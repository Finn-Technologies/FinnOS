//! A shared data device for Copy, Paste and file drops. Clipboard::load waits for
//! EOF and buffers the whole reply. Keep the display thread responsive even
//! when the owner goes away mid-transfer or sends more than a field accepts.
mod files;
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
    Connection, Dispatch, QueueHandle,
};
use wayland_protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_manager_v1::ZwpPrimarySelectionDeviceManagerV1 as PrimaryManager,
    zwp_primary_selection_device_v1::{
        self as primary_device, ZwpPrimarySelectionDeviceV1 as PrimaryDevice,
    },
    zwp_primary_selection_offer_v1::{
        self as primary_offer, ZwpPrimarySelectionOfferV1 as PrimaryOffer,
    },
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
    source: Source,
    payload: Payload,
}

struct Payload {
    limit: usize,
    expires: Instant,
    stream: UnixStream,
    bytes: Vec<u8>,
}

impl Transfer {
    fn new(target: usize, limit: usize, now: Instant) -> io::Result<(Self, UnixStream)> {
        let (payload, writer) = Payload::new(limit, now)?;
        Ok((
            Self {
                target,
                source: Source::Clipboard,
                payload,
            },
            writer,
        ))
    }

    fn poll(&mut self, now: Instant) -> Poll<Option<String>> {
        self.payload.poll(now)
    }
}

