//! Compositor scene state, spring motion, IPC state files (`blur-rects.tsv`,
//! `window-cmd`, `windows.tsv`, lock markers), and software frame renderer.
//!
//! Strictly uses `finn_comp_core::SceneLayer` for rendering and input order.
//! Contains ZERO application IDs.

use crate::blur_cache::{BackdropKey, BlurCache};
use finn_comp_core::{
    blur::pack_argb,
    hit_test,
    spring::{Spring, SpringConfig, WindowMotion},
    Rect, SceneLayer, Surface, Target,
};
use std::{
    fs,
    io::{self, Write},
    num::NonZeroU64,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
};

pub const DEFAULT_STATE_DIR: &str = "/run/finn/state";
pub const DEFAULT_LOGIN_MARKER: &str = "/run/finn/login-user";
pub const BLUR_RECTS_FILE: &str = "blur-rects.tsv";
pub const WINDOW_CMD_FILE: &str = "window-cmd";
pub const WINDOWS_TSV_FILE: &str = "windows.tsv";
pub const SESSION_LOCK_FILE: &str = "session-lock";
pub const UNLOCK_FILE: &str = "unlock";
pub const LOCK_REQUEST_FILE: &str = "lock-request";
pub const LOGOUT_REQUEST_FILE: &str = "logout-request";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayBlurRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub r: f64,
    pub opacity: f64,
}

#[derive(Clone, Debug)]
pub struct ManagedWindow {
    pub id: NonZeroU64,
    pub app_id: String,
    pub title: String,
    pub layer: SceneLayer,
    /// `None` means pinned across all virtual desktops.
    pub desktop: Option<u32>,
    pub mapped: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    pub focused: bool,
    pub owner_pid: u32,
    pub target_rect: Rect,
    pub motion: WindowMotion,
    pub input_region: Option<Vec<Rect>>,
}

impl ManagedWindow {
    pub fn effective_layer(&self) -> SceneLayer {
        if self.fullscreen && self.layer == SceneLayer::Toplevels {
            SceneLayer::Fullscreen
        } else {
            self.layer
        }
    }

    pub fn animated_rect(&self) -> Rect {
        Rect {
            x: self.motion.x.value.round() as i32,
            y: self.motion.y.value.round() as i32,
            width: self.motion.width.value.max(0.0).round() as u32,
            height: self.motion.height.value.max(0.0).round() as u32,
        }
    }
}

pub struct CompositorState {
    pub output_width: u32,
    pub output_height: u32,
    pub output_scale: u32,
    pub current_desktop: u32,
    pub desktop_count: u32,
    pub workspace_slide: Spring,
    pub session_locked: bool,
    pub dark_theme: bool,
    pub reduced_motion: bool,
    pub backdrop_version: u64,
    pub state_dir: PathBuf,
    pub login_marker_path: PathBuf,
    pub keyboard_layout: String,
    pub keyboard_variant: String,
    pub windows: Vec<ManagedWindow>,
    pub overlay_blur_rects: Vec<OverlayBlurRect>,
    next_id: u64,
    blur_rects_raw: Vec<u8>,
    last_windows_tsv: Vec<u8>,
}

impl CompositorState {
    pub fn new(
        output_width: u32,
        output_height: u32,
        output_scale: u32,
        state_dir: PathBuf,
        login_marker_path: PathBuf,
        dark_theme: bool,
        reduced_motion: bool,
    ) -> Self {
        Self {
            output_width: output_width.max(64),
            output_height: output_height.max(64),
            output_scale: output_scale.max(1),
            current_desktop: 0,
            desktop_count: 4,
            workspace_slide: Spring::new(SpringConfig::WORKSPACE, 0.0),
            session_locked: false,
            dark_theme,
            reduced_motion,
            backdrop_version: 1,
            state_dir,
            login_marker_path,
            keyboard_layout: "us".to_owned(),
            keyboard_variant: String::new(),
            windows: Vec::new(),
            overlay_blur_rects: Vec::new(),
            next_id: 1,
            blur_rects_raw: Vec::new(),
            last_windows_tsv: Vec::new(),
        }
    }

