//! A read-only data device for explicit pastes. Clipboard::load waits for
//! EOF and buffers the whole reply. Keep the display thread responsive even
//! when the owner goes away mid-transfer or sends more than a field accepts.
use super::Events;
use std::{
    io::{self, Read},
    os::{fd::AsFd, unix::net::UnixStream},
    task::Poll,
    time::{Duration, Instant},
};
use wayland_client::{
    delegate_noop, event_created_child,
    globals::GlobalList,
    protocol::{
        wl_data_device::{self, WlDataDevice},
        wl_data_device_manager::WlDataDeviceManager,
        wl_data_offer::{self, WlDataOffer},
        wl_seat::WlSeat,
    },
    Connection, Dispatch, Proxy, QueueHandle,
};

const TIMEOUT: Duration = Duration::from_secs(2);
const MAX_REQUEST: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
enum ReadState {
    Pending,
    Complete,
    Rejected,
}

pub(super) struct Transfer {
    target: usize,
    limit: usize,
    expires: Instant,
    stream: UnixStream,
    bytes: Vec<u8>,
}

impl Transfer {
    fn new(target: usize, limit: usize, now: Instant) -> io::Result<(Self, UnixStream)> {
        let (stream, write) = UnixStream::pair()?;
        stream.set_nonblocking(true)?;
        Ok((
            Self {
                target,
                limit: limit.min(MAX_REQUEST),
                expires: now + TIMEOUT,
                stream,
                bytes: Vec::new(),
            },
            write,
        ))
    }

    fn drain(&mut self, now: Instant) -> ReadState {
        if now >= self.expires {
            return ReadState::Rejected;
        }
        let mut buffer = [0; 4096];
        loop {
            let count = buffer.len().min(self.limit - self.bytes.len() + 1);
            match self.stream.read(&mut buffer[..count]) {
                Ok(0) => return ReadState::Complete,
                Ok(n) if self.bytes.len() + n <= self.limit => {
                    self.bytes.extend_from_slice(&buffer[..n])
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return ReadState::Pending,
                _ => return ReadState::Rejected,
            }
        }
    }

    fn poll(&mut self, now: Instant) -> Poll<Option<String>> {
        match self.drain(now) {
            ReadState::Pending => Poll::Pending,
            ReadState::Rejected => Poll::Ready(None),
            ReadState::Complete => Poll::Ready(
                String::from_utf8(std::mem::take(&mut self.bytes))
                    .ok()
                    .filter(|s| !s.is_empty()),
            ),
        }
    }
}

// A single-use owner can finish writing and clear the selection before
// our next frame. Preserve only an already complete reply on withdrawal.
// A replacement offer always cancels, as does an incomplete transfer.
// Delivery still checks the deadline, focus and field constraints.
fn selection_changed(transfer: &mut Option<Transfer>, withdrawn: bool, now: Instant) {
    if withdrawn
        && transfer
            .as_mut()
            .is_some_and(|t| t.drain(now) == ReadState::Complete)
    {
        return;
    }
    *transfer = None;
}

fn rank(mime: &str) -> Option<usize> {
    [
        "text/plain;charset=utf-8",
        "text/plain; charset=utf-8",
        "UTF8_STRING",
        "text/plain",
    ]
    .iter()
    .position(|s| mime.eq_ignore_ascii_case(s))
}

struct Offer {
    id: WlDataOffer,
    mime: Option<String>,
}

impl Drop for Offer {
    fn drop(&mut self) {
        self.id.destroy();
    }
}

pub(super) struct Receiver {
    seat_name: u32,
    seat: WlSeat,
    device: WlDataDevice,
    announced: Option<Offer>,
    selection: Option<Offer>,
    drag: Option<Offer>,
    pub(super) transfer: Option<Transfer>,
}

impl Receiver {
    pub(super) fn bind(globals: &GlobalList, qh: &QueueHandle<Events>) -> Option<Self> {
        // Winit's keyboard events carry no Wayland seat ID. Never guess
        // between multiple seats or carry an offer across a seat change.
        let seat_name = globals.contents().with_list(|list| {
            let mut seats = list.iter().filter(|g| g.interface == "wl_seat");
            let seat = seats.next()?;
            seats.next().is_none().then_some(seat.name)
        })?;
        let manager = globals
            .bind::<WlDataDeviceManager, _, _>(qh, 2..=3, ())
            .ok()?;
        let seat = globals.bind::<WlSeat, _, _>(qh, 1..=5, ()).ok()?;
        let device = manager.get_data_device(&seat, qh, ());
        Some(Self {
            seat_name,
            seat,
            device,
            announced: None,
            selection: None,
            drag: None,
            transfer: None,
        })
    }

    pub(super) fn removed(&self, name: u32) -> bool {
        name == self.seat_name
    }

    pub(super) fn offers_text(&self) -> bool {
        self.selection
            .as_ref()
            .is_some_and(|offer| offer.mime.is_some())
    }

    pub(super) fn request(&mut self, target: usize, limit: usize) -> Option<()> {
        self.transfer = None;
        let offer = self.selection.as_ref()?;
        let mime = offer.mime.clone()?;
        let (transfer, write) = Transfer::new(target, limit, Instant::now()).ok()?;
        offer.id.receive(mime, write.as_fd());
        self.transfer = Some(transfer);
        Some(())
    }