impl Payload {
    fn new(limit: usize, now: Instant) -> io::Result<(Self, UnixStream)> {
        let (stream, write) = UnixStream::pair()?;
        stream.set_nonblocking(true)?;
        Ok((
            Self {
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

/// A clipboard paste replaces the selection. Only a middle click
/// requests primary text and carries the clicked UTF-8 byte offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Clipboard,
    Primary(usize),
}

// A single-use owner can finish writing and clear the selection before
// our next frame. Preserve only an already complete reply on withdrawal.
// A replacement offer always cancels, as does an incomplete transfer.
// Delivery still checks the deadline, focus and field constraints.
fn selection_changed(
    transfer: &mut Option<Transfer>,
    primary: bool,
    withdrawn: bool,
    now: Instant,
) {
    // The two owners can change independently.
    if transfer
        .as_ref()
        .is_some_and(|t| matches!(t.source, Source::Primary(_)) != primary)
    {
        return;
    }
    if withdrawn
        && transfer
            .as_mut()
            .is_some_and(|t| t.payload.drain(now) == ReadState::Complete)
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

#[derive(PartialEq)]
enum Id {
    Clipboard(WlDataOffer),
    Primary(PrimaryOffer),
}

struct Offer {
    id: Id,
    uris: bool,
    mime: Option<String>,
}

impl Drop for Offer {
    fn drop(&mut self) {
        match &self.id {
            Id::Clipboard(id) => id.destroy(),
            Id::Primary(id) => id.destroy(),
        }
    }
}

// The protocols can interleave. Each device announces its own MIME
// types before assigning the offer to a selection (or a drag).
#[derive(Default)]
struct Offers {
    announced: Option<Offer>,
    selection: Option<Offer>,
}

impl Offers {
    fn announce(&mut self, id: Id) {
        self.announced = Some(Offer {
            id,
            mime: None,
            uris: false,
        });
    }

    fn mime(&mut self, id: Id, mime: String) {
        if mime == files::MIME {
            if let Some(offer) = self.announced.as_mut().filter(|o| o.id == id) {
                offer.uris = true;
            }
            return;
        }
        let Some(priority) = rank(&mime) else { return };
        let Some(offer) = &mut self.announced else {
            return;
        };
        if offer.id == id
            && offer
                .mime
                .as_deref()
                .and_then(rank)
                .is_none_or(|r| priority < r)
        {
            // Pass the exact spelling back, including charset case.
            offer.mime = Some(mime);
        }
    }

    fn take(&mut self, id: Option<Id>) -> Option<Offer> {
        self.announced
            .take()
            .filter(|offer| Some(&offer.id) == id.as_ref())
    }
}

pub(super) struct Receiver {
    pub(super) sender: Option<super::copy::Sender>,
    device: WlDataDevice,
    primary_device: Option<PrimaryDevice>,
    clipboard: Offers,
    primary: Offers,
    pub(super) files: files::Files,
    pub(super) transfer: Option<Transfer>,
}

impl Receiver {
    pub(super) fn bind(
        globals: &GlobalList,
        qh: &QueueHandle<Events>,
        seat: &WlSeat,
        surface: &wayland_client::protocol::wl_surface::WlSurface,
        wants_primary: bool,
        copy: bool,
    ) -> Option<Self> {
        let manager = globals
            .bind::<WlDataDeviceManager, _, _>(qh, 2..=3, ())
            .ok()?;
        let device = manager.get_data_device(seat, qh, ());
        let primary_device = if wants_primary {
            globals
                .bind::<PrimaryManager, _, _>(qh, 1..=1, ())
                .ok()
                .map(|manager| {
                    let device = manager.get_device(seat, qh, ());
                    manager.destroy();
                    device
                })
        } else {
            None
        };
        Some(Self {
            sender: copy.then(|| super::copy::Sender::new(manager, &device)),
            device,
            primary_device,
            clipboard: Offers::default(),
            primary: Offers::default(),
            files: files::Files::new(surface),
            transfer: None,
        })
    }

    pub(super) fn offers_text(&self) -> bool {
        self.clipboard
            .selection
            .as_ref()
            .is_some_and(|offer| offer.mime.is_some())
    }

    pub(super) fn request(&mut self, target: usize, limit: usize, source: Source) -> Option<()> {
        self.transfer = None;
        let offer = match source {
            Source::Clipboard => self.clipboard.selection.as_ref()?,
            Source::Primary(_) => self.primary.selection.as_ref()?,
        };
        let mime = offer.mime.clone()?;
        let (mut transfer, write) = Transfer::new(target, limit, Instant::now()).ok()?;
        transfer.source = source;
        match &offer.id {
            Id::Clipboard(id) => id.receive(mime, write.as_fd()),
            Id::Primary(id) => id.receive(mime, write.as_fd()),
        }
        self.transfer = Some(transfer);
        Some(())
    }

    pub(super) fn poll(&mut self, now: Instant) -> Option<(usize, Source, String)> {
        let transfer = self.transfer.as_mut()?;
        let Poll::Ready(text) = transfer.poll(now) else {
            return None;
        };
        let (target, source) = (transfer.target, transfer.source);
        self.transfer = None;
        text.map(|s| (target, source, s))
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.sender = None;
        self.device.release();
        if let Some(device) = &self.primary_device {
            device.destroy();
        }
    }
}

delegate_noop!(Events: ignore WlDataDeviceManager);
delegate_noop!(Events: ignore PrimaryManager);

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
        let offers = &mut receiver.clipboard;
        match event {
            Event::DataOffer { id } => offers.announce(Id::Clipboard(id)),
            Event::Selection { id } => {
                selection_changed(&mut receiver.transfer, false, id.is_none(), Instant::now());
                offers.selection = offers.take(id.map(Id::Clipboard));
            }
            Event::Enter {
                id,
                serial,
                surface,
                x,
                y,
            } => {
                receiver
                    .files
                    .enter(surface, serial, offers.take(id.map(Id::Clipboard)), x, y);
            }
            Event::Motion { x, y, .. } => receiver.files.motion(x, y),
            Event::Leave => receiver.files.leave(),
            Event::Drop => receiver.files.receive(),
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
        let Some(receiver) = &mut state.paste else {
            return;
        };
        match event {
            wl_data_offer::Event::Offer { mime_type } => {
                receiver
                    .clipboard
                    .mime(Id::Clipboard(id.clone()), mime_type);
            }
            wl_data_offer::Event::Action { dnd_action } => receiver.files.action(id, dnd_action),
            _ => {}
        }
    }
}

impl Dispatch<PrimaryDevice, ()> for Events {
    event_created_child!(Events, PrimaryDevice, [0 => (PrimaryOffer, ())]);
    fn event(
        state: &mut Self,
        _: &PrimaryDevice,
        event: primary_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use primary_device::Event;
        let Some(receiver) = state.paste.as_mut() else {
            if let Event::DataOffer { offer } = event {
                offer.destroy();
            }
            return;
        };
        let offers = &mut receiver.primary;
        match event {
            Event::DataOffer { offer } => offers.announce(Id::Primary(offer)),
            Event::Selection { id } => {
                selection_changed(&mut receiver.transfer, true, id.is_none(), Instant::now());
                offers.selection = offers.take(id.map(Id::Primary));
            }
            _ => {}
        }
    }
}

impl Dispatch<PrimaryOffer, ()> for Events {
    fn event(
        state: &mut Self,
        id: &PrimaryOffer,
        event: primary_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let (Some(receiver), primary_offer::Event::Offer { mime_type }) =
            (&mut state.paste, event)
        {
            receiver.primary.mime(Id::Primary(id.clone()), mime_type);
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
            selection_changed(&mut transfer, false, withdrawn, now);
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
    fn primary_and_clipboard_owners_change_independently() {
        let now = Instant::now();
        for source in [Source::Clipboard, Source::Primary(7)] {
            let primary = matches!(source, Source::Primary(_));
            let (mut incoming, mut writer) = Transfer::new(42, 16, now).unwrap();
            incoming.source = source;
            let mut transfer = Some(incoming);
            writer.write_all(b"first").unwrap();
            selection_changed(&mut transfer, !primary, true, now);
            selection_changed(&mut transfer, !primary, false, now);
            let t = transfer.as_mut().unwrap();
            assert_eq!(t.source, source);
            assert_eq!(t.poll(now), Poll::Pending);
            writer.write_all(b" last").unwrap();
            drop(writer);
            selection_changed(&mut transfer, primary, true, now);
            assert_eq!(
                transfer.as_mut().unwrap().poll(now),
                Poll::Ready(Some("first last".into()))
            );
            selection_changed(&mut transfer, primary, false, now);
            assert!(transfer.is_none());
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
            selection_changed(&mut transfer, false, true, now);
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
        assert_eq!(rank(files::MIME), None);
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
        assert_eq!(incoming.payload.limit, MAX_REQUEST);
    }
}