    pub fn add_window(
        &mut self,
        layer: SceneLayer,
        app_id: String,
        title: String,
        rect: Rect,
        owner_pid: u32,
    ) -> NonZeroU64 {
        let id = NonZeroU64::new(self.next_id).expect("monotonic non-zero window id");
        self.next_id += 1;
        let mut motion = WindowMotion::new(
            rect.x as f64,
            rect.y as f64,
            rect.width as f64,
            rect.height as f64,
        );
        motion.begin_open(
            rect.x as f64,
            rect.y as f64,
            rect.width as f64,
            rect.height as f64,
            self.reduced_motion,
        );
        let desktop = if layer == SceneLayer::Toplevels {
            Some(self.current_desktop)
        } else {
            None
        };
        if layer == SceneLayer::Toplevels {
            for w in &mut self.windows {
                w.focused = false;
            }
        }
        self.windows.push(ManagedWindow {
            id,
            app_id,
            title,
            layer,
            desktop,
            mapped: true,
            minimized: false,
            maximized: false,
            fullscreen: false,
            focused: layer == SceneLayer::Toplevels,
            owner_pid,
            target_rect: rect,
            motion,
            input_region: None,
        });
        self.bump_backdrop();
        id
    }

    pub fn find_window(&self, id: u64) -> Option<&ManagedWindow> {
        self.windows.iter().find(|w| w.id.get() == id)
    }

    pub fn find_window_mut(&mut self, id: u64) -> Option<&mut ManagedWindow> {
        self.windows.iter_mut().find(|w| w.id.get() == id)
    }

    pub fn focus_window(&mut self, id: u64) -> bool {
        let Some(pos) = self.windows.iter().position(|w| w.id.get() == id) else {
            return false;
        };
        if let Some(d) = self.windows[pos].desktop {
            if d != self.current_desktop {
                self.switch_desktop(d);
            }
        }
        for w in &mut self.windows {
            w.focused = false;
        }
        let target = &mut self.windows[pos];
        target.minimized = false;
        target.focused = true;
        target.motion.opacity.set_target(1.0);
        target.motion.scale.set_target(1.0);
        self.bump_backdrop();
        true
    }

    pub fn minimize_window(&mut self, id: u64) -> bool {
        let reduced = self.reduced_motion;
        let Some(w) = self.find_window_mut(id) else {
            return false;
        };
        w.minimized = true;
        w.focused = false;
        w.motion.begin_close(reduced);
        self.bump_backdrop();
        true
    }

    pub fn toggle_window(&mut self, id: u64) -> bool {
        let Some(w) = self.find_window(id) else {
            return false;
        };
        if w.focused && !w.minimized {
            self.minimize_window(id)
        } else {
            self.focus_window(id)
        }
    }

