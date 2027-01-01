//! Compositor scene state, spring motion, IPC state files (`blur-rects.tsv`,
//! `window-cmd`, `windows.tsv`, lock markers), and software frame renderer.
//!
//! Strictly uses `finn_comp_core::SceneLayer` for rendering and input order.
//! Contains ZERO application IDs.

use crate::blur_cache::{BackdropKey, BlurCache};
use finn_comp_core::{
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

// Keep ordered add/subtract operations in surface coordinates. Rasterizing
// one scanline at a time bounds scratch memory by the visible output width.
pub type Region = Vec<(bool, Rect)>;

fn region_row(region: &Region, y: i64, left: i64, scale: u32, mask: &mut [bool]) {
    mask.fill(false);
    let scale = i64::from(scale);
    let len = mask.len() as i64;
    let clip = |x: i64| (x * scale - left).clamp(0, len) as usize;
    let y = y / scale;
    for &(add, r) in region {
        let dy = y - i64::from(r.y);
        if (0..i64::from(r.height)).contains(&dy) {
            let x = i64::from(r.x);
            let start = clip(x);
            let end = clip(x + i64::from(r.width));
            mask[start..end].fill(add);
        }
    }
}

fn mask_to_spans(mask: &[bool], spans: &mut Vec<(usize, usize)>) {
    spans.clear();
    let mut i = 0;
    let len = mask.len();
    while i < len {
        while i < len && !mask[i] {
            i += 1;
        }
        let start = i;
        while i < len && mask[i] {
            i += 1;
        }
        if start < i {
            spans.push((start, i));
        }
    }
}

/// Computes blurred X spans for one scanline, avoiding full-row bool rasterization
/// whenever zero or one region rectangle intersects the logical row (the common case
/// for rounded-corner client windows).
fn region_row_spans(
    region: &Region,
    y: i64,
    left: i64,
    scale: u32,
    vw: usize,
    mask: &mut [bool],
    spans: &mut Vec<(usize, usize)>,
) {
    let scale_i = i64::from(scale);
    let ly = y / scale_i;
    let mut single: Option<(bool, usize, usize)> = None;
    let mut multiple = false;
    let len = vw as i64;
    let clip = |x: i64| (x * scale_i - left).clamp(0, len) as usize;
    for &(add, r) in region {
        let dy = ly - i64::from(r.y);
        if (0..i64::from(r.height)).contains(&dy) {
            if single.is_some() {
                multiple = true;
                break;
            }
            let x = i64::from(r.x);
            single = Some((add, clip(x), clip(x + i64::from(r.width))));
        }
    }
    if !multiple {
        spans.clear();
        if let Some((true, start, end)) = single {
            if start < end {
                spans.push((start, end));
            }
        }
        return;
    }
    region_row(region, y, left, scale, mask);
    mask_to_spans(mask, spans);
}

fn composite_unblurred_1to1(dst: &mut [u32], src: &[u32], opacity: u32) {
    if opacity == 255 {
        let mut d_chunks = dst.chunks_exact_mut(8);
        let mut s_chunks = src.chunks_exact(8);
        for (d, s) in (&mut d_chunks).zip(&mut s_chunks) {
            if (s[0] & s[1] & s[2] & s[3] & s[4] & s[5] & s[6] & s[7]) >= 0xff00_0000 {
                d.copy_from_slice(s);
            } else {
                for j in 0..8 {
                    d[j] = crate::shm::blend_opaque(s[j], d[j]);
                }
            }
        }
        for (d, &s) in d_chunks
            .into_remainder()
            .iter_mut()
            .zip(s_chunks.remainder().iter())
        {
            *d = crate::shm::blend_opaque(s, *d);
        }
    } else {
        for (d, &s) in dst.iter_mut().zip(src.iter()) {
            *d = crate::shm::blend(s, *d, opacity);
        }
    }
}

fn composite_unblurred_scaled(dst: &mut [u32], src_row: &[u32], sx_lut: &[u32], opacity: u32) {
    if opacity == 255 {
        for (d, &sx) in dst.iter_mut().zip(sx_lut.iter()) {
            *d = crate::shm::blend_opaque(src_row[sx as usize], *d);
        }
    } else {
        for (d, &sx) in dst.iter_mut().zip(sx_lut.iter()) {
            *d = crate::shm::blend(src_row[sx as usize], *d, opacity);
        }
    }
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
    pub frame: Option<crate::shm::Frame>,
    pub blur: Region,
    pub input_region: Option<Region>,
    keyboard_on_demand: bool,
}

impl ManagedWindow {
    pub fn accepts_overlay_keys(&self) -> bool {
        self.layer == SceneLayer::LayerOverlay && self.keyboard_on_demand
    }

    pub fn effective_layer(&self) -> SceneLayer {
        if self.fullscreen && self.layer == SceneLayer::Toplevels {
            SceneLayer::Fullscreen
        } else {
            self.layer
        }
    }

    pub fn animated_rect(&self) -> Rect {
        // Rendering and hit testing must agree during the scale spring.
        let axis = |origin: f64, length: f64| {
            let size = (length * self.motion.scale.value).round().max(1.0);
            ((origin + (length - size) * 0.5).round() as i32, size as u32)
        };
        let (x, width) = axis(self.motion.x.value, self.motion.width.value);
        let (y, height) = axis(self.motion.y.value, self.motion.height.value);
        Rect { x, y, width, height }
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
    pub keymap: std::sync::OnceLock<Option<Vec<u8>>>,
    pub keyboard_layout: String,
    pub keyboard_variant: String,
    pub windows: Vec<ManagedWindow>,
    // At most one detached buffer, never a focus or input candidate.
    departing: Option<ManagedWindow>,
    pub pending_close: Option<u64>,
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
            keymap: Default::default(),
            keyboard_layout: "us".to_owned(),
            keyboard_variant: String::new(),
            windows: Vec::new(),
            departing: None,
            pending_close: None,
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
            // Layer surfaces animate their own content. Scaling the surface
            // here would move its controls away from the published mask.
            self.reduced_motion || layer != SceneLayer::Toplevels,
        );
        let desktop = if layer == SceneLayer::Toplevels {
            Some(self.current_desktop)
        } else {
            None
        };
        let mapped = rect.width > 0 && rect.height > 0;
        if mapped && layer == SceneLayer::Toplevels {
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
            mapped,
            minimized: false,
            maximized: false,
            fullscreen: false,
            focused: mapped && layer == SceneLayer::Toplevels,
            owner_pid,
            target_rect: rect,
            motion,
            frame: None,
            blur: Vec::new(),
            input_region: None,
            keyboard_on_demand: false,
        });
        self.bump_backdrop();
        id
    }

    pub fn commit_buffer(&mut self, id: u64, image: Option<crate::shm::Frame>, scale: u32) {
        let (ow, oh) = (self.output_width, self.output_height);
        let reduced = self.reduced_motion;
        let output_scale = self.output_scale;
        let Some(win) = self.find_window_mut(id) else { return };
        let first = win.frame.is_none();
        if let Some(frame) = &image {
            if win.layer == SceneLayer::Toplevels && !win.fullscreen && !win.maximized {
                // Use the client's chosen size until an explicit WM resize.
                // Keep oversized content at its native scale and clip at the output.
                let dimension = |px: usize| (px as u32 / scale).saturating_mul(output_scale);
                let width = dimension(frame.width);
                let height = dimension(frame.height);
                let mut rect = win.target_rect;
                if first {
                    rect.x = (ow.saturating_sub(width) / 2) as i32;
                    rect.y = (oh.saturating_sub(height) / 2) as i32;
                }
                rect.width = width;
                rect.height = height;
                if first {
                    win.motion.begin_open(rect.x as f64, rect.y as f64, width as f64, height as f64, reduced);
                } else if win.target_rect != rect {
                    win.motion.set_target_rect(rect.x as f64, rect.y as f64, width as f64, height as f64, true);
                }
                win.target_rect = rect;
            }
        }
        let was_focused = win.focused;
        // A clock tick or a panel fade changes the overlay, not the pixels
        // sampled underneath it. Other overlay surfaces may sample this one.
        let overlay = win.layer == SceneLayer::LayerOverlay;
        let activate = first && image.is_some() && win.layer == SceneLayer::Toplevels;
        win.mapped = image.is_some();
        win.frame = image;
        if !win.mapped {
            win.focused = false;
            if was_focused {
                self.restore_focus();
            }
        } else if activate {
            self.focus_window(id);
        }
        if !overlay || self.windows.iter().any(|w| {
            w.layer == SceneLayer::LayerOverlay && w.id.get() != id && w.mapped
        }) {
            self.bump_backdrop();
        }
    }

    fn restore_focus(&mut self) {
        if let Some(w) = self.windows.iter_mut().rev().find(|w| {
            w.mapped && !w.minimized && w.desktop == Some(self.current_desktop)
        }) {
            w.focused = true;
        }
    }

    pub fn find_window(&self, id: u64) -> Option<&ManagedWindow> {
        self.windows.iter().find(|w| w.id.get() == id)
    }

    pub fn find_window_mut(&mut self, id: u64) -> Option<&mut ManagedWindow> {
        self.windows.iter_mut().find(|w| w.id.get() == id)
    }

    pub fn set_overlay_keyboard(&mut self, id: u64, enabled: bool) {
        let Some(win) = self.find_window_mut(id) else { return };
        if win.layer != SceneLayer::LayerOverlay {
            return;
        }
        win.keyboard_on_demand = enabled;
        if !enabled && win.focused {
            win.focused = false;
            self.restore_focus();
        }
    }

    pub fn focus_window(&mut self, id: u64) -> bool {
        if self.session_locked {
            return false;
        }
        let Some(pos) = self.windows.iter().position(|w| w.id.get() == id) else {
            return false;
        };
        if !self.windows[pos].mapped || self.windows[pos].layer != SceneLayer::Toplevels {
            return false;
        }
        if let Some(d) = self.windows[pos].desktop {
            if d != self.current_desktop {
                self.switch_desktop(d);
            }
        }
        for w in &mut self.windows {
            w.focused = false;
        }
        // Preserve the actual focus history when another window takes focus.
        self.windows[pos..].rotate_left(1);
        let target = self.windows.last_mut().unwrap();
        if target.minimized {
            target.motion.y.set_target(target.target_rect.y as f64);
        }
        target.minimized = false;
        target.focused = true;
        target.motion.opacity.set_target(1.0);
        target.motion.scale.set_target(1.0);
        if self.reduced_motion {
            target.motion.step(0.0, true);
        }
        self.bump_backdrop();
        true
    }

    /// Only a pointer click inside a mapped, opt-in overlay grants it keys.
    /// It must not reorder the application's focus history.
    pub fn focus_clicked(&mut self, id: u64) -> bool {
        if self.session_locked {
            return false;
        }
        if self.find_window(id).is_some_and(|w| {
            w.accepts_overlay_keys() && w.mapped && !w.minimized
        }) {
            for win in &mut self.windows {
                win.focused = win.id.get() == id;
            }
            self.bump_backdrop();
            return true;
        }
        self.focus_window(id)
    }

    pub fn minimize_window(&mut self, id: u64) -> bool {
        let reduced = self.reduced_motion;
        let bottom = self.output_height.saturating_sub(36 * self.output_scale) as f64;
        let Some(w) = self.find_window_mut(id) else {
            return false;
        };
        if w.layer != SceneLayer::Toplevels || !w.mapped || w.minimized {
            return false;
        }
        let was_focused = w.focused;
        w.minimized = true;
        w.focused = false;
        w.motion.minimize(bottom, reduced);
        if was_focused { self.restore_focus(); }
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
        let Some(index) = self.windows.iter().position(|w| w.id.get() == id) else {
            return false;
        };
        let mut win = self.windows.remove(index);
        if win.focused {
            self.restore_focus();
            if !self.reduced_motion && !self.session_locked && win.mapped
                && win.layer == SceneLayer::Toplevels && win.frame.is_some()
            {
                win.motion.begin_close(false);
                self.departing = Some(win);
            }
        }
        self.bump_backdrop();
        true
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
        if self.session_locked {
            return;
        }
        let clamped = index.min(self.desktop_count.saturating_sub(1));
        if clamped == self.current_desktop {
            return;
        }
        self.current_desktop = clamped;
        for win in &mut self.windows {
            win.focused = false;
        }
        self.restore_focus();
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

    fn presented_rect(&self, win: &ManagedWindow) -> Rect {
        let mut rect = if win.fullscreen {
            Rect { x: 0, y: 0, width: self.output_width, height: self.output_height }
        } else {
            win.animated_rect()
        };
        if let Some(desktop) = win.desktop {
            let dx = desktop as f64 * self.output_width as f64 + self.workspace_slide.value;
            rect.x = rect.x.saturating_add(dx.round() as i32);
        }
        rect
    }

    /// Hit-tests pointer coordinates using the single `finn-comp-core` 8-layer stack.
    pub fn hit_test_at(&self, x: f64, y: f64) -> Option<(NonZeroU64, Target)> {
        let stack: Vec<Surface<'_>> = self
            .windows
            .iter()
            .map(|w| {
                let frame = self.presented_rect(w);
                let accepts = w.input_region.as_ref().is_none_or(|ops| {
                    let local = |v: f64, start: i32, span: u32, size: u32| {
                        (v - start as f64) * size as f64 / span.max(1) as f64 / self.output_scale as f64
                    };
                    let lx = local(x, frame.x, frame.width, w.target_rect.width);
                    let ly = local(y, frame.y, frame.height, w.target_rect.height);
                    ops.iter().rev().find_map(|&(add, r)| {
                        let dx = lx - r.x as f64;
                        let dy = ly - r.y as f64;
                        (dx >= 0. && dx < r.width as f64 && dy >= 0. && dy < r.height as f64).then_some(add)
                    }).unwrap_or(false)
                });
                Surface {
                    id: w.id,
                    layer: w.effective_layer(),
                    frame,
                    content: Rect {
                        x: 0, y: 0,
                        width: w.target_rect.width / self.output_scale,
                        height: w.target_rect.height / self.output_scale,
                    },
                    title_height: 0,
                    input_region: None,
                    desktop: w.desktop,
                    mapped: w.mapped && accepts,
                    minimized: w.minimized,
                    focused: w.focused,
                }
            })
            .collect();
        hit_test(&stack, self.current_desktop, self.session_locked, x, y)
    }

    /// Steps all active spring animations. Returns `true` if another frame is needed.
    pub fn step_animations(&mut self, dt_secs: f64) -> bool {
        let previous_slide = self.workspace_slide.value;
        let mut active = if self.reduced_motion {
            self.workspace_slide.snap(self.workspace_slide.target);
            false
        } else {
            self.workspace_slide.step(dt_secs, 0.25, 0.5)
        };
        let mut changed = self.workspace_slide.value != previous_slide;
        if let Some(win) = &mut self.departing {
            win.motion.step(dt_secs, self.reduced_motion);
            changed = true;
            if self.session_locked || win.motion.opacity.value <= 0.01 {
                self.departing = None;
            } else {
                active = true;
            }
        }
        for w in &mut self.windows {
            let previous = w.motion;
            active |= w.motion.step(dt_secs, self.reduced_motion);
            changed |= previous != w.motion;
        }
        if changed {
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
        if self.session_locked {
            return false;
        }
        let line = content.lines().next().unwrap_or("").trim();
        let mut parts = line.split_whitespace();
        let (Some(verb), Some(arg_s)) = (parts.next(), parts.next()) else {
            return false;
        };
        let Ok(arg) = arg_s.parse::<u64>() else {
            return false;
        };
        if verb == "workspace" && arg < self.desktop_count as u64 {
            self.switch_desktop(arg as u32);
            return true;
        }
        if arg == 0 {
            return false;
        }
        let changed = match verb {
            "focus" => self.focus_window(arg),
            "minimize" => self.minimize_window(arg),
            "toggle" => self.toggle_window(arg),
            "close" if self.find_window(arg).is_some_and(|w| {
                w.mapped && w.layer == SceneLayer::Toplevels
            }) => {
                self.pending_close = Some(arg);
                true
            }
            "yield-focus" => {
                if self.session_locked {
                    false
                } else {
                    let focused_owner = self
                        .windows
                        .iter()
                        .find(|w| w.focused && (w.fullscreen || w.layer == SceneLayer::LayerOverlay)
                            && w.owner_pid as u64 == arg)
                        .map(|w| w.id.get());
                    if let Some(id) = focused_owner {
                        if let Some(w) = self.find_window_mut(id) {
                            w.focused = false;
                            if w.layer == SceneLayer::LayerOverlay {
                                self.restore_focus();
                            }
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
        let lock = self.state_dir.join(SESSION_LOCK_FILE);
        if lock.exists() {
            let _ = fs::remove_file(&unlock);
            let _ = fs::remove_file(&lock);
            let changed = !self.session_locked;
            self.session_locked = true;
            self.departing = None;
            return changed;
        }
        if unlock.exists() {
            let _ = fs::remove_file(&unlock);
            if self.session_locked {
                self.session_locked = false;
                return true;
            }
            return false;
        }
        false
    }

    /// Atomically writes `<state_dir>/windows.tsv` matching `src/comp/server.cpp`.
    pub fn write_windows_tsv(&mut self) -> io::Result<()> {
        let mut buf = Vec::new();
        writeln!(buf, "#OUT\t{}\t{}", self.output_width, self.output_height)?;
        for w in &self.windows {
            if !w.mapped || w.fullscreen || w.layer != SceneLayer::Toplevels {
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
        if self.session_locked {
            return vec![0xff000000; w * h];
        }
        blur_cache.ensure_output(self.output_width, self.output_height, self.dark_theme, self.output_scale);
        let mut frame = blur_cache.desktop().to_vec();

        let mut ordered: Vec<(usize, &ManagedWindow)> = self
            .windows
            .iter()
            .chain(self.departing.iter())
            .enumerate()
            .filter(|(_, win)| {
                win.mapped
                    && win.motion.opacity.value > 0.01
                    && win.desktop.is_none_or(|d| {
                        (d as f64 * w as f64 + self.workspace_slide.value).abs() < w as f64
                    })
            })
            .collect();
        ordered.sort_by_key(|(i, win)| win.effective_layer().priority(win.focused, *i));

        let mut overlay_pending = !self.overlay_blur_rects.is_empty();
        let mut background_only = true;
        let mut mask = Vec::new();
        let mut spans = Vec::new();
        let mut x_lut = Vec::new();
        let mut sx_lut = Vec::new();
        for (_, win) in ordered {
            // Layer-shell surfaces supply their own
            // glass tint. Blur the scene below the shell, never its controls.
            if overlay_pending && win.effective_layer() >= SceneLayer::LayerOverlay {
                self.paint_overlay_glass(&mut frame, blur_cache, background_only);
                overlay_pending = false;
            }
            let r = self.presented_rect(win);
            let Some(image) = &win.frame else { continue };
            let opacity = (win.motion.opacity.value.clamp(0.0, 1.0) * 255.0).round() as u32;
            let x0 = r.x.max(0) as usize;
            let y0 = r.y.max(0) as usize;
            let x1 = r.x.saturating_add(r.width as i32).clamp(0, w as i32) as usize;
            let y1 = r.y.saturating_add(r.height as i32).clamp(0, h as i32) as usize;
            if x0 >= x1 || y0 >= y1 { continue; }
            let vw = x1 - x0;
            let vh = y1 - y0;
            let blur = if win.blur.is_empty() {
                None
            } else {
                mask.resize(vw, false);
                let key = BackdropKey {
                    version: self.backdrop_version, exclude_id: win.id.get(),
                    x: x0 as i32, y: y0 as i32, w: vw as u32, h: vh as u32,
                    dark: self.dark_theme, dim_alpha: 0,
                };
                Some(blur_cache.sample_region(key, &frame, w, h, background_only))
            };
            background_only = false;

            let one_to_one = image.width == r.width as usize && image.height == r.height as usize;
            let sx0 = (x0 as i64 - r.x as i64) as usize;
            if !one_to_one {
                sx_lut.clear();
                sx_lut.reserve(vw);
                let r_w = r.width as usize;
                for px in x0..x1 {
                    sx_lut.push(((px as i64 - r.x as i64) as usize * image.width / r_w) as u32);
                }
            }

            let Some(blur) = blur else {
                for py in y0..y1 {
                    let dst_row = &mut frame[py * w + x0..py * w + x1];
                    let sy = if one_to_one {
                        (py as i64 - r.y as i64) as usize
                    } else {
                        (py as i64 - r.y as i64) as usize * image.height / r.height as usize
                    };
                    let src_row = &image.pixels[sy * image.width..(sy + 1) * image.width];
                    if one_to_one {
                        composite_unblurred_1to1(dst_row, &src_row[sx0..sx0 + vw], opacity);
                    } else {
                        composite_unblurred_scaled(dst_row, src_row, &sx_lut, opacity);
                    }
                }
                continue;
            };

            let use_4x = one_to_one && blur.is_4x_exact(vw);
            if !use_4x {
                blur.build_x_lut(vw, &mut x_lut);
            }
            let mut prev_logical_y = None;
            let scale = i64::from(self.output_scale);
            for py in y0..y1 {
                let dy = py as i64 - r.y as i64;
                let logical_y = dy / scale;
                if prev_logical_y != Some(logical_y) {
                    region_row_spans(
                        &win.blur,
                        dy,
                        x0 as i64 - r.x as i64,
                        self.output_scale,
                        vw,
                        &mut mask,
                        &mut spans,
                    );
                    prev_logical_y = Some(logical_y);
                }
                let dst_row = &mut frame[py * w + x0..py * w + x1];
                let sy = if one_to_one {
                    dy as usize
                } else {
                    dy as usize * image.height / r.height as usize
                };
                let src_row = &image.pixels[sy * image.width..(sy + 1) * image.width];
                if spans.is_empty() {
                    if one_to_one {
                        composite_unblurred_1to1(dst_row, &src_row[sx0..sx0 + vw], opacity);
                    } else {
                        composite_unblurred_scaled(dst_row, src_row, &sx_lut, opacity);
                    }
                    continue;
                }
                let (row0, row1, ty) = blur.row_params(py - y0, vh);
                let mut cursor = 0usize;
                for &(s0, s1) in &spans {
                    if cursor < s0 {
                        if one_to_one {
                            composite_unblurred_1to1(
                                &mut dst_row[cursor..s0],
                                &src_row[sx0 + cursor..sx0 + s0],
                                opacity,
                            );
                        } else {
                            composite_unblurred_scaled(
                                &mut dst_row[cursor..s0],
                                src_row,
                                &sx_lut[cursor..s0],
                                opacity,
                            );
                        }
                    }
                    if use_4x {
                        blur.composite_span_1to1_4x(
                            &mut dst_row[s0..s1],
                            &src_row[sx0 + s0..sx0 + s1],
                            s0,
                            row0,
                            row1,
                            ty,
                            opacity,
                        );
                    } else if one_to_one {
                        crate::blur_cache::CachedBackdrop::composite_span_1to1_lut(
                            &mut dst_row[s0..s1],
                            &src_row[sx0 + s0..sx0 + s1],
                            &x_lut[s0..s1],
                            row0,
                            row1,
                            ty,
                            opacity,
                        );
                    } else {
                        crate::blur_cache::CachedBackdrop::composite_span_scaled_lut(
                            &mut dst_row[s0..s1],
                            src_row,
                            &sx_lut[s0..s1],
                            &x_lut[s0..s1],
                            row0,
                            row1,
                            ty,
                            opacity,
                        );
                    }
                    cursor = s1;
                }
                if cursor < vw {
                    if one_to_one {
                        composite_unblurred_1to1(
                            &mut dst_row[cursor..vw],
                            &src_row[sx0 + cursor..sx0 + vw],
                            opacity,
                        );
                    } else {
                        composite_unblurred_scaled(
                            &mut dst_row[cursor..vw],
                            src_row,
                            &sx_lut[cursor..vw],
                            opacity,
                        );
                    }
                }
            }
        }

        if overlay_pending {
            self.paint_overlay_glass(&mut frame, blur_cache, background_only);
        }
        frame
    }

    fn paint_overlay_glass(&self, frame: &mut [u32], blur_cache: &mut BlurCache, wallpaper_only: bool) {
            let (w,h) = (self.output_width as usize, self.output_height as usize);
            let scale = f64::from(self.output_scale);
            // Only overlapping live surfaces need the original scene preserved
            // across draws. A single panel can sample before modifying the frame.
            let scene_snapshot = (!wallpaper_only && self.overlay_blur_rects.len() > 1)
                .then(|| frame.to_vec());
            for ov in &self.overlay_blur_rects {
                if ov.w <= 0.0 || ov.h <= 0.0 || ov.opacity <= 0.01 {
                    continue;
                }
                // The publisher uses GTK logical coordinates. Clip before
                // allocating the sampled region, including stale resize data.
                let x = (ov.x * scale).round().clamp(0., w as f64);
                let y = (ov.y * scale).round().clamp(0., h as f64);
                let right = ((ov.x + ov.w) * scale).round().min(w as f64);
                let bottom = ((ov.y + ov.h) * scale).round().min(h as f64);
                if right <= x || bottom <= y { continue; }
                let key = BackdropKey {
                    version: self.backdrop_version,
                    exclude_id: 0,
                    x: x as i32,
                    y: y as i32,
                    w: (right-x) as u32,
                    h: (bottom-y) as u32,
                    dark: self.dark_theme,
                    dim_alpha: 0,
                };
                let scene = scene_snapshot.as_deref().unwrap_or(frame);
                let blur = if ov.r == 0. && key.w == self.output_width && key.h == self.output_height {
                    blur_cache.fullscreen_glass(scene, (!wallpaper_only).then_some(self.backdrop_version))
                } else {
                    blur_cache.sample_region(key, scene, w, h, wallpaper_only)
                };
                BlurCache::composite_glass_rect(
                    frame,
                    w,
                    h,
                    key.x,
                    key.y,
                    key.w,
                    key.h,
                    (ov.r * scale) as f32,
                    0,
                    ov.opacity as f32,
                    blur,
                );
            }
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
    fn overlay_blur_scales_before_the_shell_and_never_blurs_its_foreground() {
        let dir = test_temp_dir("overlay-scale");
        let mut state = mk_state(&dir);
        state.output_scale = 2;
        state.reduced_motion = true;
        let rect = Rect { x: 0, y: 0, width: 1280, height: 800 };
        let mut layer = |kind, pixels| {
            let id = state.add_window(kind, String::new(), String::new(), rect, 100);
            state.commit_buffer(id.get(), Some(crate::shm::Frame {
                width: 1280, height: 800, pixels: std::sync::Arc::new(pixels),
            }), 2);
        };
        let mut scene = vec![0xff000000; 1280*800];
        scene[120*1280+120] = 0xffffffff;
        scene[60*1280+60] = 0xffffffff;
        layer(SceneLayer::Toplevels, scene);
        let mut overlay = vec![0; 1280*800];
        overlay[119*1280+120] = 0xffff0000;
        layer(SceneLayer::LayerOverlay, overlay);
        state.overlay_blur_rects.push(OverlayBlurRect {
            x: 50., y: 50., w: 40., h: 40., r: 0., opacity: 1.,
        });
        let frame = state.render_frame(&mut BlurCache::new(4));
        assert_eq!(frame[60*1280+60], 0xffffffff);
        assert_eq!(frame[119*1280+120], 0xffff0000);
        assert!(frame[120*1280+120] & 255 < 32);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn clipped_blur_region_preserves_subtraction_order_at_double_scale() {
        let rect = |x, width| Rect { x, y: 1, width, height: 1 };
        let region = vec![(true, rect(-2, 8)), (false, rect(1, 2)), (true, rect(2, 1))];
        let mut row = [false; 6];
        region_row(&region, 2, 1, 2, &mut row);
        assert_eq!(row, [true, false, false, true, true, true]);
        region_row(&region, 4, 1, 2, &mut row);
        assert_eq!(row, [false; 6]);
    }

    #[test]
    fn commit_centres_client_pixels_once_and_preserves_resize_origin() {
        let dir = test_temp_dir("commit");
        let mut st = mk_state(&dir);
        st.output_height = 832;
        st.reduced_motion = true;
        let rect = Rect { x: 0, y: 0, width: 1, height: 1 };
        let id = st.add_window(SceneLayer::Toplevels, "".into(), "".into(), rect, 100).get();
        let image = |width, height| Some(crate::shm::Frame {
            width, height, pixels: vec![0xffabc123; width * height].into(),
        });
        st.commit_buffer(id, image(1600, 1000), 2);
        let expected = Rect { x: 240, y: 166, width: 800, height: 500 };
        let local = Target::Client { x: 20., y: 24. };
        assert_eq!(st.hit_test_at(260., 190.).unwrap().1, local);
        st.find_window_mut(id).unwrap().input_region = Some(vec![(true, expected)]);
        assert!(st.hit_test_at(260., 190.).is_none());
        st.find_window_mut(id).unwrap().input_region = None;
        assert_eq!(st.find_window(id).unwrap().animated_rect(), expected);
        st.commit_buffer(id, image(380, 540), 1);
        assert_eq!(st.find_window(id).unwrap().target_rect, Rect { width: 380, height: 540, ..expected });
        st.commit_buffer(id, None, 1);
        assert!(st.hit_test_at(260., 190.).is_none());
        st.output_scale = 2;
        st.commit_buffer(id, image(760, 1080), 2);
        assert_eq!(st.find_window(id).unwrap().animated_rect(), Rect { x: 260, y: 0, width: 760, height: 1080 });
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn focus_returns_to_last_visible_client_on_each_desktop() {
        let dir = test_temp_dir("focus-order");
        let mut st = mk_state(&dir);
        st.reduced_motion = true;
        let rect = Rect { x: 0, y: 0, width: 100, height: 100 };
        let add = |s: &mut CompositorState, layer| {
            s.add_window(layer, String::new(), String::new(), rect, 100).get()
        };
        let active = |s: &CompositorState| {
            s.windows.iter().filter(|w| w.focused).map(|w| w.id.get()).collect::<Vec<_>>()
        };
        let a = add(&mut st, SceneLayer::Toplevels);
        let b = add(&mut st, SceneLayer::Toplevels);
        let c = add(&mut st, SceneLayer::Toplevels);
        assert!(st.focus_window(a));
        assert!(st.focus_window(b));
        assert!(st.minimize_window(b));
        assert_eq!(active(&st), [a]);
        assert_eq!(st.hit_test_at(50., 50.).unwrap().0.get(), a);
        st.switch_desktop(1);
        assert!(active(&st).is_empty());
        let d = add(&mut st, SceneLayer::Toplevels);
        st.switch_desktop(0);
        assert_eq!(active(&st), [a]);
        st.close_window(a);
        assert_eq!(active(&st), [c]);
        st.switch_desktop(1);
        assert_eq!(active(&st), [d]);
        st.reduced_motion = false;
        let panel = add(&mut st, SceneLayer::LayerOverlay);
        assert_eq!(st.find_window(panel).unwrap().animated_rect(), rect);
        assert_eq!(st.find_window(panel).unwrap().motion.opacity.value, 1.);
        st.write_windows_tsv().unwrap();
        let rows = fs::read_to_string(dir.join(WINDOWS_TSV_FILE)).unwrap();
        assert!(!rows.lines().any(|row| row.starts_with(&format!("{panel}\t"))));
        assert!(!st.focus_window(panel));
        assert_eq!(st.hit_test_at(50., 50.).unwrap().0.get(), panel);
        assert!(!st.focus_clicked(panel));
        st.set_overlay_keyboard(panel, true);
        assert!(st.focus_clicked(panel));
        assert_eq!(active(&st), [panel]);
        st.set_overlay_keyboard(panel, false);
        assert_eq!(active(&st), [d]);
        assert!(!st.focus_clicked(panel));
        st.set_overlay_keyboard(panel, true);
        assert!(st.focus_clicked(panel));
        fs::write(dir.join(WINDOW_CMD_FILE), "yield-focus 100\n").unwrap();
        assert!(st.poll_window_commands());
        assert_eq!(active(&st), [d]);
        st.session_locked = true;
        assert!(!st.focus_clicked(panel));
        st.session_locked = false;
        st.find_window_mut(panel).unwrap().input_region = Some(Vec::new());
        assert_eq!(st.hit_test_at(50., 50.).unwrap().0.get(), d);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn workspace_tracks_pixels_input_and_pinned_layers() {
        let dir = test_temp_dir("slide");
        let mut st = mk_state(&dir);
        st.reduced_motion = true;
        let rect = Rect { x: 0, y: 0, width: 1280, height: 800 };
        let add = |st: &mut CompositorState, color| {
            let id = st.add_window(SceneLayer::Toplevels, String::new(), String::new(), rect, 100);
            st.commit_buffer(id.get(), Some(crate::shm::Frame {
                width: 1280, height: 800, pixels: std::sync::Arc::new(vec![color; 1280*800]),
            }), 1);
            id
        };
        add(&mut st, 0xffff0000);
        st.switch_desktop(1);
        let second = add(&mut st, 0xff00ff00);
        let panel = st.add_window(SceneLayer::LayerOverlay, String::new(), String::new(),
            Rect { x: 0, y: 0, width: 40, height: 12 }, 101);
        st.switch_desktop(0);
        st.reduced_motion = false;
        fs::write(dir.join(WINDOW_CMD_FILE), "workspace 1").unwrap();
        assert!(st.poll_window_commands());
        assert!(st.step_animations(0.05));
        let frame = st.render_frame(&mut BlurCache::new(4));
        assert_eq!(frame[10], 0xffff0000);
        assert_eq!(frame[1200], 0xff00ff00);
        assert_eq!(st.hit_test_at(10., 4.).unwrap().0, panel);
        assert!(st.hit_test_at(10., 30.).is_none());
        assert_eq!(st.hit_test_at(1200., 30.).unwrap().0, second);
        st.reduced_motion = true;
        assert!(!st.step_animations(0.01));
        assert_eq!(st.hit_test_at(10., 30.).unwrap().0, second);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn overlay_repaint_reuses_glass_until_the_desktop_changes() {
        let dir = test_temp_dir("glass-motion");
        let mut st = mk_state(&dir);
        st.reduced_motion = true;
        let rect = Rect { x: 0, y: 0, width: 1280, height: 800 };
        let mut layer = |kind| st.add_window(kind, String::new(), String::new(), rect, 100).get();
        let client = layer(SceneLayer::Toplevels);
        let shell = layer(SceneLayer::LayerOverlay);
        let buffer = |color| Some(crate::shm::Frame {
            width: 1280, height: 800, pixels: std::sync::Arc::new(vec![color; 1280*800]),
        });
        st.commit_buffer(client, buffer(0xff00ff00), 1);
        st.commit_buffer(shell, buffer(0), 1);
        st.overlay_blur_rects.push(OverlayBlurRect {
            x: 50., y: 50., w: 40., h: 40., r: 0., opacity: 1.,
        });
        let mut cache = BlurCache::new(4);
        let before = st.render_frame(&mut cache);
        st.commit_buffer(shell, buffer(0), 1);
        assert_eq!(st.render_frame(&mut cache), before);
        assert_eq!(cache.cache_hits, 1);
        st.commit_buffer(client, buffer(0xff0000ff), 1);
        assert_ne!(st.render_frame(&mut cache)[60*1280+60], before[60*1280+60]);
        assert_eq!(cache.cache_misses, 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn minimize_reverses_and_lock_discards_departing_content() {
        let dir = test_temp_dir("depart");
        let mut st = mk_state(&dir);
        st.reduced_motion = true;
        let rect = Rect { x: 0, y: 0, width: 100, height: 80 };
        let id = st.add_window(SceneLayer::Toplevels, String::new(), String::new(), rect, 100).get();
        st.commit_buffer(id, Some(crate::shm::Frame {
            width: 100, height: 80, pixels: std::sync::Arc::new(vec![0xffffffff; 8000]),
        }), 1);
        st.reduced_motion = false;
        assert!(st.minimize_window(id));
        st.step_animations(0.04);
        let win = st.find_window(id).unwrap();
        let y = win.motion.y.value;
        assert!(y > win.target_rect.y as f64);
        assert!(st.focus_window(id));
        assert_eq!(st.find_window(id).unwrap().motion.y.value, y);
        for _ in 0..60 { st.step_animations(0.016); }
        let win = st.find_window(id).unwrap();
        assert_eq!(win.animated_rect(), win.target_rect);
        assert!(st.close_window(id));
        assert!(st.windows.is_empty() && st.departing.is_some());
        assert!(st.hit_test_at(640., 400.).is_none());
        fs::write(dir.join(UNLOCK_FILE), "").unwrap();
        fs::write(dir.join(SESSION_LOCK_FILE), "").unwrap();
        assert!(st.poll_lock_files());
        assert!(st.departing.is_none());
        assert!(st.render_frame(&mut BlurCache::new(4)).iter().all(|p| *p == 0xff000000));
        assert!(!st.poll_lock_files() && st.session_locked);
        fs::remove_dir_all(dir).unwrap();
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
