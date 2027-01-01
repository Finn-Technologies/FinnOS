//! Compositor capture backend supporting `finn_desktop_v1` (`OP_CAPTURE`) over
//! the Wayland UNIX socket and fallback to `finn_session_client::STATE_DIR/capture-request`.
//! Zero fake screenshots: returns honest errors when capture IPC is unavailable.

use image::{ColorType, ImageEncoder};
use std::{
    collections::VecDeque,
    env,
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Cursor, Write},
    os::unix::{
        fs::{DirBuilderExt, OpenOptionsExt},
        io::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const DEFAULT_WAYLAND_PATH: &str = "/run/finn/wayland-0";
const OP_CAPTURE: u32 = 1;
const WL_DISPLAY_ID: u32 = 1;
const WL_DISPLAY_SYNC: u16 = 0;
const WL_DISPLAY_GET_REGISTRY: u16 = 1;
const WL_DISPLAY_EVENT_ERROR: u16 = 0;
const WL_DISPLAY_EVENT_DELETE_ID: u16 = 1;
const WL_REGISTRY_BIND: u16 = 0;
const WL_REGISTRY_EVENT_GLOBAL: u16 = 0;
const WL_CALLBACK_EVENT_DONE: u16 = 0;
const FINN_DESKTOP_PERFORM: u16 = 0;
const FINN_DESKTOP_EVENT_FRAME: u16 = 0;
const FINN_DESKTOP_EVENT_DONE: u16 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    FullScreen,
    Delayed3,
    Delayed5,
}

impl CaptureMode {
    pub const ALL: [CaptureMode; 3] = [
        CaptureMode::FullScreen,
        CaptureMode::Delayed3,
        CaptureMode::Delayed5,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CaptureMode::FullScreen => "Full Screen",
            CaptureMode::Delayed3 => "Delayed 3s",
            CaptureMode::Delayed5 => "Delayed 5s",
        }
    }

    pub fn delay_secs(self) -> u64 {
        match self {
            CaptureMode::FullScreen => 0,
            CaptureMode::Delayed3 => 3,
            CaptureMode::Delayed5 => 5,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
    pub backend: String,
    pub saved_path: Option<PathBuf>,
}

/// Resolves candidate Wayland display sockets in priority order.
pub fn wayland_socket_candidates(
    finn_sock: Option<&str>,
    xdg_runtime: Option<&str>,
    wayland_display: Option<&str>,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(p) = finn_sock.map(str::trim).filter(|s| !s.is_empty()) {
        out.push(PathBuf::from(p));
    }
    if let Some(display) = wayland_display.map(str::trim).filter(|s| !s.is_empty()) {
        let dp = Path::new(display);
        if dp.is_absolute() {
            out.push(dp.to_path_buf());
        } else if let Some(rt) = xdg_runtime.map(str::trim).filter(|s| !s.is_empty()) {
            out.push(Path::new(rt).join(dp));
        }
    }
    out.push(PathBuf::from(DEFAULT_WAYLAND_PATH));
    out
}

pub fn current_socket_candidates() -> Vec<PathBuf> {
    let finn_sock = env::var("FINN_WAYLAND_SOCK").ok();
    let xdg_rt = env::var("XDG_RUNTIME_DIR").ok();
    let wl_disp = env::var("WAYLAND_DISPLAY").ok();
    wayland_socket_candidates(finn_sock.as_deref(), xdg_rt.as_deref(), wl_disp.as_deref())
}

/// Converts packed little-endian BGRX/RGB32 compositor pixels into straight RGBA8 bytes.
pub fn bgra_to_rgba(bgra: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
        return Err(format!("Invalid captured frame dimensions {width}x{height}"));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "Frame byte size overflow".to_owned())?;
    if bgra.len() != expected {
        return Err(format!(
            "Captured frame size mismatch: got {} bytes, expected {expected}",
            bgra.len()
        ));
    }
    let mut rgba = Vec::with_capacity(expected);
    for px in bgra.chunks_exact(4) {
        rgba.push(px[2]);
        rgba.push(px[1]);
        rgba.push(px[0]);
        rgba.push(255);
    }
    Ok(rgba)
}

