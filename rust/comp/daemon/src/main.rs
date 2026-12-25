mod blur_cache;
mod shm;
mod state;
mod wallpaper;
mod wayland;

use blur_cache::BlurCache;
use state::{CompositorState, DEFAULT_LOGIN_MARKER, DEFAULT_STATE_DIR};
use std::{
    env, io,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

static SHUTDOWN: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_signal(_sig: libc::c_int) {
    SHUTDOWN.store(true, Ordering::Relaxed);
}

fn install_signal_handlers() -> io::Result<()> {
    for sig in [libc::SIGTERM, libc::SIGINT] {
        let mut sa: libc::sigaction = unsafe { std::mem::zeroed() };
        sa.sa_sigaction = handle_signal as *const () as usize;
        sa.sa_flags = 0;
        unsafe { libc::sigemptyset(&mut sa.sa_mask) };
        if unsafe { libc::sigaction(sig, &sa, std::ptr::null_mut()) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn default_socket_path() -> PathBuf {
    if let Some(p) = env::var_os("FINN_WAYLAND_SOCK").filter(|s| !s.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(rt) = env::var_os("XDG_RUNTIME_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(rt).join("wayland-0");
    }
    PathBuf::from("/run/finn/wayland-0")
}

fn main() -> io::Result<()> {
    let mut socket_path = default_socket_path();
    let mut state_dir = env::var_os("FINN_STATE_DIR")
        .filter(|s| !s.is_empty())
        .map_or_else(|| PathBuf::from(DEFAULT_STATE_DIR), PathBuf::from);
    let mut login_marker = PathBuf::from(DEFAULT_LOGIN_MARKER);
    let mut width = 1280u32;
    let mut height = 800u32;
    let mut scale = 1u32;
    let mut dark = true;
    let mut reduced_motion = false;
    let mut headless = false;
    let mut want_drm = false;
    let mut layout = None;
    let mut variant = None;

    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                println!(
                    "usage: finn-comp-rs [--socket PATH] [--state-dir DIR] [--login-marker PATH] \
                     [--layout NAME] [--variant NAME] [--width N] [--height N] [--scale N] [--light|--dark] [--reduced-motion] [--headless]"
                );
                return Ok(());
            }
            "--version" => {
                println!("finn-comp-rs {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--socket" => {
                i += 1;
                socket_path = PathBuf::from(args.get(i).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "--socket requires a path")
                })?);
            }
            "--state-dir" => {
                i += 1;
                state_dir = PathBuf::from(args.get(i).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "--state-dir requires a path")
                })?);
            }
            "--login-marker" => {
                i += 1;
                login_marker = PathBuf::from(args.get(i).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "--login-marker requires a path",
                    )
                })?);
            }
            "--width" => {
                i += 1;
                width = args.get(i).and_then(|s| s.parse().ok()).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "invalid --width")
                })?;
            }
            "--height" => {
                i += 1;
                height = args.get(i).and_then(|s| s.parse().ok()).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "invalid --height")
                })?;
            }
            "--scale" => {
                i += 1;
                scale = args.get(i).and_then(|s| s.parse().ok()).ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, "invalid --scale")
                })?;
            }
            "--layout" | "--variant" => {
                let name = args
                    .get(i + 1)
                    .filter(|s| valid_xkb_name(s))
                    .ok_or_else(|| {
                        io::Error::new(io::ErrorKind::InvalidInput, format!("invalid {}", args[i]))
                    })?;
                if args[i] == "--layout" {
                    layout = Some(name.clone());
                } else {
                    variant = Some(name.clone());
                }
                i += 1;
            }
            "--light" => dark = false,
            "--dark" => dark = true,
            "--reduced-motion" => reduced_motion = true,
            "--headless" => headless = true,
            "--drm" => want_drm = true,
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("unknown argument: {other}"),
                ));
            }
        }
        i += 1;
    }

    if want_drm {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "DRM/KMS/GBM/seatd/libinput backend is not yet linked on this host (requires target \
             libdrm-devel, libgbm-devel, libseat-devel, and libinput-devel headers); run with --headless",
        ));
    }

    let _ = headless;
    install_signal_handlers()?;
    let mut state = CompositorState::new(
        width,
        height,
        scale,
        state_dir,
        login_marker,
        dark,
        reduced_motion,
    );
    if layout.is_some() || variant.is_some() {
        if let Some(name) = layout {
            state.keyboard_layout = name;
        }
        state.keyboard_variant = variant.unwrap_or_default();
        if wayland::keymap(&state).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "xkbcli could not compile the requested keyboard layout and variant",
            ));
        }
    }
    let mut blur_cache = BlurCache::with_wallpaper(64, wallpaper::desktop);
    let socket = wayland::bind_wayland_socket(&socket_path)?;
    wayland::run_server(socket, &mut state, &mut blur_cache, &SHUTDOWN)
}

fn valid_xkb_name(s: &str) -> bool {
    s.len() <= 64
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

#[test]
fn accepts_single_xkb_names_only() {
    for name in ["de", "nodeadkeys", "dvorak-intl", "altgr_weur"] {
        assert!(valid_xkb_name(name));
    }
    for name in ["", "--help", "../us", "us,de", "us+de", "de(nodeadkeys)"] {
        assert!(!valid_xkb_name(name));
    }
}
