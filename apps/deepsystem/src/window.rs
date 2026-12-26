use crate::{
    engine::{self, Signal},
    ui::App,
    wayland::Presenter,
};
use finn_native::{
    window::{Action, Key, NamedKey},
    Renderer, Theme,
};
use resvg::tiny_skia::Pixmap;
use std::{
    rc::Rc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
    platform::wayland::WindowAttributesExtWayland,
    window::{ResizeDirection, Window, WindowId},
};

enum Message {
    Assistant(u64, Signal),
    Catalogue(Vec<String>),
}
struct Host {
    app: App,
    renderer: Renderer,
    surface: Option<Presenter>,
    win: Option<Rc<Window>>,
    pixels: Option<Pixmap>,
    theme: Theme,
    check: Instant,
    frame: Instant,
    cursor: (f32, f32),
    error: Option<String>,
    dirty: bool,
    layout: (u32, u32),
    start_voice: bool,
    modifiers: ModifiersState,
}
impl Host {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<(), Box<dyn std::error::Error>> {
        if let Some(frame) = self.renderer.frame(1, 1, 1., self.theme) {
            self.app
                .measure_prompt(&frame, self.app.initial_width() as f32);
        }
        let (w, h, min) = (
            // The desktop places a window on first map. Keep the centre line
            // fixed when transitioning from the two small surfaces to chat.
            self.app.initial_width(),
            self.app.desired_height(),
            self.app.minimum_height(),
        );
        self.layout = (h, min);
        let attrs = Window::default_attributes()
            .with_title("DeepSystem")
            .with_name("finn-deepsystem", "finn-deepsystem")
            .with_decorations(false)
            .with_transparent(true)
            .with_inner_size(LogicalSize::new(w, h))
            .with_min_inner_size(LogicalSize::new(350, min));
        let win = Rc::new(events.create_window(attrs)?);
        win.set_ime_allowed(true);
        let presenter = Presenter::new(win.clone(), !self.app.dictation_only)?;
        self.app.can_copy = presenter.clipboard().is_some();
        self.surface = Some(presenter);
        self.win = Some(win);
        if self.start_voice {
            self.app.record()
        }
        Ok(())
    }
    fn paint(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        let win = self.win.as_ref().unwrap();
        let size = win.inner_size();
        let scale = win.scale_factor() as f32;
        let (w, h) = (size.width, size.height);
        if w == 0 || h == 0 {
            return Ok(());
        }
        let surface = self.surface.as_mut().unwrap();
        let mut pixels = self
            .pixels
            .take()
            .filter(|p| p.width() == w && p.height() == h)
            .or_else(|| Pixmap::new(w, h))
            .ok_or("Frame allocation failed")?;
        pixels.data_mut().fill(0);
        let mut f = self
            .renderer
            .frame_with(pixels, scale, self.theme)
            .ok_or("Invalid scale")?;
        let (width, height) = (w as f32 / scale, h as f32 / scale);
        self.app.opaque = !surface.blur_supported();
        self.app.input.step_transitions(Instant::now(), self.theme);
        self.app.paint(&mut f, width, height);
        let i = &mut self.app.input;
        i.hover = i.hit(self.cursor.0, self.cursor.1);
        i.sync_transitions(Instant::now(), self.theme);
        let bounds = self
            .app
            .searching()
            .then(|| self.app.search_bounds(width, height));
        surface.present(&f.pixels, scale, bounds)?;
        self.pixels = Some(f.pixels);
        self.dirty = false;
        self.frame = Instant::now()
            + Duration::from_millis(if self.app.busy() && !self.app.transitioning() {
                32
            } else {
                16
            });
        Ok(())
    }
    fn resize(&self, win: &Window) -> Option<ResizeDirection> {
        let (x, y) = self.cursor;
        let size = win.inner_size().to_logical::<f32>(win.scale_factor());
        match (x < 5., x > size.width - 5., y < 5., y > size.height - 5.) {
            (true, _, true, _) => Some(ResizeDirection::NorthWest),
            (true, _, _, true) => Some(ResizeDirection::SouthWest),
            (_, true, true, _) => Some(ResizeDirection::NorthEast),
            (_, true, _, true) => Some(ResizeDirection::SouthEast),
            (true, _, _, _) => Some(ResizeDirection::West),
            (_, true, _, _) => Some(ResizeDirection::East),
            (_, _, true, _) => Some(ResizeDirection::North),
            (_, _, _, true) => Some(ResizeDirection::South),
            _ => None,
        }
    }
}
impl ApplicationHandler<Message> for Host {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.win.is_none() {
            if let Err(e) = self.open(events) {
                self.error = Some(e.to_string());
                events.exit()
            }
        }
    }
    fn user_event(&mut self, _: &ActiveEventLoop, message: Message) {
        match message {
            Message::Assistant(generation, event) => self.app.event(generation, event),
            Message::Catalogue(ids) => self.app.catalogue(ids),
        }
        self.dirty = true
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.app.exit {
            events.exit();
            return;
        }
        let height = self.app.desired_height();
        let minimum = self.app.minimum_height();
        if self.layout != (height, minimum) {
            if let Some(win) = &self.win {
                let current = win.inner_size().to_logical::<u32>(win.scale_factor());
                let (previous, old_min) = self.layout;
                if old_min != minimum {
                    win.set_min_inner_size(Some(LogicalSize::new(350, minimum)));
                }
                // Follow the compact layout until a user chooses their own size.
                if !win.is_maximized()
                    && win.fullscreen().is_none()
                    && (current.height.abs_diff(previous) <= 1
                        || current.height < minimum
                        || current.height < 160 && height > current.height)
                {
                    let _ = win.request_inner_size(LogicalSize::new(current.width, height));
                }
            }
            self.layout = (height, minimum);
        }
        let now = Instant::now();
        if self.check <= now {
            let next = Theme::load();
            self.dirty |= self.theme != next || self.app.listening();
            self.theme = next;
            self.check = now + Duration::from_secs(1);
        }
        let mut deadline = self.check;
        if self.dirty || self.app.transitioning() || self.app.input.has_active_transitions() {
            if self.frame <= now {
                if let Some(win) = &self.win {
                    win.request_redraw()
                }
            } else {
                deadline = deadline.min(self.frame)
            }
        }
        events.set_control_flow(ControlFlow::WaitUntil(deadline))
    }
    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(win) = self.win.clone() else { return };
        let i = &mut self.app.input;
        match event {
            WindowEvent::CloseRequested => {
                events.exit();
                return;
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.paint() {
                    self.error = Some(e.to_string());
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
                let a = i.hit(p.x, p.y);
                if a == i.hover {
                    return;
                }
                i.hover = a
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor = (-1., -1.);
                i.hover = Action::None;
                i.pressed = Action::None
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } => {
                if let Some(edge) = self.resize(&win) {
                    let _ = win.drag_resize_window(edge);
                    return;
                }
                let i = &mut self.app.input;
                i.pressed = i.hover;
                if i.hover == Action::Drag {
                    let _ = win.drag_window();
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Released,
                ..
            } => {
                let a = std::mem::take(&mut i.pressed);
                if a == i.hover {
                    match a {
                        Action::Close => events.exit(),
                        Action::Maximize => win.set_maximized(!win.is_maximized()),
                        Action::Minimize => win.set_minimized(true),
                        Action::Control(id) => self.app.activate(id),
                        _ => {}
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => self.app.scroll_at(
                self.cursor.0,
                match delta {
                    MouseScrollDelta::LineDelta(_, y) => (-y * 3.) as i32,
                    MouseScrollDelta::PixelDelta(p) => (-p.y / 15.).round() as i32,
                },
            ),
            WindowEvent::ModifiersChanged(s) => {
                self.modifiers = s.state();
                i.shortcut = s.state().control_key() || s.state().super_key();
                i.shift = s.state().shift_key();
                return;
            }
            WindowEvent::Focused(false) => {
                self.modifiers = ModifiersState::empty();
                i.shift = false;
                i.shortcut = false;
                i.pressed = Action::None;
                self.app.preedit.clear()
            }
            WindowEvent::Ime(Ime::Commit(s)) => {
                self.app.preedit.clear();
                self.app.insert(&s)
            }
            WindowEvent::Ime(Ime::Preedit(s, _)) => self.app.preedit = s,
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                if event.physical_key == PhysicalKey::Code(KeyCode::Space)
                    && !self.app.dictation_only
                    && (self.modifiers == ModifiersState::CONTROL | ModifiersState::SHIFT
                        || self.modifiers == ModifiersState::CONTROL | ModifiersState::ALT)
                {
                    if !event.repeat {
                        self.app.resume_prompt(self.modifiers.alt_key());
                        self.dirty = true;
                    }
                    return;
                }
                let (ctrl, shift) = (i.shortcut, i.shift);
                if ctrl
                    && !shift
                    && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("e"))
                    && self.app.in_chat()
                {
                    if !event.repeat {
                        win.set_maximized(!win.is_maximized());
                    }
                    return;
                }
                match &event.logical_key {
                    Key::Character(c) if ctrl && c.eq_ignore_ascii_case("v") => {
                        if let Some(clip) = self.surface.as_ref().and_then(|s| s.clipboard()) {
                            if let Ok(s) = clip.load() {
                                self.app.insert(&s)
                            }
                        }
                    }
                    Key::Named(NamedKey::PageUp) => self.app.scroll(-8),
                    Key::Named(NamedKey::PageDown) => self.app.scroll(8),
                    _ if !event.repeat || !ctrl => self.app.key(&event.logical_key, ctrl, shift),
                    _ => {}
                }
            }
            _ => return,
        }
        if let Some(text) = self.app.copy.take() {
            if let Some(clip) = self.surface.as_ref().and_then(|s| s.clipboard()) {
                clip.store(text)
            }
        }
        self.app.input.sync_transitions(Instant::now(), self.theme);
        self.dirty = true;
    }
}

pub fn run(mut app: App, dictate: bool, voice: bool) -> Result<(), String> {
    let events = EventLoop::<Message>::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    let proxy = events.create_proxy();
    app.dictation_only = dictate;
    if !dictate {
        let events = proxy.clone();
        std::thread::Builder::new()
            .name("installed-apps".into())
            .spawn(move || match finn_session_client::list() {
                Ok(apps) => {
                    let ids = apps
                        .into_iter()
                        .filter(|a| a.installed)
                        .map(|a| a.id)
                        .collect();
                    let _ = events.send_event(Message::Catalogue(ids));
                }
                Err(e) => eprintln!("Session catalogue unavailable: {e}"),
            })
            .map_err(|e| e.to_string())?;
    }
    app.callback = Some(Box::new(move |generation| {
        let p = proxy.clone();
        Box::new(move |event| {
            let _ = p.send_event(Message::Assistant(generation, event));
        })
    }));
    let (tx, worker) = engine::start()?;
    app.sender = Some(tx);
    let mut host = Host {
        app,
        renderer: Renderer::new()?,
        surface: None,
        win: None,
        pixels: None,
        theme: Theme::load(),
        check: Instant::now(),
        frame: Instant::now(),
        cursor: (-1., -1.),
        error: None,
        dirty: true,
        layout: (0, 0),
        start_voice: dictate || voice,
        modifiers: ModifiersState::empty(),
    };
    let result = events.run_app(&mut host);
    host.app.cancel();
    host.app.sender.take();
    worker.join().map_err(|_| "Assistant worker failed.")?;
    result.map_err(|e| e.to_string())?;
    if let Some(msg) = host.error {
        return Err(msg);
    }
    if let Some(words) = host.app.result.take() {
        print!("{words}")
    }
    Ok(())
}