/// Encodes tightly packed RGBA8 pixels into PNG bytes in-process.
pub fn encode_rgba_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "PNG byte size overflow".to_owned())?;
    if rgba.len() != expected {
        return Err(format!("Invalid RGBA buffer length: {}", rgba.len()));
    }
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(Cursor::new(&mut out));
    encoder
        .write_image(rgba, width, height, ColorType::Rgba8.into())
        .map_err(|e| format!("PNG encoding failed: {e}"))?;
    Ok(out)
}

pub fn default_filename() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("FinnOS-capture-{secs}.png")
}

pub fn default_screenshots_dir() -> PathBuf {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("Pictures").join("Screenshots")
}

pub fn save_png(path: &Path, bytes: &[u8], allow_overwrite: bool) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut opts = OpenOptions::new();
    opts.write(true).mode(0o600);
    if allow_overwrite {
        opts.create(true).truncate(true);
    } else {
        opts.create_new(true);
    }
    let mut file = opts.open(path)?;
    if let Err(err) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        if !allow_overwrite {
            let _ = fs::remove_file(path);
        }
        return Err(err);
    }
    Ok(())
}

// --- Pure-Rust Wayland finn_desktop_v1 OP_CAPTURE client ---

fn push_wl_string(buf: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = bytes.len() + 1;
    buf.extend_from_slice(&(len as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
    buf.push(0);
    let pad = (4 - (len % 4)) % 4;
    buf.resize(buf.len() + pad, 0);
}

fn read_u32(payload: &[u8], off: &mut usize) -> Option<u32> {
    let v = u32::from_le_bytes(payload.get(*off..*off + 4)?.try_into().ok()?);
    *off += 4;
    Some(v)
}

fn read_i32(payload: &[u8], off: &mut usize) -> Option<i32> {
    read_u32(payload, off).map(|v| v as i32)
}

fn read_wl_string(payload: &[u8], off: &mut usize) -> Option<String> {
    let len = read_u32(payload, off)? as usize;
    if len == 0 {
        return Some(String::new());
    }
    let raw = payload.get(*off..*off + len)?;
    let padded = (len + 3) & !3;
    *off += padded;
    let body = raw.strip_suffix(&[0]).unwrap_or(raw);
    Some(String::from_utf8_lossy(body).into_owned())
}

fn send_msg(stream: &UnixStream, object_id: u32, opcode: u16, payload: &[u8]) -> io::Result<()> {
    let total_len = 8 + payload.len();
    let mut frame = Vec::with_capacity(total_len);
    frame.extend_from_slice(&object_id.to_le_bytes());
    let word = ((total_len as u32) << 16) | (opcode as u32);
    frame.extend_from_slice(&word.to_le_bytes());
    frame.extend_from_slice(payload);

    let mut written = 0;
    while written < frame.len() {
        let n = unsafe {
            libc::send(
                stream.as_raw_fd(),
                frame[written..].as_ptr() as *const libc::c_void,
                frame.len() - written,
                libc::MSG_NOSIGNAL,
            )
        };
        if n < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        written += n as usize;
    }
    Ok(())
}

struct WaylandCaptureClient {
    stream: UnixStream,
    next_id: u32,
    registry_id: u32,
    desktop_id: Option<u32>,
    rx_buf: Vec<u8>,
    rx_fds: VecDeque<OwnedFd>,
}

impl WaylandCaptureClient {
    fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = UnixStream::connect(socket_path)
            .map_err(|e| format!("{}: {e}", socket_path.display()))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let mut client = Self {
            stream,
            next_id: 3,
            registry_id: 2,
            desktop_id: None,
            rx_buf: Vec::with_capacity(4096),
            rx_fds: VecDeque::new(),
        };
        send_msg(
            &client.stream,
            WL_DISPLAY_ID,
            WL_DISPLAY_GET_REGISTRY,
            &client.registry_id.to_le_bytes(),
        )
        .map_err(|e| format!("wl_display.get_registry failed: {e}"))?;
        let _ = client.roundtrip(true)?;
        if client.desktop_id.is_none() {
            return Err(format!(
                "{}: compositor does not advertise finn_desktop_v1",
                socket_path.display()
            ));
        }
        Ok(client)
    }

    fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(2);
        id
    }

    fn recv_more(&mut self) -> Result<(), String> {
        let mut tmp = [0u8; 4096];
        let mut cmsg_buf = [0u8; 256];
        let mut iov = libc::iovec {
            iov_base: tmp.as_mut_ptr() as *mut libc::c_void,
            iov_len: tmp.len(),
        };
        let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = cmsg_buf.as_mut_ptr() as *mut libc::c_void;
        msg.msg_controllen = cmsg_buf.len() as _;

        let n = loop {
            let r = unsafe { libc::recvmsg(self.stream.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC) };
            if r < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(format!("Wayland socket recv failed: {err}"));
            }
            if r == 0 {
                return Err("Compositor closed connection".into());
            }
            break r as usize;
        };
        self.rx_buf.extend_from_slice(&tmp[..n]);

        unsafe {
            let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
            while !cmsg.is_null() {
                if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                    let hdr_len = libc::CMSG_LEN(0) as usize;
                    let data_len = ((*cmsg).cmsg_len as usize).saturating_sub(hdr_len);
                    let count = data_len / std::mem::size_of::<RawFd>();
                    let ptr = libc::CMSG_DATA(cmsg) as *const RawFd;
                    for i in 0..count {
                        let fd = std::ptr::read_unaligned(ptr.add(i));
                        if fd >= 0 {
                            self.rx_fds.push_back(OwnedFd::from_raw_fd(fd));
                        }
                    }
                }
                cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
            }
        }
        Ok(())
    }

    fn roundtrip(&mut self, binding: bool) -> Result<Option<(Vec<u8>, u32, u32)>, String> {
        let cb_id = self.alloc_id();
        send_msg(&self.stream, WL_DISPLAY_ID, WL_DISPLAY_SYNC, &cb_id.to_le_bytes())
            .map_err(|e| format!("wl_display.sync failed: {e}"))?;

        let mut synced = false;
        let mut frame: Option<(Vec<u8>, u32, u32)> = None;
        let mut desktop_error: Option<String> = None;

        while !synced {
            while self.rx_buf.len() >= 8 {
                let obj = u32::from_le_bytes(self.rx_buf[0..4].try_into().unwrap());
                let word = u32::from_le_bytes(self.rx_buf[4..8].try_into().unwrap());
                let size = (word >> 16) as usize;
                let op = (word & 0xffff) as u16;
                if size < 8 {
                    return Err("Malformed Wayland message".into());
                }
                if self.rx_buf.len() < size {
                    break;
                }
                let payload: Vec<u8> = self.rx_buf.drain(..size).skip(8).collect();
                let mut off = 0;

                if obj == WL_DISPLAY_ID && op == WL_DISPLAY_EVENT_ERROR {
                    let _target = read_u32(&payload, &mut off);
                    let code = read_u32(&payload, &mut off).unwrap_or(0);
                    let msg = read_wl_string(&payload, &mut off).unwrap_or_default();
                    return Err(format!("Wayland protocol error {code}: {msg}"));
                } else if obj == WL_DISPLAY_ID && op == WL_DISPLAY_EVENT_DELETE_ID {
                    continue;
                } else if obj == cb_id && op == WL_CALLBACK_EVENT_DONE {
                    synced = true;
                } else if binding && obj == self.registry_id && op == WL_REGISTRY_EVENT_GLOBAL {
                    let name = read_u32(&payload, &mut off).unwrap_or(0);
                    let iface = read_wl_string(&payload, &mut off).unwrap_or_default();
                    let version = read_u32(&payload, &mut off).unwrap_or(0);
                    if iface == "finn_desktop_v1" && version >= 1 && self.desktop_id.is_none() {
                        let new_id = self.alloc_id();
                        let mut bind = Vec::new();
                        bind.extend_from_slice(&name.to_le_bytes());
                        push_wl_string(&mut bind, "finn_desktop_v1");
                        bind.extend_from_slice(&1u32.to_le_bytes());
                        bind.extend_from_slice(&new_id.to_le_bytes());
                        send_msg(&self.stream, self.registry_id, WL_REGISTRY_BIND, &bind)
                            .map_err(|e| format!("wl_registry.bind failed: {e}"))?;
                        self.desktop_id = Some(new_id);
                    }
                } else if Some(obj) == self.desktop_id {
                    match op {
                        FINN_DESKTOP_EVENT_FRAME => {
                            let w = read_i32(&payload, &mut off).unwrap_or(0);
                            let h = read_i32(&payload, &mut off).unwrap_or(0);
                            if let Some(fd) = self.rx_fds.pop_front() {
                                if w > 0 && h > 0 && w <= 16_384 && h <= 16_384 {
                                    let len = (w as usize) * (h as usize) * 4;
                                    let mut buf = vec![0u8; len];
                                    let got = unsafe {
                                        libc::pread(
                                            fd.as_raw_fd(),
                                            buf.as_mut_ptr() as *mut libc::c_void,
                                            len,
                                            0,
                                        )
                                    };
                                    if got == len as isize {
                                        frame = Some((buf, w as u32, h as u32));
                                    }
                                }
                            }
                        }
                        FINN_DESKTOP_EVENT_DONE => {
                            let err = read_wl_string(&payload, &mut off).unwrap_or_default();
                            if !err.is_empty() {
                                desktop_error = Some(err);
                            }
                        }
                        _ => {}
                    }
                }
            }
            if !synced {
                self.recv_more()?;
            }
        }
        if let Some(err) = desktop_error {
            return Err(err);
        }
        Ok(frame)
    }

    fn capture(&mut self) -> Result<(Vec<u8>, u32, u32), String> {
        let id = self.desktop_id.ok_or("finn_desktop_v1 not bound")?;
        let mut payload = Vec::with_capacity(20);
        payload.extend_from_slice(&OP_CAPTURE.to_le_bytes());
        payload.extend_from_slice(&[0u8; 16]);
        send_msg(&self.stream, id, FINN_DESKTOP_PERFORM, &payload)
            .map_err(|e| format!("finn_desktop_v1.perform failed: {e}"))?;
        self.roundtrip(false)?
            .ok_or_else(|| "Compositor returned no frame buffer".to_owned())
    }
}

