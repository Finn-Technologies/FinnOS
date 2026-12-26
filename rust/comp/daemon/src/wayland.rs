//! Pure-Rust Wayland wire-protocol server for `finn-comp-rs`.
//!
//! Speaks standard little-endian Wayland framing (including `SCM_RIGHTS` fd
//! passing and `SO_PEERCRED` peer authentication) with zero C-header build
//! dependencies, so headless and nested UNIX-socket sessions build and test
//! cleanly even on hosts lacking `libdrm-devel`, `libgbm-devel`,
//! `libseat-devel`, or `libinput-devel`.
//!
//! Advertises: `wl_data_device_manager`, `wl_compositor`, `wl_shm`, `wl_seat`, `wl_output`,
//! `xdg_wm_base`, `zwlr_layer_shell_v1`, and `finn_desktop_v1` (matching
//! `src/protocol/finn-desktop-v1.xml`).

#[path = "selection.rs"]
mod selection;
#[path = "seat.rs"]
mod seat;
pub(crate) use seat::keymap;

use crate::{blur_cache::BlurCache, state::CompositorState};
use finn_comp_core::{Rect, SceneLayer};
use std::{
    collections::HashMap,
    fs,
    io::{self, Error, ErrorKind, Write},
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        io::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

const MAX_WAYLAND_MSG_SIZE: usize = 65_536;
const MAX_PENDING_BYTES: usize = 262_144;
const IDLE_POLL_MS: i32 = 200;
const ANIM_POLL_MS: i32 = 16;

// Registry global names (1-based).
const GLOBAL_COMPOSITOR: u32 = 1;
const GLOBAL_SHM: u32 = 2;
const GLOBAL_SEAT: u32 = 3;
const GLOBAL_OUTPUT: u32 = 4;
const GLOBAL_XDG_WM_BASE: u32 = 5;
const GLOBAL_LAYER_SHELL: u32 = 6;
const GLOBAL_FINN_DESKTOP: u32 = 7;
const GLOBAL_EFFECTS: u32 = 8;
const GLOBAL_DATA: u32 = 9;
const GLOBAL_SHORTCUTS: u32 = 10;

const GLOBALS: &[(u32, &str, u32)] = &[
    (GLOBAL_COMPOSITOR, "wl_compositor", 5),
    (GLOBAL_SHM, "wl_shm", 1),
    (GLOBAL_SHORTCUTS, "finn_shortcuts_v1", 1),
    (GLOBAL_DATA, "wl_data_device_manager", 3),
    (GLOBAL_SEAT, "wl_seat", 7),
    (GLOBAL_OUTPUT, "wl_output", 3),
    (GLOBAL_XDG_WM_BASE, "xdg_wm_base", 2),
    (GLOBAL_LAYER_SHELL, "zwlr_layer_shell_v1", 4),
    (GLOBAL_FINN_DESKTOP, "finn_desktop_v1", 2),
    (GLOBAL_EFFECTS, "ext_background_effect_manager_v1", 1),
];

// finn_desktop_v1 operation enum values (src/protocol/finn-desktop-v1.xml).
const OP_CHECK: u32 = 0;
const OP_CAPTURE: u32 = 1;
const OP_FOCUS: u32 = 2;
const OP_POINTER: u32 = 3;
const OP_KEY: u32 = 4;
const OP_STATE: u32 = 5;
const OP_WATCH: u32 = 6;

// Only target geometry matters. Animation frames and unrelated surface commits
// must not wake a waiting client or cause pixel transfers.
fn desktop_signature(state: &CompositorState) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut sig = std::collections::hash_map::DefaultHasher::new();
    (state.current_desktop, state.output_width, state.output_height).hash(&mut sig);
    for w in state.windows.iter().filter(|w| w.mapped && !w.fullscreen) {
        let r = w.target_rect;
        (w.id, &w.app_id, &w.title, w.desktop, w.focused, w.minimized, w.maximized,
         r.x, r.y, r.width, r.height).hash(&mut sig);
    }
    sig.finish()
}

/// Minimal Wayland wire encoder.
pub struct WireBuf {
    bytes: Vec<u8>,
}

impl WireBuf {
    pub fn new(object_id: u32, opcode: u16) -> Self {
        let mut bytes = Vec::with_capacity(32);
        bytes.extend_from_slice(&object_id.to_le_bytes());
        bytes.extend_from_slice(&(opcode as u32).to_le_bytes());
        Self { bytes }
    }

    pub fn u32(&mut self, v: u32) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    pub fn i32(&mut self, v: i32) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    pub fn string(&mut self, s: &str) {
        let len = s.len() + 1; // NUL-terminated per Wayland wire spec
        self.bytes.extend_from_slice(&(len as u32).to_le_bytes());
        self.bytes.extend_from_slice(s.as_bytes());
        self.bytes.push(0);
        while self.bytes.len() % 4 != 0 {
            self.bytes.push(0);
        }
    }

    pub fn array(&mut self, data: &[u8]) {
        self.bytes
            .extend_from_slice(&(data.len() as u32).to_le_bytes());
        self.bytes.extend_from_slice(data);
        while self.bytes.len() % 4 != 0 {
            self.bytes.push(0);
        }
    }

    pub fn finish(mut self) -> Vec<u8> {
        let size = self.bytes.len() as u32;
        let opcode = u32::from_le_bytes([
            self.bytes[4],
            self.bytes[5],
            self.bytes[6],
            self.bytes[7],
        ]) & 0xffff;
        let word1 = (size << 16) | opcode;
        self.bytes[4..8].copy_from_slice(&word1.to_le_bytes());
        self.bytes
    }
}

/// Cursor decoding one Wayland message payload.
pub struct WireReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn u32(&mut self) -> Option<u32> {
        let end = self.pos.checked_add(4)?;
        let slice = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }

    pub fn i32(&mut self) -> Option<i32> {
        self.u32().map(|v| v as i32)
    }

    pub fn string(&mut self) -> Option<&'a str> {
        let len = self.u32()? as usize;
        if len == 0 {
            return Some("");
        }
        let padded = (len + 3) & !3;
        let end = self.pos.checked_add(padded)?;
        let raw = self.data.get(self.pos..self.pos + len)?;
        if end > self.data.len() {
            return None;
        }
        self.pos = end;
        let body = raw.strip_suffix(&[0]).unwrap_or(raw);
        std::str::from_utf8(body).ok()
    }
}

#[derive(Clone, Debug)]
enum ObjKind {
    Display,
    Registry,
    Compositor,
    Surface { window_id: Option<u64> },
    Region(crate::state::Region),
    Effects,
    Effect(Option<u32>),
    Shm,
    ShmPool(std::sync::Arc<fs::File>, u64),
    Buffer(crate::shm::Buffer),
    Data(selection::Object),
    Seat(u32),
    Pointer(u32, Option<u32>),
    Keyboard(Option<u32>),
    Output,
    XdgWmBase,
    XdgPositioner,
    XdgSurface { surface_obj: u32 },
    XdgToplevel { window_id: u64, xdg: u32, surface: u32 },
    LayerShell,
    LayerSurface { window_id: u64 },
    FinnDesktop(u32),
    Shortcuts,
    ShortcutTarget(u64),
}

