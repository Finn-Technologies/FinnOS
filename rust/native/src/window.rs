//! Event-driven redraws with smooth hover/press transitions and idle suppression.
mod text;
use super::{tokens::*, Area, Frame, Renderer, Theme};
use resvg::tiny_skia::Pixmap;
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

fn accent_ink(background: u32) -> Pair {
    let luminance = super::contrast::luminance(background);
    // Pick whichever ink gives higher contrast on the user's actual swatch.
    if (luminance + 0.05).powi(2) > 0.05 * 1.05 {
        Pair(WINDOW_INK.0, WINDOW_INK.0)
    } else {
        FILL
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
}
impl ControlMotion {
    fn is_active(&self) -> bool {
        self.hover.is_active() || self.press.is_active()
    }
    fn is_idle(&self) -> bool {
        !self.is_active() && self.hover.value <= 1e-4 && self.press.value <= 1e-4
    }
    fn highlight(&self, dark: bool) -> Option<Pair> {
        if self.hover.value <= 1e-4 && self.press.value <= 1e-4 {
            return None;
        }
        let base = SURFACE_HOVER.scale_alpha(self.hover.value);
        let pair = base.lerp(SURFACE_PRESSED, self.press.value);
        ((pair.channel(dark) >> 24) != 0).then_some(pair)
    }
    fn visible_argb(&self, dark: bool) -> Option<u32> {
        self.highlight(dark).map(|pair| pair.channel(dark))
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
#[derive(Default, Debug)]
pub struct Input {
    pub hover: Action,
    pub pressed: Action,
    pub focus: Action,
    pub shortcut: bool,
    pub shift: bool,
    clipboard_available: bool,
    pending_copy: Option<String>,
    #[cfg(target_os = "linux")]
    pending_paste: Option<(usize, usize)>,
    requested_width: Option<u32>,
    targets: Vec<(Area, Action)>,
    sliders: Vec<(usize, Area)>,
    fields: text::Fields,
    sliding: Option<(usize, f32)>,
    motions: Vec<(Action, ControlMotion)>,
    tracked_hover: Action,
    tracked_pressed: Action,
    dark: bool,
    last_step: Option<Instant>,
}
impl Input {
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
            return if self.hover == action && self.pressed == action {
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
    /// Updates hover/press transition targets from self.hover and self.pressed.
    /// Returns true when any control highlight changes immediately.
    pub fn sync_transitions(&mut self, now: Instant, theme: Theme) -> bool {
        let mut visual_changed = self.step_transitions(now, theme);
        self.dark = theme.dark;
        let active_hover = self.hover.is_interactive().then_some(self.hover);
        let active_press =
            (self.hover.is_interactive() && self.pressed == self.hover).then_some(self.pressed);

        if let Some(action) = active_hover {
            if !self.motions.iter().any(|(a, _)| *a == action) {
                self.motions.push((action, ControlMotion::default()));
            }
        }
        if let Some(action) = active_press {
            if !self.motions.iter().any(|(a, _)| *a == action) {
                self.motions.push((action, ControlMotion::default()));
            }
        }

        for (action, motion) in &mut self.motions {
            let before = motion.visible_argb(theme.dark);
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

            if motion.visible_argb(theme.dark) != before {
                visual_changed = true;
            }
        }

        self.motions.retain(|(_, m)| !m.is_idle());
        self.tracked_hover = self.hover;
        self.tracked_pressed = self.pressed;
        self.last_step = self.has_active_transitions().then_some(now);
        visual_changed
    }
    /// Advances in-flight hover/press transitions to now.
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
            let before = motion.visible_argb(theme.dark);
            motion.hover.advance(dt, theme.reduced);
            motion.press.advance(dt, theme.reduced);
            if motion.visible_argb(theme.dark) != before {
                visual_changed = true;
            }
        }
        self.motions.retain(|(_, m)| !m.is_idle());
        self.last_step = self.has_active_transitions().then_some(now);
        visual_changed
    }
    fn prune_missing_targets(&mut self) {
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
        let action = Action::Control(id);
        if enabled {
            self.register(area, action);
        }
        let edge = if enabled && self.focus == action {
            f.theme.focus()
        } else {
            HAIR_SOFT
        };
        let fill = if emphasis { f.theme.focus() } else { TILE };
        f.rect(area, R_SM, fill, Some(edge));
        if let Some(fill) = self.highlight(action).filter(|_| enabled) {
            f.rect(area, R_SM, fill, None)
        }
        let size = if caption.chars().count() == 1 {
            SECTION
        } else if f.measure(caption, BODY) <= area.2 - 8. {
            BODY
        } else {
            LABEL
        };
        let len = f.measure(caption, size).min(area.2 - 8.);
        f.label(
            caption,
            area.0 + (area.2 - len) * 0.5,
            area.1 + area.3 * 0.5,
            size,
            area.2 - 8.,
            if emphasis {
                accent_ink(fill.channel(f.theme.dark))
            } else if !enabled {
                WINDOW_CAPTION
            } else {
                WINDOW_INK
            },
        );
    }
    pub fn chrome(&mut self, f: &mut Frame, width: f32) {
        self.targets.clear();
        self.sliders.clear();
        self.fields.clear();
        self.register(Area(0., 0., width, 54.), Action::Drag);
        let x = width - 94.;
        f.card(Area(x, 6., 88., 28.), false);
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
            f.icon(icon, left + 4., 10.);
        }
    }
}

pub trait Client {
    /// The window's localized title may change while its app ID stays fixed.
    fn window_title(&self) -> Option<&'static str> {
        None
    }

    fn wants_clipboard(&self) -> bool {
        false
    }
    fn wants_paste(&self) -> bool {
        false
    }
    fn paste(&mut self, _control: usize, _text: &str) {}
    fn select_text(&mut self, _control: usize, _selection: TextSelection) {}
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
                let pixels = 80. * scale;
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
    next_check: Instant,
    next_frame: Option<Instant>,
    redraw_pending: bool,
}
impl FrameScheduler {
    fn new(now: Instant) -> Self {
        Self {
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

struct App<C> {
    client: C,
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
    fit: f32,
    cursor: (f32, f32),
    scroll: PageScroll,
    modified: bool,
    theme: Theme,
    scheduler: FrameScheduler,
    error: Option<Box<dyn Error>>,
}
type Result<T> = std::result::Result<T, Box<dyn Error>>;
pub fn run(title: &'static str, client: impl Client) -> Result<()> {
    let now = Instant::now();
    let mut app = App {
        client,
        renderer: Renderer::new()?,
        input: Input::default(),
        title,
        window: None,
        surface: None,
        #[cfg(not(target_os = "linux"))]
        surface_size: (0, 0),
        pixels: None,
        fit: 1.,
        cursor: (-1., -1.),
        scroll: PageScroll::default(),
        modified: false,
        theme: Theme::load(),
        scheduler: FrameScheduler::new(now),
        error: None,
    };
    EventLoop::new()?.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}
impl<C: Client> App<C> {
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
            )?;
            self.input.clipboard_available = presenter.clipboard().is_some();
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
    fn paint(&mut self, win: &Window) -> Result<()> {
        self.scheduler.begin_paint();
        if self.surface.is_none() {
            return Ok(());
        }
        let size = win.inner_size();
        let (Some(w), Some(h)) = (
            std::num::NonZeroU32::new(size.width),
            std::num::NonZeroU32::new(size.height),
        ) else {
            return Ok(());
        };
        let now = Instant::now();
        let _ = self.input.step_transitions(now, self.theme);
        let surface_scale = win.scale_factor() as f32;
        self.fit = layout_fit(w.get(), h.get(), surface_scale);
        let scale = surface_scale * self.fit;
        let pixmap = match self.pixels.take() {
            Some(px) if px.width() == w.get() && px.height() == h.get() => px,
            _ => Pixmap::new(w.get(), h.get()).ok_or("Cannot allocate frame")?,
        };
        let mut f = self
            .renderer
            .frame_with(pixmap, scale, self.theme)
            .ok_or("Cannot allocate frame")?;
        // An unblurred desktop under small text makes the content unreadable.
        #[cfg(target_os = "linux")]
        if self.surface.as_ref().is_some_and(|s| s.blur_supported()) {
            f.pixels.data_mut().fill(0);
        } else {
            f.pixels.data_mut().fill(0);
            f.rect(
                Area(0., 0., w.get() as f32 / scale, h.get() as f32 / scale),
                R_LG,
                SURFACE_CANVAS,
                None,
            );
        }
        #[cfg(not(target_os = "linux"))]
        f.pixels.fill(self.theme.color(SURFACE_CANVAS));
        self.client.paint(
            &mut f,
            &mut self.input,
            w.get() as f32 / scale,
            h.get() as f32 / scale,
        );
        let pixels = f.pixels;
        // A filter or resize can move a target without a pointer event.
        let (x, y) = content_point(self.cursor, self.fit);
        let hover = self.input.hit(x, y);
        if self.input.hover != hover {
            win.set_cursor(if self.input.fields.contains(hover) {
                CursorIcon::Text
            } else {
                CursorIcon::Default
            });
            self.input.hover = hover;
            if self.input.sync_transitions(now, self.theme) {
                self.request_redraw(win);
            }
        }
        self.input.prune_missing_targets();
        if !self.input.targets.iter().any(|t| t.1 == self.input.focus) {
            self.input.focus = Action::None;
        }
        self.scheduler
            .finish_paint(now, self.input.has_active_transitions());
        let Some(surface) = self.surface.as_mut() else {
            return Ok(());
        };
        #[cfg(target_os = "linux")]
        surface.present(&pixels, surface_scale, self.fit)?;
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
}
impl<C: Client> ApplicationHandler for App<C> {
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
            let pending = surface.paste_pending();
            if let Some((control, text)) = reply {
                if self.input.focus == Action::Control(control) {
                    self.client.paste(control, &text);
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
        let polled = (due || self.client.work_pending()) && self.client.poll();
        if due || polled {
            self.scheduler.next_check = now + POLL_INTERVAL;
            let theme = Theme::load();
            let theme_changed = theme != self.theme;
            if theme_changed {
                self.theme = theme;
                let _ = self.input.sync_transitions(now, self.theme);
                if !self.input.has_active_transitions() {
                    self.scheduler.clear_frame();
                }
            }
            if polled || theme_changed {
                if let Some(w) = self.window.clone() {
                    if let Some(title) = self.client.window_title().filter(|&s| s != self.title) {
                        self.title = title;
                        w.set_title(title);
                    }
                    self.request_redraw(&w);
                }
            }
        }
        if let Some(frame_at) = self.scheduler.next_frame {
            if !self.input.has_active_transitions() {
                self.scheduler.clear_frame();
            } else if now >= frame_at {
                self.scheduler.clear_frame();
                let visual_changed = self.input.step_transitions(now, self.theme);
                if visual_changed {
                    if let Some(w) = self.window.clone() {
                        self.request_redraw(&w);
                    }
                } else if self.input.has_active_transitions() {
                    self.scheduler.schedule_frame(now);
                }
            }
        }
        let wake = self.scheduler.next_wakeup();
        events.set_control_flow(ControlFlow::WaitUntil(
            if self.client.work_pending() || paste_pending {
                wake.min(now + FRAME_STEP)
            } else {
                wake
            },
        ))
    }
    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(win) = self.window.clone() else {
            return;
        };
        let now = Instant::now();
        let theme = self.theme;
        let cursor = content_point(self.cursor, self.fit);
        let i = &mut self.input;
        #[cfg(target_os = "linux")]
        if matches!(
            event,
            WindowEvent::Focused(false)
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Resized(_)
        ) || matches!(&event,WindowEvent::KeyboardInput{event,..} if event.state.is_pressed())
        {
            if let Some(surface) = self.surface.as_mut() {
                surface.cancel_paste();
            }
        }
        let redraw = match event {
            WindowEvent::CloseRequested => {
                events.exit();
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
                self.scroll = PageScroll::default();
                // Ignore pointer presses between configure and repaint. The
                // old hit targets may now be under entirely different controls.
                i.targets.clear();
                i.sliders.clear();
                i.fields.clear();
                i.fields.cancel();
                i.sliding = None;
                i.pressed = Action::None;
                i.hover = Action::None;
                win.set_cursor(CursorIcon::Default);
                let _ = i.sync_transitions(now, theme);
                true
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(win.scale_factor());
                self.cursor = (p.x, p.y);
                let (x, y) = content_point(self.cursor, self.fit);
                let mut dragging = i.slide(x);
                if let Some((id, selection)) = i.fields.drag(x) {
                    self.client.select_text(id, selection);
                    dragging = true;
                }
                let next = i.hit(x, y);
                if !dragging && next == i.hover {
                    return;
                }
                if next != i.hover {
                    win.set_cursor(if i.fields.contains(next) {
                        CursorIcon::Text
                    } else {
                        CursorIcon::Default
                    });
                }
                i.hover = next;
                i.sync_transitions(now, theme) || dragging
            }
            WindowEvent::Focused(false) => {
                self.scroll = PageScroll::default();
                i.fields.cancel();
                self.modified = false;
                i.shift = false;
                i.shortcut = false;
                i.pressed = Action::None;
                let cancelled = i.sliding.take().is_some();
                i.sync_transitions(now, theme) || cancelled
            }
            WindowEvent::CursorLeft { .. } => {
                self.scroll = PageScroll::default();
                i.fields.cancel();
                win.set_cursor(CursorIcon::Default);
                self.cursor = (-1., -1.);
                i.hover = Action::None;
                i.pressed = Action::None;
                let cancelled = i.sliding.take().is_some();
                i.sync_transitions(now, theme) || cancelled
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                if self.modified || i.pressed != Action::None || cursor.0 < 0. || cursor.1 < 54. {
                    self.scroll = PageScroll::default();
                    return;
                }
                let Some(key) =
                    self.scroll
                        .update(now, delta, phase, win.scale_factor() * f64::from(self.fit))
                else {
                    return;
                };
                self.client.scroll_page(cursor, key, i);
                true
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } => {
                self.scroll = PageScroll::default();
                let size = win.inner_size().to_logical::<f32>(win.scale_factor());
                if self.cursor.0 > size.width - 12. && self.cursor.1 > size.height - 12. {
                    let _ = win.drag_resize_window(ResizeDirection::SouthEast);
                    return;
                }
                i.pressed = i.hover;
                if let Some((id, selection)) = i.fields.press(i.pressed, cursor, i.shift, now) {
                    i.focus = i.pressed;
                    self.client.select_text(id, selection);
                    self.request_redraw(&win);
                    return;
                }
                let sliding = i.slide(cursor.0);
                if i.pressed == Action::Drag {
                    let _ = win.drag_window();
                    return;
                }
                i.sync_transitions(now, theme) || sliding
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Released,
                ..
            } => {
                let pressed = std::mem::take(&mut i.pressed);
                let mut changed = i.sync_transitions(now, theme);
                if i.fields.dragging.take().is_some() {
                    changed = true;
                } else if pressed == i.hover || i.sliding.is_some() {
                    match pressed {
                        Action::Close => {
                            events.exit();
                            return;
                        }
                        Action::Minimize => {
                            win.set_minimized(true);
                            changed = true;
                        }
                        Action::Maximize => {
                            win.set_maximized(!win.is_maximized());
                            changed = true;
                        }
                        Action::Control(id) => {
                            i.focus = pressed;
                            self.client.activate(id, i);
                            changed = true;
                        }
                        _ => {}
                    }
                }
                i.sliding = None;
                changed
            }
            WindowEvent::ModifiersChanged(s) => {
                self.scroll = PageScroll::default();
                self.modified = !s.state().is_empty();
                i.shift = s.state().shift_key();
                i.shortcut = s.state().control_key() || s.state().super_key();
                return;
            }
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                if event.repeat && !i.accepts_repeat(&event.logical_key) {
                    return;
                }
                self.scroll = PageScroll::default();
                if i.fields.dragging.is_some() {
                    i.pressed = Action::None;
                }
                i.fields.cancel();
                match event.logical_key {
                    Key::Named(NamedKey::Escape) if i.sliding.is_some() => {
                        i.sliding = None;
                        i.pressed = Action::None;
                        let _ = i.sync_transitions(now, theme);
                        true
                    }
                    _ if i.sliding.is_some() => return,
                    Key::Named(NamedKey::Tab) => {
                        let prev = i.focus;
                        i.traverse(i.shift);
                        i.focus != prev
                    }
                    ref key => {
                        self.client.key(key, i);
                        true
                    }
                }
            }
            _ => return,
        };
        #[cfg(target_os = "linux")]
        if let Some(text) = i.pending_copy.take() {
            if let Some(clipboard) = self.surface.as_ref().and_then(|s| s.clipboard()) {
                clipboard.store(text);
            }
        }
        #[cfg(target_os = "linux")]
        if let Some((control, limit)) = i.pending_paste.take() {
            if let Some(surface) = self.surface.as_mut() {
                surface.request_paste(control, limit);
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
            self.request_redraw(&win);
        } else if self.input.has_active_transitions() {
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