fn capture_via_wayland() -> Result<CapturedFrame, String> {
    let mut errors = Vec::new();
    for sock in current_socket_candidates() {
        if !sock.exists() {
            errors.push(format!("{}: not found", sock.display()));
            continue;
        }
        match WaylandCaptureClient::connect(&sock).and_then(|mut c| c.capture()) {
            Ok((bgra, w, h)) => {
                let rgba = bgra_to_rgba(&bgra, w, h)?;
                let png = encode_rgba_png(&rgba, w, h)?;
                return Ok(CapturedFrame {
                    width: w,
                    height: h,
                    png,
                    backend: format!("finn_desktop_v1 ({})", sock.display()),
                    saved_path: None,
                });
            }
            Err(err) => errors.push(err),
        }
    }
    Err(errors.join("; "))
}

// --- Legacy state-dir capture-request fallback ---

struct PendingRequest(PathBuf);

impl PendingRequest {
    fn create(state_dir: &Path) -> io::Result<Self> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = state_dir.join(format!("capture-{}-{nonce}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&dir)?;
        let pending = Self(dir);
        let line = format!("{}\n", pending.png_path().display());
        if line.len() > 1024 || line.lines().count() != 1 {
            return Err(io::Error::other("Invalid compositor capture path"));
        }
        let staged = pending.0.join("request");
        fs::write(&staged, line)?;
        fs::hard_link(staged, state_dir.join("capture-request")).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                io::Error::other("Another capture request is already pending")
            } else {
                e
            }
        })?;
        Ok(pending)
    }

    fn png_path(&self) -> PathBuf {
        self.0.join("screen.png")
    }

    fn is_ready(&self) -> io::Result<bool> {
        self.0.join("screen.png.done").try_exists()
    }
}

