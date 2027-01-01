//! Event-driven redraws with smooth hover/press transitions and idle suppression.
mod edit;
mod gesture;
mod ime;
mod pan;
mod shortcut;
pub use edit::{EditLabels, EditState};
mod text;
mod toast;
pub use toast::ToastKind;
mod touch;
#[cfg(target_os = "linux")]
use super::wayland::Source;
use super::{glass::Canvas, tokens::*, Area, Frame, Renderer, Theme};
pub use ime::Preedit;
use resvg::tiny_skia::{Paint, Pixmap, Stroke};
#[cfg(not(target_os = "linux"))]
use softbuffer::{Context, Surface};
use std::{
    error::Error,
    rc::Rc,
    time::{Duration, Instant},
};
pub use text::{TextLine, TextSelection};
pub use winit::keyboard::{Key, NamedKey};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{ModifiersState, PhysicalKey},
    window::{CursorIcon, ResizeDirection, Window, WindowId},
};

const FRAME_STEP: Duration = Duration::from_millis(16);
const POLL_INTERVAL: Duration = Duration::from_secs(1);
const MIN_WIDTH: u32 = 360;
const MIN_HEIGHT: u32 = 480;

// A maximized or tiled configure can be smaller than the requested minimum,
// particularly after a live DPI change. Keep the compositor's buffer size
// and surface coordinates. Fit only the client layout into the available area.
fn layout_fit(width: u32, height: u32, scale: f32) -> f32 {
    let available = (width as f32 / MIN_WIDTH as f32).min(height as f32 / MIN_HEIGHT as f32);
    (available / scale).min(1.)
}

fn content_point((x, y): (f32, f32), fit: f32) -> (f32, f32) {
    (x / fit, y / fit)
}

// Double only an unscaled buffer, preserving its logical dimensions.
// Limit this early allocation to the SDK's usual 4096-pixel draw range.
#[cfg(target_os = "linux")]
fn initial_buffer(
    size: winit::dpi::PhysicalSize<u32>,
    scale: f32,
) -> (winit::dpi::PhysicalSize<u32>, f32) {
    if scale == 1. && (1..=2048).contains(&size.width) && (1..=2048).contains(&size.height) {
        (
            winit::dpi::PhysicalSize::new(2 * size.width, 2 * size.height),
            2.,
        )
    } else {
        (size, scale)
    }
}

fn accent_ink(background: u32) -> Pair {
    let luminance = super::contrast::luminance(background);
    // Pick whichever ink gives higher contrast on the user's actual swatch.
    if (luminance + 0.05).powi(2) > 0.05 * 1.05 {
        Pair(WINDOW_INK.0, WINDOW_INK.0)
    } else {
        FILL
    }
}

