//! One local file offered to an explicit area of a live window.
//! Keep drag offers independent of the two text selections. Only a
//! completed drop may start a bounded read. Never negotiate a move.
use super::{Id, Offer, Payload};
use crate::Area;
use std::{os::fd::AsFd, path::PathBuf, task::Poll, time::Instant};
use wayland_client::{
    protocol::{
        wl_data_device_manager::DndAction, wl_data_offer::WlDataOffer, wl_surface::WlSurface,
    },
    Proxy, WEnum,
};

pub(super) const MIME: &str = "text/uri-list";
const LIMIT: usize = 16 * 1024;

fn local_file(list: &str) -> Option<PathBuf> {
    let mut entries = list
        .lines()
        .filter(|s| !s.is_empty() && !s.starts_with('#'));
    let uri = entries.next()?;
    if entries.next().is_some() || uri.contains(['?', '#']) {
        return None;
    }
    let path = uri.strip_prefix("file://")?;
    let path = path
        .strip_prefix("localhost/")
        .or_else(|| path.strip_prefix('/'))?;
    let mut bytes = vec![b'/'];
    let mut input = path.bytes();
    while let Some(b) = input.next() {
        if b == b'%' {
            let hi = (input.next()? as char).to_digit(16)?;
            let lo = (input.next()? as char).to_digit(16)?;
            let decoded = (hi * 16 + lo) as u8;
            if decoded == b'/' {
                return None;
            }
            bytes.push(decoded);
        } else {
            bytes.push(b);
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    if path.chars().any(char::is_control)
        || path[1..].split('/').any(|c| matches!(c, "" | "." | ".."))
    {
        return None;
    }
    Some(path.into())
}

struct Drag {
    offer: Offer,
    serial: u32,
    over: bool,
    copy: bool,
}

impl Drag {
    fn id(&self) -> Option<&WlDataOffer> {
        match &self.offer.id {
            Id::Clipboard(id) => Some(id),
            Id::Primary(_) => None,
        }
    }

    fn accept(&mut self, over: bool) {
        if self.over == over {
            return;
        }
        let Some(id) = self.id() else { return };
        let action = if over {
            DndAction::Copy
        } else {
            DndAction::empty()
        };
        id.set_actions(action, action);
        id.accept(self.serial, over.then(|| MIME.into()));
        self.copy = false;
        self.over = over;
    }
}

pub(in crate::wayland) struct Files {
    surface: WlSurface,
    area: Option<Area>,
    drag: Option<Drag>,
    reading: Option<(Drag, Payload)>,
}

impl Files {
    pub(super) fn new(surface: &WlSurface) -> Self {
        Self {
            surface: surface.clone(),
            area: None,
            drag: None,
            reading: None,
        }
    }

    pub(in crate::wayland) fn target(&mut self, area: Option<Area>) {
        if self.area != area {
            self.cancel();
            self.area = area;
        }
    }

    pub(in crate::wayland) fn cancel(&mut self) {
        if let Some(mut drag) = self.drag.take() {
            drag.accept(false);
        }
        self.reading = None;
    }

    pub(super) fn enter(
        &mut self,
        surface: WlSurface,
        serial: u32,
        offer: Option<Offer>,
        x: f64,
        y: f64,
    ) {
        self.drag = None;
        let Some(offer) = offer else { return };
        let Id::Clipboard(id) = &offer.id else { return };
        if surface != self.surface
            || self.area.is_none()
            || self.pending()
            || !offer.uris
            || id.version() < 3
        {
            return;
        }
        self.drag = Some(Drag {
            offer,
            serial,
            over: false,
            copy: false,
        });
        self.motion(x, y);
    }

    pub(super) fn motion(&mut self, x: f64, y: f64) {
        if let Some(drag) = &mut self.drag {
            drag.accept(self.area.is_some_and(|a| a.contains(x as f32, y as f32)));
        }
    }

    pub(super) fn action(&mut self, id: &WlDataOffer, action: WEnum<DndAction>) {
        if let Some(drag) = self.drag.as_mut().filter(|d| d.id() == Some(id)) {
            drag.copy = action == WEnum::Value(DndAction::Copy);
        }
    }

    pub(super) fn leave(&mut self) {
        self.drag = None;
    }

    pub(in crate::wayland) fn enabled(&self) -> bool {
        self.area.is_some()
    }

    pub(in crate::wayland) fn over(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.over && d.copy)
    }

    pub(in crate::wayland) fn pending(&self) -> bool {
        self.reading.is_some()
    }

    pub(super) fn receive(&mut self) {
        let Some(drag) = self.drag.take().filter(|d| d.over && d.copy) else {
            return;
        };
        let Some(id) = drag.id() else { return };
        let Ok((read, write)) = Payload::new(LIMIT, Instant::now()) else {
            return;
        };
        id.receive(MIME.into(), write.as_fd());
        self.reading = Some((drag, read));
    }

    pub(in crate::wayland) fn poll(&mut self, now: Instant) -> Option<PathBuf> {
        let Poll::Ready(reply) = self.reading.as_mut()?.1.poll(now) else {
            return None;
        };
        let (drag, _) = self.reading.take()?;
        let path = local_file(&reply?)?;
        drag.id()?.finish();
        Some(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_one_local_path_once() {
        for host in ["", "localhost"] {
            let input =
                format!("# photo\r\n\r\nfile://{host}/home/test/A%20G%c3%B6l%20%231+%252F.png\r\n");
            assert_eq!(
                local_file(&input),
                Some("/home/test/A Göl #1+%2F.png".into())
            );
        }
    }

    #[test]
    fn require_a_single_local_absolute_file() {
        for case in [
            "",
            "# only a comment",
            "file://host/a",
            "smb://host/a",
            "/tmp/a",
            "file:///a\nfile:///b",
            "file://localhost",
            "file:////host/a",
            "file://localhost//a",
            "file:///a?data",
            "file:///a#b",
            "file:///a/",
            "file:///a/../b",
            "file:///a/./b",
            "file:///a/%2e%2e/b",
            "file:///a%2Fb",
            "file:///x%00y",
            "file:///a%0db",
            "file:///a%0Ab",
            "file:///a%ff",
            "file:///a%",
            "file:///a%8",
            "file:///a%ZA",
        ] {
            assert!(local_file(case).is_none(), "{case:?}");
        }
    }

    #[test]
    fn drop_transfer_waits_for_eof_and_respects_the_limit_and_deadline() {
        use std::io::Write;
        let start = Instant::now();
        let (mut data, mut writer) = Payload::new(LIMIT, start).unwrap();
        writer.write_all(b"file:///a").unwrap();
        assert_eq!(data.poll(start), Poll::Pending);
        writer.write_all(b".png\r\n").unwrap();
        drop(writer);
        assert_eq!(
            data.poll(start),
            Poll::Ready(Some("file:///a.png\r\n".into()))
        );
        let (mut data, mut writer) = Payload::new(LIMIT, start).unwrap();
        writer.write_all(&[b'a'; LIMIT + 1]).unwrap();
        assert_eq!(data.poll(start), Poll::Ready(None));
        let (mut data, _writer) = Payload::new(LIMIT, start).unwrap();
        assert_eq!(data.poll(start + super::super::TIMEOUT), Poll::Ready(None));
    }
}