impl Drop for PendingRequest {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn capture_via_state_dir(state_dir: &Path) -> Result<CapturedFrame, String> {
    if !state_dir.is_dir() {
        return Err(format!("{} is unavailable", state_dir.display()));
    }
    let job = PendingRequest::create(state_dir)
        .map_err(|e| format!("capture-request failed: {e}"))?;
    let start = Instant::now();
    while !job.is_ready().map_err(|e| e.to_string())? {
        if start.elapsed() > Duration::from_secs(5) {
            return Err("Timed out waiting for compositor screenshot".to_owned());
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    let mut png = Vec::new();
    File::open(job.png_path())
        .and_then(|mut f| io::Read::read_to_end(&mut f, &mut png))
        .map_err(|e| format!("Compositor did not write screen.png: {e}"))?;
    let decoded = image::load_from_memory(&png)
        .map_err(|e| format!("Invalid PNG returned by compositor: {e}"))?;
    Ok(CapturedFrame {
        width: decoded.width(),
        height: decoded.height(),
        png,
        backend: format!("capture-request ({})", state_dir.display()),
        saved_path: None,
    })
}

/// Attempts real screen capture via `finn_desktop_v1`, then legacy `capture-request` IPC.
pub fn capture_screen() -> Result<CapturedFrame, String> {
    match capture_via_wayland() {
        Ok(frame) => Ok(frame),
        Err(wl_err) => match capture_via_state_dir(Path::new(finn_session_client::STATE_DIR)) {
            Ok(frame) => Ok(frame),
            Err(state_err) => Err(format!(
                "Compositor capture IPC unavailable. Wayland: {wl_err}. State dir: {state_err}."
            )),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_modes_expose_expected_delays() {
        assert_eq!(CaptureMode::FullScreen.delay_secs(), 0);
        assert_eq!(CaptureMode::Delayed3.delay_secs(), 3);
        assert_eq!(CaptureMode::Delayed5.delay_secs(), 5);
    }

    #[test]
    fn wayland_socket_candidates_order_correctly() {
        let c = wayland_socket_candidates(
            Some("/tmp/custom.sock"),
            Some("/run/user/1000"),
            Some("wayland-1"),
        );
        assert_eq!(
            c,
            vec![
                PathBuf::from("/tmp/custom.sock"),
                PathBuf::from("/run/user/1000/wayland-1"),
                PathBuf::from(DEFAULT_WAYLAND_PATH),
            ]
        );
    }

    #[test]
    fn bgra_to_rgba_and_png_roundtrip() {
        // 2x1 BGRX pixels: blue (255,0,0,0) and green (0,255,0,10).
        let bgra = [255u8, 0, 0, 0, 0, 255, 0, 10];
        let rgba = bgra_to_rgba(&bgra, 2, 1).expect("convert");
        assert_eq!(rgba, vec![0, 0, 255, 255, 0, 255, 0, 255]);
        let png = encode_rgba_png(&rgba, 2, 1).expect("encode png");
        let decoded = image::load_from_memory(&png).expect("decode png").to_rgba8();
        assert_eq!(decoded.dimensions(), (2, 1));
        assert_eq!(decoded.into_raw(), rgba);
    }

    #[test]
    fn bgra_to_rgba_rejects_invalid_sizes() {
        assert!(bgra_to_rgba(&[], 0, 1).is_err());
        assert!(bgra_to_rgba(&[0, 0, 0], 1, 1).is_err());
    }

    #[test]
    fn exclusive_capture_request_and_save() -> io::Result<()> {
        let dir = env::temp_dir().join(format!(
            "finn-capture-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir)?;
        let pending = PendingRequest::create(&dir)?;
        assert!(PendingRequest::create(&dir).is_err());
        assert!(!pending.is_ready()?);
        fs::write(pending.png_path(), b"pngdata")?;
        fs::write(pending.0.join("screen.png.done"), b"ok\n")?;
        assert!(pending.is_ready()?);

        let target = dir.join("out.png");
        save_png(&target, b"first", false)?;
        assert!(save_png(&target, b"second", false).is_err());
        assert_eq!(fs::read(&target)?, b"first");
        save_png(&target, b"updated", true)?;
        assert_eq!(fs::read(&target)?, b"updated");

        drop(pending);
        fs::remove_dir_all(dir)
    }
}
