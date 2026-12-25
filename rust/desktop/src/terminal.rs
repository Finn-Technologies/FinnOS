use gtk::{
    gdk::RGBA,
    glib::{self, translate::*},
    prelude::*,
    Box as Panel, Button, Label, Orientation, Widget,
};
use libloading::Library;
use std::{
    cell::Cell,
    ffi::{c_char, c_int, c_void, CStr, CString},
    ptr,
    rc::Rc,
    sync::OnceLock,
};

type Terminal = *mut gtk::ffi::GtkWidget;
type SelectedText = unsafe extern "C" fn(Terminal, c_int) -> *mut c_char;
const VTE_FORMAT_TEXT: c_int = 1;
type Completion = unsafe extern "C" fn(Terminal, c_int, *mut glib::ffi::GError, *mut c_void);
type Spawn = unsafe extern "C" fn(
    Terminal,
    c_int,
    *const c_char,
    *mut *mut c_char,
    *mut *mut c_char,
    glib::ffi::GSpawnFlags,
    glib::ffi::GSpawnChildSetupFunc,
    *mut c_void,
    glib::ffi::GDestroyNotify,
    c_int,
    *mut gtk::gio::ffi::GCancellable,
    Completion,
    *mut c_void,
);

type SetColor = unsafe extern "C" fn(Terminal, *const gtk::gdk::ffi::GdkRGBA);

struct Colors {
    ink: SetColor,
    paper: SetColor,
    cursor: SetColor,
    cursor_text: SetColor,
    selection: SetColor,
    selection_text: SetColor,
}

