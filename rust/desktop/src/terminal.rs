use gtk::{
    glib::{self, translate::*},
    prelude::*,
    Box as Panel, Button, Label, Orientation, Widget,
};
use libloading::Library;
use std::{
    ffi::{c_char, c_int, c_void, CStr, CString},
    ptr,
    sync::OnceLock,
};

type Terminal = *mut gtk::ffi::GtkWidget;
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
    paste: unsafe extern "C" fn(Terminal),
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
                paste: *lib.get(b"vte_terminal_paste_clipboard\0")?,
                _library: lib,
            })
        }
    }
}

// GObject keeps class callbacks registered even after the last terminal closes.
static VTE: OnceLock<Result<Api, libloading::Error>> = OnceLock::new();

struct Launch {
    status: Label,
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
    if terminal.is_null() {
        return;
    }
    if !error.is_null() {
        let text = unsafe { CStr::from_ptr((*error).message) }.to_string_lossy();
        launch.status.set_text(&text);
    } else {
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
    // VTE can bind Shift+Insert to the primary selection. Use the same
    // regular clipboard as the toolbar, leaving Ctrl+C for the foreground job.
    terminal.connect_key_press_event(move |widget, event| {
        use gtk::gdk::{keys::constants, ModifierType as Mod};
        let modifiers = event.state() & gtk::accelerator_get_default_mod_mask();
        if modifiers != (Mod::CONTROL_MASK | Mod::SHIFT_MASK) {
            return glib::Propagation::Proceed;
        }
        // SAFETY: this handler is connected only to the VTE widget created above.
        match event.keyval() {
            constants::V | constants::v => unsafe { (api.paste)(widget.as_ptr()) },
            constants::C | constants::c => unsafe { (api.copy)(widget.as_ptr(), 1) },
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    let bar = Panel::new(Orientation::Horizontal, 6);
    for title in ["Copy", "Paste"] {
        let button = Button::with_label(title);
        bar.add(&button);
        let widget = terminal.clone();
        button.connect_clicked(move |_| {
            // The signal holds the same VTE widget returned by api.new.
            unsafe {
                if title == "Copy" {
                    (api.copy)(widget.as_ptr(), 1)
                } else {
                    (api.paste)(widget.as_ptr())
                }
            }
            widget.grab_focus();
        });
    }
    panel.add(&bar);
    panel.pack_start(&terminal, true, true, 0);
    terminal.connect_local("child-exited", false, {
        let label = status.clone();
        move |args| {
            use std::os::unix::process::ExitStatusExt;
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
    window.add(&panel);
    window.show_all();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while status.text() == "Starting shell…" && std::time::Instant::now() < deadline {
        context.iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(status.text().starts_with('/'), "{}", status.text());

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
            assert_eq!(clipboard.wait_for_text().as_deref(), Some(expected.as_str()));
        }
    }

    window.close();
    for _ in 0..10 {
        context.iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    display.sync();
}