#[derive(Default)]
struct SurfaceState {
    attachment: Option<u32>,
    effect: Option<u32>,
    pending_blur: Option<crate::state::Region>,
    scale: Option<u32>,
    pending_scale: Option<u32>,
    initial_configure: Option<(u32, u32)>,
    pending_input: Option<Option<crate::state::Region>>,
    restore: Option<Rect>,
    requested: Option<(u32, bool, Rect)>,
    acknowledged: Option<(bool, Rect)>,
    pending_callbacks: Vec<u32>,
    committed_callbacks: Vec<u32>,
}

struct ClientConn {
    stream: std::rc::Rc<UnixStream>,
    selection: selection::Peer,
    peer_uid: u32,
    peer_pid: u32,
    watch: Option<(u32, u64)>,
    rx_buf: Vec<u8>,
    rx_fds: Vec<OwnedFd>,
    objects: HashMap<u32, ObjKind>,
    surfaces: HashMap<u32, SurfaceState>,
    input: Vec<seat::Request>,
    serial: u32,
    dead: bool,
}

impl ClientConn {
    fn new(stream: UnixStream) -> io::Result<Self> {
        let (peer_uid, peer_pid) = peer_credentials(&stream)?;
        let mut objects = HashMap::new();
        objects.insert(1, ObjKind::Display);
        Ok(Self {
            stream: std::rc::Rc::new(stream),
            selection: selection::Peer::default(),
            peer_uid,
            peer_pid,
            watch: None,
            rx_buf: Vec::new(),
            rx_fds: Vec::new(),
            surfaces: HashMap::new(),
            objects,
            input: Vec::new(),
            serial: 1,
            dead: false,
        })
    }

    fn next_serial(&mut self) -> u32 {
        let s = self.serial;
        self.serial = self.serial.wrapping_add(1).max(1);
        s
    }

    fn send(&mut self, msg: Vec<u8>, fds: &[RawFd]) {
        if self.dead {
            return;
        }
        if send_with_fds(self.stream.as_raw_fd(), &msg, fds).is_err() {
            self.dead = true;
        }
    }

    fn send_error(&mut self, obj: u32, code: u32, message: &str) {
        let mut wb = WireBuf::new(1, 0); // wl_display.error
        wb.u32(obj);
        wb.u32(code);
        wb.string(message);
        self.send(wb.finish(), &[]);
        self.dead = true;
    }

    fn send_delete_id(&mut self, id: u32) {
        let mut wb = WireBuf::new(1, 1); // wl_display.delete_id
        wb.u32(id);
        self.send(wb.finish(), &[]);
    }

    fn send_callback_done(&mut self, callback_id: u32, serial: u32) {
        let mut wb = WireBuf::new(callback_id, 0); // wl_callback.done
        wb.u32(serial);
        self.send(wb.finish(), &[]);
        self.send_delete_id(callback_id);
    }

    fn recv_available(&mut self) -> bool {
        let mut tmp = [0u8; 4096];
        loop {
            match recv_with_fds(self.stream.as_raw_fd(), &mut tmp) {
                Ok((0, _)) => {
                    self.dead = true;
                    return false;
                }
                Ok((n, fds)) => {
                    if self.rx_buf.len() + n > MAX_PENDING_BYTES || self.rx_fds.len() + fds.len() > 64 {
                        self.dead = true;
                        return false;
                    }
                    self.rx_buf.extend_from_slice(&tmp[..n]);
                    self.rx_fds.extend(fds);
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    self.dead = true;
                    return false;
                }
            }
        }
        true
    }
}

fn peer_credentials(stream: &UnixStream) -> io::Result<(u32, u32)> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return Err(Error::last_os_error());
    }
    Ok((cred.uid, cred.pid.max(0) as u32))
}

