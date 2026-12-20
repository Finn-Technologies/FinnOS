//! Finn-Viewer: frosted glass document and image viewer built on FinnUI and
//! the existing Rust document engine (PdfCraft, WordCraft, DeckCraft,
//! craft-xlsx, craft-ods).

mod animation;
mod app;
mod content;
mod document;
mod engine;
mod image_edit;
mod odp;
mod menu_export;
mod pdf_export;
mod reader;
mod sheet;
mod video;
mod view_math;

use finn_ui::gtk::prelude::WidgetExt;
use std::path::{Path, PathBuf};

fn first_cli_path() -> Option<PathBuf> {
    std::env::args_os()
        .nth(1)
        .filter(|arg| !arg.is_empty() && Path::new(&arg).components().next().is_some())
        .map(PathBuf::from)
}

fn main() {
    gtk::init().expect("GTK initialization failed");
    finn_ui::theme();
    let app = app::build_ui(first_cli_path());
    app.window().connect_destroy(|_| gtk::main_quit());
    app.show_all();
    gtk::main();
}
