//! FinnOS Archive — frosted glass archive inspector, creator, and safe extractor.

mod archive;

use archive::{
    create_archive, default_extract_here_dir, extract_archive, format_bytes, inspect_archive,
    ArchiveEntry, ArchiveSummary,
};
use finn_ui::{
    glass::{GlassCard, GlassWindow, WindowControlsPill},
    gtk::{
        self, gdk, gio, glib, prelude::*, Align, Box, Button, CellRendererText,
        FileChooserAction, FileChooserDialog, FileFilter, Label, ListStore, Orientation,
        PolicyType, ProgressBar, ResponseType, ScrolledWindow, SearchEntry, TreeView,
        TreeViewColumn, Window,
    },
    preferences, style,
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

#[derive(Clone)]
struct AppState {
    window: Window,
    summary: Rc<RefCell<Option<ArchiveSummary>>>,
    store: ListStore,
    search: SearchEntry,
    card_name: Label,
    card_count: Label,
    card_size: Label,
    card_ratio: Label,
    status_lbl: Label,
    progress: ProgressBar,
    toolbar_btns: Vec<Button>,
    extract_btns: Vec<Button>,
}

impl AppState {
    fn set_busy(&self, busy: bool, message: &str) {
        for btn in &self.toolbar_btns {
            btn.set_sensitive(!busy);
        }
        let has_archive = self.summary.borrow().is_some();
        for btn in &self.extract_btns {
            btn.set_sensitive(!busy && has_archive);
        }
        self.status_lbl.set_text(message);
        self.progress.set_visible(busy);
        if busy {
            self.progress.pulse();
        }
    }

    fn apply_summary(&self, summary: ArchiveSummary) {
        let name = summary
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let entry_count = summary.entries.len();
        self.card_name.set_text(&name);
        self.card_count.set_text(&format!(
            "{entry_count} {}",
            if entry_count == 1 { "item" } else { "items" }
        ));
        self.card_size
            .set_text(&format_bytes(summary.total_uncompressed));
        self.card_ratio.set_text(&summary.compression_ratio_label());

        let warn = if summary.unsafe_count > 0 {
            format!(
                " · ⚠ {} unsafe/symlink entry(s) blocked on extract",
                summary.unsafe_count
            )
        } else {
            String::new()
        };
        let fmt = summary.format.label();
        let size = format_bytes(summary.archive_size);
        *self.summary.borrow_mut() = Some(summary);
        self.refresh_rows();
        self.set_busy(false, &format!("{fmt} · {size}{warn}"));
    }

    fn refresh_rows(&self) {
        self.store.clear();
        let query = self.search.text().to_string().to_lowercase();
        let Some(ref summary) = *self.summary.borrow() else {
            return;
        };
        for entry in &summary.entries {
            if !query.is_empty() && !entry.path.to_lowercase().contains(&query) {
                continue;
            }
            self.append_row(entry);
        }
    }

    fn append_row(&self, entry: &ArchiveEntry) {
        let uncomp = if entry.is_dir {
            "—".into()
        } else {
            format_bytes(entry.uncompressed_size)
        };
        let comp = match entry.compressed_size {
            Some(sz) if !entry.is_dir => format_bytes(sz),
            _ => "—".into(),
        };
        let iter = self.store.append();
        self.store.set(
            &iter,
            &[
                (0, &entry.path),
                (1, &entry.kind_label),
                (2, &uncomp),
                (3, &comp),
            ],
        );
    }

    fn open_path(&self, path: PathBuf) {
        let st = self.clone();
        self.set_busy(true, "Inspecting archive…");
        glib::MainContext::default().spawn_local(async move {
            let res = gio::spawn_blocking(move || inspect_archive(&path)).await;
            match res {
                Ok(Ok(summary)) => st.apply_summary(summary),
                Ok(Err(err)) => st.set_busy(false, &err.to_string()),
                Err(_) => st.set_busy(false, "Inspection interrupted"),
            }
        });
    }

    fn extract_to(&self, dest: PathBuf, allow_overwrite: bool) {
        let Some(path) = self.summary.borrow().as_ref().map(|s| s.path.clone()) else {
            return;
        };
        let st = self.clone();
        self.set_busy(true, "Extracting safely…");
        glib::MainContext::default().spawn_local(async move {
            let dest_clone = dest.clone();
            let res = gio::spawn_blocking(move || {
                extract_archive(&path, &dest_clone, allow_overwrite)
            })
            .await;
            match res {
                Ok(Ok(report)) => st.set_busy(
                    false,
                    &format!(
                        "Extracted {} files, {} folders ({}) to {}",
                        report.files,
                        report.dirs,
                        format_bytes(report.bytes),
                        dest.display()
                    ),
                ),
                Ok(Err(err)) => st.set_busy(false, &err.to_string()),
                Err(_) => st.set_busy(false, "Extraction interrupted"),
            }
        });
    }

    fn create_from_folder(&self) {
        let Some(folder) = choose_path(
            &self.window,
            FileChooserAction::SelectFolder,
            "Choose folder to compress",
            "Select",
            None,
            &[],
        ) else {
            return;
        };
        let default_name = format!(
            "{}.zip",
            folder
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("archive")
        );
        let Some(mut out_path) = choose_path(
            &self.window,
            FileChooserAction::Save,
            "Save archive (.zip or .tar.gz)",
            "Create",
            Some(&default_name),
            &["*.zip", "*.tar.gz", "*.tgz"],
        ) else {
            return;
        };
        let lower = out_path.to_string_lossy().to_ascii_lowercase();
        if !lower.ends_with(".zip") && !lower.ends_with(".tar.gz") && !lower.ends_with(".tgz") {
            out_path.as_mut_os_string().push(".zip");
        }
        let st = self.clone();
        self.set_busy(true, "Creating archive…");
        glib::MainContext::default().spawn_local(async move {
            let out_clone = out_path.clone();
            let res = gio::spawn_blocking(move || create_archive(&folder, &out_clone)).await;
            match res {
                Ok(Ok(())) => {
                    st.set_busy(false, &format!("Created {}", out_path.display()));
                    st.open_path(out_path);
                }
                Ok(Err(err)) => st.set_busy(false, &err.to_string()),
                Err(_) => st.set_busy(false, "Archive creation interrupted"),
            }
        });
    }
}

fn choose_path(
    parent: &Window,
    action: FileChooserAction,
    title: &str,
    accept: &str,
    default_name: Option<&str>,
    patterns: &[&str],
) -> Option<PathBuf> {
    let dialog = FileChooserDialog::with_buttons(
        Some(title),
        Some(parent),
        action,
        &[
            ("Cancel", ResponseType::Cancel),
            (accept, ResponseType::Accept),
        ],
    );
    if !patterns.is_empty() {
        let filter = FileFilter::new();
        filter.set_name(Some("Supported Archives"));
        for pat in patterns {
            filter.add_pattern(pat);
        }
        dialog.add_filter(filter);
        let all = FileFilter::new();
        all.set_name(Some("All files"));
        all.add_pattern("*");
        dialog.add_filter(all);
    }
    if action == FileChooserAction::Save {
        dialog.set_current_name(default_name.unwrap_or("archive.zip"));
    }
    let chosen = (dialog.run() == ResponseType::Accept)
        .then(|| dialog.filename())
        .flatten();
    dialog.close();
    chosen
}

fn make_summary_card(caption: &str, initial_val: &str) -> (GlassCard, Label) {
    let card = GlassCard::with_radius(10.0);
    let inner = Box::new(Orientation::Vertical, 2);
    inner.set_margin_start(12);
    inner.set_margin_end(12);
    inner.set_margin_top(8);
    inner.set_margin_bottom(8);
    let cap = Label::new(Some(caption));
    cap.set_xalign(0.0);
    style(&cap, "arch-card-cap");
    let val = Label::new(Some(initial_val));
    val.set_xalign(0.0);
    val.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    style(&val, "arch-card-val");
    inner.pack_start(&cap, false, false, 0);
    inner.pack_start(&val, false, false, 0);
    card.add(&inner);
    (card, val)
}

fn install_css(window: &Window) {
    let build = |pref: &preferences::Preferences| -> String {
        let accent = pref.accent.as_deref().unwrap_or("#0066DB");
        if pref.dark {
            format!(
                r#"
.arch-toolbar {{
    background: rgba(255, 255, 255, 0.05);
    border-bottom: 1px solid rgba(255, 255, 255, 0.09);
    padding: 8px 12px;
}}
.arch-btn {{
    background: rgba(255, 255, 255, 0.08);
    color: #F5F7FA;
    border: 1px solid rgba(255, 255, 255, 0.11);
    border-radius: 8px;
    min-height: 28px;
    padding: 0 11px;
    font-size: 12px;
    font-weight: 500;
    box-shadow: none;
}}
.arch-btn:hover {{ background: rgba(255, 255, 255, 0.15); }}
.arch-btn:disabled {{ opacity: 0.4; }}
.arch-btn.primary {{ background: {accent}; color: #FFFFFF; border-color: transparent; }}
.arch-btn.primary:hover {{ background: shade({accent}, 1.12); }}
.arch-search {{
    background: rgba(255, 255, 255, 0.08);
    color: #F5F7FA;
    border: 1px solid rgba(255, 255, 255, 0.10);
    border-radius: 100px;
    min-height: 28px;
    padding: 0 10px;
    font-size: 12px;
}}
.arch-search:focus {{ border-color: {accent}; }}
.arch-card-cap {{ font-size: 11px; color: #949DAE; font-weight: 500; }}
.arch-card-val {{ font-size: 14px; color: #F5F7FA; font-weight: 600; }}
.arch-table-wrap {{
    background: rgba(12, 15, 22, 0.42);
    border: 1px solid rgba(255, 255, 255, 0.09);
    border-radius: 10px;
}}
.arch-table {{ background: transparent; color: #E2E8F0; font-size: 13px; }}
.arch-table header button {{
    background: rgba(255, 255, 255, 0.06);
    color: #CBD5E1;
    border: none;
    border-bottom: 1px solid rgba(255, 255, 255, 0.08);
    font-size: 12px;
    font-weight: 600;
    padding: 6px 10px;
}}
.arch-footer {{
    background: rgba(255, 255, 255, 0.04);
    border-top: 1px solid rgba(255, 255, 255, 0.08);
    padding: 6px 14px;
}}
.arch-status {{ font-size: 12px; color: #9BA4B5; }}
"#
            )
        } else {
            format!(
                r#"
.arch-toolbar {{
    background: rgba(255, 255, 255, 0.46);
    border-bottom: 1px solid rgba(0, 0, 0, 0.07);
    padding: 8px 12px;
}}
.arch-btn {{
    background: rgba(255, 255, 255, 0.80);
    color: #0F141A;
    border: 1px solid rgba(0, 0, 0, 0.09);
    border-radius: 8px;
    min-height: 28px;
    padding: 0 11px;
    font-size: 12px;
    font-weight: 500;
    box-shadow: none;
}}
.arch-btn:hover {{ background: rgba(0, 0, 0, 0.06); }}
.arch-btn:disabled {{ opacity: 0.4; }}
.arch-btn.primary {{ background: {accent}; color: #FFFFFF; border-color: transparent; }}
.arch-btn.primary:hover {{ background: shade({accent}, 0.90); }}
.arch-search {{
    background: rgba(255, 255, 255, 0.82);
    color: #0F141A;
    border: 1px solid rgba(0, 0, 0, 0.09);
    border-radius: 100px;
    min-height: 28px;
    padding: 0 10px;
    font-size: 12px;
}}
.arch-search:focus {{ border-color: {accent}; }}
.arch-card-cap {{ font-size: 11px; color: #646D7A; font-weight: 500; }}
.arch-card-val {{ font-size: 14px; color: #0F141A; font-weight: 600; }}
.arch-table-wrap {{
    background: rgba(255, 255, 255, 0.66);
    border: 1px solid rgba(0, 0, 0, 0.07);
    border-radius: 10px;
}}
.arch-table {{ background: transparent; color: #0F141A; font-size: 13px; }}
.arch-table header button {{
    background: rgba(0, 0, 0, 0.04);
    color: #475569;
    border: none;
    border-bottom: 1px solid rgba(0, 0, 0, 0.07);
    font-size: 12px;
    font-weight: 600;
    padding: 6px 10px;
}}
.arch-footer {{
    background: rgba(255, 255, 255, 0.45);
    border-top: 1px solid rgba(0, 0, 0, 0.06);
    padding: 6px 14px;
}}
.arch-status {{ font-size: 12px; color: #566070; }}
"#
            )
        }
    };
    let provider = gtk::CssProvider::new();
    let _ = provider.load_from_data(build(&preferences::current()).as_bytes());
    if let Some(screen) = gdk::Screen::default() {
        gtk::StyleContext::add_provider_for_screen(
            &screen,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }
    preferences::subscribe_widget(window, move |_, pref| {
        let _ = provider.load_from_data(build(pref).as_bytes());
    });
}

fn build_ui(initial: Option<PathBuf>) -> GlassWindow {
    let glass = GlassWindow::new("Archive", 820, 520, 12.0);
    glass.set_tint_alpha(0.76);
    let win = glass.window().clone();
    win.set_size_request(640, 400);
    install_css(&win);

    let root = Box::new(Orientation::Vertical, 0);

    // Top frosted toolbar
    let tb_eb = gtk::EventBox::new();
    tb_eb.set_visible_window(false);
    let toolbar = Box::new(Orientation::Horizontal, 6);
    style(&toolbar, "arch-toolbar");
    tb_eb.add(&toolbar);
    GlassWindow::attach_drag_handle(&win, &tb_eb);

    let open_btn = Button::with_label("Open Archive");
    open_btn.set_focus_on_click(false);
    style(&open_btn, "arch-btn");
    style(&open_btn, "primary");

    let extract_here_btn = Button::with_label("Extract Here");
    extract_here_btn.set_focus_on_click(false);
    extract_here_btn.set_sensitive(false);
    style(&extract_here_btn, "arch-btn");

    let extract_to_btn = Button::with_label("Extract To…");
    extract_to_btn.set_focus_on_click(false);
    extract_to_btn.set_sensitive(false);
    style(&extract_to_btn, "arch-btn");

    let create_btn = Button::with_label("Create Archive");
    create_btn.set_focus_on_click(false);
    style(&create_btn, "arch-btn");

    let spacer = Box::new(Orientation::Horizontal, 0);
    let search = SearchEntry::new();
    search.set_placeholder_text(Some("Filter entries…"));
    search.set_width_request(180);
    style(&search, "arch-search");

    let controls = WindowControlsPill::new(&win);

    toolbar.pack_start(&open_btn, false, false, 0);
    toolbar.pack_start(&extract_here_btn, false, false, 0);
    toolbar.pack_start(&extract_to_btn, false, false, 0);
    toolbar.pack_start(&create_btn, false, false, 0);
    toolbar.pack_start(&spacer, true, true, 0);
    toolbar.pack_start(&search, false, false, 4);
    toolbar.pack_start(controls.widget(), false, false, 2);
    root.pack_start(&tb_eb, false, false, 0);

    // Summary GlassCards row
    let cards_row = Box::new(Orientation::Horizontal, 10);
    cards_row.set_homogeneous(true);
    cards_row.set_margin_start(14);
    cards_row.set_margin_end(14);
    cards_row.set_margin_top(12);
    cards_row.set_margin_bottom(10);

    let (c_name, card_name) = make_summary_card("Archive", "None open");
    let (c_count, card_count) = make_summary_card("Entries", "—");
    let (c_size, card_size) = make_summary_card("Uncompressed", "—");
    let (c_ratio, card_ratio) = make_summary_card("Ratio", "—");
    for c in [c_name, c_count, c_size, c_ratio] {
        cards_row.pack_start(c.widget(), true, true, 0);
    }
    root.pack_start(&cards_row, false, false, 0);

    // Entries TreeView
    let store = ListStore::new(&[
        glib::Type::STRING,
        glib::Type::STRING,
        glib::Type::STRING,
        glib::Type::STRING,
    ]);
    let tree = TreeView::with_model(&store);
    tree.set_headers_visible(true);
    tree.set_search_column(0);
    style(&tree, "arch-table");

    for (idx, (title, expand, align)) in [
        ("Path", true, 0.0),
        ("Type", false, 0.0),
        ("Size", false, 1.0),
        ("Compressed", false, 1.0),
    ]
    .into_iter()
    .enumerate()
    {
        let col = TreeViewColumn::new();
        col.set_title(title);
        col.set_resizable(true);
        col.set_expand(expand);
        let cell = CellRendererText::new();
        gtk::prelude::CellRendererExt::set_alignment(&cell, align, 0.5);
        if idx == 0 {
            cell.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        }
        gtk::prelude::TreeViewColumnExt::pack_start(&col, &cell, true);
        gtk::prelude::TreeViewColumnExt::add_attribute(&col, &cell, "text", idx as i32);
        tree.append_column(&col);
    }

    let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(PolicyType::Automatic, PolicyType::Automatic);
    scroll.set_margin_start(14);
    scroll.set_margin_end(14);
    scroll.set_margin_bottom(10);
    style(&scroll, "arch-table-wrap");
    scroll.add(&tree);
    root.pack_start(&scroll, true, true, 0);

    // Footer status + progress bar
    let footer = Box::new(Orientation::Horizontal, 10);
    style(&footer, "arch-footer");
    let status_lbl = Label::new(Some(
        "Open a .zip, .tar.gz, .tgz, or .tar archive to inspect or extract safely.",
    ));
    status_lbl.set_xalign(0.0);
    status_lbl.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    style(&status_lbl, "arch-status");
    let progress = ProgressBar::new();
    progress.set_size_request(140, -1);
    progress.set_valign(Align::Center);
    progress.set_no_show_all(true);
    footer.pack_start(&status_lbl, true, true, 0);
    footer.pack_end(&progress, false, false, 0);
    root.pack_end(&footer, false, false, 0);

    glass.set_child(&root);

    let state = AppState {
        window: win.clone(),
        summary: Rc::new(RefCell::new(None)),
        store,
        search: search.clone(),
        card_name,
        card_count,
        card_size,
        card_ratio,
        status_lbl,
        progress,
        toolbar_btns: vec![open_btn.clone(), create_btn.clone()],
        extract_btns: vec![extract_here_btn.clone(), extract_to_btn.clone()],
    };

    let st = state.clone();
    open_btn.connect_clicked(move |_| {
        if let Some(p) = choose_path(
            &st.window,
            FileChooserAction::Open,
            "Open archive",
            "Open",
            None,
            &["*.zip", "*.tar.gz", "*.tgz", "*.tar"],
        ) {
            st.open_path(p);
        }
    });

    let st = state.clone();
    extract_here_btn.connect_clicked(move |_| {
        let Some(arch) = st.summary.borrow().as_ref().map(|s| s.path.clone()) else {
            return;
        };
        match default_extract_here_dir(&arch) {
            Ok(dest) => st.extract_to(dest, false),
            Err(err) => st.set_busy(false, &err.to_string()),
        }
    });

    let st = state.clone();
    extract_to_btn.connect_clicked(move |_| {
        if let Some(dest) = choose_path(
            &st.window,
            FileChooserAction::SelectFolder,
            "Extract archive to folder",
            "Extract",
            None,
            &[],
        ) {
            st.extract_to(dest, false);
        }
    });

    let st = state.clone();
    create_btn.connect_clicked(move |_| st.create_from_folder());

    let st = state.clone();
    search.connect_search_changed(move |_| st.refresh_rows());

    let st = state.clone();
    win.connect_key_press_event(move |_, ev| {
        let ctrl = ev.state().contains(gdk::ModifierType::CONTROL_MASK);
        if ctrl {
            match ev.keyval() {
                gdk::keys::constants::o | gdk::keys::constants::O => {
                    if let Some(p) = choose_path(
                        &st.window,
                        FileChooserAction::Open,
                        "Open archive",
                        "Open",
                        None,
                        &["*.zip", "*.tar.gz", "*.tgz", "*.tar"],
                    ) {
                        st.open_path(p);
                    }
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::f | gdk::keys::constants::F => {
                    st.search.grab_focus();
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
        }
        glib::Propagation::Proceed
    });

    if let Some(path) = initial {
        state.open_path(path);
    }

    glass
}

fn first_cli_path() -> Option<PathBuf> {
    std::env::args_os()
        .nth(1)
        .filter(|arg| !arg.is_empty() && Path::new(arg).components().next().is_some())
        .map(PathBuf::from)
}

fn main() {
    gtk::init().expect("GTK initialization failed");
    finn_ui::theme();
    let app = build_ui(first_cli_path());
    app.window().connect_destroy(|_| gtk::main_quit());
    app.show_all();
    gtk::main();
}
