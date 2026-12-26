//! Pure-Rust Wayland wire protocol client speaking `wl_display`, `wl_registry`,
//! `wl_callback`, and `finn_desktop_v1` directly over the UNIX socket with
//! `SCM_RIGHTS` file-descriptor passing. Zero `libwayland-client` C header deps!

use std::collections::VecDeque;
use std::io;
use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

pub const DEFAULT_WAYLAND_PATH: &str = "/run/finn/wayland-0";

pub const OP_CHECK: u32 = 0;
pub const OP_CAPTURE: u32 = 1;
pub const OP_FOCUS: u32 = 2;
pub const OP_POINTER: u32 = 3;
pub const OP_KEY: u32 = 4;
pub const OP_STATE: u32 = 5;
pub const OP_WATCH: u32 = 6;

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
const FINN_DESKTOP_EVENT_WINDOW: u16 = 1;
const FINN_DESKTOP_EVENT_KEYBOARD: u16 = 2;
const FINN_DESKTOP_EVENT_DONE: u16 = 3;

#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub id: u32,
    pub app: String,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub desktop: i32,
    pub focused: bool,
    pub minimized: bool,
    pub maximized: bool,
}

#[derive(Debug, Clone)]
pub struct PerformReply {
    pub error: String,
    pub width: i32,
    pub height: i32,
    pub desktop: i32,
    pub layout: String,
    pub variant: String,
    pub windows: Vec<WindowInfo>,
    /// Packed RGB32/BGRX pixels (4 bytes/pixel) if `OP_CAPTURE` succeeded.
    pub frame_bgra: Option<(Vec<u8>, i32, i32)>,
}

pub struct DesktopClient {
    stream: UnixStream,
    next_id: u32,
    registry_id: u32,
    desktop_id: Option<u32>,
    version: u32,
    changed: bool,
    rx_buf: Vec<u8>,
    rx_fds: VecDeque<OwnedFd>,
    pub layout: String,
    pub variant: String,
}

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

