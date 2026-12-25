//! Clipboard transfers are direct between the two clients. The server never
//! buffers contents or keeps a source alive after its Wayland object dies.
use super::{seat, send_with_fds, ClientConn, CompositorState, ObjKind, WireBuf, WireReader};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    net::Shutdown,
    os::unix::{io::AsRawFd, net::UnixStream},
    rc::{Rc, Weak},
};

const SERVER_IDS: u32 = 0xff00_0000;
const MAX_OFFERS: usize = 128;

#[derive(Clone, Debug)]
pub(super) enum Object {
    Manager(u32),
    Source(Rc<Source>),
    Device {
        version: u32,
        last: Option<(u64, u64)>,
    },
    Offer(u64, u64),
}

#[derive(Debug)]
pub(super) struct Source {
    stream: Weak<UnixStream>,
    uid: u32,
    id: u32,
    types: RefCell<Vec<String>>,
    used: Cell<bool>,
}

impl Source {
    fn send(&self, msg: WireBuf, fds: &[i32]) {
        if let Some(stream) = self.stream.upgrade() {
            if send_with_fds(stream.as_raw_fd(), &msg.finish(), fds).is_err() {
                // A short write may have left a partial message on the wire.
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }

    fn cancel(&self) {
        self.send(WireBuf::new(self.id, 2), &[]);
    }
}

#[derive(Default)]
pub(super) struct Peer {
    serials: VecDeque<u32>,
    focus: Option<u32>,
    epoch: u64,
    next_offer: u32,
}

impl Peer {
    pub(super) fn record(&mut self, serial: u32) {
        if self.serials.len() == 32 {
            self.serials.pop_front();
        }
        self.serials.push_back(serial);
    }

    // A delayed set_selection must not supersede a newer copy. Queue order
    // remains meaningful across the Wayland serial counter wrapping to zero.
    fn consume(&mut self, serial: u32) -> bool {
        let Some(index) = self.serials.iter().position(|&s| s == serial) else {
            return false;
        };
        self.serials.drain(..=index);
        true
    }

    pub(super) fn focus(&mut self, surface: Option<u32>) {
        if self.focus != surface {
            self.serials.clear();
            self.focus = surface;
            self.epoch += 1;
        }
    }
}

impl ClientConn {
    pub(super) fn valid_new_id(&self, id: u32) -> bool {
        (1..SERVER_IDS).contains(&id) && !self.objects.contains_key(&id)
    }

    fn can_select(&self, state: &CompositorState) -> bool {
        self.selection.focus.is_some()
            && self.surface_for(seat::focused(state)) == self.selection.focus
            && state.desktop_protocol_allowed(self.peer_uid)
    }

    fn offer(&mut self, device: u32, owner: Option<&Source>, generation: u64) {
        let mut id = 0;
        if let Some(source) = owner {
            if self
                .objects
                .keys()
                .filter(|&&key| key >= SERVER_IDS)
                .count()
                >= MAX_OFFERS
            {
                return self.send_error(device, 0, "too many outstanding selection offers");
            }
            loop {
                id = self.selection.next_offer.max(SERVER_IDS);
                self.selection.next_offer = id.wrapping_add(1);
                if !self.objects.contains_key(&id) {
                    break;
                }
            }
            self.objects.insert(
                id,
                ObjKind::Data(Object::Offer(generation, self.selection.epoch)),
            );
            let mut announce = WireBuf::new(device, 0);
            announce.u32(id);
            self.send(announce.finish(), &[]);
            for mime in source.types.borrow().iter() {
                let mut event = WireBuf::new(id, 0);
                event.string(mime);
                self.send(event.finish(), &[]);
            }
        }
        let mut event = WireBuf::new(device, 5);
        event.u32(id);
        self.send(event.finish(), &[]);
    }
}

#[derive(Default)]
pub(super) struct Clipboard {
    owner: Option<Weak<Source>>,
    generation: u64,
}

impl Clipboard {
    fn replace(&mut self, source: Option<&Rc<Source>>) {
        if let Some(old) = self.owner.take().and_then(|s| s.upgrade()) {
            old.cancel();
        }
        self.owner = source.map(Rc::downgrade);
        self.generation += 1;
    }

    pub(super) fn sync(&mut self, clients: &mut [ClientConn], state: &CompositorState) {
        let current = self
            .owner
            .as_ref()
            .and_then(Weak::upgrade)
            .filter(|s| state.desktop_protocol_allowed(s.uid));
        if self.owner.is_some() && current.is_none() {
            self.replace(None);
        }
        for c in clients {
            let focus = c.can_select(state);
            let next = focus.then_some((self.generation, c.selection.epoch));
            let mut updates = Vec::new();
            for (&id, kind) in &mut c.objects {
                if let ObjKind::Data(Object::Device { last, .. }) = kind {
                    if *last != next {
                        *last = next;
                        updates.push(id);
                    }
                }
            }
            for device in updates {
                let owner = current.as_deref().filter(|s| focus && s.uid == c.peer_uid);
                c.offer(device, owner, self.generation);
            }
        }
    }

    pub(super) fn request(
        &mut self,
        c: &mut ClientConn,
        state: &CompositorState,
        id: u32,
        object: Object,
        op: u16,
        r: &mut WireReader<'_>,
    ) {
        use Object::*;
        match (object, op) {
            (Manager(version), 0 | 1) => {
                let Some(new) = r.u32().filter(|n| c.valid_new_id(*n)) else {
                    return c.send_error(id, 0, "invalid data object id");
                };
                let kind = if op == 0 {
                    Source(Rc::new(self::Source {
                        stream: Rc::downgrade(&c.stream),
                        id: new,
                        uid: c.peer_uid,
                        types: RefCell::default(),
                        used: Cell::new(false),
                    }))
                } else {
                    if !matches!(
                        r.u32().and_then(|n| c.objects.get(&n)),
                        Some(ObjKind::Seat(_))
                    ) {
                        return c.send_error(id, 0, "invalid selection seat");
                    }
                    Device {
                        version,
                        last: None,
                    }
                };
                c.objects.insert(new, ObjKind::Data(kind));
            }
            (Source(src), 0) => {
                let Some(mime) = r
                    .string()
                    .filter(|s| !s.is_empty() && s.len() <= 256 && !s.contains('\0'))
                else {
                    return c.send_error(id, 0, "invalid MIME type");
                };
                let mut types = src.types.borrow_mut();
                if types.len() >= 64 || src.used.get() {
                    return c.send_error(id, 0, "invalid selection source");
                }
                if !types.iter().any(|s| s == mime) {
                    types.push(mime.to_owned());
                }
            }
            (Device { .. }, 1) => {
                let (Some(key), Some(serial)) = (r.u32(), r.u32()) else {
                    return c.send_error(id, 0, "malformed selection");
                };
                if !c.can_select(state) || !c.selection.consume(serial) {
                    return;
                }
                if key == 0 {
                    self.replace(None);
                } else if let Some(ObjKind::Data(Source(src))) = c.objects.get(&key) {
                    if src.used.replace(true) {
                        return c.send_error(id, 1, "selection source already used");
                    }
                    self.replace(Some(src));
                } else {
                    c.send_error(id, 0, "invalid selection source");
                }
            }
            (Offer(generation, epoch), 1) => {
                if c.rx_fds.is_empty() {
                    return c.send_error(id, 0, "missing transfer descriptor");
                }
                // Consume even rejected transfers so later requests see their own fd.
                let fd = c.rx_fds.remove(0);
                if generation != self.generation
                    || epoch != c.selection.epoch
                    || !c.can_select(state)
                {
                    return;
                }
                let Some(source) = self.owner.as_ref().and_then(Weak::upgrade) else {
                    return;
                };
                let Some(mime) = r.string() else { return };
                if source.uid != c.peer_uid || !source.types.borrow().iter().any(|s| s == mime) {
                    return;
                }
                let mut event = WireBuf::new(source.id, 1);
                event.string(mime);
                source.send(event, &[fd.as_raw_fd()]);
            }
            (Source(_), 1) | (Device { version: 2.., .. }, 2) => {
                c.objects.remove(&id);
                c.send_delete_id(id);
            }
            (Offer(..), 2) => {
                c.objects.remove(&id);
            }
            // No drag targets exist on the virtual seat. End a drag immediately.
            (Device { .. }, 0) => {
                if let Some(ObjKind::Data(Source(src))) = r.u32().and_then(|n| c.objects.get(&n)) {
                    if !src.used.replace(true) {
                        src.cancel();
                    }
                }
            }
            (Source(_), 2) | (Offer(..), 0) => {}
            _ => c.send_error(id, 1, "unsupported data device request"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{test_temp_dir, LOCK_REQUEST_FILE, LOGOUT_REQUEST_FILE};
    use finn_comp_core::{Rect, SceneLayer};
    use std::{
        fs,
        io::{Read, Write},
        time::Duration,
    };

    const MIME: &str = "text/plain;charset=utf-8";

    fn peer(state: &mut CompositorState) -> (ClientConn, UnixStream, u64) {
        let (server, wire) = UnixStream::pair().unwrap();
        let mut c = ClientConn::new(server).unwrap();
        c.peer_uid = 1001;
        let window = state
            .add_window(
                SceneLayer::Toplevels,
                String::new(),
                String::new(),
                Rect {
                    x: 0,
                    y: 0,
                    width: 120,
                    height: 100,
                },
                c.peer_pid,
            )
            .get();
        c.objects.insert(
            2,
            ObjKind::Surface {
                window_id: Some(window),
            },
        );
        c.objects.insert(3, ObjKind::Seat(7));
        c.objects.insert(4, ObjKind::Data(Object::Manager(3)));
        (c, wire, window)
    }

    fn request(cb: &mut Clipboard, state: &CompositorState, c: &mut ClientConn, msg: WireBuf) {
        let bytes = msg.finish();
        let mut r = WireReader::new(&bytes);
        let id = r.u32().unwrap();
        let op = r.u32().unwrap() as u16;
        let ObjKind::Data(kind) = c.objects[&id].clone() else {
            panic!()
        };
        cb.request(c, state, id, kind, op, &mut r);
        assert!(!c.dead);
    }

    fn words(id: u32, op: u16, args: &[u32]) -> WireBuf {
        let mut msg = WireBuf::new(id, op);
        for &arg in args {
            msg.u32(arg);
        }
        msg
    }

    fn receive(
        cb: &mut Clipboard,
        state: &CompositorState,
        c: &mut ClientConn,
        offer: u32,
        mime: &str,
    ) -> UnixStream {
        let (reader, writer) = UnixStream::pair().unwrap();
        reader
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        c.rx_fds.push(writer.into());
        let mut msg = WireBuf::new(offer, 1);
        msg.string(mime);
        request(cb, state, c, msg);
        assert!(c.rx_fds.is_empty());
        reader
    }

    #[test]
    fn delayed_and_replayed_selections_cannot_replace_newer_copies() {
        let mut peer = Peer::default();
        for serial in [u32::MAX - 1, u32::MAX, 1, 2] {
            peer.record(serial);
        }
        assert!(!peer.consume(45));
        assert!(peer.consume(1));
        assert!(!peer.consume(u32::MAX));
        assert!(!peer.consume(1));
        assert!(peer.consume(2));
    }

    #[test]
    fn selection_is_scoped_to_focus_source_lifetime_and_login() {
        let dir = test_temp_dir("selection");
        let marker = dir.join("login-user");
        fs::write(&marker, "tester\n1001\n").unwrap();
        let mut state = CompositorState::new(320, 200, 1, dir.clone(), marker, true, true);
        let mut cb = Clipboard::default();
        let (mut owner, mut wire, a) = peer(&mut state);
        let (mut reader, _reader_wire, b) = peer(&mut state);
        request(&mut cb, &state, &mut reader, words(4, 1, &[5, 3]));
        request(&mut cb, &state, &mut owner, words(4, 1, &[5, 3]));
        request(&mut cb, &state, &mut owner, words(4, 0, &[6]));
        let mut mime = WireBuf::new(6, 0);
        mime.string(MIME);
        request(&mut cb, &state, &mut owner, mime);
        let mut clients = [owner, reader];
        state.focus_window(a);
        seat::sync_focus(&mut clients, &state);
        clients[0].selection.record(42);
        request(&mut cb, &state, &mut clients[0], words(5, 1, &[6, 99]));
        assert!(cb.owner.is_none());
        request(&mut cb, &state, &mut clients[0], words(5, 1, &[6, 42]));
        cb.sync(&mut clients, &state);
        assert!(clients[0].objects.contains_key(&SERVER_IDS));
        assert!(!clients[1].objects.contains_key(&SERVER_IDS));
        state.focus_window(b);
        seat::sync_focus(&mut clients, &state);
        cb.sync(&mut clients, &state);
        assert!(clients[0].selection.serials.is_empty());
        request(&mut cb, &state, &mut clients[0], words(5, 1, &[0, 42]));
        assert!(cb.owner.is_some());
        for (index, mime) in [(0, MIME), (1, "image/png")] {
            assert_eq!(
                receive(&mut cb, &state, &mut clients[index], SERVER_IDS, mime)
                    .read(&mut [0])
                    .unwrap(),
                0
            );
        }
        let mut rx = receive(&mut cb, &state, &mut clients[1], SERVER_IDS, MIME);
        let mut raw = Vec::new();
        let mut fds = Vec::new();
        loop {
            let (id, op, payload) =
                super::super::tests::read_wire_msg(&mut wire, &mut raw, &mut fds);
            if id == 6 {
                assert_eq!(op, 1);
                assert_eq!(WireReader::new(&payload).string(), Some(MIME));
                break;
            }
        }
        assert_eq!(fds.len(), 1);
        UnixStream::from(fds.pop().unwrap())
            .write_all(b"14")
            .unwrap();
        let mut data = String::new();
        rx.read_to_string(&mut data).unwrap();
        assert_eq!(data, "14");
        clients[1].peer_uid = 1002;
        assert_eq!(
            receive(&mut cb, &state, &mut clients[1], SERVER_IDS, MIME)
                .read(&mut [0])
                .unwrap(),
            0
        );
        clients[1].peer_uid = 1001;
        for file in [LOCK_REQUEST_FILE, LOGOUT_REQUEST_FILE] {
            fs::write(dir.join(file), "1").unwrap();
            assert_eq!(
                receive(&mut cb, &state, &mut clients[1], SERVER_IDS, MIME)
                    .read(&mut [0])
                    .unwrap(),
                0
            );
            cb.sync(&mut clients, &state);
            assert!(cb.owner.is_none());
            fs::remove_file(dir.join(file)).unwrap();
        }
        clients[1].selection.record(47);
        request(&mut cb, &state, &mut clients[1], words(4, 0, &[7]));
        request(&mut cb, &state, &mut clients[1], words(5, 1, &[7, 47]));
        assert!(cb.owner.is_some());
        request(&mut cb, &state, &mut clients[1], words(7, 1, &[]));
        cb.sync(&mut clients, &state);
        assert!(cb.owner.is_none());
        // Disconnect without destroying the source. The surviving client
        // must never see a selection backed by a dead socket.
        clients[1].selection.record(48);
        request(&mut cb, &state, &mut clients[1], words(4, 0, &[8]));
        request(&mut cb, &state, &mut clients[1], words(5, 1, &[8, 48]));
        let [survivor, disconnected] = clients;
        drop(disconnected);
        state.close_window(b);
        let mut clients = [survivor];
        seat::sync_focus(&mut clients, &state);
        cb.sync(&mut clients, &state);
        assert!(cb.owner.is_none());
        assert!(clients[0].can_select(&state));
        fs::remove_dir_all(dir).unwrap();
    }
}
