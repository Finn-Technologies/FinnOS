use gtk::{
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

struct Api {
    new: unsafe extern "C" fn() -> Terminal,
    shell: unsafe extern "C" fn() -> *mut c_char,
    spawn: Spawn,
    copy: unsafe extern "C" fn(Terminal, c_int),
    selected_text: Option<SelectedText>,
    paste: unsafe extern "C" fn(Terminal),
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
    panel.add(&bar);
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
    terminal.connect_map(|w| {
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
    let bar = panel.children()[1].clone().downcast::<Panel>().unwrap();
    let buttons = bar.children();
    assert_eq!(buttons.len(), 3);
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

    window.close();
    for _ in 0..10 {
        context.iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    display.sync();
}