fn recv_with_fds(fd: RawFd, buf: &mut [u8]) -> io::Result<(usize, Vec<OwnedFd>)> {
    let mut iov = libc::iovec {
        iov_base: buf.as_mut_ptr().cast(),
        iov_len: buf.len(),
    };
    let cmsg_cap = unsafe { libc::CMSG_SPACE((8 * std::mem::size_of::<RawFd>()) as u32) } as usize;
    let mut ctrl = vec![0u8; cmsg_cap];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = ctrl.as_mut_ptr().cast();
    msg.msg_controllen = ctrl.len();

    let n = unsafe { libc::recvmsg(fd, &mut msg, libc::MSG_CMSG_CLOEXEC | libc::MSG_DONTWAIT) };
    if n < 0 {
        return Err(Error::last_os_error());
    }
    let mut fds = Vec::new();
    let mut cmsg = unsafe { libc::CMSG_FIRSTHDR(&msg) };
    while !cmsg.is_null() {
        unsafe {
            if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                let data = libc::CMSG_DATA(cmsg);
                let hdr_len = libc::CMSG_LEN(0) as usize;
                let data_len = (*cmsg).cmsg_len.saturating_sub(hdr_len);
                let count = data_len / std::mem::size_of::<RawFd>();
                for i in 0..count {
                    let mut raw: RawFd = -1;
                    std::ptr::copy_nonoverlapping(
                        data.add(i * std::mem::size_of::<RawFd>()),
                        (&mut raw as *mut RawFd).cast(),
                        std::mem::size_of::<RawFd>(),
                    );
                    if raw >= 0 {
                        fds.push(OwnedFd::from_raw_fd(raw));
                    }
                }
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }
    if msg.msg_flags & libc::MSG_CTRUNC != 0 {
        return Err(Error::new(ErrorKind::InvalidData, "truncated descriptor list"));
    }
    Ok((n as usize, fds))
}

fn send_with_fds(fd: RawFd, data: &[u8], fds: &[RawFd]) -> io::Result<()> {
    let mut offset = 0usize;
    let mut sent_fds = false;
    while offset < data.len() {
        let mut iov = libc::iovec {
            iov_base: data[offset..].as_ptr().cast_mut().cast(),
            iov_len: data.len() - offset,
        };
        let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;

        let mut ctrl = Vec::new();
        if !fds.is_empty() && !sent_fds {
            let payload_len = fds.len() * std::mem::size_of::<RawFd>();
            let space = unsafe { libc::CMSG_SPACE(payload_len as u32) } as usize;
            ctrl.resize(space, 0u8);
            msg.msg_control = ctrl.as_mut_ptr().cast();
            msg.msg_controllen = space;
            unsafe {
                let cmsg = libc::CMSG_FIRSTHDR(&msg);
                (*cmsg).cmsg_level = libc::SOL_SOCKET;
                (*cmsg).cmsg_type = libc::SCM_RIGHTS;
                (*cmsg).cmsg_len = libc::CMSG_LEN(payload_len as u32) as usize;
                let dst = libc::CMSG_DATA(cmsg);
                std::ptr::copy_nonoverlapping(fds.as_ptr().cast::<u8>(), dst, payload_len);
            }
        }
        let n = unsafe { libc::sendmsg(fd, &msg, libc::MSG_NOSIGNAL) };
        if n < 0 {
            let err = Error::last_os_error();
            if err.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        offset += n as usize;
        sent_fds = true;
    }
    Ok(())
}

pub(crate) fn create_memfd_rgb32(pixels: &[u32]) -> io::Result<OwnedFd> {
    // Packed RGB32 bytes (little-endian BGRX == ARGB32 u32 in memory).
    let mut bytes = Vec::with_capacity(pixels.len() * 4);
    for &px in pixels {
        bytes.extend_from_slice(&(px | 0xff00_0000).to_le_bytes());
    }
    create_memfd(&bytes)
}

fn create_memfd(bytes: &[u8]) -> io::Result<OwnedFd> {
    use std::io::Seek;
    let raw = unsafe { libc::memfd_create(c"finn-frame".as_ptr(), libc::MFD_CLOEXEC) };
    if raw < 0 { return Err(Error::last_os_error()); }
    let mut file = unsafe { fs::File::from_raw_fd(raw) };
    file.write_all(bytes)?;
    file.rewind()?;
    Ok(file.into())
}

fn dispatch_message(
    conn: &mut ClientConn,
    obj_id: u32,
    opcode: u16,
    payload: &[u8],
    state: &mut CompositorState,
    blur_cache: &mut BlurCache,
    clipboard: &mut selection::Clipboard,
) {
    let Some(kind) = conn.objects.get(&obj_id).cloned() else {
        conn.send_error(obj_id, 0, "invalid object");
        return;
    };
    let mut r = WireReader::new(payload);
    match kind {
        ObjKind::Data(data) => clipboard.request(conn, state, obj_id, data, opcode, &mut r),
        ObjKind::Display => match opcode {
            0 => {
                // sync(callback)
                if let Some(cb) = r.u32() {
                    let s = conn.next_serial();
                    conn.send_callback_done(cb, s);
                }
            }
            1 => {
                // get_registry(registry)
                if let Some(reg_id) = r.u32() {
                    conn.objects.insert(reg_id, ObjKind::Registry);
                    for &(name, iface, version) in GLOBALS {
                        if name == GLOBAL_SHORTCUTS && !state.desktop_protocol_allowed(conn.peer_uid) {
                            continue;
                        }
                        let mut wb = WireBuf::new(reg_id, 0);
                        wb.u32(name);
                        wb.string(iface);
                        wb.u32(version);
                        conn.send(wb.finish(), &[]);
                    }
                }
            }
            _ => conn.send_error(obj_id, 1, "unknown wl_display request"),
        },
        ObjKind::Registry if opcode == 0 => {
            // bind(name, interface, version, new_id)
            let (Some(name), Some(iface), Some(_ver), Some(new_id)) =
                (r.u32(), r.string(), r.u32(), r.u32())
            else {
                conn.send_error(obj_id, 1, "malformed wl_registry.bind");
                return;
            };
            if !conn.valid_new_id(new_id) || !GLOBALS.iter().any(|&(n, i, v)| {
                n == name && i == iface && (1..=v).contains(&_ver)
            }) {
                return conn.send_error(obj_id, 0, "invalid registry binding");
            }
            let obj = match (name, iface) {
                (GLOBAL_DATA, "wl_data_device_manager") => ObjKind::Data(selection::Object::Manager(_ver)),
                (GLOBAL_COMPOSITOR, "wl_compositor") => ObjKind::Compositor,
                (GLOBAL_SHM, "wl_shm") => {
                    for fmt in [0u32, 1u32] {
                        let mut wb = WireBuf::new(new_id, 0); // wl_shm.format
                        wb.u32(fmt);
                        conn.send(wb.finish(), &[]);
                    }
                    ObjKind::Shm
                }
                (GLOBAL_SEAT, "wl_seat") => {
                    let mut cap = WireBuf::new(new_id, 0); // capabilities: pointer | keyboard
                    cap.u32(if seat::keymap(state).is_some() { 3 } else { 1 });
                    conn.send(cap.finish(), &[]);
                    if _ver >= 2 {
                    let mut nm = WireBuf::new(new_id, 1); // name
                    nm.string("seat0");
                    conn.send(nm.finish(), &[]);
                    }
                    ObjKind::Seat(_ver.min(7))
                }
                (GLOBAL_OUTPUT, "wl_output") => {
                    let mut geo = WireBuf::new(new_id, 0);
                    geo.i32(0);
                    geo.i32(0);
                    geo.i32(state.output_width as i32);
                    geo.i32(state.output_height as i32);
                    geo.i32(0);
                    geo.string("FinnOS");
                    geo.string("Virtual");
                    geo.i32(0);
                    conn.send(geo.finish(), &[]);
                    let mut mode = WireBuf::new(new_id, 1);
                    mode.u32(3); // CURRENT | PREFERRED
                    mode.i32(state.output_width as i32);
                    mode.i32(state.output_height as i32);
                    mode.i32(60_000);
                    conn.send(mode.finish(), &[]);
                    let mut scale = WireBuf::new(new_id, 3);
                    scale.i32(state.output_scale as i32);
                    conn.send(scale.finish(), &[]);
                    let done = WireBuf::new(new_id, 2);
                    conn.send(done.finish(), &[]);
                    ObjKind::Output
                }
                (GLOBAL_XDG_WM_BASE, "xdg_wm_base") => ObjKind::XdgWmBase,
                (GLOBAL_LAYER_SHELL, "zwlr_layer_shell_v1") => ObjKind::LayerShell,
                (GLOBAL_SHORTCUTS, "finn_shortcuts_v1") => {
                    if !state.desktop_protocol_allowed(conn.peer_uid)
                        || conn.objects.values().any(|o| matches!(o, ObjKind::Shortcuts | ObjKind::ShortcutTarget(_))) {
                        return conn.send_error(obj_id, 0, "Shortcut binding unavailable");
                    }
                    ObjKind::Shortcuts
                }
                (GLOBAL_FINN_DESKTOP, "finn_desktop_v1") => ObjKind::FinnDesktop(_ver),
                (GLOBAL_EFFECTS, "ext_background_effect_manager_v1") => {
                    let mut capabilities = WireBuf::new(new_id, 0);
                    capabilities.u32(1);
                    conn.send(capabilities.finish(), &[]);
                    ObjKind::Effects
                }
                _ => {
                    conn.send_error(obj_id, 0, "unknown global");
                    return;
                }
            };
            conn.objects.insert(new_id, obj);
        }
        ObjKind::Seat(version) if opcode == 0 => {
            if let Some(id) = r.u32() {
                conn.objects.insert(id, ObjKind::Pointer(version, None));
            }
        }
        ObjKind::Seat(version) if opcode == 1 => {
            if let Some(id) = r.u32() {
                conn.bind_keyboard(id, version, state);
            }
        }
        ObjKind::Pointer(_, _) if opcode == 1 => {
            conn.objects.remove(&obj_id);
            conn.send_delete_id(obj_id);
        }
        ObjKind::Keyboard(_) if opcode == 0 => {
            conn.objects.remove(&obj_id);
            conn.send_delete_id(obj_id);
        }
        ObjKind::Seat(_) if opcode == 3 => {
            conn.objects.remove(&obj_id);
            conn.send_delete_id(obj_id);
        }
        ObjKind::Compositor => match opcode {
            0 => {
                if let Some(surf_id) = r.u32() {
                    conn.surfaces.insert(surf_id, SurfaceState::default());
                    conn.objects
                        .insert(surf_id, ObjKind::Surface { window_id: None });
                }
            }
            1 => {
                if let Some(reg_id) = r.u32() {
                    conn.objects.insert(reg_id, ObjKind::Region(Vec::new()));
                }
            }
            _ => {}
        },
        ObjKind::Shm if opcode == 0 => {
            let (Some(pool), Some(size)) = (r.u32(), r.i32()) else {
                return conn.send_error(obj_id, 2, "invalid pool request");
            };
            if conn.rx_fds.is_empty() || size <= 0 {
                return conn.send_error(obj_id, 2, "invalid pool descriptor or size");
            }
            let file = fs::File::from(conn.rx_fds.remove(0));
            if !file.metadata().is_ok_and(|m| m.is_file() && m.len() >= size as u64) {
                return conn.send_error(obj_id, 2, "pool backing file too small");
            }
            conn.objects.insert(pool, ObjKind::ShmPool(file.into(), size as u64));
        }
        ObjKind::ShmPool(file, size) => match opcode {
            0 => {
                let Some(id) = r.u32() else { return conn.send_error(obj_id, 1, "missing buffer id") };
                let fields = std::array::from_fn(|_| r.i32().unwrap_or(-1));
                let Some(buffer) = crate::shm::Buffer::new(file, size, fields) else {
                    return conn.send_error(obj_id, 1, "invalid buffer geometry or format");
                };
                conn.objects.insert(id, ObjKind::Buffer(buffer));
            }
            2 => {
                let new = r.i32().unwrap_or(0).max(0) as u64;
                if new <= size || !file.metadata().is_ok_and(|m| m.len() >= new) {
                    return conn.send_error(obj_id, 2, "invalid pool growth");
                }
                conn.objects.insert(obj_id, ObjKind::ShmPool(file, new));
            }
            1 => {
                conn.objects.remove(&obj_id);
                conn.send_delete_id(obj_id);
            }
            _ => {}
        },
        ObjKind::Effects if opcode == 1 => {
            let (Some(effect), Some(surface)) = (r.u32(), r.u32()) else {
                return conn.send_error(obj_id, 0, "missing background effect or surface");
            };
            let Some(target) = conn.surfaces.get_mut(&surface) else {
                return conn.send_error(obj_id, 0, "unknown surface");
            };
            if target.effect.is_some() {
                return conn.send_error(obj_id, 0, "background effect already exists");
            }
            target.effect = Some(effect);
            conn.objects.insert(effect, ObjKind::Effect(Some(surface)));
        }
        ObjKind::Effect(surface) => {
            let target = surface.and_then(|id| conn.surfaces.get_mut(&id));
            if opcode == 0 {
                if let Some(target) = target {
                    target.pending_blur = Some(Vec::new());
                    target.effect = None;
                }
                conn.objects.remove(&obj_id);
                conn.send_delete_id(obj_id);
            } else if let Some(target) = target {
                let region = match r.u32() {
                    Some(0) => Vec::new(),
                    Some(id) => match conn.objects.get(&id) {
                        Some(ObjKind::Region(rects)) => rects.clone(),
                        _ => return conn.send_error(obj_id, 0, "unknown blur region"),
                    },
                    _ => return conn.send_error(obj_id, 0, "invalid blur region"),
                };
                target.pending_blur = Some(region);
            } else {
                conn.send_error(obj_id, 0, "surface destroyed");
            }
        }
        ObjKind::Region(_) if matches!(opcode, 1 | 2) => {
            let (Some(x), Some(y), Some(width), Some(height)) = (r.i32(), r.i32(), r.i32(), r.i32()) else {
                return conn.send_error(obj_id, 0, "malformed region");
            };
            if width > 0 && height > 0 {
                if let Some(ObjKind::Region(rects)) = conn.objects.get_mut(&obj_id) {
                    if rects.len() >= 4096 {
                        return conn.send_error(obj_id, 0, "region too complex");
                    }
                    rects.push((opcode == 1, Rect { x, y, width: width as u32, height: height as u32 }));
                }
            }
        }
        ObjKind::Buffer(_) | ObjKind::Region(_) | ObjKind::Effects if opcode == 0 => {
            for surface in conn.surfaces.values_mut() {
                if surface.attachment == Some(obj_id) {
                    surface.attachment = None;
                }
            }
            conn.objects.remove(&obj_id);
            conn.send_delete_id(obj_id);
        }
        ObjKind::Surface { window_id } => match opcode {
            1 => {
                let Some(id) = r.u32() else { return conn.send_error(obj_id, 0, "missing buffer") };
                if id != 0 && !matches!(conn.objects.get(&id), Some(ObjKind::Buffer(_))) {
                    return conn.send_error(obj_id, 0, "unknown buffer");
                }
                conn.surfaces.get_mut(&obj_id).unwrap().attachment = Some(id);
            }
            0 => {
                for object in conn.objects.values_mut() {
                    if let ObjKind::Pointer(_, focus) | ObjKind::Keyboard(focus) = object {
                        if *focus == Some(obj_id) { *focus = None; }
                    }
                }
                if let Some(surface) = conn.surfaces.remove(&obj_id) {
                    if let Some(effect) = surface.effect {
                        conn.objects.insert(effect, ObjKind::Effect(None));
                    }
                    for cb in surface.pending_callbacks.into_iter().chain(surface.committed_callbacks) {
                        conn.send_delete_id(cb);
                    }
                }
                if let Some(wid) = window_id {
                    state.close_window(wid);
                    let _ = state.write_windows_tsv();
                }
                conn.objects.remove(&obj_id);
                conn.send_delete_id(obj_id);
            }
            3 => {
                let Some(cb) = r.u32() else { return conn.send_error(obj_id, 0, "missing callback") };
                let surface = conn.surfaces.get_mut(&obj_id).unwrap();
                if surface.pending_callbacks.len() + surface.committed_callbacks.len() >= 256 {
                    return conn.send_error(obj_id, 0, "too many outstanding frame callbacks");
                }
                surface.pending_callbacks.push(cb);
            }
            5 => {
                let region = match r.u32() {
                    Some(0) => None,
                    Some(id) => match conn.objects.get(&id) {
                        Some(ObjKind::Region(rects)) => Some(rects.clone()),
                        _ => return conn.send_error(obj_id, 0, "unknown input region"),
                    },
                    None => return conn.send_error(obj_id, 0, "missing input region"),
                };
                conn.surfaces.get_mut(&obj_id).unwrap().pending_input = Some(region);
            }
            8 => {
                let Some(scale) = r.i32().filter(|s| *s > 0) else {
                    return conn.send_error(obj_id, 0, "invalid buffer scale");
                };
                conn.surfaces.get_mut(&obj_id).unwrap().pending_scale = Some(scale as u32);
            }
            6 => {
                let surface = conn.surfaces.get_mut(&obj_id).unwrap();
                surface.committed_callbacks.append(&mut surface.pending_callbacks);
                surface.scale = surface.pending_scale.take().or(surface.scale);
                let scale = surface.scale.unwrap_or(1);
                let attachment = surface.attachment.take();
                if let (Some(id), Some(region)) = (window_id, surface.pending_input.take()) {
                    if let Some(win) = state.find_window_mut(id) {
                        win.input_region = region;
                    }
                }
                let acknowledged = if attachment.is_some() { surface.acknowledged.take() } else { None };
                if let (Some(id), Some(region)) = (window_id, surface.pending_blur.take()) {
                    if let Some(win) = state.find_window_mut(id) {
                        win.blur = region;
                        state.bump_backdrop();
                    }
                }
                if let Some((xdg, top)) = surface.initial_configure.take() {
                    // Zero dimensions let the client choose its initial logical size.
                    let mut tc = WireBuf::new(top, 0);
                    tc.i32(0);
                    tc.i32(0);
                    tc.array(&[]);
                    conn.send(tc.finish(), &[]);
                    let mut sc = WireBuf::new(xdg, 0);
                    sc.u32(conn.next_serial());
                    conn.send(sc.finish(), &[]);
                }
                if let Some(id) = attachment {
                    let image = match conn.objects.get(&id) {
                        Some(ObjKind::Buffer(buffer)) => {
                            let Ok(image) = buffer.snapshot() else {
                                return conn.send_error(obj_id, 2, "unreadable shared buffer");
                            };
                            conn.send(WireBuf::new(id, 0).finish(), &[]);
                            Some(image)
                        }
                        _ => None,
                    };
                    if let Some(wid) = window_id {
                        if image.as_ref().is_some_and(|im| im.width as u32 % scale != 0 || im.height as u32 % scale != 0) {
                            return conn.send_error(obj_id, 2, "buffer size is not divisible by scale");
                        }
                        let mapping = image.is_some() && state.find_window(wid).is_some_and(|w| !w.mapped);
                        if mapping {
                            for (&output, kind) in &conn.objects {
                                if matches!(kind, ObjKind::Output) {
                                    let mut enter = WireBuf::new(obj_id, 0);
                                    enter.u32(output);
                                    if send_with_fds(conn.stream.as_raw_fd(), &enter.finish(), &[]).is_err() {
                                        conn.dead = true;
                                    }
                                }
                            }
                        }
                        if let (Some((maximized, rect)), Some(frame)) = (acknowledged, &image) {
                            if (frame.width as u32 / scale, frame.height as u32 / scale)
                                == (rect.width / state.output_scale, rect.height / state.output_scale)
                            {
                                if let Some(w) = state.find_window_mut(wid) {
                                    w.maximized = maximized;
                                }
                                state.move_resize_window(wid, rect);
                                if !maximized {
                                    conn.surfaces.get_mut(&obj_id).unwrap().restore = None;
                                }
                            }
                        }
                        state.commit_buffer(wid, image, scale);
                        let _ = state.write_windows_tsv();
                    }
                }
            }
            _ => {}
        },
        ObjKind::XdgWmBase => match opcode {
            0 => {
                conn.objects.remove(&obj_id);
                conn.send_delete_id(obj_id);
            }
            1 => {
                if let Some(pos_id) = r.u32() {
                    conn.objects.insert(pos_id, ObjKind::XdgPositioner);
                }
            }
            2 => {
                if let (Some(xdg_id), Some(surf_obj)) = (r.u32(), r.u32()) {
                    conn.objects
                        .insert(xdg_id, ObjKind::XdgSurface { surface_obj: surf_obj });
                }
            }
            _ => {}
        },
        ObjKind::XdgSurface { surface_obj } => match opcode {
            0 => {
                conn.objects.remove(&obj_id);
                conn.send_delete_id(obj_id);
            }
            4 => {
                if let (Some(surface), Some(serial)) = (conn.surfaces.get_mut(&surface_obj), r.u32()) {
                    if let Some((expected, mode, rect)) = surface.requested {
                        if serial == expected {
                            surface.acknowledged = Some((mode, rect));
                            surface.requested = None;
                        }
                    }
                }
            }
            1 => {
                if let Some(top_id) = r.u32() {
                    let Some(surface) = conn.surfaces.get_mut(&surface_obj) else {
                        return conn.send_error(obj_id, 0, "missing surface");
                    };
                    surface.initial_configure = Some((obj_id, top_id));
                    let default_rect = Rect { x: 0, y: 0, width: 0, height: 0 };
                    let wid = state
                        .add_window(
                            SceneLayer::Toplevels,
                            String::new(),
                            String::new(),
                            default_rect,
                            conn.peer_pid,
                        )
                        .get();
                    if let Some(ObjKind::Surface { window_id }) = conn.objects.get_mut(&surface_obj)
                    {
                        *window_id = Some(wid);
                    }
                    conn.objects
                        .insert(top_id, ObjKind::XdgToplevel { window_id: wid, xdg: obj_id, surface: surface_obj });
                }
            }
            _ => {}
        },
        ObjKind::XdgToplevel { window_id, xdg, surface } => match opcode {
            9 | 10 => {
                let maximized = opcode == 9;
                let Some(win) = state.find_window(window_id) else { return };
                let serial = conn.next_serial();
                let Some(s) = conn.surfaces.get_mut(&surface) else { return };
                if !win.mapped { return; }
                let rect = if maximized {
                    s.restore.get_or_insert(win.target_rect);
                    Rect { x: 0, y: 0, width: state.output_width, height: state.output_height }
                } else {
                    s.restore.unwrap_or(win.target_rect)
                };
                // Do not change published geometry until the matching ack and buffer.
                s.requested = Some((serial, maximized, rect));
                s.acknowledged = None;
                let mut tc = WireBuf::new(obj_id, 0);
                tc.u32(rect.width / state.output_scale);
                tc.u32(rect.height / state.output_scale);
                let mut flags = Vec::new();
                if maximized { flags.extend_from_slice(&1u32.to_le_bytes()); }
                if win.focused { flags.extend_from_slice(&4u32.to_le_bytes()); }
                tc.array(&flags);
                conn.send(tc.finish(), &[]);
                let mut sc = WireBuf::new(xdg, 0);
                sc.u32(serial);
                conn.send(sc.finish(), &[]);
            }
            13 => {
                state.minimize_window(window_id);
                let _ = state.write_windows_tsv();
            }
            0 => {
                state.close_window(window_id);
                let _ = state.write_windows_tsv();
                conn.objects.remove(&obj_id);
                conn.send_delete_id(obj_id);
            }
            2 => {
                if let Some(title) = r.string() {
                    if let Some(w) = state.find_window_mut(window_id) {
                        w.title = title.chars().take(768).collect();
                    }
                    let _ = state.write_windows_tsv();
                }
            }
            3 => {
                if let Some(app_id) = r.string() {
                    if let Some(w) = state.find_window_mut(window_id) {
                        w.app_id = app_id.chars().take(256).collect();
                    }
                    let _ = state.write_windows_tsv();
                }
            }
            _ => {}
        },
        ObjKind::LayerShell if opcode == 0 => {
            let (Some(ls_id), Some(surf_obj), Some(_output), Some(layer_raw), Some(ns)) =
                (r.u32(), r.u32(), r.u32(), r.u32(), r.string())
            else {
                return;
            };
            let layer = match layer_raw {
                0 => SceneLayer::LayerBackground,
                1 => SceneLayer::LayerBottom,
                2 => SceneLayer::LayerTop,
                _ => SceneLayer::LayerOverlay,
            };
            let full = Rect {
                x: 0,
                y: 0,
                width: state.output_width,
                height: state.output_height,
            };
            let wid = state
                .add_window(layer, ns.to_owned(), ns.to_owned(), full, conn.peer_pid)
                .get();
            if let Some(ObjKind::Surface { window_id }) = conn.objects.get_mut(&surf_obj) {
                *window_id = Some(wid);
            }
            conn.objects
                .insert(ls_id, ObjKind::LayerSurface { window_id: wid });
            let serial = conn.next_serial();
            let mut cfg = WireBuf::new(ls_id, 0);
            cfg.u32(serial);
            cfg.u32(state.output_width);
            cfg.u32(state.output_height);
            conn.send(cfg.finish(), &[]);
        }
        ObjKind::LayerSurface { window_id } if opcode == 7 => {
            state.close_window(window_id);
            conn.objects.remove(&obj_id);
            conn.send_delete_id(obj_id);
        }
        ObjKind::Shortcuts if opcode == 0 => {
            // Resolve the object on this connection only. Window IDs do not
            // get recycled when the client reuses a Wayland object number.
            let Some(ObjKind::Surface { window_id: Some(wid) }) =
                r.u32().and_then(|id| conn.objects.get(&id)) else {
                return conn.send_error(obj_id, 0, "Shortcut target requires an owned toplevel");
            };
            conn.objects.insert(obj_id, ObjKind::ShortcutTarget(*wid));
        }
        ObjKind::FinnDesktop(_) if opcode == 0 => {
            handle_finn_desktop(conn, obj_id, &mut r, state, blur_cache);
        }
        _ => {}
    }
}

fn handle_finn_desktop(
    conn: &mut ClientConn,
    obj_id: u32,
    r: &mut WireReader<'_>,
    state: &mut CompositorState,
    blur_cache: &mut BlurCache,
) {
    let (Some(op), Some(x), Some(y), Some(button), Some(scroll)) =
        (r.u32(), r.i32(), r.i32(), r.u32(), r.i32())
    else {
        conn.send_error(obj_id, 1, "malformed finn_desktop_v1.perform");
        return;
    };

    let send_done = |c: &mut ClientConn, err: &str, w: i32, h: i32, d: i32| {
        let mut wb = WireBuf::new(obj_id, 3); // done
        wb.string(err);
        wb.i32(w);
        wb.i32(h);
        wb.i32(d);
        c.send(wb.finish(), &[]);
    };

    if !state.desktop_protocol_allowed(conn.peer_uid) {
        send_done(conn, "Requires your unlocked FinnOS desktop", 0, 0, -1);
        return;
    }

    let ow = state.output_width as i32;
    let oh = state.output_height as i32;
    let cur_d = state.current_desktop as i32;

    match op {
        OP_CHECK => {
            let mut kb = WireBuf::new(obj_id, 2); // keyboard
            let available = seat::keymap(state).is_some();
            kb.string(if available { &state.keyboard_layout } else { "" });
            kb.string(if available { &state.keyboard_variant } else { "" });
            conn.send(kb.finish(), &[]);
            send_done(conn, "", ow, oh, cur_d);
        }
        OP_WATCH | OP_STATE => {
            if op == OP_WATCH {
                if !matches!(conn.objects.get(&obj_id), Some(ObjKind::FinnDesktop(2))) {
                    send_done(conn, "Desktop events unavailable", 0, 0, -1);
                    return;
                }
                conn.watch = Some((obj_id, desktop_signature(state)));
            }
            for w in &state.windows {
                if !w.mapped || w.fullscreen {
                    continue;
                }
                let mut ev = WireBuf::new(obj_id, 1); // window
                ev.u32(w.id.get().min(u32::MAX as u64) as u32);
                ev.string(&w.app_id);
                ev.string(&w.title);
                ev.i32(w.target_rect.x);
                ev.i32(w.target_rect.y);
                ev.i32(w.target_rect.width as i32);
                ev.i32(w.target_rect.height as i32);
                ev.i32(w.desktop.map_or(-1, |d| d as i32));
                ev.u32(u32::from(w.focused));
                ev.u32(u32::from(w.minimized));
                ev.u32(u32::from(w.maximized));
                conn.send(ev.finish(), &[]);
            }
            send_done(conn, "", ow, oh, cur_d);
        }
        OP_CAPTURE => {
            let pixels = state.render_frame(blur_cache);
            match create_memfd_rgb32(&pixels) {
                Ok(fd) => {
                    let mut ev = WireBuf::new(obj_id, 0); // frame
                    ev.i32(ow);
                    ev.i32(oh);
                    conn.send(ev.finish(), &[fd.as_raw_fd()]);
                    send_done(conn, "", ow, oh, cur_d);
                }
                Err(_) => send_done(conn, "Capture failed", ow, oh, cur_d),
            }
        }
        OP_FOCUS => {
            if x <= 0 || state.find_window(x as u64).is_none_or(|w| w.fullscreen) || !state.focus_window(x as u64) {
                send_done(conn, "Window unavailable", ow, oh, cur_d);
                return;
            }
            let _ = state.write_windows_tsv();
            send_done(conn, "", ow, oh, state.current_desktop as i32);
        }
        OP_POINTER => {
            if x < 0 || y < 0 || x >= ow || y >= oh || (button > 2 && button != 4) || !(-50..=50).contains(&scroll) {
                send_done(conn, "Invalid pointer action", ow, oh, cur_d);
                return;
            }
            conn.input.push(seat::Request { reply: obj_id, action: seat::Action::Pointer(x, y, button, scroll) });
        }
        OP_KEY => {
            if seat::shortcut(x as u32, y as u32).is_none() && !state.windows.iter().any(|w| w.mapped && w.focused) {
                send_done(conn, "No keyboard focus", ow, oh, cur_d);
                return;
            }
            if !(1..=127).contains(&x) || !(0..=31).contains(&y) {
                send_done(conn, "Invalid key", ow, oh, cur_d);
                return;
            }
            conn.input.push(seat::Request { reply: obj_id, action: seat::Action::Key(x as u32, y as u32) });
        }
        _ => send_done(conn, "Unknown action", ow, oh, cur_d),
    }
}

fn process_client(
    conn: &mut ClientConn,
    state: &mut CompositorState,
    blur_cache: &mut BlurCache,
    clipboard: &mut selection::Clipboard,
) {
    if !conn.recv_available() {
        return;
    }
    loop {
        if conn.rx_buf.len() < 8 {
            break;
        }
        let obj_id = u32::from_le_bytes([
            conn.rx_buf[0],
            conn.rx_buf[1],
            conn.rx_buf[2],
            conn.rx_buf[3],
        ]);
        let word1 = u32::from_le_bytes([
            conn.rx_buf[4],
            conn.rx_buf[5],
            conn.rx_buf[6],
            conn.rx_buf[7],
        ]);
        let size = (word1 >> 16) as usize;
        let opcode = (word1 & 0xffff) as u16;
        if size < 8 || size > MAX_WAYLAND_MSG_SIZE {
            conn.dead = true;
            break;
        }
        if conn.rx_buf.len() < size {
            break;
        }
        let payload = conn.rx_buf[8..size].to_vec();
        conn.rx_buf.drain(0..size);
        dispatch_message(conn, obj_id, opcode, &payload, state, blur_cache, clipboard);
        if conn.dead {
            break;
        }
    }
}

/// Removes the bound Wayland socket when the compositor exits.
pub struct SocketGuard {
    path: PathBuf,
    listener: UnixListener,
}

impl SocketGuard {
    pub fn listener(&self) -> &UnixListener {
        &self.listener
    }
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn bind_wayland_socket(path: &Path) -> io::Result<SocketGuard> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
    }
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(Error::new(
                ErrorKind::AlreadyExists,
                format!("compositor already listening on {}", path.display()),
            ));
        }
        fs::remove_file(path)?;
    }
    let listener = UnixListener::bind(path)?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o660));
    listener.set_nonblocking(true)?;
    Ok(SocketGuard {
        path: path.to_owned(),
        listener,
    })
}