fn contrast(a: &RGBA, b: &RGBA) -> f64 {
    fn linear(channel: f64) -> f64 {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }
    let luminance = |c: &RGBA| {
        0.2126 * linear(c.red()) + 0.7152 * linear(c.green()) + 0.0722 * linear(c.blue())
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn highlights(ink: &RGBA, paper: &RGBA, accent: RGBA) -> (RGBA, RGBA, RGBA) {
    // If the user's accent vanishes into the surface use the SDK ink.
    let cursor = if contrast(&accent, paper) >= 3. {
        accent
    } else {
        *ink
    };
    let character = if contrast(&cursor, ink) > contrast(&cursor, paper) {
        *ink
    } else {
        *paper
    };
    // Match FinnTerminalView's selection overlay. VTE accepts an opaque
    // highlight color, so composite the accent against the actual surface.
    let blend = |fg, bg| (fg * 100. + bg * 155.) / 255.;
    let selection = RGBA::new(
        blend(cursor.red(), paper.red()),
        blend(cursor.green(), paper.green()),
        blend(cursor.blue(), paper.blue()),
        1.,
    );
    (cursor, character, selection)
}

#[test]
fn selection_and_cursor_remain_visible_against_identical_accents() {
    let light = RGBA::new(1., 1., 1., 1.);
    let dark = RGBA::new(0., 0., 0., 1.);
    let custom = RGBA::new(0.47, 0.1, 0.9, 1.);
    for (ink, paper) in [(light, dark), (dark, light)] {
        let (cursor, text, selection) = highlights(&ink, &paper, paper);
        assert_eq!(cursor, ink);
        assert_eq!(text, paper);
        assert!(contrast(&ink, &selection) >= 4.5);
        assert!(contrast(&paper, &selection) >= 2.);
        let (cursor, text, selection) = highlights(&ink, &paper, custom);
        assert_eq!(cursor, custom);
        assert!(contrast(&cursor, &text) >= 4.5);
        assert!(contrast(&selection, &ink) >= 4.5);
    }
}

impl Colors {
    fn load(lib: &Library) -> Result<Self, libloading::Error> {
        // All six setters take a borrowed GTK 3 GdkRGBA and copy its value.
        unsafe {
            Ok(Self {
                ink: *lib.get(b"vte_terminal_set_color_foreground\0")?,
                paper: *lib.get(b"vte_terminal_set_color_background\0")?,
                cursor: *lib.get(b"vte_terminal_set_color_cursor\0")?,
                cursor_text: *lib.get(b"vte_terminal_set_color_cursor_foreground\0")?,
                selection: *lib.get(b"vte_terminal_set_color_highlight\0")?,
                selection_text: *lib.get(b"vte_terminal_set_color_highlight_foreground\0")?,
            })
        }
    }

    fn apply(&self, terminal: &Widget) {
        let Some(window) = terminal.toplevel() else {
            return;
        };
        let style = window.style_context();
        let state = gtk::StateFlags::NORMAL;
        let ink = style.color(state);
        let Ok(paper) = style
            .style_property_for_state("background-color", state)
            .get::<RGBA>()
        else {
            return;
        };
        if paper.alpha() == 0. || contrast(&ink, &paper) < 4.5 {
            return;
        }
        let (r, g, b, a) = finn_ui::preferences::accent_rgba();
        let (cursor, character, selection) = highlights(&ink, &paper, RGBA::new(r, g, b, a));
        // Preserve explicitly colored output and programs' indexed palettes.
        for (set, color) in [
            (self.paper, paper),
            (self.ink, ink),
            (self.cursor, cursor),
            (self.cursor_text, character),
            (self.selection, selection),
            (self.selection_text, ink),
        ] {
            // Called only for the VTE instance returned by api.new.
            unsafe { set(terminal.as_ptr(), color.to_glib_none().0) };
        }
    }
}

struct Api {
    colors: Colors,
    new: unsafe extern "C" fn() -> Terminal,
    shell: unsafe extern "C" fn() -> *mut c_char,
    spawn: Spawn,
    copy: unsafe extern "C" fn(Terminal, c_int),
    selected_text: Option<SelectedText>,
    paste: unsafe extern "C" fn(Terminal),
    set_font: unsafe extern "C" fn(Terminal, *const gtk::pango::ffi::PangoFontDescription),
    feed: unsafe extern "C" fn(Terminal, *const c_char, isize),
    select_all: unsafe extern "C" fn(Terminal),
    has_selection: unsafe extern "C" fn(Terminal) -> glib::ffi::gboolean,
    _library: Library,
}

impl Api {
    fn load() -> Result<Self, libloading::Error> {
        // VTE 2.91 for GTK 3. The GTK 4 build uses a different SONAME and widget ABI.
        unsafe {
            let lib = Library::new("libvte-2.91.so.0")?;
            Ok(Self {
                colors: Colors::load(&lib)?,
                new: *lib.get(b"vte_terminal_new\0")?,
                shell: *lib.get(b"vte_get_user_shell\0")?,
                spawn: *lib.get(b"vte_terminal_spawn_async\0")?,
                copy: *lib.get(b"vte_terminal_copy_clipboard_format\0")?,
                // Older GTK 3 distributions predate this VTE 0.70 API.
                selected_text: lib
                    .get(b"vte_terminal_get_text_selected\0")
                    .ok()
                    .map(|f| *f),
                paste: *lib.get(b"vte_terminal_paste_clipboard\0")?,
                set_font: *lib.get(b"vte_terminal_set_font\0")?,
                feed: *lib.get(b"vte_terminal_feed\0")?,
                select_all: *lib.get(b"vte_terminal_select_all\0")?,
                has_selection: *lib.get(b"vte_terminal_get_has_selection\0")?,
                _library: lib,
            })
        }
    }

    unsafe fn offer_selection(&self, terminal: Terminal) -> bool {
        let Some(read) = self.selected_text else {
            unsafe { (self.copy)(terminal, VTE_FORMAT_TEXT) };
            return true;
        };
        // VTE returns newly allocated UTF-8, or null for an empty selection.
        let raw = unsafe { read(terminal, VTE_FORMAT_TEXT) };
        if raw.is_null() {
            return false;
        }
        let text: glib::GString = unsafe { from_glib_full(raw) };
        // The GTK persistence hint appends SAVE_TARGETS to a source already
        // in use. Offer the immutable text once, without requesting storage.
        let targets = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"]
            .map(|name| gtk::TargetEntry::new(name, gtk::TargetFlags::empty(), 0));
        gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_with_data(
            &targets,
            move |_, selection, _| {
                selection.set_text(&text);
            },
        )
    }
}

// GObject keeps class callbacks registered even after the last terminal closes.
static VTE: OnceLock<Result<Api, libloading::Error>> = OnceLock::new();

struct Launch {
    status: Label,
    paste: Button,
    exited: Rc<Cell<bool>>,
    shell: CString,
    argv: [*mut c_char; 2],
}

unsafe extern "C" fn completed(
    terminal: Terminal,
    _pid: c_int,
    error: *mut glib::ffi::GError,
    data: *mut c_void,
) {
    // VTE calls the completion exactly once, with a null widget if it was destroyed.
    let launch = unsafe { Box::from_raw(data.cast::<Launch>()) };
    if terminal.is_null() || launch.exited.get() {
        return;
    }
    if !error.is_null() {
        let text = unsafe { CStr::from_ptr((*error).message) }.to_string_lossy();
        launch.status.set_text(&text);
    } else {
        launch.paste.set_sensitive(true);
        launch.status.set_text(&launch.shell.to_string_lossy());
    }
}

fn start(panel: &Panel, status: &Label) -> Result<(), String> {
    let api = VTE
        .get_or_init(Api::load)
        .as_ref()
        .map_err(|e| format!("Cannot load VTE: {e}"))?;
    // vte_get_user_shell returns an owned GLib string from the user's account.
    let shell = unsafe {
        let raw = (api.shell)();
        if raw.is_null() {
            return Err("No login shell configured".into());
        }
        let value = CStr::from_ptr(raw).to_owned();
        glib::ffi::g_free(raw.cast());
        value
    };
    if !shell.as_bytes().starts_with(b"/") {
        return Err("The login shell path must be absolute".into());
    }
    let terminal: Widget = unsafe {
        let raw = (api.new)();
        if raw.is_null() {
            return Err("VTE could not create a terminal".into());
        }
        from_glib_none(raw)
    };
    let copy = Button::with_label("Copy");
    let paste = Button::with_label("Paste");
    let select_all = Button::with_label("Select All");
    copy.set_sensitive(false);
    paste.set_sensitive(false);
    terminal.connect_local("selection-changed", false, {
        let copy = copy.clone();
        let widget = terminal.downgrade();
        move |_| {
            if let Some(widget) = widget.upgrade() {
                // The weak reference always refers to the VTE instance above.
                copy.set_sensitive(unsafe { (api.has_selection)(widget.as_ptr()) != 0 });
            }
            None
        }
    });
    let bar = Panel::new(Orientation::Horizontal, 6);
    for (button, shortcut, action) in [
        (&copy, "Ctrl+Shift+C", ClipboardAction::Copy),
        (&paste, "Ctrl+Shift+V", ClipboardAction::Paste),
        (&select_all, "Ctrl+Shift+A", ClipboardAction::SelectAll),
    ] {
        button.set_tooltip_text(Some(shortcut));
        bar.add(button);
        let widget = terminal.downgrade();
        let label = status.clone();
        button.connect_clicked(move |button| {
            let Some(widget) = widget.upgrade().filter(|_| button.is_sensitive()) else {
                return;
            };
            // The signal refers only to the VTE instance returned by api.new.
            unsafe {
                match action {
                    ClipboardAction::Copy => {
                        if !api.offer_selection(widget.as_ptr()) {
                            label.set_text("Cannot offer the selected terminal text");
                        }
                    }
                    ClipboardAction::Paste => (api.paste)(widget.as_ptr()),
                    ClipboardAction::SelectAll => (api.select_all)(widget.as_ptr()),
                }
            }
            widget.grab_focus();
        });
    }
    // Share sensitivity and behavior with the toolbar. Ctrl+C belongs to the job.
    terminal.connect_key_press_event({
        let paste = paste.clone();
        move |_, event| {
            let modifiers = event.state() & gtk::accelerator_get_default_mod_mask();
            let button = match clipboard_action(event.keyval(), modifiers) {
                Some(ClipboardAction::Copy) => &copy,
                Some(ClipboardAction::Paste) => &paste,
                Some(ClipboardAction::SelectAll) => &select_all,
                None => return glib::Propagation::Proceed,
            };
            if button.is_sensitive() {
                button.emit_clicked();
            }
            glib::Propagation::Stop
        }
    });
    panel.add(&View::toolbar(api, &terminal, &bar));
    panel.pack_start(&terminal, true, true, 0);
    let exited = Rc::new(Cell::new(false));
    terminal.connect_local("child-exited", false, {
        let label = status.clone();
        let paste = paste.clone();
        let exited = exited.clone();
        move |args| {
            use std::os::unix::process::ExitStatusExt;
            exited.set(true);
            paste.set_sensitive(false);
            let text = match args.get(1).and_then(|v| v.get::<i32>().ok()) {
                Some(raw) => format!("Shell ended ({})", std::process::ExitStatus::from_raw(raw)),
                None => "Shell ended".to_string(),
            };
            label.set_text(&text);
            None
        }
    });
    finn_ui::preferences::subscribe_widget(&terminal, move |w, _| api.colors.apply(w));
    terminal.connect_map(move |w| {
        api.colors.apply(w);
        w.grab_focus();
    });
    let launch = Box::new(Launch {
        status: status.clone(),
        paste,
        exited,
        argv: [shell.as_ptr().cast_mut(), ptr::null_mut()],
        shell,
    });
    let data = Box::into_raw(launch);
    // Keep argv and its storage alive through completion. VTE inherits the current
    // environment and creates the PTY without a child setup hook.
    unsafe {
        (api.spawn)(
            terminal.as_ptr(),
            0,
            ptr::null(),
            (*data).argv.as_mut_ptr(),
            ptr::null_mut(),
            0,
            None,
            ptr::null_mut(),
            None,
            -1,
            ptr::null_mut(),
            completed,
            data.cast(),
        );
    }
    Ok(())
}

// TerminalApp.qml starts at 13 and caps zoom at 24. The Qt view clamps
// the lower end to 10 pixels even if the shortcut requests 9.
const DEFAULT_PX: i32 = 13;
const MIN_PX: i32 = 10;
const MAX_PX: i32 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewAction {
    Smaller,
    Reset,
    Larger,
    Clear,
}

impl ViewAction {
    fn key(key: gtk::gdk::keys::Key, mods: gtk::gdk::ModifierType) -> Option<Self> {
        use gtk::gdk::{keys::constants as k, ModifierType as Mod};
        let ctrl = Mod::CONTROL_MASK;
        let both = ctrl | Mod::SHIFT_MASK;
        match key {
            k::equal | k::plus if mods == ctrl || mods == both => Some(Self::Larger),
            k::KP_Add if mods == ctrl => Some(Self::Larger),
            k::minus | k::KP_Subtract if mods == ctrl => Some(Self::Smaller),
            k::_0 | k::KP_0 if mods == ctrl => Some(Self::Reset),
            k::k | k::K if mods == both => Some(Self::Clear),
            _ => None,
        }
    }

    fn size(self, pixels: i32) -> i32 {
        match self {
            Self::Smaller => (pixels - 1).max(MIN_PX),
            Self::Larger => (pixels + 1).min(MAX_PX),
            Self::Reset => DEFAULT_PX,
            Self::Clear => pixels,
        }
    }
}

struct View {
    pixels: Cell<i32>,
    smaller: Button,
    larger: Button,
    reset: Button,
    clear: Button,
}

impl View {
    fn button(&self, action: ViewAction) -> &Button {
        match action {
            ViewAction::Smaller => &self.smaller,
            ViewAction::Larger => &self.larger,
            ViewAction::Reset => &self.reset,
            ViewAction::Clear => &self.clear,
        }
    }

    fn resize(&self, api: &Api, terminal: &Widget, px: i32) {
        let mut font = gtk::pango::FontDescription::new();
        font.set_family("JetBrains Mono,monospace");
        font.set_absolute_size(f64::from(px * gtk::pango::SCALE));
        // VTE copies the description and updates the PTY grid on allocation.
        unsafe { (api.set_font)(terminal.as_ptr(), font.to_glib_none().0) };
        self.pixels.set(px);
        self.smaller.set_sensitive(px > MIN_PX);
        self.larger.set_sensitive(px < MAX_PX);
        self.reset.set_label(&format!("{px} px"));
        self.reset.set_sensitive(px != DEFAULT_PX);
    }

    fn toolbar(api: &'static Api, terminal: &Widget, bar: &Panel) -> gtk::Overlay {
        let view = Rc::new(Self {
            pixels: Cell::new(DEFAULT_PX),
            smaller: Button::with_label("−"),
            larger: Button::with_label("+"),
            reset: Button::new(),
            clear: Button::with_label("Clear"),
        });
        let zoom = Panel::new(Orientation::Horizontal, 6);
        bar.add(&view.clear);
        for button in [&view.smaller, &view.reset, &view.larger] {
            zoom.add(button);
        }
        // Keep the optional controls out of GTK's minimum width. Otherwise
        // the first wide allocation clamps a subsequent narrow configure.
        let toolbar = gtk::Overlay::new();
        toolbar.add(bar);
        zoom.set_halign(gtk::Align::End);
        zoom.set_valign(gtk::Align::Center);
        toolbar.add_overlay(&zoom);
        view.resize(api, terminal, DEFAULT_PX);
        zoom.show_all();
        let needed = zoom.preferred_width().1 + 6;
        zoom.set_no_show_all(true);
        zoom.hide();
        bar.connect_size_allocate(move |row, rect| {
            zoom.set_visible(rect.width() >= 560.max(needed + row.preferred_width().1));
        });
        for (action, hint) in [
            (ViewAction::Smaller, "Zoom out (Ctrl+-)"),
            (ViewAction::Reset, "Reset text size (Ctrl+0)"),
            (ViewAction::Larger, "Zoom in (Ctrl+=)"),
            (ViewAction::Clear, "Clear screen (Ctrl+Shift+K)"),
        ] {
            let button = view.button(action);
            button.set_tooltip_text(Some(hint));
            let widget = terminal.downgrade();
            let owner = Rc::downgrade(&view);
            button.connect_clicked(move |button| {
                let (Some(terminal), Some(view)) = (widget.upgrade(), owner.upgrade()) else {
                    return;
                };
                if !button.is_sensitive() {
                    return;
                }
                if action == ViewAction::Clear {
                    // Feed display control sequences only to VTE's renderer.
                    // Do not send a command or a keystroke to the running job.
                    let data = b"\x1b[2J\x1b[H";
                    unsafe {
                        (api.feed)(terminal.as_ptr(), data.as_ptr().cast(), data.len() as isize)
                    };
                } else {
                    view.resize(api, &terminal, action.size(view.pixels.get()));
                }
                terminal.grab_focus();
            });
        }
        terminal.connect_key_press_event(move |_, event| {
            let modifiers = event.state() & gtk::accelerator_get_default_mod_mask();
            let Some(action) = ViewAction::key(event.keyval(), modifiers) else {
                return glib::Propagation::Proceed;
            };
            let button = view.button(action);
            if button.is_sensitive() {
                button.emit_clicked();
            }
            glib::Propagation::Stop
        });
        toolbar
    }
}

#[test]
fn view_shortcuts_and_bounds_match_the_existing_terminal() {
    use gtk::gdk::{keys::constants as k, ModifierType as Mod};
    let ctrl = Mod::CONTROL_MASK;
    let both = ctrl | Mod::SHIFT_MASK;
    for (key, mods, action) in [
        (k::plus, both, ViewAction::Larger),
        (k::equal, ctrl, ViewAction::Larger),
        (k::equal, both, ViewAction::Larger),
        (k::KP_Add, ctrl, ViewAction::Larger),
        (k::minus, ctrl, ViewAction::Smaller),
        (k::KP_Subtract, ctrl, ViewAction::Smaller),
        (k::_0, ctrl, ViewAction::Reset),
        (k::KP_0, ctrl, ViewAction::Reset),
        (k::K, both, ViewAction::Clear),
    ] {
        assert_eq!(ViewAction::key(key, mods), Some(action));
        assert_eq!(ViewAction::key(key, mods | Mod::MOD1_MASK), None);
        assert_eq!(ViewAction::key(key, Mod::empty()), None);
    }
    for key in [k::k, k::c, k::d, k::l, k::v] {
        assert_eq!(ViewAction::key(key, ctrl), None);
    }
    assert_eq!(ViewAction::Smaller.size(MIN_PX), MIN_PX);
    assert_eq!(ViewAction::Larger.size(MAX_PX), MAX_PX);
    assert_eq!(ViewAction::Reset.size(MAX_PX), DEFAULT_PX);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClipboardAction {
    Copy,
    Paste,
    SelectAll,
}

fn clipboard_action(
    key: gtk::gdk::keys::Key,
    modifiers: gtk::gdk::ModifierType,
) -> Option<ClipboardAction> {
    use gtk::gdk::{keys::constants, ModifierType as Mod};
    if modifiers != (Mod::CONTROL_MASK | Mod::SHIFT_MASK) {
        return None;
    }
    match key {
        constants::C | constants::c => Some(ClipboardAction::Copy),
        constants::V | constants::v => Some(ClipboardAction::Paste),
        constants::A | constants::a => Some(ClipboardAction::SelectAll),
        _ => None,
    }
}

#[test]
fn preserve_foreground_job_shortcuts() {
    use gtk::gdk::{keys::constants, ModifierType as Mod};
    let both = Mod::CONTROL_MASK | Mod::SHIFT_MASK;
    for (key, expected) in [
        (constants::c, ClipboardAction::Copy),
        (constants::V, ClipboardAction::Paste),
        (constants::a, ClipboardAction::SelectAll),
    ] {
        assert_eq!(clipboard_action(key, both), Some(expected));
        for mask in [Mod::CONTROL_MASK, Mod::SHIFT_MASK, both | Mod::MOD1_MASK] {
            assert_eq!(clipboard_action(key, mask), None);
        }
    }
    assert_eq!(clipboard_action(constants::D, both), None);
}

pub fn page() -> Panel {
    let panel = Panel::new(Orientation::Vertical, 6);
    let status = Label::new(Some("Starting shell…"));
    status.set_line_wrap(true);
    status.set_xalign(0.);
    panel.add(&status);
    if let Err(message) = start(&panel, &status) {
        status.set_text(&message)
    }
    panel
}

#[test]
#[ignore = "requires GTK display and VTE, starts the user's login shell"]
fn launch_shell() {
    gtk::init().unwrap();
    let context = glib::MainContext::default();
    let display = gtk::gdk::Display::default().expect("GTK display unavailable");
    let seat_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < seat_deadline {
        context.iteration(false);
        display.sync();
        if display.default_seat().is_some_and(|seat| {
            seat.capabilities()
                .contains(gtk::gdk::SeatCapabilities::KEYBOARD)
                && seat.keyboard().is_some()
        }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let seat = display
        .default_seat()
        .expect("GTK Wayland seat unavailable");
    assert!(
        seat.capabilities()
            .contains(gtk::gdk::SeatCapabilities::KEYBOARD),
        "GTK seat lacks keyboard capability: {:?}",
        seat.capabilities()
    );
    assert!(seat.keyboard().is_some(), "GTK seat has no keyboard device");

    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title("Terminal");
    window.set_default_size(800, 500);
    let panel = page();
    let status = panel.children()[0].clone().downcast::<Label>().unwrap();
    let toolbar = panel.children()[1]
        .clone()
        .downcast::<gtk::Overlay>()
        .unwrap();
    let bar = toolbar.child().unwrap().downcast::<Panel>().unwrap();
    let buttons = bar.children();
    assert_eq!(buttons.len(), 4);
    assert!(!buttons[0].is_sensitive() && !buttons[1].is_sensitive());
    window.add(&panel);
    window.show_all();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while status.text() == "Starting shell…" && std::time::Instant::now() < deadline {
        context.iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(status.text().starts_with('/'), "{}", status.text());
    assert!(!buttons[0].is_sensitive());
    assert!(buttons[1].is_sensitive() && buttons[2].is_sensitive());

    if let Some(sentinel) = std::env::var_os("FINN_TERMINAL_SENTINEL") {
        let path = std::path::PathBuf::from(sentinel);
        let wait = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while std::time::Instant::now() < wait {
            context.iteration(false);
            if std::fs::read_to_string(&path).is_ok_and(|text| text.trim() == "finn-seat-ok") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let content = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("Sentinel {} missing: {err}", path.display()));
        assert_eq!(content.trim(), "finn-seat-ok");
        if let Ok(expected) = std::env::var("FINN_TERMINAL_EXPECT_COPY") {
            let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
            assert_eq!(
                clipboard.wait_for_text().as_deref(),
                Some(expected.as_str())
            );
        }
    }

    let zoom = toolbar.children()[1].clone().downcast::<Panel>().unwrap();
    let controls: Vec<_> = zoom
        .children()
        .into_iter()
        .map(|w| w.downcast::<Button>().unwrap())
        .collect();
    let [smaller, reset, larger] = controls.as_slice() else {
        panic!("Expected the three text size controls")
    };
    assert!(zoom.is_visible());
    assert_eq!(toolbar.preferred_width().0, bar.preferred_width().0);
    assert_eq!(reset.label().as_deref(), Some("13 px"));
    assert!(!reset.is_sensitive());
    for _ in 0..4 {
        smaller.emit_clicked();
    }
    assert_eq!(reset.label().as_deref(), Some("10 px"));
    assert!(!smaller.is_sensitive());
    for _ in 0..15 {
        larger.emit_clicked();
    }
    assert_eq!(reset.label().as_deref(), Some("24 px"));
    assert!(!larger.is_sensitive());
    reset.emit_clicked();
    assert_eq!(reset.label().as_deref(), Some("13 px"));
    assert!(larger.is_sensitive() && smaller.is_sensitive());
    assert!(!reset.is_sensitive());
    window.close();
    for _ in 0..10 {
        context.iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    display.sync();
}
