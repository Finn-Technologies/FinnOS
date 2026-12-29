//! Clipboard offers on the same event queue as the window's seat.
//! A reader may request the same text more than once, even after the
//! window loses focus. Keep a snapshot for every accepted transfer.
use super::Events;
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, Write},
    os::fd::{AsRawFd, OwnedFd},
    rc::Rc,
    time::{Duration, Instant},
};
use wayland_client::{
    protocol::{
        wl_data_device::WlDataDevice,
        wl_data_device_manager::WlDataDeviceManager,
        wl_data_source::{self, WlDataSource},
    },
    Connection, Dispatch, QueueHandle,
};

const TYPES: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
const LIMIT: usize = 8;
const TIMEOUT: Duration = Duration::from_secs(2);
pub(super) const SUPPORTED: bool = cfg!(any(target_arch = "x86_64", target_arch = "aarch64"));

struct Selection(WlDataSource, Rc<str>);

impl Drop for Selection {
    fn drop(&mut self) {
        self.0.destroy();
    }
}

pub(super) struct Sender {
    manager: WlDataDeviceManager,
    device: WlDataDevice,
    sources: VecDeque<Selection>,
    writes: Vec<Transfer>,
}

impl Sender {
    pub(super) fn new(manager: WlDataDeviceManager, device: &WlDataDevice) -> Self {
        Self {
            manager,
            device: device.clone(),
            sources: VecDeque::new(),
            writes: Vec::new(),
        }
    }

    pub(super) fn store(&mut self, text: String, serial: u32, qh: &QueueHandle<Events>) {
        let source = self.manager.create_data_source(qh, ());
        for mime in TYPES {
            source.offer(mime.into());
        }
        self.device.set_selection(Some(&source), serial);
        // The compositor cancels a replaced offer asynchronously. Keep
        // its bytes until then, including when Copy follows Cut in one
        // dispatch. Bound storage even if no cancellation comes back.
        if self.sources.len() == LIMIT {
            self.sources.pop_front();
        }
        self.sources.push_back(Selection(source, text.into()));
    }

    pub(super) fn pending(&self) -> bool {
        !self.writes.is_empty()
    }

    pub(super) fn poll(&mut self, now: Instant) {
        self.writes.retain_mut(|transfer| transfer.pending(now));
    }
}

impl Dispatch<WlDataSource, ()> for Events {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(sender) = state.sender() else { return };
        match event {
            wl_data_source::Event::Cancelled => sender.sources.retain(|s| s.0 != *source),
            wl_data_source::Event::Send { mime_type, fd }
                if TYPES.contains(&mime_type.as_str()) && sender.writes.len() < LIMIT =>
            {
                let Some(Selection(_, text)) = sender.sources.iter().find(|s| s.0 == *source)
                else {
                    return;
                };
                if let Some(transfer) = Transfer::start(fd, text.clone(), Instant::now()) {
                    sender.writes.push(transfer);
                }
            }
            _ => {}
        }
    }
}

struct Transfer {
    file: File,
    text: Rc<str>,
    offset: usize,
    deadline: Instant,
}

impl Transfer {
    fn start(fd: OwnedFd, text: Rc<str>, now: Instant) -> Option<Self> {
        if !nonblocking(&fd) {
            return None;
        }
        let mut transfer = Self {
            file: fd.into(),
            text,
            offset: 0,
            deadline: now + TIMEOUT,
        };
        transfer.pending(now).then_some(transfer)
    }

    // Never delay the window on a full pipe. Retry short writes on the
    // next frame and bound how long a stalled reader retains its snapshot.
    fn pending(&mut self, now: Instant) -> bool {
        if now >= self.deadline {
            return false;
        }
        match self.file.write(&self.text.as_bytes()[self.offset..]) {
            Ok(0) => false,
            Ok(n) => {
                self.offset += n;
                self.offset < self.text.len()
            }
            Err(e) => matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ),
        }
    }
}

#[allow(unsafe_code)]
fn nonblocking(fd: &OwnedFd) -> bool {
    use std::ffi::c_int;
    const F_GETFL: c_int = 3;
    const F_SETFL: c_int = 4;
    const O_NONBLOCK: c_int = 0o4000;
    unsafe extern "C" {
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    }
    if !SUPPORTED {
        return false;
    }
    // SAFETY: These commands on Linux x86_64 and ARM64 require no
    // argument and one c_int respectively. The owned fd stays live.
    unsafe {
        let flags = fcntl(fd.as_raw_fd(), F_GETFL);
        flags >= 0 && fcntl(fd.as_raw_fd(), F_SETFL, flags | O_NONBLOCK) >= 0
    }
}

#[cfg(all(test, any(target_arch = "x86_64", target_arch = "aarch64")))]
mod tests {
    use super::*;
    use std::io::{pipe, Read};
    use std::os::unix::net::UnixStream;

    #[test]
    fn each_reader_gets_the_complete_plain_text_and_eof() {
        let text: Rc<str> = " Café\n漢字 👋🏽 ".into();
        for _ in 0..2 {
            let (mut read, write) = pipe().unwrap();
            assert!(Transfer::start(write.into(), text.clone(), Instant::now()).is_none());
            let mut bytes = Vec::new();
            read.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, text.as_bytes());
        }
    }

    #[test]
    fn short_writes_resume_at_the_correct_byte_in_the_original_snapshot() {
        let now = Instant::now();
        let text: Rc<str> = "👋🏽abc".repeat(200_000).into();
        let (mut read, write) = UnixStream::pair().unwrap();
        read.set_nonblocking(true).unwrap();
        let mut transfer = Transfer::start(write.into(), text.clone(), now).unwrap();
        assert!(transfer.offset > 0 && transfer.offset < text.len());
        let mut result = Vec::new();
        for _ in 0..1024 {
            let e = read.read_to_end(&mut result).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::WouldBlock);
            if !transfer.pending(now) {
                break;
            }
        }
        drop(transfer);
        read.read_to_end(&mut result).unwrap();
        assert_eq!(result.len(), text.len());
        assert_eq!(result, text.as_bytes());
    }

    #[test]
    fn stalled_readers_time_out_and_closed_readers_do_not_retain_text() {
        let now = Instant::now();
        let text: Rc<str> = "a".repeat(2 * 1024 * 1024).into();
        let (read, write) = pipe().unwrap();
        let mut transfer = Transfer::start(write.into(), text.clone(), now).unwrap();
        assert!(transfer.pending(now));
        assert!(!transfer.pending(now + TIMEOUT));
        drop(transfer);
        drop(read);
        let (read, write) = pipe().unwrap();
        drop(read);
        assert!(Transfer::start(write.into(), text.clone(), now).is_none());
        assert_eq!(Rc::strong_count(&text), 1);
    }
}