/// Runs the headless / nested UNIX-socket compositor loop until `shutdown` is set.
pub fn run_server(
    guard: SocketGuard,
    state: &mut CompositorState,
    blur_cache: &mut BlurCache,
    shutdown: &AtomicBool,
) -> io::Result<()> {
    let _ = state.write_windows_tsv();

    let mut clients: Vec<ClientConn> = Vec::new();
    let mut clipboard = selection::Clipboard::default();
    let mut animating = false;
    let epoch = Instant::now();
    let mut last_tick = epoch;
    let mut last_frame = epoch;

    while !shutdown.load(Ordering::Relaxed) {
        let mut pfds = Vec::with_capacity(clients.len() + 1);
        pfds.push(libc::pollfd {
            fd: guard.listener().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        for c in &clients {
            pfds.push(libc::pollfd {
                fd: c.stream.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
        }
        let waiting = clients.iter().any(|c| c.surfaces.values().any(|s| !s.committed_callbacks.is_empty()));
        let timeout_ms = if animating || waiting {
            (ANIM_POLL_MS - last_frame.elapsed().as_millis().min(ANIM_POLL_MS as u128) as i32).max(0)
        } else {
            IDLE_POLL_MS
        };
        let rc = unsafe { libc::poll(pfds.as_mut_ptr(), pfds.len() as libc::nfds_t, timeout_ms) };
        if rc < 0 {
            let err = Error::last_os_error();
            if err.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }

        let polled_clients = clients.len();
        if (pfds[0].revents & libc::POLLIN) != 0 {
            loop {
                match guard.listener().accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(true);
                        if let Ok(conn) = ClientConn::new(stream) {
                            clients.push(conn);
                        }
                    }
                    Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(err) => return Err(err),
                }
            }
        }

        for (i, c) in clients.iter_mut().take(polled_clients).enumerate() {
            if (pfds[i + 1].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) != 0 {
                process_client(c, state, blur_cache, &mut clipboard);
            }
        }
        let time = epoch.elapsed().as_millis() as u32;
        for idx in 0..clients.len() {
            if clients[idx].dead { continue; }
            for request in std::mem::take(&mut clients[idx].input) {
                let err = if state.desktop_protocol_allowed(clients[idx].peer_uid) {
                    seat::route(&mut clients, state, request.action, time)
                } else {
                    "Requires your unlocked FinnOS desktop"
                };
                let mut reply = WireBuf::new(request.reply, 3);
                reply.string(err);
                reply.i32(state.output_width as i32);
                reply.i32(state.output_height as i32);
                reply.i32(state.current_desktop as i32);
                clients[idx].send(reply.finish(), &[]);
            }
        }
        for client in clients.iter().filter(|c| c.dead) {
            for object in client.objects.values() {
                if let ObjKind::Surface { window_id: Some(id) } = object {
                    state.close_window(*id);
                }
            }
            let _ = state.write_windows_tsv();
        }
        clients.retain(|c| !c.dead);

        let mut changed = false;
        changed |= state.poll_lock_files();
        changed |= state.poll_blur_rects();
        changed |= state.poll_window_commands();
        seat::sync_focus(&mut clients, state);
        clipboard.sync(&mut clients, state);
        if rc > 0 || changed {
            let mut signature = None;
            for c in &mut clients {
                if let Some((id, before)) = c.watch {
                    if before != *signature.get_or_insert_with(|| desktop_signature(state)) {
                        c.watch = None;
                        if state.desktop_protocol_allowed(c.peer_uid) {
                            c.send(WireBuf::new(id, 4).finish(), &[]);
                        }
                    }
                }
            }
        }
        let now = Instant::now();
        let dt = now.duration_since(last_tick).as_secs_f64();
        last_tick = now;
        animating = state.step_animations(dt.min(0.05)) || changed;
        // The headless output has a software frame clock. A callback belongs
        // to the next commit, never to the frame request itself.
        if now.duration_since(last_frame).as_millis() >= ANIM_POLL_MS as u128 {
            last_frame = now;
            let timestamp = now.duration_since(epoch).as_millis() as u32;
            for client in &mut clients {
                let mut ready = Vec::new();
                for surface in client.surfaces.values_mut() {
                    ready.append(&mut surface.committed_callbacks);
                }
                for cb in ready {
                    client.send_callback_done(cb, timestamp);
                }
            }
        }
        if changed {
            let _ = state.write_windows_tsv();
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::test_temp_dir;
    use std::{
        io::Read,
        sync::Arc,
        thread,
        time::Duration,
    };

    pub(super) fn read_wire_msg(stream: &mut UnixStream, raw: &mut Vec<u8>, fds: &mut Vec<OwnedFd>) -> (u32, u16, Vec<u8>) {
        let mut tmp = [0u8; 4096];
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if raw.len() >= 8 {
                let obj = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                let word1 = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
                let size = (word1 >> 16) as usize;
                let op = (word1 & 0xffff) as u16;
                if raw.len() >= size {
                    let payload = raw[8..size].to_vec();
                    raw.drain(0..size);
                    return (obj, op, payload);
                }
            }
            assert!(Instant::now() < deadline, "timed out waiting for wire message");
            match recv_with_fds(stream.as_raw_fd(), &mut tmp) {
                Ok((0, _)) => panic!("unexpected EOF"),
                Ok((n, got)) => {
                    raw.extend_from_slice(&tmp[..n]);
                    fds.extend(got);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(e) => panic!("{e}"),
            }
        }
    }

    fn read_all_msgs_until_done(
        stream: &mut UnixStream,
        raw: &mut Vec<u8>,
        fds: &mut Vec<OwnedFd>,
        finn_obj: u32,
    ) -> Vec<(u32, u16, Vec<u8>)> {
        let mut msgs = Vec::new();
        loop {
            let (obj, op, payload) = read_wire_msg(stream, raw, fds);
            msgs.push((obj, op, payload));
            if obj == finn_obj && op == 3 {
                return msgs;
            }
        }
    }

    #[test]
    fn wayland_registry_xdg_toplevel_and_finn_desktop_capture() {
        let dir = test_temp_dir("wl-wire");
        let sock = dir.join("wayland-0");
        let marker = dir.join("login-user");
        let euid = unsafe { libc::geteuid() };
        fs::write(&marker, format!("tester\n{euid}\n")).unwrap();

        let mut st = CompositorState::new(320, 200, 1, dir.clone(), marker.clone(), true, true);
        let mut cache = BlurCache::new(16);
        let shutdown = Arc::new(AtomicBool::new(false));
        let stop_srv = Arc::clone(&shutdown);
        // A filesystem entry can appear between bind(2) and listen(2).
        let guard = bind_wayland_socket(&sock).unwrap();
        let srv = thread::spawn(move || {
            run_server(guard, &mut st, &mut cache, &stop_srv).unwrap();
        });
        let mut cli = UnixStream::connect(&sock).unwrap();
        let fd = cli.as_raw_fd();

        // 1. wl_display.get_registry(2) + sync(3)
        let mut req = WireBuf::new(1, 1);
        req.u32(2);
        send_with_fds(fd, &req.finish(), &[]).unwrap();

        let mut raw = Vec::new();
        let mut fds = Vec::new();

        let mut found_finn_desktop = false;
        for _ in 0..GLOBALS.len() {
            let (obj, op, payload) = read_wire_msg(&mut cli, &mut raw, &mut fds);
            assert_eq!((obj, op), (2, 0));
            let mut rr = WireReader::new(&payload);
            let _name = rr.u32().unwrap();
            let iface = rr.string().unwrap();
            if iface == "finn_desktop_v1" {
                found_finn_desktop = true;
            }
        }
        assert!(found_finn_desktop);

        // 2. Bind wl_compositor (3), xdg_wm_base (4), finn_desktop_v1 (5)
        for (name, iface, ver, new_id) in [
            (GLOBAL_COMPOSITOR, "wl_compositor", 5, 3),
            (GLOBAL_SHM, "wl_shm", 1, 7),
            (GLOBAL_XDG_WM_BASE, "xdg_wm_base", 2, 4),
            (GLOBAL_FINN_DESKTOP, "finn_desktop_v1", 1, 5),
            (GLOBAL_LAYER_SHELL, "zwlr_layer_shell_v1", 4, 6),
        ] {
            let mut b = WireBuf::new(2, 0);
            b.u32(name);
            b.string(iface);
            b.u32(ver);
            b.u32(new_id);
            send_with_fds(fd, &b.finish(), &[]).unwrap();
        }

        // 3. Create surface(10) -> xdg_surface(11) -> xdg_toplevel(12) + set_app_id + set_title
        let mut cs = WireBuf::new(3, 0);
        cs.u32(10);
        send_with_fds(fd, &cs.finish(), &[]).unwrap();
        let mut gx = WireBuf::new(4, 2);
        gx.u32(11);
        gx.u32(10);
        send_with_fds(fd, &gx.finish(), &[]).unwrap();
        let mut gt = WireBuf::new(11, 1);
        gt.u32(12);
        send_with_fds(fd, &gt.finish(), &[]).unwrap();
        let mut set_app = WireBuf::new(12, 3);
        set_app.string("org.example.sample");
        send_with_fds(fd, &set_app.finish(), &[]).unwrap();
        let mut set_title = WireBuf::new(12, 2);
        set_title.string("Example Surface");
        send_with_fds(fd, &set_title.finish(), &[]).unwrap();

        send_with_fds(fd, &WireBuf::new(10, 6).finish(), &[]).unwrap();

        // 4. Create a LayerOverlay surface to verify zwlr_layer_shell_v1
        let mut cs2 = WireBuf::new(3, 0);
        cs2.u32(20);
        send_with_fds(fd, &cs2.finish(), &[]).unwrap();
        let mut gls = WireBuf::new(6, 0);
        gls.u32(21);
        gls.u32(20);
        gls.u32(0);
        gls.u32(3); // overlay
        gls.string("overlay-panel");
        send_with_fds(fd, &gls.finish(), &[]).unwrap();

        // A padded XRGB buffer survives pool destruction and is copied on commit.
        let source = create_memfd_rgb32(&[0, 0x123456, 0, 0xabcdef]).unwrap();
        let mut pool = WireBuf::new(7, 0);
        pool.u32(30);
        pool.i32(16);
        send_with_fds(fd, &pool.finish(), &[source.as_raw_fd()]).unwrap();
        drop(source);
        let mut buf = WireBuf::new(30, 0);
        for value in [31, 4, 1, 2, 8, 1] {
            buf.i32(value);
        }
        send_with_fds(fd, &buf.finish(), &[]).unwrap();
        send_with_fds(fd, &WireBuf::new(30, 1).finish(), &[]).unwrap();
        let mut attach_top = WireBuf::new(10, 1);
        attach_top.u32(31);
        attach_top.i32(0);
        attach_top.i32(0);
        send_with_fds(fd, &attach_top.finish(), &[]).unwrap();
        send_with_fds(fd, &WireBuf::new(10, 6).finish(), &[]).unwrap();
        let mut cb = WireBuf::new(10, 3);
        cb.u32(32);
        send_with_fds(fd, &cb.finish(), &[]).unwrap();
        let mut attach = WireBuf::new(20, 1);
        attach.u32(31);
        attach.i32(0);
        attach.i32(0);
        send_with_fds(fd, &attach.finish(), &[]).unwrap();
        send_with_fds(fd, &WireBuf::new(20, 6).finish(), &[]).unwrap();

        // Drain the configure messages sent above, then query finn_desktop_v1 OP_STATE.
        let mut st_req = WireBuf::new(5, 0);
        st_req.u32(OP_STATE);
        st_req.i32(0);
        st_req.i32(0);
        st_req.u32(0);
        st_req.i32(0);
        send_with_fds(fd, &st_req.finish(), &[]).unwrap();

        let msgs = read_all_msgs_until_done(&mut cli, &mut raw, &mut fds, 5);
        assert!(msgs.iter().any(|(o, op, p)| {
            if *o != 5 || *op != 1 {
                return false;
            }
            let mut rr = WireReader::new(p);
            let _id = rr.u32();
            rr.string() == Some("org.example.sample") && rr.string() == Some("Example Surface")
        }));

        assert!(msgs.iter().any(|(obj, op, _)| (*obj, *op) == (31, 0)));
        assert!(msgs.iter().any(|(o, op, p)| (*o, *op) == (12, 0) && p[..8] == [0; 8]));
        assert!(!msgs.iter().any(|(o, _, _)| *o == 32));
        send_with_fds(fd, &WireBuf::new(10, 6).finish(), &[]).unwrap();
        let (obj, op, data) = read_wire_msg(&mut cli, &mut raw, &mut fds);
        assert_eq!((obj, op), (32, 0));
        assert!(WireReader::new(&data).u32().unwrap() >= ANIM_POLL_MS as u32);
        let (obj, op, data) = read_wire_msg(&mut cli, &mut raw, &mut fds);
        assert_eq!((obj, op, WireReader::new(&data).u32()), (1, 1, Some(32)));
        send_with_fds(fd, &WireBuf::new(31, 0).finish(), &[]).unwrap();

        // 5. Capture a real memfd RGB32 frame over SCM_RIGHTS.
        let mut cap_req = WireBuf::new(5, 0);
        cap_req.u32(OP_CAPTURE);
        cap_req.i32(0);
        cap_req.i32(0);
        cap_req.u32(0);
        cap_req.i32(0);
        send_with_fds(fd, &cap_req.finish(), &[]).unwrap();
        let cap_msgs = read_all_msgs_until_done(&mut cli, &mut raw, &mut fds, 5);
        assert_eq!(fds.len(), 1);
        let mut frame_file = unsafe { fs::File::from_raw_fd(libc::dup(fds[0].as_raw_fd())) };
        let mut pixels = Vec::new();
        frame_file.read_to_end(&mut pixels).unwrap();
        assert_eq!(pixels.len(), 320 * 200 * 4);
        assert_eq!(&pixels[..4], &0xff123456u32.to_le_bytes());
        assert_eq!(&pixels[pixels.len() - 4..], &0xffabcdefu32.to_le_bytes());
        assert!(cap_msgs.iter().any(|(o, op, p)| {
            *o == 5 && *op == 3 && WireReader::new(p).string() == Some("")
        }));

        shutdown.store(true, Ordering::Relaxed);
        srv.join().unwrap();
        assert!(!sock.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