    pub fn close_window(&mut self, id: u64) -> bool {
        let before = self.windows.len();
        self.windows.retain(|w| w.id.get() != id);
        let removed = self.windows.len() != before;
        if removed {
            self.bump_backdrop();
        }
        removed
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn move_resize_window(&mut self, id: u64, rect: Rect) -> bool {
        let reduced = self.reduced_motion;
        let Some(w) = self.find_window_mut(id) else {
            return false;
        };
        w.target_rect = rect;
        w.motion.set_target_rect(
            rect.x as f64,
            rect.y as f64,
            rect.width as f64,
            rect.height as f64,
            reduced,
        );
        self.bump_backdrop();
        true
    }

    pub fn switch_desktop(&mut self, index: u32) {
        let clamped = index.min(self.desktop_count.saturating_sub(1));
        if clamped == self.current_desktop {
            return;
        }
        self.current_desktop = clamped;
        let target_x = -(clamped as f64) * self.output_width as f64;
        if self.reduced_motion {
            self.workspace_slide.snap(target_x);
        } else {
            self.workspace_slide.set_target(target_x);
        }
        self.bump_backdrop();
    }

    pub fn bump_backdrop(&mut self) {
        self.backdrop_version = self.backdrop_version.wrapping_add(1);
    }

    /// Hit-tests pointer coordinates using the single `finn-comp-core` 8-layer stack.
    pub fn hit_test_at(&self, x: f64, y: f64) -> Option<(NonZeroU64, Target)> {
        let full = Rect {
            x: 0,
            y: 0,
            width: self.output_width,
            height: self.output_height,
        };
        let stack: Vec<Surface<'_>> = self
            .windows
            .iter()
            .map(|w| {
                let frame = if w.fullscreen {
                    full
                } else {
                    w.animated_rect()
                };
                Surface {
                    id: w.id,
                    layer: w.effective_layer(),
                    frame,
                    content: frame,
                    title_height: 0,
                    input_region: w.input_region.as_deref(),
                    desktop: w.desktop,
                    mapped: w.mapped,
                    minimized: w.minimized,
                    focused: w.focused,
                }
            })
            .collect();
        hit_test(&stack, self.current_desktop, self.session_locked, x, y)
    }

    /// Steps all active spring animations. Returns `true` if another frame is needed.
    pub fn step_animations(&mut self, dt_secs: f64) -> bool {
        let mut active = if self.reduced_motion {
            self.workspace_slide.snap(self.workspace_slide.target);
            false
        } else {
            self.workspace_slide.step(dt_secs, 0.25, 0.5)
        };
        for w in &mut self.windows {
            active |= w.motion.step(dt_secs, self.reduced_motion);
        }
        if active {
            self.bump_backdrop();
        }
        active
    }

    /// Parses `<state_dir>/blur-rects.tsv` matching `CompositorServer::pollOverlayBlurRects`.
    pub fn poll_blur_rects(&mut self) -> bool {
        let path = self.state_dir.join(BLUR_RECTS_FILE);
        let Ok(raw) = fs::read(&path) else {
            return false;
        };
        if raw == self.blur_rects_raw {
            return false;
        }
        self.blur_rects_raw = raw;
        let text = String::from_utf8_lossy(&self.blur_rects_raw);
        let mut next = Vec::new();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 5 {
                continue;
            }
            let mut vals = [0.0f64, 0.0, 0.0, 0.0, 0.0, 1.0];
            let mut ok = true;
            for (slot, part) in vals.iter_mut().zip(parts.iter().take(6)) {
                match part.parse::<f64>() {
                    Ok(v) if v.is_finite() => *slot = v,
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                continue;
            }
            next.push(OverlayBlurRect {
                x: vals[0],
                y: vals[1],
                w: vals[2].clamp(0.0, 100_000.0),
                h: vals[3].clamp(0.0, 100_000.0),
                r: vals[4].clamp(0.0, 1_000.0),
                opacity: vals[5].clamp(0.0, 1.0),
            });
        }
        self.overlay_blur_rects = next;
        true
    }

    /// Reads and consumes `<state_dir>/window-cmd`.
    pub fn poll_window_commands(&mut self) -> bool {
        let path = self.state_dir.join(WINDOW_CMD_FILE);
        let Ok(content) = fs::read_to_string(&path) else {
            return false;
        };
        let _ = fs::remove_file(&path);
        let line = content.lines().next().unwrap_or("").trim();
        let mut parts = line.split_whitespace();
        let (Some(verb), Some(arg_s)) = (parts.next(), parts.next()) else {
            return false;
        };
        let Ok(arg) = arg_s.parse::<u64>() else {
            return false;
        };
        if arg == 0 {
            return false;
        }
        let changed = match verb {
            "focus" => self.focus_window(arg),
            "minimize" => self.minimize_window(arg),
            "toggle" => self.toggle_window(arg),
            "close" => self.close_window(arg),
            "yield-focus" => {
                if self.session_locked {
                    false
                } else {
                    let focused_owner = self
                        .windows
                        .iter()
                        .find(|w| w.focused && w.fullscreen && w.owner_pid as u64 == arg)
                        .map(|w| w.id.get());
                    if let Some(id) = focused_owner {
                        if let Some(w) = self.find_window_mut(id) {
                            w.focused = false;
                        }
                        self.bump_backdrop();
                        true
                    } else {
                        false
                    }
                }
            }
            _ => false,
        };
        if changed {
            let _ = self.write_windows_tsv();
        }
        changed
    }

    /// Synchronizes lock state with `<state_dir>/session-lock` and `<state_dir>/unlock`.
    pub fn poll_lock_files(&mut self) -> bool {
        let unlock = self.state_dir.join(UNLOCK_FILE);
        if unlock.exists() {
            let _ = fs::remove_file(&unlock);
            if self.session_locked {
                self.session_locked = false;
                return true;
            }
            return false;
        }
        let lock = self.state_dir.join(SESSION_LOCK_FILE);
        if lock.exists() {
            let _ = fs::remove_file(&lock);
            if !self.session_locked {
                self.session_locked = true;
                return true;
            }
        }
        false
    }

    /// Atomically writes `<state_dir>/windows.tsv` matching `src/comp/server.cpp`.
    pub fn write_windows_tsv(&mut self) -> io::Result<()> {
        let mut buf = Vec::new();
        writeln!(buf, "#OUT\t{}\t{}", self.output_width, self.output_height)?;
        for w in &self.windows {
            if !w.mapped || w.fullscreen {
                continue;
            }
            let app = w.app_id.replace(['\t', '\n'], " ");
            let title = w.title.replace(['\t', '\n'], " ");
            writeln!(
                buf,
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                w.id.get(),
                app,
                title,
                w.target_rect.x,
                w.target_rect.y,
                w.target_rect.width,
                w.target_rect.height,
                u8::from(w.focused),
                u8::from(w.minimized),
                u8::from(w.maximized),
            )?;
        }
        if buf == self.last_windows_tsv {
            return Ok(());
        }
        fs::create_dir_all(&self.state_dir)?;
        let tmp = self.state_dir.join("windows.tsv.tmp");
        let dst = self.state_dir.join(WINDOWS_TSV_FILE);
        fs::write(&tmp, &buf)?;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o644));
        fs::rename(&tmp, &dst)?;
        self.last_windows_tsv = buf;
        Ok(())
    }

    /// Checks whether a Wayland peer UID is allowed to invoke `finn_desktop_v1`.
    /// Matches `src/comp/desktop.cpp::allowed()`.
    pub fn desktop_protocol_allowed(&self, peer_uid: u32) -> bool {
        if peer_uid == 0 || self.session_locked {
            return false;
        }
        if self.state_dir.join(SESSION_LOCK_FILE).exists()
            || self.state_dir.join(LOCK_REQUEST_FILE).exists()
            || self.state_dir.join(LOGOUT_REQUEST_FILE).exists()
        {
            return false;
        }
        let Ok(marker) = fs::read_to_string(&self.login_marker_path) else {
            return false;
        };
        parse_login_marker_uid(&marker) == Some(peer_uid)
    }

    /// Renders the full scene into an ARGB8888 buffer in strict `SceneLayer`
    /// order, including cached frosted glass overlay regions.
    pub fn render_frame(&self, blur_cache: &mut BlurCache) -> Vec<u32> {
        let w = self.output_width as usize;
        let h = self.output_height as usize;
        blur_cache.ensure_default_wallpaper(self.output_width, self.output_height, self.dark_theme);
        let (qw, qh, wp) = blur_cache.wallpaper_quarter();
        let mut frame = vec![0u32; w * h];
        for y in 0..h {
            let sy = (y * qh) / h;
            for x in 0..w {
                let sx = (x * qw) / w;
                frame[y * w + x] = wp[sy * qw + sx];
            }
        }

        // Order surfaces strictly by (effective_layer, stack_index + focus_boost).
        let mut ordered: Vec<(usize, &ManagedWindow)> = self
            .windows
            .iter()
            .enumerate()
            .filter(|(_, win)| {
                win.mapped
                    && !win.minimized
                    && win.motion.opacity.value > 0.01
                    && win.desktop.is_none_or(|d| d == self.current_desktop)
            })
            .collect();
        ordered.sort_by_key(|(i, win)| (win.effective_layer(), i + if win.focused { 500 } else { 0 }));

        let full = Rect {
            x: 0,
            y: 0,
            width: self.output_width,
            height: self.output_height,
        };
        for (_, win) in ordered {
            let r = if win.fullscreen {
                full
            } else {
                win.animated_rect()
            };
            let fill = if self.dark_theme {
                if win.focused {
                    pack_argb(235, 36, 40, 48)
                } else {
                    pack_argb(215, 28, 31, 38)
                }
            } else if win.focused {
                pack_argb(238, 248, 250, 252)
            } else {
                pack_argb(218, 238, 241, 246)
            };
            let x0 = r.x.max(0) as usize;
            let y0 = r.y.max(0) as usize;
            let x1 = r.x.saturating_add(r.width as i32).clamp(0, w as i32) as usize;
            let y1 = r.y.saturating_add(r.height as i32).clamp(0, h as i32) as usize;
            let a = (((fill >> 24) & 0xff) as f64 * win.motion.opacity.value.clamp(0.0, 1.0)) as u32;
            let inv = 255 - a;
            let sr = (fill >> 16) & 0xff;
            let sg = (fill >> 8) & 0xff;
            let sb = fill & 0xff;
            for py in y0..y1 {
                for px in x0..x1 {
                    let dst = frame[py * w + px];
                    let dr = (dst >> 16) & 0xff;
                    let dg = (dst >> 8) & 0xff;
                    let db = dst & 0xff;
                    frame[py * w + px] = pack_argb(
                        255,
                        ((sr * a + dr * inv) / 255) as u8,
                        ((sg * a + dg * inv) / 255) as u8,
                        ((sb * a + db * inv) / 255) as u8,
                    );
                }
            }
        }

        // Composite frosted overlay blur rectangles using the dirty-version cache.
        if !self.overlay_blur_rects.is_empty() {
            let scene_snapshot = frame.clone();
            let wallpaper_only = self.windows.iter().all(|w| !w.mapped || w.minimized);
            let tint = if self.dark_theme {
                pack_argb(135, 24, 26, 32)
            } else {
                pack_argb(150, 248, 250, 254)
            };
            for ov in &self.overlay_blur_rects {
                if ov.w <= 0.0 || ov.h <= 0.0 || ov.opacity <= 0.01 {
                    continue;
                }
                let key = BackdropKey {
                    version: self.backdrop_version,
                    exclude_id: 0,
                    x: ov.x.round() as i32,
                    y: ov.y.round() as i32,
                    w: ov.w.round() as u32,
                    h: ov.h.round() as u32,
                    dark: self.dark_theme,
                    dim_alpha: 0,
                };
                let blur = blur_cache
                    .sample_region(key, &scene_snapshot, w, h, wallpaper_only)
                    .clone();
                BlurCache::composite_glass_rect(
                    &mut frame,
                    w,
                    h,
                    key.x,
                    key.y,
                    key.w,
                    key.h,
                    ov.r as f32,
                    tint,
                    ov.opacity as f32,
                    &blur,
                );
            }
        }

        frame
    }
}