impl DesktopClient {
    pub fn connect(socket_path: &Path) -> Result<Self, String> {
        let stream = UnixStream::connect(socket_path)
            .map_err(|e| format!("Cannot connect to FinnOS display {}: {e}", socket_path.display()))?;
        let mut client = Self {
            stream,
            next_id: 2,
            registry_id: 2,
            desktop_id: None,
            version: 0,
            changed: false,
            rx_buf: Vec::with_capacity(4096),
            rx_fds: VecDeque::new(),
            layout: String::new(),
            variant: String::new(),
        };
        client.next_id = 3;
        send_msg(&client.stream, WL_DISPLAY_ID, WL_DISPLAY_GET_REGISTRY, &client.registry_id.to_le_bytes())
            .map_err(|e| format!("wl_display.get_registry failed: {e}"))?;
        let mut dummy = PerformReply {
            error: String::new(),
            width: 0,
            height: 0,
            desktop: -1,
            layout: String::new(),
            variant: String::new(),
            windows: Vec::new(),
            frame_bgra: None,
        };
        client.roundtrip(&mut dummy, true)?;
        if client.desktop_id.is_none() {
            return Err("Desktop protocol (finn_desktop_v1) unavailable on this compositor".into());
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
                return Err("Display disconnected".into());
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

    fn roundtrip(&mut self, reply: &mut PerformReply, binding: bool) -> Result<(), String> {
        let cb_id = self.alloc_id();
        send_msg(&self.stream, WL_DISPLAY_ID, WL_DISPLAY_SYNC, &cb_id.to_le_bytes())
            .map_err(|e| format!("wl_display.sync failed: {e}"))?;

        let mut synced = false;
        while !synced {
            while self.rx_buf.len() >= 8 {
                let obj = u32::from_le_bytes(self.rx_buf[0..4].try_into().unwrap());
                let word = u32::from_le_bytes(self.rx_buf[4..8].try_into().unwrap());
                let size = (word >> 16) as usize;
                let op = (word & 0xffff) as u16;
                if size < 8 {
                    return Err("malformed Wayland message size".into());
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
                        self.version = version.min(2);
                        bind.extend_from_slice(&self.version.to_le_bytes());
                        bind.extend_from_slice(&new_id.to_le_bytes());
                        send_msg(&self.stream, self.registry_id, WL_REGISTRY_BIND, &bind)
                            .map_err(|e| format!("wl_registry.bind failed: {e}"))?;
                        self.desktop_id = Some(new_id);
                    }
                } else if Some(obj) == self.desktop_id {
                    match op {
                        4 => self.changed = true,
                        FINN_DESKTOP_EVENT_FRAME => {
                            let w = read_i32(&payload, &mut off).unwrap_or(0);
                            let h = read_i32(&payload, &mut off).unwrap_or(0);
                            if let Some(fd) = self.rx_fds.pop_front() {
                                if w > 0 && h > 0 && w <= 16384 && h <= 16384 {
                                    let byte_len = (w as usize) * (h as usize) * 4;
                                    let mut buf = vec![0u8; byte_len];
                                    let got = unsafe {
                                        libc::pread(
                                            fd.as_raw_fd(),
                                            buf.as_mut_ptr() as *mut libc::c_void,
                                            byte_len,
                                            0,
                                        )
                                    };
                                    if got == byte_len as isize {
                                        reply.frame_bgra = Some((buf, w, h));
                                    }
                                }
                            }
                        }
                        FINN_DESKTOP_EVENT_WINDOW => {
                            let id = read_u32(&payload, &mut off).unwrap_or(0);
                            let app = read_wl_string(&payload, &mut off).unwrap_or_default();
                            let title = read_wl_string(&payload, &mut off).unwrap_or_default();
                            let x = read_i32(&payload, &mut off).unwrap_or(0);
                            let y = read_i32(&payload, &mut off).unwrap_or(0);
                            let width = read_i32(&payload, &mut off).unwrap_or(0);
                            let height = read_i32(&payload, &mut off).unwrap_or(0);
                            let desktop = read_i32(&payload, &mut off).unwrap_or(0);
                            let focused = read_u32(&payload, &mut off).unwrap_or(0) != 0;
                            let minimized = read_u32(&payload, &mut off).unwrap_or(0) != 0;
                            let maximized = read_u32(&payload, &mut off).unwrap_or(0) != 0;
                            reply.windows.push(WindowInfo {
                                id,
                                app,
                                title,
                                x,
                                y,
                                width,
                                height,
                                desktop,
                                focused,
                                minimized,
                                maximized,
                            });
                        }
                        FINN_DESKTOP_EVENT_KEYBOARD => {
                            self.layout = read_wl_string(&payload, &mut off).unwrap_or_default();
                            self.variant = read_wl_string(&payload, &mut off).unwrap_or_default();
                            reply.layout = self.layout.clone();
                            reply.variant = self.variant.clone();
                        }
                        FINN_DESKTOP_EVENT_DONE => {
                            reply.error = read_wl_string(&payload, &mut off).unwrap_or_default();
                            reply.width = read_i32(&payload, &mut off).unwrap_or(0);
                            reply.height = read_i32(&payload, &mut off).unwrap_or(0);
                            reply.desktop = read_i32(&payload, &mut off).unwrap_or(-1);
                        }
                        _ => {}
                    }
                }
            }
            if !synced {
                self.recv_more()?;
            }
        }
        Ok(())
    }

    pub fn wait_for_change(&self, ms: i32) -> Result<(), String> {
        if self.changed || !self.rx_buf.is_empty() { return Ok(()); }
        let mut fd = libc::pollfd { fd: self.stream.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: fd lives for this call and references the borrowed display connection.
        if unsafe { libc::poll(&mut fd, 1, ms) } < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return Err("Event wait failed".into());
        }
        Ok(())
    }

    pub fn perform(
        &mut self,
        op: u32,
        x: i32,
        y: i32,
        button: u32,
        scroll: i32,
    ) -> Result<PerformReply, String> {
        if op == OP_WATCH {
            if self.version < 2 { return Err("Desktop events require compositor protocol v2".into()); }
            self.changed = false;
        }
        let id = self.desktop_id.ok_or("finn_desktop_v1 not bound")?;
        let mut payload = Vec::with_capacity(20);
        payload.extend_from_slice(&op.to_le_bytes());
        payload.extend_from_slice(&x.to_le_bytes());
        payload.extend_from_slice(&y.to_le_bytes());
        payload.extend_from_slice(&button.to_le_bytes());
        payload.extend_from_slice(&scroll.to_le_bytes());
        send_msg(&self.stream, id, FINN_DESKTOP_PERFORM, &payload)
            .map_err(|e| format!("finn_desktop_v1.perform failed: {e}"))?;

        let mut reply = PerformReply {
            error: String::new(),
            width: 0,
            height: 0,
            desktop: -1,
            layout: self.layout.clone(),
            variant: self.variant.clone(),
            windows: Vec::new(),
            frame_bgra: None,
        };
        self.roundtrip(&mut reply, false)?;
        if !reply.error.is_empty() {
            return Err(reply.error);
        }
        Ok(reply)
    }
}
