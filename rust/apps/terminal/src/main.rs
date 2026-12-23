//! Finn Terminal — standalone Rust terminal for FinnOS.
//!
//! Built on the v6 "Clarity layers" design language with liquid glass chrome,
//! solid Onyx terminal canvas (or blurred background option), flat fetch output
//! and the full smart-terminal feature set: scrollback search, smooth
//! scrolling, themes/fonts, URL detection, paste guard, split-screen broadcast,
//! tabs + vertical rail, settings, hacker effects and Fetch Extended.

mod config;
mod fetch;
mod pty;
mod render;
mod settings;
mod sixel;
mod state;
mod system;
mod terminal;
mod theme;
mod ui;
mod vt;

pub use state::AppState;
pub use ui::{
    focus_active, handle_key_shortcut, open_url, refresh_tabs, show_paste_dialog,
    show_terminal_menu, zoom_font,
};

use std::path::PathBuf;

use finn_ui::glass::GlassWindow;
use gtk::prelude::*;

fn normalize_dir(candidate: Option<PathBuf>) -> PathBuf {
    candidate
        .filter(|p| p.is_dir())
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_dir()))
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn parse_args() -> PathBuf {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut dir: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--version" || arg == "-V" {
            println!("finn-terminal {}", env!("CARGO_PKG_VERSION"));
            std::process::exit(0);
        }
        if arg == "--help" || arg == "-h" {
            println!(
                "finn-terminal {}\n\nUsage: finn-terminal [--working-directory DIR]\n\nOptions:\n  --working-directory DIR   Start shells in DIR\n  --version                 Print version\n  --help                    Show this help",
                env!("CARGO_PKG_VERSION")
            );
            std::process::exit(0);
        }
        if arg == "--working-directory" {
            if let Some(value) = args.get(i + 1) {
                dir = Some(PathBuf::from(value));
                i += 2;
                continue;
            }
        } else if let Some(value) = arg.strip_prefix("--working-directory=") {
            dir = Some(PathBuf::from(value));
        } else if !arg.starts_with('-') {
            dir = Some(PathBuf::from(arg));
        }
        i += 1;
    }
    normalize_dir(dir)
}

fn build_ui(gtk_app: &gtk::Application, start_dir: PathBuf) {
    config::register_bundled_fonts();
    finn_ui::theme();
    let glass = GlassWindow::new("Terminal", 1120, 720, 18.0);
    glass.set_tint_alpha(0.78);
    glass.window().set_application(Some(gtk_app));

    let app = ui::build_app(&glass, start_dir);
    let root_overlay = app.borrow().root_overlay.clone();
    glass.set_child(&root_overlay);
    glass.show_all();
    ui::start(&app);
}

fn main() {
    let app = gtk::Application::builder()
        .application_id("org.finnos.Terminal")
        .build();
    let start_dir = parse_args();
    app.connect_activate(move |gtk_app| build_ui(gtk_app, start_dir.clone()));
    app.run_with_args::<&str>(&[]);
}