    pub(super) fn poll(&mut self, now: Instant) -> Option<(usize, String)> {
        let transfer = self.transfer.as_mut()?;
        let Poll::Ready(text) = transfer.poll(now) else {
            return None;
        };
        let target = transfer.target;
        self.transfer = None;
        text.map(|s| (target, s))
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.device.release();
        if self.seat.version() >= 5 {
            self.seat.release();
        }
    }
}

delegate_noop!(Events: ignore WlDataDeviceManager);
delegate_noop!(Events: ignore WlSeat);

impl Dispatch<WlDataDevice, ()> for Events {
    event_created_child!(Events, WlDataDevice, [0 => (WlDataOffer, ())]);
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_device::Event;
        let Some(receiver) = state.paste.as_mut() else {
            if let Event::DataOffer { id } = event {
                id.destroy()
            }
            return;
        };
        match event {
            Event::DataOffer { id } => receiver.announced = Some(Offer { id, mime: None }),
            Event::Selection { id } => {
                selection_changed(&mut receiver.transfer, id.is_none(), Instant::now());
                receiver.selection = receiver
                    .announced
                    .take()
                    .filter(|offer| Some(&offer.id) == id.as_ref());
            }
            // Drag offers cannot provide clipboard input. Retain until
            // the compositor finishes the drag interaction.
            Event::Enter { id, .. } => {
                receiver.drag = receiver
                    .announced
                    .take()
                    .filter(|offer| Some(&offer.id) == id.as_ref())
            }
            Event::Leave | Event::Drop => receiver.drag = None,
            _ => {}
        }
    }
}

impl Dispatch<WlDataOffer, ()> for Events {
    fn event(
        state: &mut Self,
        id: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let wl_data_offer::Event::Offer { mime_type } = event else {
            return;
        };
        let Some(priority) = rank(&mime_type) else {
            return;
        };
        let Some(offer) = state.paste.as_mut().and_then(|p| p.announced.as_mut()) else {
            return;
        };
        if offer.id == *id
            && offer
                .mime
                .as_deref()
                .and_then(rank)
                .is_none_or(|r| priority < r)
        {
            // Pass back the exact offered spelling, including charset case.
            offer.mime = Some(mime_type);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn withdrawn_offer_preserves_only_a_finished_reply() {
        let now = Instant::now();
        for (eof, withdrawn) in [(true, true), (false, true), (true, false), (false, false)] {
            let (incoming, mut writer) = Transfer::new(25, 4, now).unwrap();
            writer.write_all(b"old").unwrap();
            let mut transfer = Some(incoming);
            assert_eq!(transfer.as_mut().unwrap().poll(now), Poll::Pending);
            writer.write_all(b"!").unwrap();
            if eof {
                writer.shutdown(std::net::Shutdown::Write).unwrap();
            }
            selection_changed(&mut transfer, withdrawn, now);
            if eof && withdrawn {
                let mut kept = transfer.unwrap();
                assert_eq!(kept.target, 25);
                assert_eq!(kept.poll(now), Poll::Ready(Some("old!".into())));
            } else {
                assert!(transfer.is_none());
            }
        }
    }

    #[test]
    fn single_use_sources_are_subject_to_the_same_limits() {
        let now = Instant::now();
        for bytes in [b"".as_slice(), b"\xff", b"12345", b"late"] {
            let (incoming, mut writer) = Transfer::new(25, 4, now).unwrap();
            writer.write_all(bytes).unwrap();
            drop(writer);
            let mut transfer = Some(incoming);
            selection_changed(&mut transfer, true, now);
            if bytes == b"12345" {
                assert!(transfer.is_none());
            } else {
                let at = if bytes == b"late" { now + TIMEOUT } else { now };
                assert_eq!(transfer.unwrap().poll(at), Poll::Ready(None));
            }
        }
    }

    #[test]
    fn only_plain_utf8_text_is_accepted() {
        assert_eq!(rank("text/plain;charset=UTF-8"), Some(0));
        assert_eq!(rank("UTF8_STRING"), Some(2));
        assert_eq!(rank("text/html"), None);
        assert_eq!(rank("text/plain;charset=iso-8859-1"), None);
        assert_eq!(rank("image/png"), None);
    }
    #[test]
    fn never_returns_partial_or_late_text() {
        let now = Instant::now();
        let (mut incoming, mut writer) = Transfer::new(15, 4, now).unwrap();
        writer.write_all(&[0xc3]).unwrap();
        assert_eq!(incoming.poll(now), Poll::Pending);
        writer.write_all(&[0xa9, b'b', b'c']).unwrap();
        assert_eq!(incoming.poll(now), Poll::Pending);
        drop(writer);
        assert_eq!(incoming.poll(now), Poll::Ready(Some("ébc".into())));
        let (mut late, mut writer) = Transfer::new(15, 128, now).unwrap();
        writer.write_all(b"late").unwrap();
        assert_eq!(late.poll(now), Poll::Pending);
        drop(writer);
        assert_eq!(late.poll(now + TIMEOUT), Poll::Ready(None));
    }
    #[test]
    fn invalid_empty_and_oversized_payloads_are_rejected() {
        let now = Instant::now();
        for text in [b"".as_slice(), b"\xff", b"12345"] {
            let (mut incoming, mut writer) = Transfer::new(0, 4, now).unwrap();
            writer.write_all(text).unwrap();
            drop(writer);
            assert_eq!(incoming.poll(now), Poll::Ready(None));
        }
        let (incoming, _) = Transfer::new(0, usize::MAX, now).unwrap();
        assert_eq!(incoming.limit, MAX_REQUEST);
    }
}
