//! One redraw per invalidation. Logical sizes and pointer coordinates share the window scale.
use super::{tokens::*, Area, Frame, Renderer, Theme};
use softbuffer::{Context, Surface};
use std::{
    error::Error,
    rc::Rc,
    time::{Duration, Instant},
};
pub use winit::keyboard::{Key, NamedKey};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{ResizeDirection, Window, WindowId},
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    #[default]
    None,
    Drag,
    Maximize,
    Minimize,
    Close,
    Control(usize),
}
#[derive(Default, Debug)]
pub struct Input {
    pub hover: Action,
    pub pressed: Action,
    pub focus: Action,
    pub shortcut: bool,
    targets: Vec<(Area, Action)>,
}
impl Input {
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
    pub fn highlight(&self, action: Action) -> Option<Pair> {
        if self.hover == action && self.pressed == action {
            Some(SURFACE_PRESSED)
        } else if self.hover == action {
            Some(SURFACE_HOVER)
        } else {
            None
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
    pub fn button(&mut self, f: &mut Frame, area: Area, id: usize, caption: &str, emphasis: bool) {
        let action = Action::Control(id);
        self.register(area, action);
        let edge = if self.focus == action {
            f.theme.focus()
        } else {
            HAIR_SOFT
        };
        f.rect(area, R_SM, if emphasis { ACCENT } else { TILE }, Some(edge));
        if let Some(fill) = self.highlight(action) {
            f.rect(area, R_SM, fill, None)
        }
        let size = if caption.chars().count() > 4 {
            LABEL
        } else {
            SECTION
        };
        let len = f.measure(caption, size).min(area.2 - 8.);
        f.label(
            caption,
            area.0 + (area.2 - len) * 0.5,
            area.1 + area.3 * 0.5,
            size,
            area.2 - 8.,
            if emphasis { FILL } else { WINDOW_INK },
        );
    }
    pub fn chrome(&mut self, f: &mut Frame, width: f32) {
        self.targets.clear();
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
    fn initial_size(&self) -> (u32, u32) {
        (800, 500)
    }
    fn paint(&mut self, frame: &mut Frame, input: &mut Input, w: f32, h: f32);
    fn activate(&mut self, control: usize, input: &mut Input);
    fn key(&mut self, key: &Key, input: &mut Input);
    fn poll(&mut self) -> bool {
        false
    }
}
struct App<C> {
    client: C,
    renderer: Renderer,
    input: Input,
    title: &'static str,
    window: Option<Rc<Window>>,
    surface: Option<Surface<Rc<Window>, Rc<Window>>>,
    cursor: (f32, f32),
    shift: bool,
    theme: Theme,
    next_check: Instant,
    error: Option<Box<dyn Error>>,
}
type Result<T> = std::result::Result<T, Box<dyn Error>>;
pub fn run(title: &'static str, client: impl Client) -> Result<()> {
    let mut app = App {
        client,
        renderer: Renderer::new()?,
        input: Input::default(),
        title,
        window: None,
        surface: None,
        cursor: (-1., -1.),
        shift: false,
        theme: Theme::load(),
        next_check: Instant::now(),
        error: None,
    };
    EventLoop::new()?.run_app(&mut app)?;
    app.error.map_or(Ok(()), Err)
}
impl<C: Client> App<C> {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let (width, height) = self.client.initial_size();
        let attrs = Window::default_attributes()
            .with_title(self.title)
            .with_decorations(false)
            .with_inner_size(LogicalSize::new(width, height))
            .with_min_inner_size(LogicalSize::new(360, 480));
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
        let ctx = Context::new(win.clone())?;
        self.surface = Some(Surface::new(&ctx, win.clone())?);
        win.request_redraw();
        self.window = Some(win);
        Ok(())
    }
    fn paint(&mut self, win: &Window) -> Result<()> {
        let Some(surface) = self.surface.as_mut() else {
            return Ok(());
        };
        let size = win.inner_size();
        let (Some(w), Some(h)) = (
            std::num::NonZeroU32::new(size.width),
            std::num::NonZeroU32::new(size.height),
        ) else {
            return Ok(());
        };
        let scale = win.scale_factor() as f32;
        let mut f = self
            .renderer
            .frame(w.get(), h.get(), scale, self.theme)
            .ok_or("Cannot allocate frame")?;
        // XRGB presentation needs an opaque backing until the alpha backend is available.
        f.pixels.fill(self.theme.color(SURFACE_CANVAS));
        self.client.paint(
            &mut f,
            &mut self.input,
            w.get() as f32 / scale,
            h.get() as f32 / scale,
        );
        // A filter or resize can move a target without a pointer event.
        let hover = self.input.hit(self.cursor.0, self.cursor.1);
        if self.input.hover != hover {
            self.input.hover = hover;
            win.request_redraw();
        }
        if !self.input.targets.iter().any(|t| t.1 == self.input.focus) {
            self.input.focus = Action::None;
        }
        surface.resize(w, h)?;
        let mut buf = surface.buffer_mut()?;
        for (dst, src) in buf.iter_mut().zip(f.pixels.pixels()) {
            *dst = u32::from_be_bytes([0, src.red(), src.green(), src.blue()]);
        }
        win.pre_present_notify();
        buf.present()?;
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
        if Instant::now() >= self.next_check {
            self.next_check = Instant::now() + Duration::from_secs(1);
            let theme = Theme::load();
            if self.client.poll() || theme != self.theme {
                self.theme = theme;
                if let Some(w) = &self.window {
                    w.request_redraw()
                }
            }
        }
        events.set_control_flow(ControlFlow::WaitUntil(self.next_check))
    }
    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(win) = self.window.clone() else {
            return;
        };
        let i = &mut self.input;
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.paint(&win) {
                    self.error = Some(e);
                    events.exit()
                }
                return;
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                i.pressed = Action::None;
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(win.scale_factor());
                self.cursor = (p.x, p.y);
                let next = i.hit(p.x, p.y);
                if next == i.hover {
                    return;
                }
                i.hover = next;
            }
            WindowEvent::Focused(false) => {
                self.shift = false;
                i.shortcut = false;
                i.pressed = Action::None;
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = (-1., -1.);
                i.hover = Action::None;
                i.pressed = Action::None;
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } => {
                let size = win.inner_size().to_logical::<f32>(win.scale_factor());
                if self.cursor.0 > size.width - 12. && self.cursor.1 > size.height - 12. {
                    let _ = win.drag_resize_window(ResizeDirection::SouthEast);
                    return;
                }
                i.pressed = i.hover;
                if i.pressed == Action::Drag {
                    let _ = win.drag_window();
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Released,
                ..
            } => {
                let pressed = std::mem::take(&mut i.pressed);
                if pressed == i.hover {
                    match pressed {
                        Action::Close => events.exit(),
                        Action::Minimize => win.set_minimized(true),
                        Action::Maximize => win.set_maximized(!win.is_maximized()),
                        Action::Control(id) => {
                            i.focus = pressed;
                            self.client.activate(id, i)
                        }
                        _ => {}
                    }
                }
            }
            WindowEvent::ModifiersChanged(s) => {
                self.shift = s.state().shift_key();
                i.shortcut = s.state().control_key() || s.state().super_key();
                return;
            }
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                match event.logical_key {
                    Key::Named(NamedKey::Tab) => i.traverse(self.shift),
                    ref key => self.client.key(key, i),
                }
            }
            _ => return,
        }
        win.request_redraw();
    }
}