impl Frame<'_> {
    fn button_ring(&mut self, area: Area, primary: Option<Pair>, opacity: f32) {
        if opacity <= 0.01 {
            return;
        }
        // FinnFocusRing.qml paints a two-pixel outer border. Keep the
        // original hit box. Separate a primary fill from a matching ring
        // with the same contrasting ink as its label.
        let Area(x, y, w, h) = area;
        let ring = self.theme.focus_ring();
        let mut stroke = |outset: f32, width: f32, color: Pair| {
            let outline = Area(x - outset, y - outset, w + 2. * outset, h + 2. * outset);
            let mut paint = Paint::default();
            let mut color = self.theme.color(color);
            color.set_alpha(opacity);
            paint.set_color(color);
            self.pixels.stroke_path(
                &outline.path(R_SM + outset),
                &paint,
                &Stroke {
                    width,
                    ..Stroke::default()
                },
                self.transform(),
                None,
            );
        };
        stroke(1., 2., ring);
        if let Some(ink) = primary {
            stroke(-0.5, 1., ink);
        }
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

#[derive(Debug, Default, Clone, Copy)]
struct Transition {
    from: f32,
    value: f32,
    target: f32,
    elapsed: f32,
    duration: f32,
}
impl Transition {
    fn is_active(&self) -> bool {
        self.duration > 0.0 && self.elapsed < self.duration
    }
    fn snap(&mut self, value: f32) {
        self.from = value;
        self.value = value;
        self.target = value;
        self.elapsed = 0.0;
        self.duration = 0.0;
    }
    fn retarget(&mut self, target: f32, full_duration: Duration, reduced: bool) {
        if reduced || full_duration.is_zero() {
            self.snap(target);
            return;
        }
        if (self.target - target).abs() <= f32::EPSILON {
            return;
        }
        let delta = (target - self.value).abs();
        if delta <= 1e-4 {
            self.snap(target);
            return;
        }
        self.from = self.value;
        self.target = target;
        self.elapsed = 0.0;
        // Scale duration by remaining travel so interrupted transitions settle proportionally.
        self.duration = (full_duration.as_secs_f32() * delta).max(0.001);
    }
    fn advance(&mut self, dt: f32, reduced: bool) {
        if reduced {
            self.snap(self.target);
            return;
        }
        if !self.is_active() {
            return;
        }
        self.elapsed += dt.max(0.0);
        if self.elapsed >= self.duration {
            self.snap(self.target);
        } else {
            let t = self.elapsed / self.duration;
            self.value = self.from + (self.target - self.from) * ease_out_cubic(t);
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct ControlMotion {
    hover: Transition,
    press: Transition,
    ring: Transition,
}
impl ControlMotion {
    fn is_active(&self) -> bool {
        self.hover.is_active() || self.press.is_active() || self.ring.is_active()
    }
    fn is_idle(&self) -> bool {
        !self.is_active()
            && self.hover.value <= 1e-4
            && self.press.value <= 1e-4
            && self.ring.value <= 1e-4
    }
    fn highlight(&self, dark: bool) -> Option<Pair> {
        if self.hover.value <= 1e-4 && self.press.value <= 1e-4 {
            return None;
        }
        let base = SURFACE_HOVER.scale_alpha(self.hover.value);
        let pair = base.lerp(SURFACE_PRESSED, self.press.value);
        ((pair.channel(dark) >> 24) != 0).then_some(pair)
    }
    fn visible(&self, dark: bool) -> (Option<u32>, f32) {
        // Highlight colors are byte channels, but the stroke takes a
        // float. Rounding early can suppress the final fully opaque frame.
        (
            self.highlight(dark).map(|pair| pair.channel(dark)),
            self.ring.value,
        )
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    #[default]
    None,
    Drag,
    Maximize,
    Minimize,
    Close,
    Control(usize),
}
impl Action {
    fn is_interactive(self) -> bool {
        !matches!(self, Self::None | Self::Drag)
    }
}

/// Physical mode reported for the output showing a client window.
/// Independent of layout scaling, window dimensions and preferred modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputMode {
    pub width: u32,
    pub height: u32,
    pub refresh_millihertz: Option<u32>,
}

impl OutputMode {
    fn reported(width: u32, height: u32, rate: Option<u32>) -> Option<Self> {
        // Wayland sends signed values. Winit presents them as u32 and
        // returns 0×0 when no mode is marked current.
        let valid = 1..=i32::MAX as u32;
        (valid.contains(&width) && valid.contains(&height)).then(|| Self {
            width,
            height,
            refresh_millihertz: rate.filter(|n| valid.contains(n)),
        })
    }

    fn read(win: &Window) -> Option<Self> {
        let monitor = win.current_monitor().or_else(|| {
            // Some compositors advertise outputs without sending surface
            // enter events. There is no primary output on Wayland.
            let mut outputs = win.available_monitors();
            let only = outputs.next()?;
            outputs.next().is_none().then_some(only)
        })?;
        let size = monitor.size();
        Self::reported(size.width, size.height, monitor.refresh_rate_millihertz())
    }
}

#[derive(Default, Clone, Copy, Debug, Eq, PartialEq)]
enum WindowMode {
    #[default]
    Normal,
    Maximized,
    Fullscreen,
}

impl WindowMode {
    fn read(win: &Window) -> Self {
        if win.fullscreen().is_some() {
            Self::Fullscreen
        } else if win.is_maximized() {
            Self::Maximized
        } else {
            Self::Normal
        }
    }

    fn radius(self) -> f32 {
        match self {
            Self::Normal => R_LG,
            Self::Maximized | Self::Fullscreen => 0.,
        }
    }

    fn toggle(win: &Window) {
        match Self::read(win) {
            Self::Normal => win.set_maximized(true),
            Self::Maximized => win.set_maximized(false),
            Self::Fullscreen => win.set_fullscreen(None),
        }
    }
}

#[derive(Default, Debug)]
pub struct Input {
    pub hover: Action,
    pub pressed: Action,
    pub focus: Action,
    pub shortcut: bool,
    pub shift: bool,
    single_press: Vec<PhysicalKey>,
    mode: WindowMode,
    resize_bounds: Option<(f32, f32)>,
    resize: Option<ResizeDirection>,
    output_mode: Option<OutputMode>,
    clipboard_available: bool,
    pending_copy: Option<String>,
    next_toast: toast::Request,
    toast_floor: f32,
    toast_slot: Option<Area>,
    toast_active: bool,
    #[cfg(target_os = "linux")]
    pending_paste: Option<(usize, usize)>,
    #[cfg(target_os = "linux")]
    file_target: Option<Area>,
    #[cfg(target_os = "linux")]
    file_over: bool,
    #[cfg(target_os = "linux")]
    middle: Option<edit::Editor>,
    requested_width: Option<u32>,
    targets: Vec<(Area, Action)>,
    buttons: Vec<Action>,
    sliders: Vec<(usize, Area)>,
    fields: text::Fields,
    touch: touch::Contacts,
    pan_areas: Vec<pan::Region>,
    pan: Option<pan::Pan>,
    grip_cursor: Option<CursorIcon>,
    painted_pointer: Option<(f32, f32)>,
    pointer_areas: Vec<Area>,
    edit_labels: Option<EditLabels>,
    ime: ime::Composition,
    sliding: Option<(usize, f32)>,
    motions: Vec<(Action, ControlMotion)>,
    tracked_hover: Action,
    tracked_pressed: Action,
    tracked_focus: Action,
    inactive: bool,
    dark: bool,
    last_step: Option<Instant>,
}
impl Input {
    /// Set one file drop target in the current frame. Returns true while
    /// the seat has negotiated a copy over this area.
    #[cfg(target_os = "linux")]
    pub fn file_drop_target(&mut self, area: Area) -> bool {
        self.file_target = Some(area);
        self.file_over
    }

    /// Available to clients that opt in with Client::wants_output_mode.
    pub fn output_mode(&self) -> Option<OutputMode> {
        self.output_mode
    }

    // Space can start or finish a Compose sequence. Winit reports
    // the named key even when XKB produces a different character.
    fn space_key(&self, text: Option<&str>, mods: ModifiersState) -> Option<Key> {
        let space = Some(Key::Named(NamedKey::Space));
        if mods.intersects(ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER)
            || !self.fields.contains(self.visible_focus())
        {
            return space;
        }
        match text {
            // Linux XKB consumes the key while composing or cancelling.
            // A regular press, including Shift+Space, supplies " ".
            #[cfg(target_os = "linux")]
            None => None,
            Some(s) if !s.is_empty() && s != " " && !s.chars().any(char::is_control) => {
                Some(Key::Character(s.into()))
            }
            _ => space,
        }
    }

    // A compositor may repeat the key after the first activation has
    // changed pages or replaced a switch with its opposite action.
    fn accepts_repeat(&self, key: &Key) -> bool {
        match key {
            Key::Named(
                NamedKey::Enter
                | NamedKey::Escape
                | NamedKey::F5
                | NamedKey::BrowserBack
                | NamedKey::BrowserForward,
            ) => false,
            Key::Named(NamedKey::Space) => !self.shortcut && self.fields.contains(self.focus),
            Key::Character(_) => !self.shortcut,
            _ => true,
        }
    }

    // A shortcut can close a menu or lose its modifier while the
    // activation key is still down. Its repeats belong to the original
    // press, even if the focused editor would now accept that key.
    fn ignore_repeat(
        &mut self,
        physical: PhysicalKey,
        state: ElementState,
        repeat: bool,
        once: bool,
    ) -> bool {
        if state.is_pressed() && repeat {
            return once || self.single_press.contains(&physical);
        }
        self.single_press.retain(|&key| key != physical);
        if state.is_pressed() && once {
            self.single_press.push(physical);
        }
        false
    }

    pub fn can_copy(&self) -> bool {
        self.clipboard_available
    }
    /// Queue a selection offer. Only a recipient can confirm a transfer.
    pub fn copy(&mut self, text: &str) {
        if self.can_copy() {
            self.pending_copy = Some(text.to_owned());
        }
    }
    /// Request plain text only in response to the user's paste action.
    /// A later edit, focus loss or a change of selection cancels delivery.
    pub fn request_paste(&mut self, limit: usize) {
        #[cfg(target_os = "linux")]
        if let Action::Control(id) = self.focus {
            self.pending_paste = Some((id, limit));
        }
        #[cfg(not(target_os = "linux"))]
        let _ = limit;
    }
    pub fn request_width(&mut self, width: u32) {
        self.requested_width = Some(width);
    }
    fn begin_pointer_frame(&mut self, (x, y): (f32, f32)) {
        self.painted_pointer = (x >= 0. && y >= 0.).then_some((x, y));
        self.pointer_areas.clear();
    }

    /// Watch a region in window coordinates for this frame. Entering or
    /// leaving it requests a repaint even in the gaps between controls.
    /// This adds no click target and does not change the cursor.
    pub fn pointer_over(&mut self, area: Area) -> bool {
        self.pointer_areas.push(area);
        self.painted_pointer
            .is_some_and(|(x, y)| area.contains(x, y))
    }

    fn pointer_crossed(&self, (x, y): (f32, f32)) -> bool {
        self.pointer_areas.iter().any(|area| {
            let inside = x >= 0. && y >= 0. && area.contains(x, y);
            inside
                != self
                    .painted_pointer
                    .is_some_and(|(a, b)| area.contains(a, b))
        })
    }

    pub fn hit(&self, x: f32, y: f32) -> Action {
        self.targets
            .iter()
            .rev()
            .find(|(a, _)| a.contains(x, y))
            .map_or(Action::None, |t| t.1)
    }
    pub fn register(&mut self, area: Area, action: Action) {
        self.targets.push((area, action))
    }

    /// Paint buttons, switches and sliders in local coordinates. Clip their hit
    /// targets to the same viewport and omit fully hidden ones from Tab.
    /// Text fields track extra geometry and must stay outside.
    pub fn button_viewport(
        &mut self,
        f: &mut Frame,
        area: Area,
        paint: impl FnOnce(&mut Frame, &mut Self),
    ) -> bool {
        let first = self.targets.len();
        let first_slider = self.sliders.len();
        if !f.viewport(area, |layer| paint(layer, self)) {
            return false;
        }
        let Area(left, top, w, h) = area;
        let width = w.min(f.pixels.width() as f32 / f.scale - left);
        let height = h.min(f.pixels.height() as f32 / f.scale - top);
        let mut end = first;
        for index in first..self.targets.len() {
            let (Area(x, y, w, h), action) = self.targets[index];
            let right = (x + w).min(width);
            let bottom = (y + h).min(height);
            let (x, y) = (x.max(0.), y.max(0.));
            if x < right && y < bottom {
                self.targets[end] = (Area(left + x, top + y, right - x, bottom - y), action);
                end += 1;
            }
        }
        self.targets.truncate(end);
        // Only the hit area is cropped. A partially visible track still
        // measures a drag against its full width in window coordinates.
        let mut end = first_slider;
        for index in first_slider..self.sliders.len() {
            let (id, Area(x, y, w, h)) = self.sliders[index];
            if self.targets[first..]
                .iter()
                .any(|(_, action)| *action == Action::Control(id))
            {
                self.sliders[end] = (id, Area(left + x, top + y, w, h));
                end += 1;
            }
        }
        self.sliders.truncate(end);
        true
    }

    fn pointer_target(&self, at: (f32, f32), fit: f32) -> (Action, Option<ResizeDirection>) {
        if self.panning() {
            return (Action::None, None);
        }
        let (x, y) = content_point(at, fit);
        let target = self.hit(x, y);
        // In a compact layout the corner and a visible control can overlap.
        // Keep the control usable, and never intercept an ongoing drag.
        if !target.is_interactive() && self.pressed == Action::None {
            if let Some(edge) = self.resize_bounds.and_then(|s| gesture::resize_at(at, s)) {
                return (Action::None, Some(edge));
            }
        }
        (target, None)
    }

    /// Moving between two edges only changes the cursor, not the frame.
    fn update_pointer(&mut self, win: &Window, at: (f32, f32), fit: f32) -> bool {
        let (hover, resize) = self.pointer_target(at, fit);
        let changed = hover != self.hover;
        let thumb = if resize.is_none() && hover == Action::None {
            self.thumb_cursor(content_point(at, fit))
        } else {
            None
        };
        if changed || resize != self.resize || thumb != self.grip_cursor {
            let icon = if let Some(edge) = resize {
                edge.into()
            } else if let Some(icon) = thumb {
                icon
            } else if self.fields.contains(hover) {
                CursorIcon::Text
            } else if hover.is_interactive() {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            };
            win.set_cursor(icon);
            self.hover = hover;
            self.resize = resize;
            self.grip_cursor = thumb;
        }
        changed
    }

    /// Live fraction during a drag, including its release callback. Keyboard
    /// actions do not inherit the pointer position from a previous drag.
    pub fn slider_fraction(&self, id: usize) -> Option<f32> {
        self.sliding
            .filter(|(target, _)| *target == id)
            .map(|(_, v)| v)
    }
    fn slide(&mut self, x: f32) -> bool {
        let Action::Control(id) = self.pressed else {
            return false;
        };
        let Some((_, a)) = self.sliders.iter().find(|(target, _)| *target == id) else {
            return false;
        };
        if !x.is_finite() || a.2 <= 18. {
            return false;
        }
        let value = ((x - a.0 - 9.) / (a.2 - 18.)).clamp(0., 1.);
        self.sliding.replace((id, value)) != Some((id, value))
    }
    /// Register one keyboard target for the entire track. The caller paints
    /// its label from the returned fraction and persists only on activation.
    pub fn slider(
        &mut self,
        f: &mut Frame,
        area: Area,
        id: usize,
        value: f32,
        enabled: bool,
    ) -> f32 {
        let action = Action::Control(id);
        if enabled {
            self.register(area, action);
            self.sliders.push((id, area));
        }
        let value = self
            .slider_fraction(id)
            .filter(|_| enabled)
            .unwrap_or(value)
            .clamp(0., 1.);
        let x = area.0 + 9.;
        let y = area.1 + area.3 * 0.5;
        let width = (area.2 - 18.).max(0.);
        let active = if enabled {
            f.theme.focus()
        } else {
            WINDOW_HINT
        };
        if enabled && self.focus == action {
            f.rect(area, R_SM, WINDOW_GLAZE, Some(active));
        }
        f.rect(Area(x, y - 2., width, 4.), R_PILL, TRACK, None);
        f.rect(Area(x, y - 2., width * value, 4.), R_PILL, active, None);
        let center = x + width * value;
        if let Some(hover) = self.highlight(action).filter(|_| enabled) {
            f.rect(Area(center - 13., y - 13., 26., 26.), R_PILL, hover, None);
        }
        f.rect(
            Area(center - 9., y - 9., 18., 18.),
            R_PILL,
            KNOB,
            Some(active),
        );
        value
    }
    pub fn highlight(&self, action: Action) -> Option<Pair> {
        if !action.is_interactive() {
            return None;
        }
        // Direct field edits outside the transition loop fall back to immediate highlights.
        if self.tracked_hover != self.hover || self.tracked_pressed != self.pressed {
            return if self.pressed == action && self.press_visible() {
                Some(SURFACE_PRESSED)
            } else if self.hover == action {
                Some(SURFACE_HOVER)
            } else {
                None
            };
        }
        self.motions
            .iter()
            .find(|(a, _)| *a == action)
            .and_then(|(_, motion)| motion.highlight(self.dark))
    }
    pub fn has_active_transitions(&self) -> bool {
        self.motions.iter().any(|(_, m)| m.is_active())
    }
    fn visible_focus(&self) -> Action {
        if self.inactive {
            Action::None
        } else {
            self.focus
        }
    }
    fn ensure_motion(&mut self, action: Action) -> &mut ControlMotion {
        let index = self
            .motions
            .iter()
            .position(|(a, _)| *a == action)
            .unwrap_or_else(|| {
                self.motions.push((action, ControlMotion::default()));
                self.motions.len() - 1
            });
        &mut self.motions[index].1
    }
    fn ring_opacity(&mut self, action: Action) -> f32 {
        let focus = self.visible_focus();
        if focus == self.tracked_focus {
            if let Some((_, motion)) = self.motions.iter().find(|(a, _)| *a == action) {
                if motion.ring.is_active() || motion.ring.value > 0. {
                    return motion.ring.value;
                }
            }
        }
        // A newly restored control or a direct render may have no
        // previous frame. Don't restart its visible ring on the next tick.
        if focus == action {
            self.ensure_motion(action).ring.snap(1.);
            1.
        } else {
            0.
        }
    }
    /// Update hover, press and button focus transitions.
    /// Returns true when any control highlight changes immediately.
    pub fn sync_transitions(&mut self, now: Instant, theme: Theme) -> bool {
        let mut visual_changed = self.step_transitions(now, theme);
        self.dark = theme.dark;
        let active_hover = self.hover.is_interactive().then_some(self.hover);
        let active_press = self.press_visible().then_some(self.pressed);

        let active_focus = self.visible_focus();
        let ring = self.buttons.contains(&active_focus).then_some(active_focus);
        for action in [active_hover, active_press, ring].into_iter().flatten() {
            self.ensure_motion(action);
        }

        for (action, motion) in &mut self.motions {
            let before = motion.visible(theme.dark);
            let hover_target = if active_hover == Some(*action) {
                1.0
            } else {
                0.0
            };
            let hover_dur = if hover_target > 0.5 {
                MOTION_HOVER_IN
            } else {
                MOTION_HOVER_OUT
            };
            motion
                .hover
                .retarget(hover_target, hover_dur, theme.reduced);

            let press_target = if active_press == Some(*action) {
                1.0
            } else {
                0.0
            };
            let press_dur = if press_target > 0.5 {
                MOTION_PRESS_IN
            } else {
                MOTION_PRESS_OUT
            };
            motion
                .press
                .retarget(press_target, press_dur, theme.reduced);

            if ring == Some(*action) {
                motion.ring.retarget(1., MOTION_HOVER_IN, theme.reduced);
            } else {
                motion.ring.retarget(0., MOTION_PRESS_IN, theme.reduced);
            }
            if motion.visible(theme.dark) != before {
                visual_changed = true;
            }
        }

        self.motions.retain(|(_, m)| !m.is_idle());
        self.tracked_hover = self.hover;
        self.tracked_pressed = self.pressed;
        self.tracked_focus = active_focus;
        self.last_step = self.has_active_transitions().then_some(now);
        visual_changed
    }
    /// Advances in-flight hover, press and focus transitions to now.
    /// Returns true when any control highlight changes.
    pub fn step_transitions(&mut self, now: Instant, theme: Theme) -> bool {
        self.dark = theme.dark;
        if !self.has_active_transitions() {
            self.last_step = None;
            return false;
        }
        let dt = self.last_step.map_or(0.0, |prev| {
            now.saturating_duration_since(prev).as_secs_f32()
        });
        let mut visual_changed = false;
        for (_, motion) in &mut self.motions {
            let before = motion.visible(theme.dark);
            motion.hover.advance(dt, theme.reduced);
            motion.press.advance(dt, theme.reduced);
            motion.ring.advance(dt, theme.reduced);
            if motion.visible(theme.dark) != before {
                visual_changed = true;
            }
        }
        self.motions.retain(|(_, m)| !m.is_idle());
        self.last_step = self.has_active_transitions().then_some(now);
        visual_changed
    }
    /// Call before painting controls whose IDs now represent different items.
    /// A pending fade or drag belongs to the previous item just as a held click does.
    pub fn forget_buttons(&mut self, replaced: impl Fn(usize) -> bool) {
        let stale = |action| matches!(action, Action::Control(id) if replaced(id));
        for action in [
            &mut self.pressed,
            &mut self.hover,
            &mut self.focus,
            &mut self.tracked_pressed,
            &mut self.tracked_hover,
            &mut self.tracked_focus,
        ] {
            if stale(*action) {
                *action = Action::None;
            }
        }
        if self.sliding.is_some_and(|(id, _)| replaced(id)) {
            self.sliding = None;
        }
        self.motions.retain(|(action, _)| !stale(*action));
        if !self.has_active_transitions() {
            self.last_step = None;
        }
    }
    fn prune_missing_targets(&mut self) {
        self.prune_touch();
        self.prune_pan();
        if self
            .fields
            .dragging
            .is_some_and(|(id, _)| !self.fields.contains(Action::Control(id)))
        {
            self.fields.cancel();
            self.pressed = Action::None;
        }
        if self
            .sliding
            .is_some_and(|(id, _)| !self.sliders.iter().any(|(s, _)| *s == id))
        {
            self.sliding = None;
            self.pressed = Action::None;
        }
        self.motions
            .retain(|(action, _)| self.targets.iter().any(|(_, target)| target == action));
        if !self.has_active_transitions() {
            self.last_step = None;
        }
    }
    /// Move within a grid of choices numbered in row-major order. Use
    /// the last painted positions so reflow, disabled choices and a short
    /// final row need no separate keyboard layout. A key at the edge is
    /// consumed to keep the application's general traversal inside the grid.
    pub fn navigate_grid(&mut self, key: NamedKey, ids: std::ops::Range<usize>) -> bool {
        let Action::Control(id) = self.focus else {
            return false;
        };
        if self.shortcut || self.shift || !ids.contains(&id) {
            return false;
        }
        let cells = self
            .targets
            .iter()
            .filter_map(|&(area, action)| match action {
                Action::Control(n) if ids.contains(&n) => Some((n, area)),
                _ => None,
            });
        let Some((_, here)) = cells.clone().find(|(n, _)| *n == id) else {
            return false;
        };
        let row = cells
            .clone()
            .filter_map(|(n, area)| (area.1 == here.1).then_some(n));
        let column = cells
            .clone()
            .filter_map(|(n, area)| (area.0 == here.0).then_some(n));
        let next = match key {
            NamedKey::ArrowLeft => row.filter(|&n| n < id).max(),
            NamedKey::ArrowRight => row.filter(|&n| n > id).min(),
            NamedKey::ArrowUp => column.filter(|&n| n < id).max(),
            NamedKey::ArrowDown => column.filter(|&n| n > id).min(),
            NamedKey::Home => cells.map(|(n, _)| n).min(),
            NamedKey::End => cells.map(|(n, _)| n).max(),
            _ => return false,
        };
        if let Some(n) = next.filter(|&n| n != id) {
            self.pressed = Action::None;
            self.focus = Action::Control(n);
        }
        true
    }
    /// Move focus within a row numbered from left to right. Home and End
    /// jump to the first and last available choices, respectively.
    /// Only controls registered for the displayed frame participate. Space
    /// returns the focused ID for activation through the usual client path.
    pub fn choice_key(&mut self, key: NamedKey, row: std::ops::Range<usize>) -> Option<usize> {
        let Action::Control(id) = self.focus else {
            return None;
        };
        if self.shortcut || self.shift || !row.contains(&id) {
            return None;
        }
        let choices = self.targets.iter().filter_map(|(_, action)| match *action {
            Action::Control(n) if row.contains(&n) => Some(n),
            _ => None,
        });
        if !choices.clone().any(|n| n == id) {
            return None;
        }
        let next = match key {
            NamedKey::ArrowLeft => choices.filter(|&n| n < id).max(),
            NamedKey::ArrowRight => choices.filter(|&n| n > id).min(),
            NamedKey::Home => choices.min().filter(|&n| n != id),
            NamedKey::End => choices.max().filter(|&n| n != id),
            NamedKey::Space => {
                self.pressed = Action::None;
                return Some(id);
            }
            _ => return None,
        };
        if let Some(next) = next {
            // A later pointer release must not apply a different choice.
            self.pressed = Action::None;
            self.focus = Action::Control(next);
        }
        None
    }
    fn cancel_displaced_press(&mut self, previous: Action) {
        // A press takes focus on release. After keyboard navigation that
        // release must not move focus back and activate the old control.
        if self.focus != previous && matches!(self.pressed, Action::Control(_)) {
            self.pressed = Action::None;
        }
    }
    pub fn traverse(&mut self, back: bool) {
        let actions: Vec<_> = self
            .targets
            .iter()
            .map(|t| t.1)
            .filter(|a| matches!(a, Action::Control(_)))
            .collect();
        if actions.is_empty() {
            return;
        }
        let n = actions.len();
        let next = match actions.iter().position(|a| *a == self.focus) {
            None if back => n - 1,
            None => 0,
            Some(i) if back => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
        };
        self.focus = actions[next];
    }
    /// A controlled switch with a row-wide target. The client owns the value.
    pub fn switch(
        &mut self,
        f: &mut Frame,
        row: Area,
        id: usize,
        label: &str,
        on: bool,
        enabled: bool,
    ) {
        let action = Action::Control(id);
        let Area(x, top, w, h) = row;
        let y = top + h * 0.5;
        if enabled {
            let area = Area(x + 1., top, w - 2., h);
            self.register(area, action);
            let edge = (self.focus == action).then_some(f.theme.focus());
            if edge.is_some() || self.highlight(action).is_some() {
                f.rect(
                    area,
                    R_NAV,
                    self.highlight(action).unwrap_or(SURFACE_HOVER),
                    edge,
                );
            }
        }
        f.label(label, x + SP_3, y, BODY, w - 86., WINDOW_INK);
        let color = if !enabled {
            WINDOW_HINT
        } else if on {
            f.theme.focus()
        } else {
            TRACK
        };
        f.rect(Area(x + w - 56., y - 12., 44., 24.), R_PILL, color, None);
        let knob = if f.theme.high_contrast && (!enabled || on) {
            let color = super::contrast::resolve(color);
            accent_ink(color.channel(f.theme.dark))
        } else {
            KNOB
        };
        f.rect(
            Area(x + w - if on { 34. } else { 54. }, y - 10., 20., 20.),
            R_PILL,
            knob,
            None,
        );
    }
    pub fn button(&mut self, f: &mut Frame, area: Area, id: usize, caption: &str, emphasis: bool) {
        self.button_enabled(f, area, id, caption, emphasis, true);
    }

    /// Draw an inactive choice in place without making it a click or tab target.
    pub fn button_enabled(
        &mut self,
        f: &mut Frame,
        area: Area,
        id: usize,
        caption: &str,
        emphasis: bool,
        enabled: bool,
    ) {
        let ink = self.button_surface(f, area, id, emphasis, enabled);
        let available = area.2 - 8.;
        f.positioned_label(caption, area.1 + area.3 * 0.5, available, ink, &|line| {
            let size = if caption.chars().count() == 1 {
                SECTION
            } else if line.width(BODY) <= available {
                BODY
            } else {
                LABEL
            };
            let len = line.width(size).min(available);
            (area.0 + (area.2 - len) * 0.5, size)
        });
    }
    /// Draw a button and return its label color for custom content. This
    /// keeps illustrated buttons on the standard hover and focus path.
    pub fn button_surface(
        &mut self,
        f: &mut Frame,
        area: Area,
        id: usize,
        emphasis: bool,
        enabled: bool,
    ) -> Pair {
        let action = Action::Control(id);
        if enabled {
            self.register(area, action);
            self.buttons.push(action);
        }
        let fill = if emphasis { f.theme.focus() } else { TILE };
        f.rect(area, R_SM, fill, Some(HAIR_SOFT));
        if let Some(fill) = self.highlight(action).filter(|_| enabled) {
            f.rect(area, R_SM, fill, None)
        }
        let primary_ink = emphasis.then(|| accent_ink(fill.channel(f.theme.dark)));
        if enabled {
            f.button_ring(area, primary_ink, self.ring_opacity(action));
        }
        primary_ink.unwrap_or(if enabled { WINDOW_INK } else { WINDOW_CAPTION })
    }
    pub fn chrome(&mut self, f: &mut Frame, width: f32) {
        self.edit_labels = None;
        self.targets.clear();
        self.buttons.clear();
        self.sliders.clear();
        self.pan_areas.clear();
        self.fields.clear();
        self.register(Area(0., 0., width, 54.), Action::Drag);
        let x = width - 94.;
        let pill = Area(x, 6., 88., 28.);
        // The two narrow gaps between the buttons are not title targets.
        self.register(pill, Action::None);
        f.card(pill, false);
        for (i, (action, icon)) in [
            (Action::Maximize, "Expand"),
            (Action::Minimize, "Minimise"),
            (Action::Close, "X"),
        ]
        .iter()
        .enumerate()
        {
            let left = x + 30. * i as f32;
            let area = Area(left, 6., 28., 28.);
            self.register(area, *action);
            if let Some(fill) = self.highlight(*action) {
                f.rect(area, R_SM, fill, None)
            }
            if *action == Action::Maximize
                && self.mode != WindowMode::Normal
                && f.status_icon("collapse", left + 4., 10., 20., WINDOW_INK)
            {
                continue;
            }
            f.icon(icon, left + 4., 10.);
        }
    }

    fn history_target(
        &self,
        button: MouseButton,
        (back, forward): (usize, usize),
    ) -> Option<Action> {
        if self.inactive
            || self.pressed != Action::None
            || self.sliding.is_some()
            || self.fields.dragging.is_some()
            || matches!(self.focus, Action::Control(id) if self.preedit(id).is_some())
        {
            return None;
        }
        let target = Action::Control(match button {
            MouseButton::Back => back,
            MouseButton::Forward => forward,
            _ => return None,
        });
        self.buttons.contains(&target).then_some(target)
    }

    fn activate_target(
        &mut self,
        action: Action,
        client: &mut impl Client,
        events: &ActiveEventLoop,
        win: &Window,
    ) -> bool {
        match action {
            Action::Close => {
                if client.can_close() {
                    events.exit();
                }
            }
            Action::Minimize => win.set_minimized(true),
            Action::Maximize => WindowMode::toggle(win),
            Action::Control(id) => {
                self.ime.cancel_draft(win);
                self.focus = action;
                client.activate(id, self);
            }
            _ => return false,
        }
        true
    }
}

pub trait Client {
    /// A terminal forwards Tab to the foreground program for completion.
    fn handles_tab(&self) -> bool {
        false
    }

    /// Editors may veto a close while a document still needs attention.
    fn can_close(&mut self) -> bool {
        true
    }

    /// Optional Back and Forward control IDs for mouse side buttons.
    /// The control must also be enabled in the last painted frame.
    /// Return None while a dialog or an editor owns navigation.
    fn history_buttons(&self) -> Option<(usize, usize)> {
        None
    }

    fn wants_output_mode(&self) -> bool {
        false
    }

    /// The window's localized title may change while its app ID stays fixed.
    fn window_title(&self) -> Option<&'static str> {
        None
    }

    /// Handle the app-level FinnIntelligence shortcut. Opt in only with
    /// non-sensitive context. Leave the original key with other clients.
    fn open_assistant(&mut self) -> bool {
        false
    }

    fn wants_clipboard(&self) -> bool {
        false
    }
    fn wants_paste(&self) -> bool {
        false
    }
    fn paste(&mut self, _control: usize, _text: &str) {}
    /// A single local file offered to Input::file_drop_target. Clients
    /// using the paste device must recheck their state and validate the
    /// path before opening anything. This only delivers a selection.
    #[cfg(target_os = "linux")]
    fn file_dropped(&mut self, _path: std::path::PathBuf, _input: &mut Input) {}
    /// In clients accepting pastes, opt registered editors into middle
    /// click on seats with primary selection. Return a byte limit.
    fn primary_paste_limit(&self) -> Option<usize> {
        None
    }
    /// Insert a complete primary selection at the clicked byte boundary.
    /// The client must reject stale positions and invalid content.
    fn paste_at(&mut self, _control: usize, _at: usize, _text: &str) {}
    /// Insert confirmed input method text at the current selection.
    fn commit_text(&mut self, _control: usize, _text: &str) {}
    fn select_text(&mut self, _control: usize, _selection: TextSelection) {}
    /// Current availability for a registered editor. A selection and
    /// menu accelerator can both arrive before the next paint. Return
    /// None if the field is no longer editable.
    fn edit_state(&mut self, _control: usize, rendered: EditState) -> Option<EditState> {
        Some(rendered)
    }
    fn initial_size(&self) -> (u32, u32) {
        (800, 500)
    }
    fn paint(&mut self, frame: &mut Frame, input: &mut Input, w: f32, h: f32);
    fn activate(&mut self, control: usize, input: &mut Input);
    fn key(&mut self, key: &Key, input: &mut Input);
    /// Paged clients share Page Up/Down behavior with the wheel. A client
    /// with independent scroll regions can route the logical position itself.
    fn scroll_page(&mut self, _at: (f32, f32), page: NamedKey, input: &mut Input) {
        self.key(&Key::Named(page), input);
    }
    /// Move a continuous viewport by logical pixels (positive scrolls down).
    /// Return false to accumulate the movement into the usual page steps.
    fn scroll_pixels(&mut self, _at: (f32, f32), _distance: f32, _input: &mut Input) -> bool {
        false
    }
    fn poll(&mut self) -> bool {
        false
    }
    /// Request prompt completion checks only while waiting for background work.
    fn work_pending(&self) -> bool {
        false
    }
}

#[derive(Default)]
struct PageScroll {
    amount: f64,
    last: Option<Instant>,
}

impl PageScroll {
    const PIXELS: f64 = 80.;

    fn vertical_pixels(delta: MouseScrollDelta, phase: TouchPhase, scale: f64) -> Option<f32> {
        let MouseScrollDelta::PixelDelta(p) = delta else {
            return None;
        };
        if !matches!(phase, TouchPhase::Started | TouchPhase::Moved)
            || !scale.is_finite()
            || scale <= 0.
            || !p.x.is_finite()
            || p.x.abs() >= p.y.abs()
        {
            return None;
        }
        let distance = (-p.y / scale) as f32;
        (distance.is_finite() && distance != 0.).then_some(distance)
    }

    fn update(
        &mut self,
        now: Instant,
        delta: MouseScrollDelta,
        phase: TouchPhase,
        scale: f64,
    ) -> Option<NamedKey> {
        // Wheel devices need not send an end event. Keep small movements
        // together only during one continuous gesture in a single direction.
        if phase != TouchPhase::Moved
            || self
                .last
                .is_some_and(|t| now.saturating_duration_since(t) > Duration::from_millis(300))
        {
            *self = Self::default();
        }
        if matches!(phase, TouchPhase::Cancelled | TouchPhase::Ended) {
            return None;
        }
        let (dx, dy) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (f64::from(x), f64::from(y)),
            MouseScrollDelta::PixelDelta(p) if scale.is_finite() && scale > 0. => {
                let pixels = Self::PIXELS * scale;
                (p.x / pixels, p.y / pixels)
            }
            _ => return None,
        };
        if !dx.is_finite() || !dy.is_finite() || dx.abs() >= dy.abs() {
            *self = Self::default();
            return None;
        }
        if self.amount.signum() != dy.signum() {
            self.amount = 0.;
        }
        self.last = Some(now);
        self.amount += dy;
        if self.amount.abs() < 1. {
            return None;
        }
        // A coalesced event must not jump past pages that were never shown.
        self.amount = self.amount.fract();
        Some(if dy > 0. {
            NamedKey::PageUp
        } else {
            NamedKey::PageDown
        })
    }
}
#[derive(Debug)]
struct FrameScheduler {
    dispatch_start: Instant,
    next_check: Instant,
    next_frame: Option<Instant>,
    redraw_pending: bool,
}
impl FrameScheduler {
    fn new(now: Instant) -> Self {
        Self {
            dispatch_start: now,
            next_check: now,
            next_frame: None,
            redraw_pending: false,
        }
    }
    fn request_redraw(&mut self) -> bool {
        if self.redraw_pending {
            return false;
        }
        self.redraw_pending = true;
        true
    }
    fn schedule_frame(&mut self, now: Instant) {
        if self.redraw_pending {
            return;
        }
        let target = now + FRAME_STEP;
        self.next_frame = Some(self.next_frame.map_or(target, |cur| cur.min(target)));
    }
    fn begin_paint(&mut self) {
        self.redraw_pending = false;
        self.next_frame = None;
    }
    fn finish_paint(&mut self, now: Instant, animating: bool) {
        if animating && !self.redraw_pending {
            self.schedule_frame(now);
        }
    }
    fn clear_frame(&mut self) {
        self.next_frame = None;
    }
    fn next_wakeup(&self) -> Instant {
        match self.next_frame {
            Some(frame_at) => self.next_check.min(frame_at),
            None => self.next_check,
        }
    }
}

// A scale confirmation can arrive with a configure even though the
// first buffer is already at the requested size. Keep its hit regions
// unavailable until repaint, just as for a real geometry change.
#[cfg(target_os = "linux")]
struct InitialLayout {
    targets: Vec<(Area, Action)>,
    buttons: Vec<Action>,
    sliders: Vec<(usize, Area)>,
    pan_areas: Vec<pan::Region>,
    fields: text::Fields,
    resize_bounds: Option<(f32, f32)>,
}

#[cfg(target_os = "linux")]
impl InitialLayout {
    fn idle(input: &Input) -> bool {
        !input.inactive
            && !input.has_active_transitions()
            && input.focus == Action::None
            && input.hover == Action::None
            && input.pressed == Action::None
            && input.sliding.is_none()
            && input.pan.is_none()
            && input.fields.dragging.is_none()
            && input.ime.requested.is_none()
    }

    fn take(input: &mut Input) -> Self {
        input.fields.cancel();
        Self {
            targets: std::mem::take(&mut input.targets),
            buttons: std::mem::take(&mut input.buttons),
            sliders: std::mem::take(&mut input.sliders),
            pan_areas: std::mem::take(&mut input.pan_areas),
            fields: std::mem::take(&mut input.fields),
            resize_bounds: input.resize_bounds.take(),
        }
    }
    fn restore(self, input: &mut Input) {
        input.targets = self.targets;
        input.buttons = self.buttons;
        input.sliders = self.sliders;
        input.pan_areas = self.pan_areas;
        input.fields = self.fields;
        input.resize_bounds = self.resize_bounds;
    }
}

struct App<C> {
    client: C,
    menu: Option<edit::Menu>,
    menu_motion: edit::Motion,
    toast: toast::Overlay,
    renderer: Renderer,
    input: Input,
    title: &'static str,
    window: Option<Rc<Window>>,
    #[cfg(target_os = "linux")]
    surface: Option<super::wayland::Presenter>,
    #[cfg(not(target_os = "linux"))]
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    #[cfg(not(target_os = "linux"))]
    surface_size: (u32, u32),
    pixels: Option<Pixmap>,
    #[cfg(target_os = "linux")]
    initial_layout: Option<InitialLayout>,
    #[cfg(target_os = "linux")]
    initial_quiet: bool,
    fit: f32,
    cursor: (f32, f32),
    title_gesture: gesture::Title,
    scroll: PageScroll,
    modifiers: ModifiersState,
    theme: Theme,
    scheduler: FrameScheduler,
    error: Option<Box<dyn Error>>,
}
type Result<T> = std::result::Result<T, Box<dyn Error>>;
pub fn run(title: &'static str, client: impl Client) -> Result<()> {
    let now = Instant::now();
    let (theme, avatar, schedule) = Theme::sample();
    let mut renderer = Renderer::new()?;
    renderer.set_avatar(avatar);
    renderer.dark_schedule = schedule;
    let mut app = App {
        client,
        menu: None,
        menu_motion: edit::Motion::default(),
        toast: toast::Overlay::default(),
        renderer,
        input: Input::default(),
        title,
        window: None,
        surface: None,
        #[cfg(not(target_os = "linux"))]
        surface_size: (0, 0),
        pixels: None,
        #[cfg(target_os = "linux")]
        initial_layout: None,
        #[cfg(target_os = "linux")]
        initial_quiet: false,
        fit: 1.,
        cursor: (-1., -1.),
        title_gesture: gesture::Title::default(),
        scroll: PageScroll::default(),
        modifiers: ModifiersState::empty(),
        theme,
        scheduler: FrameScheduler::new(now),
        error: None,
    };
    EventLoop::new()?.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}
impl<C: Client> App<C> {
    fn overlay_animating(&self) -> bool {
        self.menu_motion.active() || self.toast.animating()
    }
    fn request_redraw(&mut self, win: &Window) {
        if self.scheduler.request_redraw() {
            win.request_redraw();
        }
    }
    fn open(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let (width, height) = self.client.initial_size();
        let attrs = Window::default_attributes()
            .with_title(self.title)
            .with_decorations(false)
            .with_transparent(cfg!(target_os = "linux"))
            .with_inner_size(LogicalSize::new(width, height))
            .with_min_inner_size(LogicalSize::new(MIN_WIDTH, MIN_HEIGHT));
        #[cfg(target_os = "linux")]
        let attrs = {
            use winit::platform::wayland::WindowAttributesExtWayland;
            // Keep the executable identity separate from the localized window title.
            let exe = std::env::current_exe()?;
            let id = exe
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or("Missing application identity")?;
            attrs.with_name(id, id)
        };
        let win = Rc::new(events.create_window(attrs)?);
        #[cfg(target_os = "linux")]
        {
            let presenter = super::wayland::Presenter::new(
                win.clone(),
                self.client.wants_clipboard(),
                self.client.wants_paste(),
                self.client.primary_paste_limit().is_some(),
            )?;
            self.input.clipboard_available = presenter.can_copy();
            self.surface = Some(presenter);
        }
        #[cfg(not(target_os = "linux"))]
        {
            let ctx = Context::new(win.clone())?;
            self.surface = Some(Surface::new(&ctx, win.clone())?);
            self.surface_size = (0, 0);
        }
        self.request_redraw(&win);
        self.window = Some(win);
        Ok(())
    }
    #[cfg(target_os = "linux")]
    fn can_confirm(&self, win: &Window) -> bool {
        self.initial_quiet
            && win.scale_factor() == 2.
            && win.current_monitor().is_some()
            && !self.scheduler.redraw_pending
            && self.scheduler.next_frame.is_none()
            && self.menu.is_none()
            && !self.menu_motion.active()
            && !self.toast.visible()
            && InitialLayout::idle(&self.input)
            && !self
                .input
                .pointer_crossed(content_point(self.cursor, self.fit))
            && !self.client.wants_output_mode()
            && !self.client.work_pending()
            && self.input.mode == WindowMode::read(win)
            && self.pixels.as_ref().is_some_and(|px| {
                let size = win.inner_size();
                px.width() == size.width && px.height() == size.height
            })
    }

    fn paint(&mut self, win: &Window) -> Result<()> {
        #[cfg(target_os = "linux")]
        let replay = self.initial_layout.take().filter(|_| self.can_confirm(win));
        self.scheduler.begin_paint();
        #[cfg(target_os = "linux")]
        if let Some(layout) = replay {
            self.initial_quiet = false;
            layout.restore(&mut self.input);
            self.finish_layout(win, Instant::now());
            if let (Some(surface), Some(px)) = (self.surface.as_mut(), self.pixels.as_ref()) {
                return surface.present(px, 2., self.input.mode.radius() * self.fit);
            }
        }
        if self.surface.is_none() {
            return Ok(());
        }
        let size = win.inner_size();
        let surface_scale = win.scale_factor() as f32;
        #[cfg(target_os = "linux")]
        let first_unscaled = self.pixels.is_none() && surface_scale == 1.;
        #[cfg(target_os = "linux")]
        let (size, surface_scale) = if self
            .surface
            .as_ref()
            .is_some_and(|s| s.waiting_for_double_scale())
        {
            initial_buffer(size, surface_scale)
        } else {
            (size, surface_scale)
        };
        let (Some(w), Some(h)) = (
            std::num::NonZeroU32::new(size.width),
            std::num::NonZeroU32::new(size.height),
        ) else {
            return Ok(());
        };
        let now = Instant::now();
        // Keyboard traversal and client shortcuts can both move focus
        // without a pointer event. Retarget against the previous layout.
        if self.input.visible_focus() != self.input.tracked_focus {
            let _ = self.input.sync_transitions(now, self.theme);
        } else {
            let _ = self.input.step_transitions(now, self.theme);
        }
        self.fit = layout_fit(w.get(), h.get(), surface_scale);
        let scale = surface_scale * self.fit;
        let (pixmap, reused) = match self.pixels.take() {
            Some(px) if px.width() == w.get() && px.height() == h.get() => {
                #[cfg(target_os = "linux")]
                if let Some(surface) = &mut self.surface {
                    surface.prepare_repaint(&px)?;
                }
                (px, true)
            }
            _ => (
                Pixmap::new(w.get(), h.get()).ok_or("Cannot allocate frame")?,
                false,
            ),
        };
        let mut f = self
            .renderer
            .frame_with(pixmap, scale, self.theme)
            .ok_or("Cannot allocate frame")?;
        // Keep the fallback canvas, both layers of glass and Wayland's
        // blur region on the same outline through each configure.
        self.input.mode = WindowMode::read(win);
        let window_radius = self.input.mode.radius();
        f.window_radius = window_radius;
        // First paint and resize stay on the ordinary vector path.
        f.repaint = reused;
        // An unblurred desktop under small text makes the content unreadable.
        #[cfg(target_os = "linux")]
        let canvas = if self.surface.as_ref().is_some_and(|s| s.blur_supported()) {
            Canvas::Clear
        } else {
            Canvas::Rounded
        };
        #[cfg(not(target_os = "linux"))]
        let canvas = Canvas::Solid;
        f.prepare_canvas(canvas);
        self.input.ime.requested = None;
        self.input.resize_bounds = (self.input.mode == WindowMode::Normal && win.is_resizable())
            .then_some((
                w.get() as f32 / surface_scale,
                h.get() as f32 / surface_scale,
            ));
        self.input.output_mode = if self.client.wants_output_mode() {
            OutputMode::read(win)
        } else {
            None
        };
        #[cfg(target_os = "linux")]
        {
            self.input.file_target = None;
        }
        let width = w.get() as f32 / scale;
        let height = h.get() as f32 / scale;
        self.input.toast_active = self.toast.active_at(now, f.theme.reduced);
        self.input
            .begin_pointer_frame(content_point(self.cursor, self.fit));
        self.client.paint(&mut f, &mut self.input, width, height);
        self.toast.apply(&mut self.input, now);
        self.toast.paint(&mut f, width, height, now);
        if self
            .menu
            .as_mut()
            .is_some_and(|m| !m.sync_editor(&self.input))
        {
            self.menu = None;
            self.menu_motion.cancel();
            win.set_cursor(CursorIcon::Default);
        }
        if self.menu.is_some() {
            self.input.ime.requested = None;
        }
        let menu_cursor = self.menu.as_ref().map(edit::Menu::cursor);
        self.menu_motion.paint(
            self.menu.as_mut(),
            &mut f,
            w.get() as f32 / scale,
            h.get() as f32 / scale,
        );
        if let Some(menu) = &self.menu {
            if menu_cursor != Some(menu.cursor()) {
                win.set_cursor(menu.cursor());
            }
        }
        let pixels = f.pixels;
        self.renderer.coverage.finish();
        self.renderer.panels.finish();
        #[cfg(target_os = "linux")]
        {
            // Pointer retargeting below can clear a highlight. A frame
            // drawn with one must never be replayed as an idle window.
            self.initial_quiet =
                first_unscaled && surface_scale == 2. && InitialLayout::idle(&self.input);
        }
        self.finish_layout(win, now);
        let Some(surface) = self.surface.as_mut() else {
            return Ok(());
        };
        #[cfg(target_os = "linux")]
        {
            surface.present(&pixels, surface_scale, window_radius * self.fit)?;
            let fit = self.fit;
            // Wayland positions are surface logical coordinates, so apply
            // only the small-window fit, never the buffer scale.
            let area = self
                .input
                .file_target
                .filter(|_| self.menu.is_none())
                .map(|Area(x, y, w, h)| Area(x * fit, y * fit, w * fit, h * fit));
            surface.file_target(area);
        }
        #[cfg(not(target_os = "linux"))]
        {
            if self.surface_size != (w.get(), h.get()) {
                surface.resize(w, h)?;
                self.surface_size = (w.get(), h.get());
            }
            let mut buf = surface.buffer_mut()?;
            for (dst, src) in buf.iter_mut().zip(pixels.pixels()) {
                *dst = u32::from_be_bytes([0, src.red(), src.green(), src.blue()]);
            }
            win.pre_present_notify();
            buf.present()?;
        }
        self.pixels = Some(pixels);
        Ok(())
    }

    fn finish_layout(&mut self, win: &Window, now: Instant) {
        // A replaced track can end a thumb grab during paint. Set
        // the cursor for the new layout even without pointer motion.
        self.input.prune_missing_targets();
        // A filter or resize can move a target without a pointer event.
        if self.menu.is_none()
            && self.input.update_pointer(win, self.cursor, self.fit)
            && self.input.sync_transitions(now, self.theme)
        {
            self.request_redraw(win);
        }
        if !self.input.targets.iter().any(|t| t.1 == self.input.focus) {
            self.input.focus = Action::None;
        }
        self.input.sync_ime(win, self.fit);
        self.scheduler.finish_paint(
            now,
            self.input.has_active_transitions() || self.overlay_animating(),
        );
    }
}
impl<C: Client> ApplicationHandler for App<C> {
    fn new_events(&mut self, _: &ActiveEventLoop, _: winit::event::StartCause) {
        self.scheduler.dispatch_start = Instant::now();
    }

    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.window.is_none() {
            if let Err(e) = self.open(events) {
                self.error = Some(e);
                events.exit();
            }
        }
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        let now = Instant::now();
        let due = now >= self.scheduler.next_check;
        #[cfg(target_os = "linux")]
        let paste_pending = if let Some(surface) = self.surface.as_mut() {
            let reply = surface.poll_paste(now);
            self.input.clipboard_available = surface.can_copy();
            let (over, path) = surface.poll_drop(now);
            let pending = surface.paste_pending();
            if self.input.file_over != over || path.is_some() {
                self.input.file_over = over;
                if let Some(path) =
                    path.filter(|_| self.menu.is_none() && self.input.file_target.is_some())
                {
                    self.client.file_dropped(path, &mut self.input);
                }
                if let Some(win) = self.window.clone() {
                    self.request_redraw(&win);
                }
            }
            if let Some((control, source, text)) = reply {
                if self.input.visible_focus() == Action::Control(control) {
                    match source {
                        Source::Clipboard => self.client.paste(control, &text),
                        Source::Primary(at) => {
                            if self
                                .input
                                .current_editor(&mut self.client, self.input.focus)
                                .is_some()
                            {
                                self.client.paste_at(control, at, &text);
                            }
                        }
                    }
                    if let Some(win) = self.window.clone() {
                        self.request_redraw(&win);
                    }
                }
            }
            pending
        } else {
            false
        };
        #[cfg(not(target_os = "linux"))]
        let paste_pending = false;
        if self.refresh_menu() {
            if let (Some(win), Some(menu)) = (self.window.clone(), &self.menu) {
                win.set_cursor(menu.cursor());
                self.request_redraw(&win);
            }
        }
        let polled = (due || self.client.work_pending()) && self.client.poll();
        if due || polled {
            self.scheduler.next_check = now + POLL_INTERVAL;
            let (theme, avatar, schedule) = Theme::sample();
            let avatar_changed = self.renderer.set_avatar(avatar);
            // Editing the hours need not change the current light or
            // dark mode. Keep the displayed interval up to date too.
            let schedule_changed = self.renderer.dark_schedule != schedule;
            self.renderer.dark_schedule = schedule;
            let theme_changed = theme != self.theme;
            if theme_changed {
                self.theme = theme;
                let _ = self.input.sync_transitions(now, self.theme);
                if !self.input.has_active_transitions() && !self.overlay_animating() {
                    self.scheduler.clear_frame();
                }
            }
            // A refresh-rate change or moving to a different output
            // need not resize the window. Reuse the existing idle check.
            let output_changed = due
                && self.client.wants_output_mode()
                && self
                    .window
                    .as_ref()
                    .is_some_and(|win| OutputMode::read(win) != self.input.output_mode);
            if polled || theme_changed || avatar_changed || schedule_changed || output_changed {
                if let Some(w) = self.window.clone() {
                    if let Some(title) = self.client.window_title().filter(|&s| s != self.title) {
                        self.title = title;
                        w.set_title(title);
                    }
                    self.request_redraw(&w);
                }
            }
        }
        if self.toast.expire(now, content_point(self.cursor, self.fit)) {
            if let Some(w) = self.window.clone() {
                self.request_redraw(&w);
            }
        }
        if let Some(frame_at) = self.scheduler.next_frame {
            if !self.input.has_active_transitions() && !self.overlay_animating() {
                self.scheduler.clear_frame();
            } else if now >= frame_at {
                self.scheduler.clear_frame();
                let visual_changed = self.input.step_transitions(now, self.theme);
                if visual_changed || self.overlay_animating() {
                    if let Some(w) = self.window.clone() {
                        self.request_redraw(&w);
                    }
                } else if self.input.has_active_transitions() {
                    self.scheduler.schedule_frame(now);
                }
            }
        }
        let mut wake = self.scheduler.next_wakeup();
        if let Some(until) = self.toast.deadline() {
            wake = wake.min(until);
        }
        // A slow paint can cross the deadline while a release or
        // cancellation is waiting in the compositor queue. Require a
        // dispatch that started at or after the deadline. WaitUntil
        // with a past deadline lets winit drain that input first.
        if let Some((deadline, at)) = self.input.touch_menu() {
            if self.scheduler.dispatch_start < deadline {
                wake = wake.min(deadline);
            } else if let Some(win) = self.window.clone() {
                self.open_touch_menu(&win, at);
                self.input.sync_transitions(now, self.theme);
                self.request_redraw(&win);
            }
        }
        events.set_control_flow(ControlFlow::WaitUntil(
            if self.client.work_pending() || paste_pending {
                wake.min(now + FRAME_STEP)
            } else {
                wake
            },
        ))
    }
    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, mut event: WindowEvent) {
        let Some(win) = self.window.clone() else {
            return;
        };
        #[cfg(target_os = "linux")]
        if let Some(surface) = self.surface.as_mut() {
            // Keep the same controls on the first paint and in an
            // inactive window. Only input needs a live focus serial.
            self.input.clipboard_available = match event {
                WindowEvent::KeyboardInput { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::Touch(_) => surface.can_offer(),
                _ => surface.can_copy(),
            };
        }
        let now = Instant::now();
        let theme = self.theme;
        let cursor = content_point(self.cursor, self.fit);
        // Consume every primary press, even if a menu or resize handle
        // takes the event before a title or text field can see it.
        #[cfg(not(target_os = "linux"))]
        let press_time = None;
        #[cfg(target_os = "linux")]
        let press_time = if matches!(
            event,
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            }
        ) {
            self.surface.as_mut().and_then(|s| s.press_time())
        } else {
            None
        };
        let stamp = gesture::Stamp(now, press_time);
        // Filter before cancelling a pending paste or interrupting a gesture.
        let alternate = if let WindowEvent::KeyboardInput { event, .. } = &mut event {
            let key = &mut event.logical_key;
            let mut blocked =
                event.state.is_pressed() && self.input.mixed_edit_chord(key, self.modifiers);
            if event.state.is_pressed()
                && self.menu.is_none()
                && matches!(key, Key::Named(NamedKey::Space))
            {
                match self.input.space_key(event.text.as_deref(), self.modifiers) {
                    Some(resolved) => *key = resolved,
                    None => blocked = true,
                }
            }
            let command = self.input.alternate(key, self.modifiers);
            let once = blocked
                || command.is_some()
                || !self.input.accepts_repeat(key)
                || (self.menu.is_some() && matches!(key, Key::Named(NamedKey::Space)));
            if self
                .input
                .ignore_repeat(event.physical_key, event.state, event.repeat, once)
                || blocked
            {
                return;
            }
            command
        } else {
            None
        };
        let interrupted_pan = self.input.interrupts_pan(&event);
        if interrupted_pan {
            self.input.cancel_pan();
            self.input.sync_transitions(now, theme);
            self.request_redraw(&win);
        }
        let interrupted_touch = self.input.touch.interrupted(&event);
        if interrupted_touch {
            self.input.cancel_touch();
            self.scroll = PageScroll::default();
            self.input.sync_transitions(now, theme);
            self.request_redraw(&win);
        }
        #[cfg(target_os = "linux")]
        if matches!(
            event,
            WindowEvent::Focused(false)
                | WindowEvent::Ime(winit::event::Ime::Preedit(..) | winit::event::Ime::Commit(_))
                | WindowEvent::Touch(_)
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Resized(_)
        ) || matches!(&event,WindowEvent::KeyboardInput{event,..} if event.state.is_pressed())
        {
            if let Some(surface) = self.surface.as_mut() {
                surface.cancel_paste();
                surface.cancel_drop();
            }
            if !matches!(
                event,
                WindowEvent::MouseInput {
                    button: MouseButton::Middle,
                    state: ElementState::Released,
                    ..
                }
            ) {
                self.input.middle = None;
            }
        }
        // A second button or wheel cancels this gesture without also
        // opening a menu or navigating the pane under the pointer.
        if interrupted_pan
            && matches!(
                event,
                WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. }
            )
        {
            return;
        }
        // Invalidate the sequence before the edit menu can consume an
        // intervening press. Title clicks must belong to the same surface.
        if matches!(
            event,
            WindowEvent::Focused(false)
                | WindowEvent::CursorLeft { .. }
                | WindowEvent::Touch(_)
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Resized(_)
        ) || matches!(event, WindowEvent::MouseInput { button, .. }
            if button != MouseButton::Left || self.input.hover != Action::Drag || !self.modifiers.is_empty())
        {
            self.title_gesture = gesture::Title::Idle;
        }
        // The menu and the focused field must agree on the same shortcut.
        if let WindowEvent::KeyboardInput { event, .. } = &mut event {
            if event.state.is_pressed() {
                shortcut::resolve(&mut event.logical_key, event.physical_key, self.modifiers);
            }
        }
        let menu_redraw = match self.edit_event(&event, &win, alternate) {
            edit::Route::Consumed => return,
            edit::Route::Redraw => true,
            edit::Route::Forward => false,
        };
        #[cfg(target_os = "linux")]
        let confirm = !menu_redraw
            && matches!(
                event,
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
            )
            && self.can_confirm(&win);
        let i = &mut self.input;
        let redraw = match event {
            _ if menu_redraw => true,
            WindowEvent::Ime(event) => {
                let change = i.ime.event(i.visible_focus(), event);
                match change {
                    ime::Change::Ignore => return,
                    ime::Change::Redraw => true,
                    ime::Change::Commit(id, text) => {
                        i.fields.cancel();
                        self.client.commit_text(id, &text);
                        true
                    }
                }
            }
            WindowEvent::CloseRequested => {
                if self.client.can_close() {
                    events.exit();
                } else {
                    win.request_redraw();
                }
                return;
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.paint(&win) {
                    self.error = Some(e);
                    events.exit()
                }
                return;
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                i.ime.cancel_draft(&win);
                self.scroll = PageScroll::default();
                // A change of mode can also move the surface origin. The
                // previous local coordinates can now point at a different
                // button even when the pointer is outside the window.
                if i.mode != WindowMode::read(&win) {
                    self.cursor = (-1., -1.);
                }
                // Ignore pointer presses between configure and repaint. The
                // old hit targets may now be under entirely different controls.
                #[cfg(target_os = "linux")]
                if confirm && self.initial_layout.is_none() {
                    self.initial_layout = Some(InitialLayout::take(i));
                }
                i.targets.clear();
                i.buttons.clear();
                i.sliders.clear();
                i.pan_areas.clear();
                i.fields.clear();
                i.fields.cancel();
                i.sliding = None;
                i.pressed = Action::None;
                i.hover = Action::None;
                i.resize = None;
                i.grip_cursor = None;
                i.resize_bounds = None;
                win.set_cursor(CursorIcon::Default);
                let _ = i.sync_transitions(now, theme);
                true
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(win.scale_factor());
                self.cursor = (p.x, p.y);
                if self.title_gesture.start_move(self.cursor) {
                    let _ = win.drag_window();
                }
                let (x, y) = content_point(self.cursor, self.fit);
                let mut dragging = i.slide(x);
                let pressed = i.pressed;
                if let Some(motion) = i.pan_motion((x, y), self.fit) {
                    i.ime.cancel_draft(&win);
                    match motion {
                        pan::Motion::Page(id) => self.client.activate(id, i),
                        pan::Motion::Pixels(at, distance) => {
                            if !self.client.scroll_pixels(at, distance, i) {
                                i.cancel_pan();
                            }
                        }
                    }
                    dragging = true;
                }
                dragging |= i.pressed != pressed;
                if let Some((id, selection)) = i.fields.drag(x) {
                    i.ime.cancel_draft(&win);
                    self.client.select_text(id, selection);
                    dragging = true;
                }
                let crossed = i.pointer_crossed((x, y));
                if !i.update_pointer(&win, self.cursor, self.fit) && !dragging && !crossed {
                    return;
                }
                i.sync_transitions(now, theme) || dragging || crossed
            }
            WindowEvent::Focused(false) => {
                i.ime.disconnect(&win);
                i.inactive = true;
                self.scroll = PageScroll::default();
                i.fields.cancel();
                self.modifiers = ModifiersState::empty();
                i.shift = false;
                i.shortcut = false;
                i.single_press.clear();
                i.pressed = Action::None;
                let cancelled = i.sliding.take().is_some();
                i.sync_transitions(now, theme) || cancelled || i.fields.contains(i.focus)
            }
            WindowEvent::Focused(true) => {
                i.inactive = false;
                i.sync_transitions(now, theme) || i.fields.contains(i.focus)
            }
            WindowEvent::CursorLeft { .. } => {
                #[cfg(target_os = "linux")]
                {
                    i.middle = None;
                }
                self.scroll = PageScroll::default();
                i.fields.cancel();
                win.set_cursor(CursorIcon::Default);
                self.cursor = (-1., -1.);
                i.hover = Action::None;
                i.resize = None;
                i.grip_cursor = None;
                i.pressed = Action::None;
                let cancelled = i.sliding.take().is_some();
                i.sync_transitions(now, theme) || cancelled || i.pointer_crossed(self.cursor)
            }
            WindowEvent::Touch(t) => {
                if t.phase == TouchPhase::Started {
                    self.scroll = PageScroll::default();
                }
                let change = i.touch_event(&t, win.scale_factor(), self.fit, now);
                if change != touch::Change::Ignore {
                    i.sync_transitions(now, theme);
                }
                match change {
                    touch::Change::Activate(action) => {
                        i.activate_target(action, &mut self.client, events, &win);
                        i.sliding = None;
                    }
                    touch::Change::Place(id, pos) => {
                        i.ime.cancel_draft(&win);
                        i.focus = Action::Control(id);
                        self.client.select_text(id, TextSelection::Place(pos));
                    }
                    touch::Change::Scroll(at, distance) => {
                        i.ime.cancel_draft(&win);
                        if self.client.scroll_pixels(at, distance, i) {
                            self.scroll = PageScroll::default();
                        } else {
                            let delta =
                                MouseScrollDelta::PixelDelta((0., -f64::from(distance)).into());
                            if let Some(key) = self.scroll.update(now, delta, TouchPhase::Moved, 1.)
                            {
                                self.client.scroll_page(at, key, i);
                            }
                        }
                    }
                    touch::Change::Ignore | touch::Change::Redraw => {}
                }
                if matches!(t.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                    // Wheel input must not inherit a partial touch page.
                    self.scroll = PageScroll::default();
                }
                if change == touch::Change::Ignore {
                    return;
                }
                true
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if !self.modifiers.is_empty()
                    || i.pressed != Action::None
                    || cursor.0 < 0.
                    || cursor.1 < 54.
                {
                    self.scroll = PageScroll::default();
                    return;
                }
                let scale = win.scale_factor() * f64::from(self.fit);
                if PageScroll::vertical_pixels(delta, phase, scale)
                    .is_some_and(|dy| self.client.scroll_pixels(cursor, dy, i))
                {
                    // A gesture over a different pane cannot complete a
                    // partially accumulated page step when it returns.
                    self.scroll = PageScroll::default();
                    i.ime.cancel_draft(&win);
                } else if let Some(key) = self.scroll.update(now, delta, phase, scale) {
                    i.ime.cancel_draft(&win);
                    self.client.scroll_page(cursor, key, i);
                } else {
                    return;
                }
                true
            }
            WindowEvent::MouseInput {
                button: button @ (MouseButton::Back | MouseButton::Forward),
                state: ElementState::Pressed,
                ..
            } if !interrupted_touch && self.modifiers.is_empty() => {
                let Some(target) = self
                    .client
                    .history_buttons()
                    .and_then(|ids| i.history_target(button, ids))
                else {
                    return;
                };
                self.scroll = PageScroll::default();
                i.fields.cancel();
                i.activate_target(target, &mut self.client, events, &win)
            }
            #[cfg(target_os = "linux")]
            WindowEvent::MouseInput {
                button: MouseButton::Middle,
                state,
                ..
            } => {
                self.scroll = PageScroll::default();
                let Some(limit) = self.client.primary_paste_limit() else {
                    return;
                };
                let Some((control, at)) = i.middle_click(&mut self.client, state, cursor) else {
                    return;
                };
                if !self
                    .surface
                    .as_mut()
                    .is_some_and(|s| s.request_paste(control, limit, Source::Primary(at)))
                {
                    return;
                }
                i.ime.cancel_draft(&win);
                i.focus = Action::Control(control);
                true
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } => {
                self.scroll = PageScroll::default();
                if let Some(edge) = i.resize {
                    i.fields.cancel();
                    let _ = win.drag_resize_window(edge);
                    return;
                }
                i.pressed = i.hover;
                if let Some((id, selection)) = i.fields.press(i.pressed, cursor, i.shift, stamp) {
                    i.ime.cancel_draft(&win);
                    i.focus = i.pressed;
                    self.client.select_text(id, selection);
                    self.request_redraw(&win);
                    return;
                }
                let sliding = i.slide(cursor.0);
                if self.modifiers.is_empty() {
                    i.begin_pan(cursor);
                    if i.panning() {
                        i.update_pointer(&win, self.cursor, self.fit);
                    }
                }
                if i.pressed == Action::Drag {
                    if !self.modifiers.is_empty() {
                        let _ = win.drag_window();
                    } else if self.title_gesture.press(gesture::Click(self.cursor, stamp)) {
                        WindowMode::toggle(&win);
                    }
                    return;
                }
                i.sync_transitions(now, theme) || sliding
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Released,
                ..
            } => {
                // A thumb can remain visible throughout a grab outside
                // the watched region. Let the client hide it on release.
                let released = i.panning() && !i.pointer_areas.is_empty();
                if i.pan.take().is_some() {
                    i.update_pointer(&win, self.cursor, self.fit);
                }
                let pressed = std::mem::take(&mut i.pressed);
                if pressed == Action::Drag {
                    self.title_gesture.release();
                }
                let mut changed = i.sync_transitions(now, theme) || released;
                if i.fields.dragging.take().is_some() {
                    changed = true;
                } else if pressed == i.hover || i.sliding.is_some() {
                    changed |= i.activate_target(pressed, &mut self.client, events, &win);
                }
                i.sliding = None;
                changed
            }
            WindowEvent::ModifiersChanged(s) => {
                self.scroll = PageScroll::default();
                self.modifiers = s.state();
                i.shift = s.state().shift_key();
                i.shortcut = s.state().control_key() || s.state().super_key();
                return;
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if event.state.is_pressed() => {
                self.scroll = PageScroll::default();
                if i.fields.dragging.is_some() {
                    i.pressed = Action::None;
                }
                i.fields.cancel();
                let modifier = matches!(
                    event.logical_key,
                    Key::Named(
                        NamedKey::Shift
                            | NamedKey::Control
                            | NamedKey::Alt
                            | NamedKey::AltGraph
                            | NamedKey::Super
                            | NamedKey::Meta
                    )
                );
                // A handled shortcut doesn't edit the field. Preserve its
                // composition until the window actually gives up focus.
                let asked = !is_synthetic
                    && !event.repeat
                    && i.sliding.is_none()
                    && shortcut::ask(&event.logical_key, self.modifiers)
                    && self.client.open_assistant();
                let cancelled = !asked && !modifier && i.ime.cancel_draft(&win);
                let previous = i.focus;
                let redraw = match event.logical_key {
                    Key::Named(NamedKey::Escape) if cancelled => true,
                    Key::Named(NamedKey::Escape) if i.sliding.is_some() => {
                        i.sliding = None;
                        i.pressed = Action::None;
                        let _ = i.sync_transitions(now, theme);
                        true
                    }
                    _ if i.sliding.is_some() => return,
                    Key::Named(NamedKey::Tab) if !self.client.handles_tab() => {
                        i.traverse(i.shift);
                        i.focus != previous || cancelled
                    }
                    ref key => {
                        if asked {
                            i.pressed = Action::None;
                        } else if let Some(index) = alternate {
                            i.alternate_key(&mut self.client, index);
                        } else {
                            self.client.key(key, i);
                        }
                        true
                    }
                };
                i.cancel_displaced_press(previous);
                redraw
            }
            _ => return,
        };
        #[cfg(target_os = "linux")]
        if let Some(text) = i.pending_copy.take() {
            if let Some(surface) = self.surface.as_mut() {
                surface.copy(text);
            }
        }
        #[cfg(target_os = "linux")]
        if let Some((control, limit)) = i.pending_paste.take() {
            if let Some(surface) = self.surface.as_mut() {
                surface.request_paste(control, limit, Source::Clipboard);
            }
        }
        if let Some(width) = i
            .requested_width
            .take()
            .filter(|_| !win.is_maximized() && win.fullscreen().is_none())
        {
            let height = win
                .inner_size()
                .to_logical::<u32>(win.scale_factor())
                .height;
            let _ = win.request_inner_size(LogicalSize::new(width, height));
        }
        if redraw {
            #[cfg(target_os = "linux")]
            if confirm {
                // A separate app redraw overrides this confirmation even
                // when it arrives in the same dispatch as the resize.
                win.request_redraw();
                return;
            }
            self.request_redraw(&win);
        } else if self.input.has_active_transitions() || self.overlay_animating() {
            self.scheduler.schedule_frame(now);
        } else {
            self.scheduler.clear_frame();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_captions_match_independent_measurement_at_fit_boundaries() {
        let mut renderer = Renderer::new().unwrap();
        for (scale, dark, primary, enabled) in [
            (1., false, false, true),
            (1.25, true, true, true),
            (2., true, false, false),
        ] {
            let theme = Theme {
                dark,
                high_contrast: primary,
                reduced: true,
                ..Theme::default()
            };
            for text in ["", "9", "Öffnen", "A\u{301}", "حفظ 12", "👩‍💻"] {
                let fit = renderer
                    .frame(1, 1, scale, theme)
                    .unwrap()
                    .measure(text, BODY)
                    + 8.;
                for width in [14., fit - 0.25, fit, fit + 0.25, 128.] {
                    let area = Area(10., 8., width, 36.);
                    let mut draw = |button| {
                        let mut f = renderer
                            .frame((156. * scale) as u32, (52. * scale) as u32, scale, theme)
                            .unwrap();
                        f.pixels.fill(theme.color(SURFACE_CANVAS));
                        let mut input = Input {
                            hover: Action::Control(5),
                            ..Input::default()
                        };
                        input.sync_transitions(Instant::now(), theme);
                        if button {
                            input.button_enabled(&mut f, area, 5, text, primary, enabled);
                        } else {
                            let ink = input.button_surface(&mut f, area, 5, primary, enabled);
                            let limit = width - 8.;
                            let size = if text.chars().count() == 1 {
                                SECTION
                            } else if f.measure(text, BODY) <= limit {
                                BODY
                            } else {
                                LABEL
                            };
                            let x = 10. + (width - f.measure(text, size).min(limit)) * 0.5;
                            f.label(text, x, 26., size, limit, ink);
                        }
                        f.pixels
                    };
                    assert!(
                        draw(true).data() == draw(false).data(),
                        "{text:?} {width} at {scale}"
                    );
                }
            }
        }
    }

    #[test]
    fn button_viewport_clips_pointer_and_keyboard_targets_in_paint_order() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [0.75, 1., 1.25, 2.] {
            let mut f = renderer
                .frame(
                    (160. * scale) as u32,
                    (120. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            let mut input = Input::default();
            input.register(Area(0., 0., 160., 120.), Action::Control(1));
            assert!(
                input.button_viewport(&mut f, Area(20., 40., 120., 60.), |f, i| {
                    i.button(f, Area(-5., -19., 60., 30.), 2, "Up", false);
                    i.button(f, Area(0., -30., 70., 30.), 3, "Hidden", false);
                    i.switch(f, Area(10., 40., 120., 32.), 4, "", true, true);
                    i.button(f, Area(2., 60., 90., 30.), 5, "Below", false);
                })
            );
            assert_eq!(input.hit(19., 40.), Action::Control(1));
            assert_eq!(input.hit(20., 40.), Action::Control(2));
            assert_eq!(input.hit(20., 51.), Action::Control(1));
            assert_eq!(input.hit(139., 99.), Action::Control(4));
            assert_eq!(input.hit(140., 99.), Action::Control(1));
            assert_eq!(input.hit(139., 100.), Action::Control(1));
            assert!(!input.button_viewport(
                &mut f,
                Area(0., 121., 20., 20.),
                |_, _| unreachable!()
            ));
            for expected in [1, 2, 4, 1] {
                input.traverse(false);
                assert_eq!(input.focus, Action::Control(expected));
            }
        }
    }

    #[test]
    fn output_reports_preserve_fractional_rates_and_reject_missing_modes() {
        assert_eq!(OutputMode::reported(0, 900, Some(60_000)), None);
        assert_eq!(OutputMode::reported(1440, u32::MAX, None), None);
        for rate in [None, Some(0), Some(u32::MAX)] {
            assert_eq!(
                OutputMode::reported(1280, 832, rate)
                    .unwrap()
                    .refresh_millihertz,
                None
            );
        }
        assert_eq!(
            OutputMode::reported(1440, 900, Some(59_940)),
            Some(OutputMode {
                width: 1440,
                height: 900,
                refresh_millihertz: Some(59_940)
            })
        );
    }

    #[test]
    fn custom_content_gets_the_standard_button_surface_ink_and_hit_area() {
        let mut renderer = Renderer::new().unwrap();
        let mut input = Input::default();
        let a = Area(8., 8., 144., 44.);
        for (id, emphasis, enabled) in [(1, false, true), (2, true, true), (3, false, false)] {
            let mut f = renderer.frame(160, 60, 1., Theme::default()).unwrap();
            let ink = input.button_surface(&mut f, a, id, emphasis, enabled);
            let expected = if emphasis {
                accent_ink(ACCENT.0)
            } else if enabled {
                WINDOW_INK
            } else {
                WINDOW_CAPTION
            };
            assert_eq!(ink, expected);
            assert_eq!(
                input.hit(14., 24.),
                if enabled {
                    Action::Control(id)
                } else {
                    Action::None
                }
            );
            let pixels = f.pixels.take();
            input = Input::default();
            let mut plain = renderer.frame(160, 60, 1., Theme::default()).unwrap();
            input.button_enabled(&mut plain, a, id, "", emphasis, enabled);
            assert_eq!(pixels, plain.pixels.data());
            input = Input::default();
        }
    }

    #[test]
    fn passive_areas_track_crossings_without_claiming_controls() {
        let mut input = Input::default();
        let area = Area(0., 0., 250., 500.);
        let gap = (105., 239.);
        let row = Action::Control(3);
        input.register(Area(12., 114., 226., 36.), row);
        assert!(!input.pointer_over(area));
        assert!(input.pointer_crossed(gap));
        assert!(!input.pointer_crossed((250., 239.)));
        input.begin_pointer_frame(gap);
        assert!(input.pointer_over(area));
        assert_eq!(input.hit(gap.0, gap.1), Action::None);
        assert_eq!(input.hit(36., 128.), row);
        assert_eq!(input.pointer_target(gap, 1.), (Action::None, None));
        assert!(!input.pointer_crossed((249.5, 499.5)));
        assert!(input.pointer_crossed((250., 239.)));
        assert!(input.pointer_crossed((-1., -1.)));

        // A nested area and a fitted layout each use the current scale.
        let inner = Area(20., 120., 100., 30.);
        assert!(!input.pointer_over(inner));
        let inside = content_point((18., 64.), 0.5);
        assert!(input.pointer_crossed(inside));
        input.begin_pointer_frame(inside);
        assert!(input.pointer_over(inner));
        assert!(!input.pointer_crossed((119., 149.)));
        assert!(input.pointer_crossed(gap));
        input.begin_pointer_frame((-1., -1.));
        assert!(!input.pointer_crossed(inside));
        assert!(!input.pointer_over(Area(-4., -4., 120., 180.)));
        assert!(!input.pointer_crossed((-1., -1.)));
        assert!(input.pointer_crossed((0., 0.)));
        assert!(!input.has_active_transitions());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn confirmation_restores_hit_regions_only_when_the_buffer_is_presented() {
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(800, 540, 2., Theme::default()).unwrap();
        let mut input = Input {
            resize_bounds: Some((400., 270.)),
            ..Input::default()
        };
        input.button(&mut frame, Area(12., 20., 96., 32.), 1, "Go", false);
        input.slider(&mut frame, Area(12., 72., 150., 32.), 2, 0.5, true);
        input.register_text(
            Area(12., 120., 160., 32.),
            3,
            TextLine::new(&frame, 16., LABEL, "abc", 0..3),
        );
        let buttons = input.buttons.clone();
        let tap = input.fields.tap(3, 28.).unwrap();
        assert!(InitialLayout::idle(&input));
        for y in [36., 88., 136.] {
            assert_ne!(input.hit(52., y), Action::None);
        }
        assert!(!input.pointer_over(Area(0., 0., 200., 270.)));
        let saved = InitialLayout::take(&mut input);
        // A scale confirmation can replay the pixels but still needs
        // to notice movement over a gap in the current layout.
        assert!(input.pointer_crossed((10., 190.)));
        for y in [36., 88., 136.] {
            assert_eq!(input.hit(52., y), Action::None);
        }
        assert!(input.buttons.is_empty() && input.sliders.is_empty());
        assert_eq!(input.fields.tap(3, 28.), None);
        assert!(input.resize_bounds.is_none());
        // Modifier events can arrive between configure and redraw.
        input.shift = true;
        saved.restore(&mut input);
        assert!(input.pointer_crossed((10., 190.)));
        assert!(!input.pointer_crossed((300., 190.)));
        assert!(input.shift);
        assert_eq!(input.buttons, buttons);
        assert_eq!(input.sliders[0].0, 2);
        assert_eq!(input.hit(52., 36.), Action::Control(1));
        assert_eq!(input.hit(52., 88.), Action::Control(2));
        assert_eq!(input.hit(52., 136.), Action::Control(3));
        assert_eq!(input.fields.tap(3, 28.), Some(tap));
        assert_eq!(input.resize_bounds, Some((400., 270.)));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn active_controls_disallow_first_frame_reuse() {
        let mut i = Input::default();
        assert!(InitialLayout::idle(&i));
        i.hover = Action::Control(1);
        assert!(!InitialLayout::idle(&i));
        i.hover = Action::None;
        i.focus = Action::Control(1);
        assert!(!InitialLayout::idle(&i));
        i.focus = Action::None;
        i.pressed = Action::Control(1);
        assert!(!InitialLayout::idle(&i));
        i.pressed = Action::None;
        i.sliding = Some((1, 0.25));
        assert!(!InitialLayout::idle(&i));
        i.sliding = None;
        i.fields.dragging = Some((1, 0));
        assert!(!InitialLayout::idle(&i));
        i.fields.cancel();
        i.ime.requested = Some((1, Area(20., 20., 2., 24.)));
        assert!(!InitialLayout::idle(&i));
        i.ime.requested = None;
        i.inactive = true;
        assert!(!InitialLayout::idle(&i));
        i.inactive = false;
        assert!(InitialLayout::idle(&i));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn first_double_buffer_keeps_layout_fit_and_does_not_rescale_twice() {
        use winit::dpi::PhysicalSize;
        for (w, h) in [(800, 540), (801, 501), (351, 399), (2048, 2048)] {
            let original = PhysicalSize::new(w, h);
            let (size, scale) = initial_buffer(original, 1.);
            assert_eq!(scale, 2.);
            assert_eq!(size, PhysicalSize::new(2 * w, 2 * h));
            assert_eq!(
                layout_fit(w, h, 1.),
                layout_fit(size.width, size.height, scale)
            );
            assert_eq!(initial_buffer(size, scale), (size, scale));
            assert_eq!(initial_buffer(original, 1.5), (original, 1.5));
        }
        for (w, h) in [(0, 500), (800, 0), (2049, 1), (1, 2049), (u32::MAX, 3)] {
            let size = PhysicalSize::new(w, h);
            assert_eq!(initial_buffer(size, 1.), (size, 1.));
        }
    }

    #[test]
    fn fitting_preserves_the_requested_density_when_possible() {
        for (width, height, scale) in [(360, 480, 1.), (450, 600, 1.25), (1600, 1000, 2.)] {
            assert_eq!(layout_fit(width, height, scale), 1.);
        }
        for (width, height, scale) in [(800, 700, 2.), (320, 600, 1.), (800, 700, 3.)] {
            let fit = layout_fit(width, height, scale);
            let (w, h) = content_point((width as f32 / scale, height as f32 / scale), fit);
            assert!(w >= 359.99 && h >= 479.99);
            assert!(w < 360.01 || h < 480.01);
        }
    }

    #[test]
    fn fitted_pointer_hits_the_drawn_control_in_surface_coordinates() {
        let fit = layout_fit(800, 700, 2.);
        let mut input = Input::default();
        input.register(Area(478., 346., 52., 44.), Action::Control(1));
        assert_eq!(input.hit(364., 268.), Action::None);
        let (x, y) = content_point((364., 268.), fit);
        assert_eq!(input.hit(x, y), Action::Control(1));
        assert!(content_point((-1., -1.), fit).0 < 0.);
    }

    #[test]
    fn title_gestures_skip_the_entire_controls_pill_and_client_actions() {
        let mut renderer = Renderer::new().unwrap();
        let mut input = Input::default();
        for width in [360., 800., 1280.] {
            let mut frame = renderer
                .frame(width as u32, 80, 1., Theme::default())
                .unwrap();
            input.chrome(&mut frame, width);
            input.register(Area(150., 6., 32., 28.), Action::Control(17));
            assert_eq!(input.hit(110., 17.), Action::Drag);
            assert_eq!(input.hit(167., 17.), Action::Control(17));
            assert_eq!(input.hit(width - 80., 17.), Action::Maximize);
            assert_eq!(input.hit(width - 65., 17.), Action::None);
            assert_eq!(input.hit(width - 50., 17.), Action::Minimize);
            assert_eq!(input.hit(width - 35., 17.), Action::None);
            assert_eq!(input.hit(width - 20., 17.), Action::Close);
        }
    }

    #[test]
    fn resize_targets_use_surface_units_and_leave_buttons_and_drags_alone() {
        let mut i = Input {
            resize_bounds: Some((400., 350.)),
            ..Input::default()
        };
        i.register(Area(0., 0., 800., 54.), Action::Drag);
        i.register(Area(766., 6., 28., 28.), Action::Close);
        // The layout is fitted to half size. Pointers are still in logical
        // surface units, including the five-unit band at the top.
        let top = (200., 4.);
        assert_eq!(
            i.pointer_target(top, 0.5),
            (Action::None, Some(ResizeDirection::North))
        );
        assert_eq!(i.pointer_target((200., 5.), 0.5), (Action::Drag, None));
        assert_eq!(i.pointer_target((392., 8.), 0.5), (Action::Close, None));
        assert_eq!(
            i.pointer_target((399., 8.), 0.5).1,
            Some(ResizeDirection::NorthEast)
        );
        i.pressed = Action::Control(3);
        assert_eq!(i.pointer_target(top, 0.5), (Action::Drag, None));
        i.pressed = Action::None;
        // Maximized, fullscreen and unpainted surfaces have no handles.
        i.resize_bounds = None;
        assert_eq!(i.pointer_target(top, 0.5), (Action::Drag, None));
        assert_eq!(i.pointer_target((399., 349.), 0.5), (Action::None, None));
    }

    #[test]
    fn both_glass_layers_reach_the_corners_only_in_expanded_windows() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            for detail in [None, Some(0.), Some(120.)] {
                for dark in [false, true] {
                    let theme = Theme {
                        dark,
                        ..Theme::default()
                    };
                    let mut draw = |mode: WindowMode| {
                        let mut frame = renderer
                            .frame((400. * scale) as u32, (300. * scale) as u32, scale, theme)
                            .unwrap();
                        frame.window_radius = mode.radius();
                        frame.window_glass(400., 300., detail);
                        frame.pixels
                    };
                    let normal = draw(WindowMode::Normal);
                    let large = draw(WindowMode::Maximized);
                    let full = draw(WindowMode::Fullscreen);
                    assert_eq!(large.data(), full.data());
                    assert_eq!(normal.data(), draw(WindowMode::Normal).data());
                    for x in [0, large.width() - 1] {
                        let side = large.pixel(x, 100).unwrap();
                        assert_ne!(side.alpha(), 0);
                        assert_eq!(normal.pixel(x, 100), Some(side));
                        for y in [0, large.height() - 1] {
                            assert_eq!(normal.pixel(x, y).unwrap().alpha(), 0);
                            assert_eq!(large.pixel(x, y), Some(side));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn maximize_artwork_tracks_the_configured_state_when_bundled() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 2.] {
            for dark in [false, true] {
                let mut draw = |mode| {
                    let mut frame = renderer
                        .frame(
                            (360. * scale) as u32,
                            (80. * scale) as u32,
                            scale,
                            Theme {
                                dark,
                                ..Theme::default()
                            },
                        )
                        .unwrap();
                    let mut input = Input {
                        mode,
                        ..Input::default()
                    };
                    input.chrome(&mut frame, 360.);
                    frame.pixels.data().to_vec()
                };
                let normal = draw(WindowMode::Normal);
                let large = draw(WindowMode::Maximized);
                assert_eq!(draw(WindowMode::Fullscreen), large);
                assert_eq!(draw(WindowMode::Normal), normal);
                assert_eq!(large != normal, renderer.icons.contains_key("collapse"));
            }
        }
    }

    #[test]
    fn slider_viewport_keeps_the_full_track_and_forgets_hidden_or_reused_drags() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [0.75, 1., 1.25, 2.] {
            let mut f = renderer
                .frame(
                    (360. * scale) as u32,
                    (240. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            let mut i = Input::default();
            i.slider(&mut f, Area(5., 15., 118., 32.), 1, 0.2, true);
            let view = Area(55., 75., 160., 70.);
            assert!(i.button_viewport(&mut f, view, |f, i| {
                i.slider(f, Area(2., -32., 150., 32.), 2, 0., true);
                i.slider(f, Area(-20., 6., 218., 32.), 3, 0.2, true);
                i.slider(f, Area(5., 46., 118., 32.), 4, 0.3, true);
            }));
            assert_eq!(i.hit(54., 90.), Action::None);
            assert_eq!(i.hit(55., 90.), Action::Control(3));
            assert_eq!(i.hit(215., 90.), Action::None);
            assert_eq!(i.hit(119., 145.), Action::None);
            assert_eq!(i.sliders.len(), 3);
            for (id, x, y) in [(1, 64., 31.), (3, 144., 90.), (4, 119., 135.)] {
                i.pressed = i.hit(x, y);
                assert!(i.slide(x));
                assert_eq!(i.slider_fraction(id), Some(0.5));
            }
            i.forget_buttons(|id| id == 3);
            assert_eq!(i.slider_fraction(4), Some(0.5));
            i.forget_buttons(|id| id == 4);
            assert_eq!(i.pressed, Action::None);
            assert_eq!(i.slider_fraction(4), None);
            i.pressed = i.hit(144., 90.);
            assert!(i.slide(144.));
            i.chrome(&mut f, 360.);
            assert!(i.button_viewport(&mut f, view, |f, i| {
                i.slider(f, Area(0., 70., 118., 32.), 3, 0.2, true);
            }));
            i.prune_missing_targets();
            assert_eq!(i.pressed, Action::None);
            assert_eq!(i.slider_fraction(3), None);
        }
    }

    #[test]
    fn slider_clamps_preview_and_cancels_when_disabled() {
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(420, 200, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        let area = Area(30., 80., 218., 30.);
        i.chrome(&mut f, 420.);
        i.slider(&mut f, area, 34, 0.25, true);
        i.pressed = i.hit(139., 90.);
        assert_eq!(i.pressed, Action::Control(34));
        assert!(i.slide(139.));
        assert_eq!(i.slider_fraction(34), Some(0.5));
        assert_eq!(i.slider_fraction(35), None);
        assert!(!i.slide(139.));
        assert!(i.slide(-10.));
        assert_eq!(i.slider_fraction(34), Some(0.));
        assert!(i.slide(310.));
        assert_eq!(i.slider_fraction(34), Some(1.));
        i.chrome(&mut f, 420.);
        assert_eq!(i.slider(&mut f, area, 34, 0.25, false), 0.25);
        i.prune_missing_targets();
        assert_eq!(i.pressed, Action::None);
        assert_eq!(i.slider_fraction(34), None);
        assert_eq!(i.hit(139., 90.), Action::None);
    }

    #[test]
    fn side_buttons_use_only_enabled_history_controls_without_a_drag() {
        let mut i = Input::default();
        let ids = (71, 72);
        let back = Action::Control(ids.0);
        let forward = Action::Control(ids.1);
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        i.chrome(&mut f, 360.);
        i.button(&mut f, Area(185., 6., 28., 28.), ids.0, "‹", false);
        assert_eq!(i.history_target(MouseButton::Back, ids), Some(back));
        assert_eq!(i.history_target(MouseButton::Forward, ids), None);
        assert_eq!(i.history_target(MouseButton::Middle, ids), None);
        i.pressed = Action::Control(9);
        assert_eq!(i.history_target(MouseButton::Back, ids), None);
        i.pressed = Action::None;
        i.sliding = Some((5, 0.5));
        assert_eq!(i.history_target(MouseButton::Back, ids), None);
        i.sliding = None;
        i.fields.dragging = Some((9, 0));
        assert_eq!(i.history_target(MouseButton::Back, ids), None);
        i.fields.dragging = None;
        i.inactive = true;
        assert_eq!(i.history_target(MouseButton::Back, ids), None);
        i.inactive = false;
        i.chrome(&mut f, 360.);
        i.button(&mut f, Area(217., 6., 28., 28.), ids.1, "›", false);
        assert_eq!(i.history_target(MouseButton::Forward, ids), Some(forward));
        assert_eq!(i.history_target(MouseButton::Back, ids), None);
    }

    #[test]
    fn space_commits_composed_text_only_in_a_focused_field() {
        let mut input = Input::default();
        let mut r = Renderer::new().unwrap();
        let frame = r.frame(360, 480, 1., Theme::default()).unwrap();
        input.register_text(
            Area(0., 0., 180., 30.),
            5,
            TextLine::new(&frame, 10., BODY, "Words", 0..5),
        );
        let plain = ModifiersState::empty();
        let shift = ModifiersState::SHIFT;
        let space = Some(Key::Named(NamedKey::Space));
        for focus in [Action::None, Action::Control(6)] {
            input.focus = focus;
            assert_eq!(input.space_key(Some("^"), plain), space);
            assert_eq!(input.space_key(None, plain), space);
        }
        input.focus = Action::Control(5);
        input.inactive = true;
        assert_eq!(input.space_key(Some("^"), plain), space);
        input.inactive = false;
        for mods in [plain, shift] {
            for s in ["'", "^", "¨", "~", "΅", "\u{a0}", "\u{2008}"] {
                assert_eq!(
                    input.space_key(Some(s), mods),
                    Some(Key::Character(s.into()))
                );
            }
            for s in ["", " ", "x\n"] {
                assert_eq!(input.space_key(Some(s), mods), space);
            }
            #[cfg(target_os = "linux")]
            assert_eq!(input.space_key(None, mods), None);
            #[cfg(not(target_os = "linux"))]
            assert_eq!(input.space_key(None, mods), space);
        }
        for mods in [
            ModifiersState::CONTROL,
            ModifiersState::SUPER,
            ModifiersState::ALT,
            ModifiersState::CONTROL | shift,
        ] {
            assert_eq!(input.space_key(Some("^"), mods), space);
            assert_eq!(input.space_key(None, mods), space);
        }
    }

    #[test]
    fn key_repeat_distinguishes_text_navigation_and_single_press_actions() {
        let mut input = Input::default();
        let mut r = Renderer::new().unwrap();
        let f = r.frame(360, 480, 1., Theme::default()).unwrap();
        input.register_text(
            Area(0., 0., 180., 30.),
            5,
            TextLine::new(&f, 10., BODY, "Words", 0..5),
        );
        for focus in [Action::None, Action::Control(5), Action::Control(6)] {
            input.focus = focus;
            for shortcut in [true, false] {
                input.shortcut = shortcut;
                for key in [
                    NamedKey::Enter,
                    NamedKey::Escape,
                    NamedKey::F5,
                    NamedKey::BrowserBack,
                    NamedKey::BrowserForward,
                ] {
                    assert!(!input.accepts_repeat(&Key::Named(key)));
                }
                for key in [
                    NamedKey::ArrowRight,
                    NamedKey::Backspace,
                    NamedKey::Delete,
                    NamedKey::PageDown,
                    NamedKey::Tab,
                ] {
                    assert!(input.accepts_repeat(&Key::Named(key)));
                }
                assert_eq!(
                    input.accepts_repeat(&Key::Named(NamedKey::Space)),
                    !shortcut && focus == Action::Control(5)
                );
                assert_eq!(input.accepts_repeat(&Key::Character("v".into())), !shortcut);
            }
        }
    }

    #[test]
    fn shortcut_repeats_stop_at_release_even_after_the_menu_or_modifier_is_gone() {
        use winit::keyboard::KeyCode;
        use ElementState::{Pressed, Released};

        let mut input = Input::default();
        let space = PhysicalKey::Code(KeyCode::Space);
        let paste = PhysicalKey::Code(KeyCode::KeyV);
        let letter = PhysicalKey::Code(KeyCode::KeyA);
        assert!(!input.ignore_repeat(space, Pressed, false, true));
        assert!(!input.ignore_repeat(paste, Pressed, false, true));
        assert!(input.ignore_repeat(space, Pressed, true, false));
        assert!(input.ignore_repeat(paste, Pressed, true, false));
        assert!(!input.ignore_repeat(letter, Pressed, true, false));
        assert!(!input.ignore_repeat(space, Released, false, false));
        assert!(!input.ignore_repeat(space, Pressed, false, false));
        assert!(!input.ignore_repeat(space, Pressed, true, false));
        assert!(input.ignore_repeat(paste, Pressed, true, false));
        // A new press also retires a stale entry if a release was missed.
        assert!(!input.ignore_repeat(paste, Pressed, false, false));
        assert!(!input.ignore_repeat(paste, Pressed, true, false));
        assert!(input.ignore_repeat(paste, Pressed, true, true));
        assert!(input.single_press.is_empty());
    }

    #[test]
    fn wheel_selects_one_page_per_vertical_step() {
        let mut scroll = PageScroll::default();
        let mut step = |x, y| {
            scroll.update(
                Instant::now(),
                MouseScrollDelta::LineDelta(x, y),
                TouchPhase::Moved,
                1.,
            )
        };
        assert_eq!(step(0., -1.), Some(NamedKey::PageDown));
        assert_eq!(step(0., 4.), Some(NamedKey::PageUp));
        assert_eq!(step(1., 0.), None);
        assert_eq!(step(1., -0.5), None);
        assert_eq!(step(0., f32::NAN), None);
        assert_eq!(step(0., -0.5), None);
        assert_eq!(step(0., 0.5), None);
        assert_eq!(step(0., 0.5), Some(NamedKey::PageUp));
    }

    #[test]
    fn touchpad_distances_follow_fitted_content_units_and_ignore_sideways_motion() {
        use TouchPhase::*;
        let delta = |x, y| MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(x, y));
        let scroll = PageScroll::vertical_pixels;
        for scale in [0.75, 1., 1.25, 2.] {
            assert_eq!(scroll(delta(1., -7.5 * scale), Started, scale), Some(7.5));
            assert_eq!(scroll(delta(0., 4. * scale), Moved, scale), Some(-4.));
        }
        for phase in [Ended, Cancelled] {
            assert_eq!(scroll(delta(0., 2.), phase, 1.), None);
        }
        for value in [0., f64::NAN, f64::INFINITY] {
            assert_eq!(scroll(delta(0., 2.), Moved, value), None);
            assert_eq!(scroll(delta(0., value), Moved, 1.), None);
        }
        assert_eq!(scroll(delta(1., 1.), Moved, 1.), None);
        assert_eq!(scroll(MouseScrollDelta::LineDelta(0., 1.), Moved, 1.), None);
    }

    #[test]
    fn touchpad_accumulates_logical_distance_only_within_a_gesture() {
        use TouchPhase::*;
        let now = Instant::now();
        for scale in [1., 1.25, 2.] {
            let mut scroll = PageScroll::default();
            let mut step = |ms, y, phase| {
                scroll.update(
                    now + Duration::from_millis(ms),
                    MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(0., y * scale)),
                    phase,
                    scale,
                )
            };
            assert_eq!(step(0, -60., Started), None);
            assert_eq!(step(5, -20., Moved), Some(NamedKey::PageDown));
            assert_eq!(step(10, -60., Moved), None);
            assert_eq!(step(15, 0., Ended), None);
            assert_eq!(step(20, -30., Moved), None);
            assert_eq!(step(500, -60., Moved), None);
            assert_eq!(step(510, 0., Cancelled), None);
            assert_eq!(step(520, -30., Moved), None);
        }
    }

    #[test]
    fn themed_buttons_use_contrasting_ink_in_both_modes() {
        for dark in [true, false] {
            assert_eq!(accent_ink(FILL.channel(dark)).channel(dark), WINDOW_INK.0);
            assert_eq!(accent_ink(WINDOW_INK.0), FILL);
            let mut r = Renderer::new().unwrap();
            let theme = Theme {
                dark,
                accent: Some(SUCCESS.0),
                ..Theme::default()
            };
            let mut frame = r.frame(180, 60, 1., theme).unwrap();
            Input::default().button(&mut frame, Area(0., 0., 150., 50.), 0, "Reduced", true);
            let p = frame.pixels.pixel(10, 25).unwrap();
            assert_eq!(
                [p.alpha(), p.red(), p.green(), p.blue()],
                SUCCESS.0.to_be_bytes()
            );
        }
    }

    #[test]
    fn smooth_hover_and_press_transitions_interpolate_and_settle() {
        let t0 = Instant::now();
        let theme = Theme::default();
        let mut input = Input::default();
        let btn = Action::Control(1);

        input.hover = btn;
        assert!(!input.sync_transitions(t0, theme));
        assert!(input.has_active_transitions());
        assert_eq!(input.highlight(btn), None);

        let mid_hover = t0 + Duration::from_millis(55);
        assert!(input.step_transitions(mid_hover, theme));
        let mid_pair = input.highlight(btn).unwrap();
        assert!(mid_pair.0 > 0 && mid_pair.0 < SURFACE_HOVER.0);

        let end_hover = t0 + MOTION_HOVER_IN;
        assert!(input.step_transitions(end_hover, theme));
        assert_eq!(input.highlight(btn), Some(SURFACE_HOVER));
        assert!(!input.has_active_transitions());
        // Further stepping once settled produces no visual changes or idle redraws.
        assert!(!input.step_transitions(end_hover + FRAME_STEP, theme));

        input.pressed = btn;
        assert!(!input.sync_transitions(end_hover, theme));
        assert!(input.has_active_transitions());
        assert!(input.step_transitions(end_hover + Duration::from_millis(32), theme));
        let mid_press = input.highlight(btn).unwrap();
        assert!(mid_press.0 > SURFACE_HOVER.0 && mid_press.0 < SURFACE_PRESSED.0);

        let end_press = end_hover + MOTION_PRESS_IN;
        assert!(input.step_transitions(end_press, theme));
        assert_eq!(input.highlight(btn), Some(SURFACE_PRESSED));
        assert!(!input.has_active_transitions());

        input.pressed = Action::None;
        assert!(!input.sync_transitions(end_press, theme));
        assert!(input.has_active_transitions());
        let end_release = end_press + MOTION_PRESS_OUT;
        let _ = input.step_transitions(end_release, theme);
        assert_eq!(input.highlight(btn), Some(SURFACE_HOVER));
        assert!(!input.has_active_transitions());

        input.hover = Action::None;
        assert!(!input.sync_transitions(end_release, theme));
        assert!(input.has_active_transitions());
        let end_out = end_release + MOTION_HOVER_OUT;
        let _ = input.step_transitions(end_out, theme);
        assert_eq!(input.highlight(btn), None);
        assert!(!input.has_active_transitions());
        assert!(input.motions.is_empty());
    }

    #[test]
    fn reduced_motion_snaps_immediately_with_zero_active_transitions() {
        let t0 = Instant::now();
        let reduced = Theme {
            dark: true,
            reduced: true,
            ..Theme::default()
        };
        let mut input = Input::default();
        let btn = Action::Close;

        input.hover = btn;
        assert!(input.sync_transitions(t0, reduced));
        assert_eq!(input.highlight(btn), Some(SURFACE_HOVER));
        assert!(!input.has_active_transitions());

        input.pressed = btn;
        assert!(input.sync_transitions(t0, reduced));
        assert_eq!(input.highlight(btn), Some(SURFACE_PRESSED));
        assert!(!input.has_active_transitions());

        input.hover = Action::None;
        input.pressed = Action::None;
        assert!(input.sync_transitions(t0, reduced));
        assert_eq!(input.highlight(btn), None);
        assert!(!input.has_active_transitions());
        assert!(input.motions.is_empty());
    }

    #[test]
    fn mid_transition_enabling_reduced_motion_snaps_and_stops_animation() {
        let t0 = Instant::now();
        let normal = Theme::default();
        let reduced = Theme {
            reduced: true,
            ..Theme::default()
        };
        let mut input = Input::default();
        let btn = Action::Control(3);

        input.hover = btn;
        let _ = input.sync_transitions(t0, normal);
        assert!(input.step_transitions(t0 + Duration::from_millis(32), normal));
        assert!(input.has_active_transitions());

        assert!(input.sync_transitions(t0 + Duration::from_millis(32), reduced));
        assert_eq!(input.highlight(btn), Some(SURFACE_HOVER));
        assert!(!input.has_active_transitions());
    }

    #[test]
    fn non_interactive_and_removed_targets_suppress_idle_redraws() {
        let t0 = Instant::now();
        let theme = Theme::default();
        let mut input = Input {
            hover: Action::Drag,
            ..Input::default()
        };

        // Moving between empty canvas and titlebar drag produces no transition or highlight.
        assert!(!input.sync_transitions(t0, theme));
        assert!(!input.has_active_transitions());
        assert_eq!(input.highlight(Action::Drag), None);
        assert_eq!(input.highlight(Action::None), None);

        // Removing a mid-transition target prunes it immediately.
        let btn = Action::Control(9);
        input.register(Area(0., 0., 40., 24.), btn);
        input.hover = btn;
        let _ = input.sync_transitions(t0, theme);
        assert!(input.has_active_transitions());
        input.targets.clear();
        input.prune_missing_targets();
        assert!(!input.has_active_transitions());
        assert!(input.motions.is_empty());
    }

    #[test]
    fn direct_input_mutation_without_clock_remains_compatible() {
        let mut input = Input::default();
        let btn = Action::Control(7);
        input.hover = btn;
        assert_eq!(input.highlight(btn), Some(SURFACE_HOVER));
        input.pressed = btn;
        assert_eq!(input.highlight(btn), Some(SURFACE_PRESSED));
        input.hover = Action::None;
        assert_eq!(input.highlight(btn), None);
    }

    #[test]
    fn frame_scheduler_coalesces_redraws_and_sleeps_when_idle() {
        let t0 = Instant::now();
        let mut sched = FrameScheduler::new(t0);
        sched.next_check = t0 + POLL_INTERVAL;

        assert!(sched.request_redraw());
        assert!(!sched.request_redraw());
        sched.schedule_frame(t0);
        assert_eq!(sched.next_frame, None);

        sched.begin_paint();
        sched.finish_paint(t0, true);
        assert_eq!(sched.next_frame, Some(t0 + FRAME_STEP));
        assert_eq!(sched.next_wakeup(), t0 + FRAME_STEP);

        sched.begin_paint();
        sched.finish_paint(t0 + FRAME_STEP, false);
        assert_eq!(sched.next_frame, None);
        assert_eq!(sched.next_wakeup(), t0 + POLL_INTERVAL);
    }

    #[test]
    fn interrupted_hover_reverses_smoothly_without_jumping() {
        let t0 = Instant::now();
        let theme = Theme::default();
        let mut input = Input::default();
        let a = Action::Control(1);
        let b = Action::Control(2);

        input.hover = a;
        let _ = input.sync_transitions(t0, theme);
        let t1 = t0 + Duration::from_millis(40);
        assert!(input.step_transitions(t1, theme));
        let a_peak = input.highlight(a).unwrap().0;
        assert!(a_peak > 0 && a_peak < SURFACE_HOVER.0);

        // Moving to B starts B fading in while A reverses smoothly from its current alpha.
        input.hover = b;
        let _ = input.sync_transitions(t1, theme);
        assert_eq!(input.highlight(a).unwrap().0, a_peak);
        assert!(input.has_active_transitions());

        let t2 = t1 + Duration::from_millis(32);
        assert!(input.step_transitions(t2, theme));
        let a_after = input.highlight(a).map_or(0, |p| p.0);
        let b_after = input.highlight(b).map_or(0, |p| p.0);
        assert!(a_after < a_peak);
        assert!(b_after > 0);
    }

    #[test]
    fn keyboard_navigation_discards_only_a_displaced_control_press() {
        let mut i = Input::default();
        for n in 1..=3 {
            i.register(Area(n as f32, 0., 1., 1.), Action::Control(n));
        }
        for back in [false, true] {
            i.focus = Action::Control(2);
            let previous = i.focus;
            i.pressed = Action::Control(1);
            i.cancel_displaced_press(previous);
            assert_eq!(i.pressed, Action::Control(1));
            i.traverse(back);
            i.cancel_displaced_press(previous);
            assert_eq!(i.pressed, Action::None);
            assert_eq!(i.focus, Action::Control(if back { 1 } else { 3 }));
        }
        i.pressed = Action::Drag;
        i.cancel_displaced_press(Action::None);
        assert_eq!(i.pressed, Action::Drag);
    }

    #[test]
    fn grid_navigation_uses_painted_cells_and_consumes_edges() {
        let mut input = Input::default();
        // The middle choice in the second row is disabled. A section
        // immediately underneath also has a control in the same column.
        for n in [17, 15, 11, 12, 10, 13, 18, 20] {
            let x = ((n - 10) % 3) as f32;
            let y = ((n - 10) / 3) as f32;
            input.register(Area(x, y, 1., 1.), Action::Control(n));
        }
        input.focus = Action::Control(11);
        let grid = |input: &mut Input, key| input.navigate_grid(key, 10..19);
        for (key, id) in [
            (NamedKey::ArrowDown, 17),
            (NamedKey::ArrowDown, 17),
            (NamedKey::ArrowUp, 11),
            (NamedKey::ArrowRight, 12),
            (NamedKey::ArrowRight, 12),
            (NamedKey::ArrowDown, 15),
            (NamedKey::ArrowLeft, 13),
            (NamedKey::ArrowLeft, 13),
            (NamedKey::End, 18),
            (NamedKey::Home, 10),
        ] {
            assert!(grid(&mut input, key));
            assert_eq!(input.focus, Action::Control(id));
        }
        assert!(!grid(&mut input, NamedKey::Enter));
        assert!(!grid(&mut input, NamedKey::Space));
        assert!(!grid(&mut input, NamedKey::Tab));
    }

    #[test]
    fn choice_keys_skip_gaps_and_never_leave_the_presented_row() {
        let mut input = Input {
            focus: Action::Control(11),
            pressed: Action::Control(10),
            ..Input::default()
        };
        for n in [10, 13, 11, 14] {
            input.register(Area(n as f32, 0., 1., 1.), Action::Control(n));
        }
        let key = |input: &mut Input, k| input.choice_key(k, 11..14);
        assert_eq!(key(&mut input, NamedKey::ArrowRight), None);
        assert_eq!(input.focus, Action::Control(13));
        assert_eq!(input.pressed, Action::None);
        assert_eq!(key(&mut input, NamedKey::ArrowRight), None);
        assert_eq!(key(&mut input, NamedKey::Space), Some(13));
        assert_eq!(key(&mut input, NamedKey::ArrowLeft), None);
        assert_eq!(key(&mut input, NamedKey::ArrowLeft), None);
        assert_eq!(input.focus, Action::Control(11));
        for id in [10, 12, 14] {
            input.focus = Action::Control(id);
            assert_eq!(key(&mut input, NamedKey::ArrowRight), None);
            assert_eq!(key(&mut input, NamedKey::Space), None);
            assert_eq!(input.focus, Action::Control(id));
        }
    }

    #[test]
    fn preset_keys_jump_to_available_ends_without_selecting_them() {
        let mut input = Input {
            focus: Action::Control(13),
            pressed: Action::Control(10),
            ..Input::default()
        };
        for n in [10, 14, 13, 12, 16] {
            input.register(Area(n as f32, 0., 1., 1.), Action::Control(n));
        }
        for (key, end) in [(NamedKey::Home, 12), (NamedKey::End, 14)] {
            assert_eq!(input.choice_key(key, 11..16), None);
            assert_eq!(input.focus, Action::Control(end));
            assert_eq!(input.pressed, Action::None);
            input.pressed = Action::Control(10);
            assert_eq!(input.choice_key(key, 11..16), None);
            assert_eq!(input.pressed, Action::Control(10));
        }
        input.focus = Action::Control(11);
        assert_eq!(input.choice_key(NamedKey::End, 11..16), None);
        assert_eq!(input.focus, Action::Control(11));
        assert_eq!(input.pressed, Action::Control(10));
    }

    #[test]
    fn modified_choice_keys_do_not_change_focus_or_cancel_a_press() {
        let mut input = Input {
            focus: Action::Control(1),
            pressed: Action::Control(2),
            ..Input::default()
        };
        for n in 1..=2 {
            input.register(Area(n as f32, 0., 1., 1.), Action::Control(n));
        }
        for (shift, shortcut) in [(true, false), (false, true)] {
            input.shift = shift;
            input.shortcut = shortcut;
            for key in [
                NamedKey::ArrowRight,
                NamedKey::Home,
                NamedKey::End,
                NamedKey::Space,
            ] {
                assert_eq!(input.choice_key(key, 1..3), None);
                assert_eq!(input.focus, Action::Control(1));
                assert_eq!(input.pressed, Action::Control(2));
            }
        }
        input.shortcut = false;
        assert_eq!(input.choice_key(NamedKey::Space, 1..3), Some(1));
        assert_eq!(input.pressed, Action::None);
    }

    #[test]
    fn replacing_buttons_forgets_old_feedback_and_preserves_unrelated_motion() {
        let row = Action::Control(1);
        let footer = Action::Control(2);
        let mut input = Input {
            buttons: vec![row, footer],
            focus: footer,
            hover: row,
            pressed: row,
            ..Input::default()
        };
        let theme = Theme::default();
        let start = Instant::now();
        input.sync_transitions(start, theme);
        let mid = start + MOTION_HOVER_IN / 2;
        input.step_transitions(mid, theme);
        let ring = input.ring_opacity(footer);
        assert!(ring > 0. && ring < 1.);
        assert!(input.highlight(row).is_some());
        input.forget_buttons(|id| id == 1);
        assert_eq!(input.hover, Action::None);
        assert_eq!(input.pressed, Action::None);
        assert!(input.highlight(row).is_none());
        assert_eq!(input.focus, footer);
        assert_eq!(input.ring_opacity(footer), ring);
        assert!(input.step_transitions(start + MOTION_HOVER_IN, theme));
        assert_eq!(input.ring_opacity(footer), 1.);
        assert!(input.highlight(row).is_none());
    }

    #[test]
    fn button_focus_fades_reverses_and_respects_an_inactive_window() {
        let a = Action::Control(1);
        let b = Action::Control(2);
        let mut input = Input {
            buttons: vec![a, b],
            focus: a,
            ..Input::default()
        };
        let theme = Theme::default();
        let reduced = Theme {
            reduced: true,
            ..theme
        };
        let start = Instant::now();
        assert!(!input.sync_transitions(start, theme));
        assert!(input.has_active_transitions());
        assert_eq!(input.ring_opacity(a), 0.);
        let half = start + MOTION_HOVER_IN / 2;
        assert!(input.step_transitions(half, theme));
        let visible = input.ring_opacity(a);
        assert!(visible > 0. && visible < 1.);
        input.focus = b;
        input.sync_transitions(half, theme);
        assert_eq!(input.ring_opacity(a), visible);
        assert_eq!(input.ring_opacity(b), 0.);
        let later = half + MOTION_PRESS_IN / 3;
        assert!(input.step_transitions(later, theme));
        assert!(input.ring_opacity(a) < visible && input.ring_opacity(b) > 0.);
        assert!(input.sync_transitions(later, reduced));
        assert!(!input.has_active_transitions());
        assert_eq!(input.ring_opacity(a), 0.);
        assert_eq!(input.ring_opacity(b), 1.);
        input.inactive = true;
        assert!(input.sync_transitions(later, reduced));
        assert_eq!(input.ring_opacity(b), 0.);
        assert_eq!(input.focus, b);
        input.inactive = false;
        input.sync_transitions(later, theme);
        assert!(input.step_transitions(later + MOTION_HOVER_IN, theme));
        assert_eq!(input.ring_opacity(b), 1.);
        assert!(!input.has_active_transitions());
        input.focus = Action::None;
        let end = later + MOTION_HOVER_IN;
        input.sync_transitions(end, theme);
        assert!(input.step_transitions(end + MOTION_PRESS_IN, theme));
        assert_eq!(input.ring_opacity(b), 0.);
        assert!(input.motions.is_empty());
    }

    #[test]
    fn last_fraction_of_ring_opacity_requests_a_present_before_idle() {
        let action = Action::Control(7);
        let mut input = Input {
            buttons: vec![action],
            focus: action,
            ..Input::default()
        };
        let start = Instant::now();
        let theme = Theme::default();
        input.sync_transitions(start, theme);
        // Cubic easing is already above 254.5/255 after 90% of the time.
        // The renderer still sees a fractional alpha at that point.
        assert!(input.step_transitions(start + MOTION_HOVER_IN * 9 / 10, theme));
        assert!(input.ring_opacity(action) < 1.);
        assert!(input.step_transitions(start + MOTION_HOVER_IN, theme));
        assert_eq!(input.ring_opacity(action), 1.);
        assert!(!input.has_active_transitions());
    }

    #[test]
    fn rings_are_outside_button_hits_and_disabled_buttons_never_keep_one() {
        let mut renderer = Renderer::new().unwrap();
        let area = Area(12., 64., 108., 32.);
        let focused = Action::Control(12);
        for scale in [1., 1.25, 2.] {
            for (dark, high_contrast, accent) in [
                (false, false, None),
                (true, false, None),
                (false, false, Some(FILL.0)),
                (true, false, Some(WINDOW_INK.0)),
                (false, true, Some(FILL.0)),
                (true, true, Some(WINDOW_INK.0)),
            ] {
                let theme = Theme {
                    dark,
                    high_contrast,
                    accent,
                    ..Theme::default()
                };
                let mut input = Input {
                    focus: focused,
                    ..Input::default()
                };
                let mut draw = |input: &mut Input, enabled: bool, primary: bool| {
                    let mut f = renderer
                        .frame((132. * scale) as u32, (108. * scale) as u32, scale, theme)
                        .unwrap();
                    f.pixels.fill(theme.color(SURFACE_CANVAS));
                    input.chrome(&mut f, 132.);
                    input.button_enabled(&mut f, area, 12, "Save", primary, enabled);
                    let sample = |y: f32| {
                        f.pixels
                            .pixel((34. * scale) as u32, (y * scale) as u32)
                            .unwrap()
                    };
                    [sample(60.), sample(63.), sample(64.), sample(70.)]
                };
                for primary in [false, true] {
                    let [surface, ring, edge, inside] = draw(&mut input, true, primary);
                    assert_eq!(input.hit(34., 63.), Action::None);
                    assert_eq!(input.hit(34., 64.), focused);
                    assert_ne!(surface, ring);
                    if primary {
                        assert_ne!(edge, inside);
                    }
                    input.sync_transitions(Instant::now(), theme);
                    assert_eq!(input.ring_opacity(focused), 1.);
                    assert!(!input.has_active_transitions());
                    // The ordinary hairline also covers part of the first
                    // outside pixel. Compare with the same disabled button.
                    let disabled = draw(&mut input, false, primary);
                    assert_ne!(disabled[1], ring);
                    assert_eq!(disabled, draw(&mut Input::default(), false, primary));
                    assert_eq!(input.hit(34., 64.), Action::None);
                    input.prune_missing_targets();
                    assert!(input.motions.is_empty());
                }
            }
        }
    }

    #[test]
    fn button_and_chrome_render_smooth_and_reduced_motion_highlights() {
        let mut r = Renderer::new().unwrap();
        let t0 = Instant::now();
        let area = Area(8., 44., 80., 32.);
        let btn = Action::Control(1);

        let sample_luma = |r: &mut Renderer, input: &mut Input, theme: Theme| -> u8 {
            let mut f = r.frame(140, 96, 1., theme).unwrap();
            f.pixels.fill(theme.color(SURFACE_CANVAS));
            input.chrome(&mut f, 140.);
            input.button(&mut f, area, 1, "OK", false);
            // Sample inside the button background away from the centered label.
            f.pixels.pixel(14, 50).unwrap().red()
        };

        // Light mode: idle > mid-hover > full-hover > full-press (darkening wash).
        let light = Theme::default();
        let mut input = Input::default();
        let idle = sample_luma(&mut r, &mut input, light);
        input.hover = btn;
        let _ = input.sync_transitions(t0, light);
        assert!(input.step_transitions(t0 + Duration::from_millis(55), light));
        let mid_hover = sample_luma(&mut r, &mut input, light);
        assert!(input.step_transitions(t0 + MOTION_HOVER_IN, light));
        let full_hover = sample_luma(&mut r, &mut input, light);
        input.pressed = btn;
        let _ = input.sync_transitions(t0 + MOTION_HOVER_IN, light);
        assert!(input.step_transitions(t0 + MOTION_HOVER_IN + MOTION_PRESS_IN, light));
        let full_press = sample_luma(&mut r, &mut input, light);
        assert!(idle > mid_hover && mid_hover > full_hover && full_hover > full_press);

        // Dark mode with reduced motion: immediate brightening wash with no active transitions.
        let dark_reduced = Theme {
            dark: true,
            reduced: true,
            ..Theme::default()
        };
        let mut dark_input = Input::default();
        let dark_idle = sample_luma(&mut r, &mut dark_input, dark_reduced);
        dark_input.hover = btn;
        assert!(dark_input.sync_transitions(t0, dark_reduced));
        assert!(!dark_input.has_active_transitions());
        let dark_hover = sample_luma(&mut r, &mut dark_input, dark_reduced);
        dark_input.pressed = btn;
        assert!(dark_input.sync_transitions(t0, dark_reduced));
        assert!(!dark_input.has_active_transitions());
        let dark_press = sample_luma(&mut r, &mut dark_input, dark_reduced);
        assert!(dark_idle < dark_hover && dark_hover < dark_press);
    }
}
