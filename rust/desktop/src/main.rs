mod archive;
mod calculator;
mod capture;
mod deepsystem;
mod files;
#[cfg(feature = "browser")]
mod flourish;
mod monitor;
mod notes;
mod overlay;
mod recovery;
mod setup;
mod shell;
mod store;
mod terminal;
mod viewer;
use finn_ui::{label, style, window_bar};
use gtk::{prelude::*, Box, Orientation::*, Window};

fn main() {
    let id = std::env::args().nth(1).unwrap_or_else(|| "desktop".into());
    gtk::init().expect("A graphical session is required");
    finn_ui::theme();
    let win = Window::builder().decorated(false).build();
    win.connect_destroy(|_| gtk::main_quit());
    let app: Option<(&str, fn() -> Box)> = match id.as_str() {
        "calculator" => Some(("Calculator", calculator::page)),
        "notes" => Some(("Notes", notes::page)),
        "files" => Some(("Files", files::page)),
        "viewer" => Some(("Viewer", viewer::page)),
        "archive" => Some(("Archive", archive::page)),
        "monitor" => Some(("Monitor", monitor::page)),
        #[cfg(feature = "browser")]
        "flourish" => Some(("Flourish", flourish::page)),
        "store" => Some(("Store", store::page)),
        "capture" => Some(("Capture", capture::page)),
        "deepsystem" => Some(("DeepSystem", deepsystem::page)),
        "recovery" => Some(("Recovery", recovery::page)),
        "terminal" => Some(("Terminal", terminal::page)),
        _ => None,
    };
    if let Some((name, page)) = app {
        win.set_title(name);
        win.set_default_size(if id == "calculator" { 400 } else { 800 }, 500);
        let root = Box::new(Vertical, 12);
        style(&root, "panel");
        style(&root, "application");
        let bar = window_bar(&win);
        let row = bar.child().unwrap().downcast::<Box>().unwrap();
        style(&row, "app-header");
        let icon = if id == "recovery" { "installer" } else { &id };
        if let Some(image) = finn_ui::app_icon_at(&format!("{icon}.svg"), 24) {
            image.set_margin_end(8);
            row.pack_start(&image, false, false, 0);
        }
        let title = label(name);
        style(&title, "heading");
        row.pack_start(&title, false, false, 0);
        root.pack_start(&bar, false, false, 0);
        let content = page();
        content.set_spacing(12);
        style(&content, "app-body");
        style(&content, &id);
        root.pack_start(&content, true, true, 0);
        win.add(&root);
    } else {
        win.set_default_size(1280, 832);
        // The compositor keeps fullscreen surfaces above newly launched clients.
        if id == "shell" {
            let screen = gtk::prelude::WidgetExt::screen(&win).expect("No screen");
            win.set_visual(Some(
                &screen.rgba_visual().expect("Shell needs transparency"),
            ));
            win.set_app_paintable(true);
            style(&win, "shell-overlay");
            win.fullscreen();
        } else if id == "desktop" {
            win.maximize()
        } else {
            win.fullscreen()
        }
        win.set_title(&format!("FinnOS • {id} preview"));
        if id != "desktop" && id != "shell" {
            win.connect_key_press_event(|win, event| {
                if event.keyval() == gtk::gdk::keys::constants::Escape {
                    win.close();
                }
                gtk::glib::Propagation::Proceed
            });
        }
        win.add(&shell::screen(&id));
    }
    win.show_all();
    gtk::main();
}