/// Parses the two-line `/run/finn/login-user` marker written by `finn-login-auth`
/// (`<username>\n<uid>\n`).
pub fn parse_login_marker_uid(text: &str) -> Option<u32> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let _user = lines.next()?;
    let uid_line = lines.next()?;
    uid_line.parse::<u32>().ok().filter(|&u| u != 0)
}

/// Helper to create a clean temp directory in unit tests.
#[cfg(test)]
pub(crate) fn test_temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "finn-comp-rs-test-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn mk_state(dir: &Path) -> CompositorState {
        CompositorState::new(
            1280,
            800,
            1,
            dir.to_path_buf(),
            dir.join("login-user"),
            true,
            false,
        )
    }

    #[test]
    fn blur_rects_and_window_cmds_and_windows_tsv_roundtrip() {
        let dir = test_temp_dir("state-ipc");
        let mut st = mk_state(&dir);
        let id = st.add_window(
            SceneLayer::Toplevels,
            "org.example.sample".to_owned(),
            "Sample Window".to_owned(),
            Rect {
                x: 100,
                y: 80,
                width: 600,
                height: 400,
            },
            1234,
        );
        st.write_windows_tsv().unwrap();
        let tsv = fs::read_to_string(dir.join(WINDOWS_TSV_FILE)).unwrap();
        assert!(tsv.starts_with("#OUT\t1280\t800\n"));
        assert!(tsv.contains("org.example.sample\tSample Window\t100\t80\t600\t400\t1\t0\t0\n"));

        fs::write(
            dir.join(BLUR_RECTS_FILE),
            "# comment\n200\t720\t400\t52\t22\t0.85\n10\t20\t30\t40\t8\n",
        )
        .unwrap();
        assert!(st.poll_blur_rects());
        assert_eq!(st.overlay_blur_rects.len(), 2);
        assert_eq!(st.overlay_blur_rects[0].opacity, 0.85);
        assert_eq!(st.overlay_blur_rects[1].opacity, 1.0);
        // Same raw bytes short-circuit.
        assert!(!st.poll_blur_rects());

        fs::write(dir.join(WINDOW_CMD_FILE), format!("minimize {}\n", id.get())).unwrap();
        assert!(st.poll_window_commands());
        assert!(st.find_window(id.get()).unwrap().minimized);
        assert!(!dir.join(WINDOW_CMD_FILE).exists());

        fs::write(dir.join(WINDOW_CMD_FILE), format!("toggle {}\n", id.get())).unwrap();
        assert!(st.poll_window_commands());
        assert!(!st.find_window(id.get()).unwrap().minimized);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn desktop_protocol_enforces_marker_uid_and_lock_state() {
        let dir = test_temp_dir("auth");
        let mut st = mk_state(&dir);
        // Missing marker refuses.
        assert!(!st.desktop_protocol_allowed(1000));
        // Root always refused.
        fs::write(dir.join("login-user"), "root\n0\n").unwrap();
        assert!(!st.desktop_protocol_allowed(0));
        // Matching non-root UID allowed while unlocked.
        fs::write(dir.join("login-user"), "alice\n1000\n").unwrap();
        assert!(st.desktop_protocol_allowed(1000));
        assert!(!st.desktop_protocol_allowed(1001));
        // Pending logout refuses.
        fs::write(dir.join(LOGOUT_REQUEST_FILE), "1\n").unwrap();
        assert!(!st.desktop_protocol_allowed(1000));
        let _ = fs::remove_file(dir.join(LOGOUT_REQUEST_FILE));
        // Session lock refuses.
        st.session_locked = true;
        assert!(!st.desktop_protocol_allowed(1000));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn render_frame_composites_windows_and_cached_glass_overlay() {
        let dir = test_temp_dir("render");
        let mut st = mk_state(&dir);
        st.reduced_motion = true;
        st.add_window(
            SceneLayer::Toplevels,
            "org.example.alpha".to_owned(),
            "Alpha".to_owned(),
            Rect {
                x: 100,
                y: 80,
                width: 400,
                height: 300,
            },
            100,
        );
        st.overlay_blur_rects.push(OverlayBlurRect {
            x: 140.0,
            y: 120.0,
            w: 180.0,
            h: 60.0,
            r: 18.0,
            opacity: 0.9,
        });
        let mut cache = BlurCache::new(16);
        let f1 = st.render_frame(&mut cache);
        let f2 = st.render_frame(&mut cache);
        assert_eq!(f1.len(), 1280 * 800);
        assert_eq!(f1, f2);
        assert_eq!(cache.cache_misses, 1);
        assert_eq!(cache.cache_hits, 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn spring_animation_settles_to_idle() {
        let dir = test_temp_dir("spring");
        let mut st = mk_state(&dir);
        let id = st.add_window(
            SceneLayer::Toplevels,
            "org.example.beta".to_owned(),
            "Beta".to_owned(),
            Rect {
                x: 40,
                y: 40,
                width: 400,
                height: 300,
            },
            42,
        );
        assert!(st.move_resize_window(
            id.get(),
            Rect {
                x: 200,
                y: 120,
                width: 640,
                height: 480,
            },
        ));
        let mut still_running = true;
        for _ in 0..240 {
            still_running = st.step_animations(1.0 / 60.0);
            if !still_running {
                break;
            }
        }
        assert!(!still_running);
        assert!(!st.step_animations(1.0 / 60.0));
        let w = st.find_window(id.get()).unwrap();
        assert_eq!(w.animated_rect().x, 200);
        assert_eq!(w.animated_rect().width, 640);
        let _ = fs::remove_dir_all(&dir);
    }
}
