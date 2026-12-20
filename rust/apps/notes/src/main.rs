//! FinnOS Notes — frosted glass note editor with guarded atomic saves.

mod storage;
mod theme;

use finn_ui::{
    glass::{GlassSidebar, GlassWindow, WindowControlsPill},
    gtk::{
        self, gdk, glib, prelude::*, Align, Box, Button, FileChooserAction, FileChooserDialog,
        FileFilter, Label, ListBox, ListBoxRow, Orientation, PolicyType, ResponseType,
        Overlay, ScrolledWindow, SearchEntry, SelectionMode, TextBuffer, TextView, Window,
    },
    intelligence, style,
};
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::SystemTime,
};
use storage::{
    allocate_note_path, create_note, delete_note, derive_title_and_snippet, ensure_notes_dir,
    export_note, format_relative_time, list_notes, load_note, notes_dir, text_counts, NoteDocument,
    NoteSummary, StorageError,
};

#[derive(Clone)]
enum PendingAction {
    NewNote,
    OpenPath(PathBuf, bool),
    OpenDialog,
    CloseWindow,
}

#[derive(Clone)]
struct AppState {
    window: Window,
    notes_dir: Option<PathBuf>,
    current: Rc<RefCell<Option<NoteDocument>>>,
    pending: Rc<RefCell<Option<PendingAction>>>,
    suppress_dirty: Rc<Cell<bool>>,
    suppress_select: Rc<Cell<bool>>,
    allow_close: Rc<Cell<bool>>,
    confirm_delete_path: Rc<RefCell<Option<PathBuf>>>,
    buffer: TextBuffer,
    list: ListBox,
    search: SearchEntry,
    title_lbl: Label,
    badge_lbl: Label,
    counts_lbl: Label,
    confirm_bar: Box,
    confirm_lbl: Label,
    force_save_btn: Button,
    conflict_active: Rc<Cell<bool>>,
}

impl AppState {
    fn editor_text(&self) -> String {
        let (a, b) = self.buffer.bounds();
        self.buffer
            .text(&a, &b, true)
            .map(|g| g.to_string())
            .unwrap_or_default()
    }

    fn set_editor_text(&self, text: &str) {
        self.suppress_dirty.set(true);
        self.buffer.set_text(text);
        self.buffer.set_modified(false);
        self.suppress_dirty.set(false);
        self.update_counts();
    }

    fn update_counts(&self) {
        let text = self.editor_text();
        let (words, chars) = text_counts(&text);
        let word_word = if words == 1 { "word" } else { "words" };
        let char_word = if chars == 1 { "char" } else { "chars" };
        self.counts_lbl
            .set_text(&format!("{words} {word_word} · {chars} {char_word}"));
    }

    fn set_badge(&self, text: &str, kind: &str) {
        let ctx = self.badge_lbl.style_context();
        ctx.remove_class("dirty");
        ctx.remove_class("error");
        if !kind.is_empty() {
            ctx.add_class(kind);
        }
        self.badge_lbl.set_text(text);
    }

    fn update_header_title(&self) {
        let title = match self.current.borrow().as_ref() {
            Some(doc) => {
                let text = self.editor_text();
                derive_title_and_snippet(&text, &doc.path).0
            }
            None => {
                let text = self.editor_text();
                let first = text
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty())
                    .map(|l| l.trim_start_matches('#').trim())
                    .filter(|l| !l.is_empty());
                first.unwrap_or("Untitled Note").chars().take(42).collect()
            }
        };
        self.title_lbl.set_text(&title);
    }

    fn hide_confirm(&self) {
        *self.pending.borrow_mut() = None;
        self.conflict_active.set(false);
        self.force_save_btn.set_visible(false);
        self.confirm_bar.set_visible(false);
    }

    fn show_unsaved_confirm(&self, action: PendingAction, message: &str) {
        *self.pending.borrow_mut() = Some(action);
        self.conflict_active.set(false);
        self.force_save_btn.set_visible(false);
        self.confirm_lbl.set_text(message);
        self.confirm_bar.set_visible(true);
    }

    fn save_current(&self) -> bool {
        let text = self.editor_text();
        let mut doc_opt = self.current.borrow_mut();
        let result = if let Some(doc) = doc_opt.as_mut() {
            doc.save(&text)
        } else {
            let Some(dir) = self.notes_dir.clone() else {
                drop(doc_opt);
                self.set_badge("No notes folder", "error");
                return false;
            };
            if let Err(err) = ensure_notes_dir(&dir) {
                drop(doc_opt);
                self.set_badge(&err.to_string(), "error");
                return false;
            }
            let title_hint = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("untitled");
            let path = allocate_note_path(&dir, title_hint);
            match create_note(&path, &text, true) {
                Ok(doc) => {
                    *doc_opt = Some(doc);
                    Ok(())
                }
                Err(err) => Err(err),
            }
        };
        drop(doc_opt);

        match result {
            Ok(()) => {
                self.buffer.set_modified(false);
                self.hide_confirm();
                self.set_badge("Saved", "");
                self.update_header_title();
                self.refresh_sidebar();
                true
            }
            Err(StorageError::Conflict(msg)) => {
                self.set_badge("Conflict", "error");
                self.conflict_active.set(true);
                self.force_save_btn.set_visible(true);
                self.confirm_lbl.set_text(&msg);
                self.confirm_bar.set_visible(true);
                false
            }
            Err(err) => {
                self.set_badge(&err.to_string(), "error");
                false
            }
        }
    }

    fn execute_action(&self, action: PendingAction) {
        match action {
            PendingAction::NewNote => {
                *self.current.borrow_mut() = None;
                self.set_editor_text("");
                self.hide_confirm();
                self.set_badge("New", "");
                self.update_header_title();
                self.suppress_select.set(true);
                self.list.unselect_all();
                self.suppress_select.set(false);
            }
            PendingAction::OpenPath(path, managed) => match load_note(&path, managed) {
                Ok((doc, text)) => {
                    *self.current.borrow_mut() = Some(doc);
                    self.set_editor_text(&text);
                    self.hide_confirm();
                    self.set_badge("Saved", "");
                    self.update_header_title();
                    self.refresh_sidebar();
                }
                Err(err) => {
                    self.set_badge(&err.to_string(), "error");
                }
            },
            PendingAction::OpenDialog => {
                if let Some(path) = choose_file(&self.window, false, "Open note", None) {
                    self.execute_action(PendingAction::OpenPath(path, false));
                }
            }
            PendingAction::CloseWindow => {
                self.allow_close.set(true);
                self.window.close();
            }
        }
    }

    fn request_action(&self, action: PendingAction) {
        if self.buffer.is_modified() {
            let msg = match action {
                PendingAction::CloseWindow => "You have unsaved changes before closing.",
                _ => "You have unsaved changes in this note.",
            };
            self.show_unsaved_confirm(action, msg);
        } else {
            self.execute_action(action);
        }
    }

    fn export_current(&self) {
        let suggested = self
            .current
            .borrow()
            .as_ref()
            .and_then(|d| d.path.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("note.md")
            .to_owned();
        let Some(path) = choose_file(&self.window, true, "Export note", Some(&suggested)) else {
            return;
        };
        let text = self.editor_text();
        match export_note(&path, &text, false) {
            Ok(()) => self.set_badge("Exported", ""),
            Err(StorageError::Conflict(_)) => {
                // Ask via inline confirmation bar using GTK modal only on explicit overwrite choice.
                let dialog = gtk::MessageDialog::new(
                    Some(&self.window),
                    gtk::DialogFlags::MODAL,
                    gtk::MessageType::Question,
                    gtk::ButtonsType::None,
                    "A file already exists at that location. Replace it?",
                );
                dialog.add_button("Cancel", ResponseType::Cancel);
                dialog.add_button("Replace", ResponseType::Accept);
                let replace = dialog.run() == ResponseType::Accept;
                dialog.close();
                if replace {
                    match export_note(&path, &text, true) {
                        Ok(()) => self.set_badge("Exported", ""),
                        Err(e) => self.set_badge(&e.to_string(), "error"),
                    }
                }
            }
            Err(err) => self.set_badge(&err.to_string(), "error"),
        }
    }

    fn refresh_sidebar(&self) {
        self.suppress_select.set(true);
        for child in self.list.children() {
            self.list.remove(&child);
        }
        let query = self.search.text().to_string().to_lowercase();
        let active_path = self.current.borrow().as_ref().map(|d| d.path.clone());
        let confirm_path = self.confirm_delete_path.borrow().clone();
        let now = SystemTime::now();

        let items: Vec<NoteSummary> = self
            .notes_dir
            .as_deref()
            .map(list_notes)
            .unwrap_or_default()
            .into_iter()
            .filter(|n| {
                query.is_empty()
                    || n.title.to_lowercase().contains(&query)
                    || n.snippet.to_lowercase().contains(&query)
            })
            .collect();

        let mut selected_row = None;
        for note in items {
            let row = ListBoxRow::new();
            let card = Box::new(Orientation::Vertical, 3);
            style(&card, "notes-card");

            let top = Box::new(Orientation::Horizontal, 4);
            let title = Label::new(Some(&note.title));
            title.set_xalign(0.0);
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);
            style(&title, "notes-card-title");
            top.pack_start(&title, true, true, 0);

            let is_confirming = confirm_path.as_ref() == Some(&note.path);
            let del = Button::with_label(if is_confirming { "Delete?" } else { "×" });
            del.set_focus_on_click(false);
            del.set_tooltip_text(Some(if is_confirming {
                "Click again to permanently delete"
            } else {
                "Delete note"
            }));
            style(&del, "notes-del-btn");
            if is_confirming {
                style(&del, "confirming");
            }
            let st_del = self.clone();
            let del_path = note.path.clone();
            del.connect_clicked(move |_| {
                let already = st_del.confirm_delete_path.borrow().as_ref() == Some(&del_path);
                if already {
                    *st_del.confirm_delete_path.borrow_mut() = None;
                    if let Err(err) = delete_note(&del_path) {
                        st_del.set_badge(&err.to_string(), "error");
                    } else {
                        let was_open = st_del
                            .current
                            .borrow()
                            .as_ref()
                            .is_some_and(|d| d.path == del_path);
                        if was_open {
                            st_del.execute_action(PendingAction::NewNote);
                        }
                        st_del.refresh_sidebar();
                    }
                } else {
                    *st_del.confirm_delete_path.borrow_mut() = Some(del_path.clone());
                    st_del.refresh_sidebar();
                }
            });
            top.pack_end(&del, false, false, 0);
            card.pack_start(&top, false, false, 0);

            let snippet = Label::new(Some(&note.snippet));
            snippet.set_xalign(0.0);
            snippet.set_ellipsize(gtk::pango::EllipsizeMode::End);
            style(&snippet, "notes-card-snippet");
            card.pack_start(&snippet, false, false, 0);

            let time_lbl = Label::new(Some(&format_relative_time(note.modified, now)));
            time_lbl.set_xalign(0.0);
            style(&time_lbl, "notes-card-time");
            card.pack_start(&time_lbl, false, false, 0);

            // Store note path as widget name for safe lookup without unsafe data pointers.
            row.set_widget_name(&note.path.to_string_lossy());
            row.add(&card);
            row.show_all();
            self.list.add(&row);
            if active_path.as_ref() == Some(&note.path) {
                selected_row = Some(row);
            }
        }
        if let Some(row) = selected_row {
            self.list.select_row(Some(&row));
        }
        self.suppress_select.set(false);
    }
}

fn choose_file(
    parent: &Window,
    save: bool,
    title: &str,
    default_name: Option<&str>,
) -> Option<PathBuf> {
    let accept = if save { "Export" } else { "Open" };
    let dialog = FileChooserDialog::with_buttons(
        Some(title),
        Some(parent),
        if save {
            FileChooserAction::Save
        } else {
            FileChooserAction::Open
        },
        &[
            ("Cancel", ResponseType::Cancel),
            (accept, ResponseType::Accept),
        ],
    );
    let filter = FileFilter::new();
    filter.set_name(Some("Text & Markdown"));
    for pat in ["*.md", "*.markdown", "*.txt"] {
        filter.add_pattern(pat);
    }
    dialog.add_filter(filter);
    if save {
        dialog.set_current_name(default_name.unwrap_or("note.md"));
    }
    let path = (dialog.run() == ResponseType::Accept)
        .then(|| dialog.filename())
        .flatten();
    dialog.close();
    path
}

fn build_ui(cli_file: Option<PathBuf>) -> GlassWindow {
    let glass = GlassWindow::new("Notes", 860, 540, 12.0);
    glass.set_tint_alpha(0.76);
    let win = glass.window().clone();
    win.set_size_request(620, 420);
    theme::install(&win);

    let root = Box::new(Orientation::Horizontal, 0);
    let root_overlay = Overlay::new();
    root_overlay.add(&root);

    // 240px frosted sidebar
    let sidebar = GlassSidebar::new(240);
    let sb_top = Box::new(Orientation::Horizontal, 8);
    sb_top.set_margin_start(14);
    sb_top.set_margin_end(12);
    sb_top.set_margin_top(14);
    sb_top.set_margin_bottom(8);
    GlassWindow::attach_drag_handle(&win, &sb_top);

    let sb_title = Label::new(Some("Notes"));
    sb_title.set_xalign(0.0);
    style(&sb_title, "notes-sidebar-title");
    sb_top.pack_start(&sb_title, true, true, 0);

    let new_btn = Button::with_label("+");
    new_btn.set_tooltip_text(Some("New Note (Ctrl+N)"));
    new_btn.set_focus_on_click(false);
    style(&new_btn, "notes-icon-btn");
    sb_top.pack_end(&new_btn, false, false, 0);
    sidebar.add(&sb_top);

    let search = SearchEntry::new();
    search.set_placeholder_text(Some("Search notes…"));
    search.set_margin_start(12);
    search.set_margin_end(12);
    search.set_margin_bottom(8);
    style(&search, "notes-search");
    sidebar.add(&search);

    let list_scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    list_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    list_scroll.set_margin_start(10);
    list_scroll.set_margin_end(10);
    list_scroll.set_margin_bottom(10);
    let list = ListBox::new();
    list.set_selection_mode(SelectionMode::Single);
    list.set_activate_on_single_click(true);
    style(&list, "notes-list");
    list_scroll.add(&list);
    sidebar.widget().pack_start(&list_scroll, true, true, 0);
    root.pack_start(sidebar.widget(), false, false, 0);

    // Editor pane
    let pane = Box::new(Orientation::Vertical, 0);
    let header_eb = gtk::EventBox::new();
    header_eb.set_visible_window(false);
    let header = Box::new(Orientation::Horizontal, 8);
    header.set_margin_start(16);
    header.set_margin_end(12);
    header.set_margin_top(10);
    header.set_margin_bottom(8);
    header_eb.add(&header);
    GlassWindow::attach_drag_handle(&win, &header_eb);

    let title_lbl = Label::new(Some("Untitled Note"));
    title_lbl.set_xalign(0.0);
    title_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    style(&title_lbl, "notes-header-title");
    header.pack_start(&title_lbl, false, false, 0);

    let badge_lbl = Label::new(Some("New"));
    badge_lbl.set_valign(Align::Center);
    style(&badge_lbl, "notes-badge");
    header.pack_start(&badge_lbl, false, false, 0);

    let spacer = Box::new(Orientation::Horizontal, 0);
    header.pack_start(&spacer, true, true, 0);

    let ai_btn = Button::new();
    ai_btn.set_tooltip_text(Some("FinnIntelligence"));
    ai_btn.set_focus_on_click(false);
    ai_btn.add(&intelligence::orb_widget(18));
    style(&ai_btn, "notes-ai-btn");
    header.pack_start(&ai_btn, false, false, 0);

    let open_btn = Button::with_label("Open");
    open_btn.set_focus_on_click(false);
    style(&open_btn, "notes-action-btn");
    let export_btn = Button::with_label("Export");
    export_btn.set_focus_on_click(false);
    style(&export_btn, "notes-action-btn");
    let save_btn = Button::with_label("Save");
    save_btn.set_focus_on_click(false);
    style(&save_btn, "notes-action-btn");
    style(&save_btn, "primary");

    header.pack_start(&open_btn, false, false, 0);
    header.pack_start(&export_btn, false, false, 0);
    header.pack_start(&save_btn, false, false, 0);

    let controls = WindowControlsPill::new(&win);
    controls.widget().set_margin_start(6);
    header.pack_start(controls.widget(), false, false, 0);
    pane.pack_start(&header_eb, false, false, 0);

    // Inline unsaved / conflict confirmation bar
    let confirm_bar = Box::new(Orientation::Horizontal, 8);
    confirm_bar.set_margin_start(16);
    confirm_bar.set_margin_end(16);
    confirm_bar.set_margin_bottom(8);
    confirm_bar.set_no_show_all(true);
    style(&confirm_bar, "notes-confirm-bar");
    let confirm_lbl = Label::new(Some("You have unsaved changes."));
    confirm_lbl.set_xalign(0.0);
    confirm_lbl.set_line_wrap(true);
    confirm_lbl.show();
    let keep_btn = Button::with_label("Keep editing");
    keep_btn.show();
    style(&keep_btn, "notes-action-btn");
    let discard_btn = Button::with_label("Discard");
    discard_btn.show();
    style(&discard_btn, "notes-action-btn");
    let save_continue_btn = Button::with_label("Save");
    save_continue_btn.show();
    style(&save_continue_btn, "notes-action-btn");
    style(&save_continue_btn, "primary");
    let force_save_btn = Button::with_label("Overwrite");
    force_save_btn.set_no_show_all(true);
    style(&force_save_btn, "notes-action-btn");
    style(&force_save_btn, "danger");

    confirm_bar.pack_start(&confirm_lbl, true, true, 0);
    confirm_bar.pack_end(&save_continue_btn, false, false, 0);
    confirm_bar.pack_end(&force_save_btn, false, false, 0);
    confirm_bar.pack_end(&discard_btn, false, false, 0);
    confirm_bar.pack_end(&keep_btn, false, false, 0);
    pane.pack_start(&confirm_bar, false, false, 0);

    // Editor canvas
    let editor_scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    editor_scroll.set_margin_start(16);
    editor_scroll.set_margin_end(16);
    editor_scroll.set_margin_bottom(10);
    style(&editor_scroll, "notes-editor-wrap");

    let view = TextView::new();
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_left_margin(16);
    view.set_right_margin(16);
    view.set_top_margin(14);
    view.set_bottom_margin(14);
    view.set_pixels_above_lines(2);
    view.set_pixels_below_lines(2);
    style(&view, "notes-editor");
    let buffer = view.buffer().expect("TextView buffer");

    // FinnIntelligence button: opens the Writing Tools panel for the whole note.
    let writing = intelligence::WritingTools::new(&view, &root_overlay);
    {
        let writing_button = writing.clone();
        let button_ref = ai_btn.clone();
        ai_btn.connect_clicked(move |_| writing_button.show_for_button(&button_ref));
    }
    // Right-click menu aligned with the Qt apps: a glass card with the
    // highlighted FinnIntelligence entry, then the standard edit rows.
    let text_menu = gtk::Popover::new(Some(&view));
    style(&text_menu, "ds-ctx");
    let menu_col = Box::new(Orientation::Vertical, 2);
    let menu_row = |text: &str| {
        let btn = Button::new();
        btn.set_relief(gtk::ReliefStyle::None);
        style(&btn, "ds-ctx-row");
        let label = Label::new(Some(text));
        label.set_xalign(0.0);
        btn.add(&label);
        btn
    };
    let ds_btn = Button::new();
    ds_btn.set_relief(gtk::ReliefStyle::None);
    style(&ds_btn, "ds-ctx-row");
    style(&ds_btn, "ds-ctx-intel");
    let ds_inner = Box::new(Orientation::Horizontal, 8);
    ds_inner.add(&intelligence::orb_widget(16));
    let ds_label = Label::new(Some("FinnIntelligence"));
    ds_label.set_xalign(0.0);
    ds_inner.add(&ds_label);
    ds_btn.add(&ds_inner);
    menu_col.pack_start(&ds_btn, false, false, 0);
    let sep = gtk::Separator::new(Orientation::Horizontal);
    style(&sep, "ds-ctx-sep");
    menu_col.pack_start(&sep, false, false, 0);
    let cut_btn = menu_row("Cut");
    let copy_btn = menu_row("Copy");
    let paste_btn = menu_row("Paste");
    let all_btn = menu_row("Select All");
    for row in [&cut_btn, &copy_btn, &paste_btn, &all_btn] {
        menu_col.pack_start(row, false, false, 0);
    }
    text_menu.add(&menu_col);

    let last_click: Rc<Cell<(i32, i32)>> = Rc::new(Cell::new((8, 8)));
    {
        let writing_menu = writing.clone();
        let popover = text_menu.clone();
        let anchor = last_click.clone();
        ds_btn.connect_clicked(move |_| {
            popover.popdown();
            let (x, y) = anchor.get();
            writing_menu.show_for_point(x, y);
        });
    }
    {
        let popover = text_menu.clone();
        let view_c = view.clone();
        cut_btn.connect_clicked(move |_| {
            popover.popdown();
            view_c.emit_cut_clipboard();
        });
    }
    {
        let popover = text_menu.clone();
        let view_c = view.clone();
        copy_btn.connect_clicked(move |_| {
            popover.popdown();
            view_c.emit_copy_clipboard();
        });
    }
    {
        let popover = text_menu.clone();
        let view_c = view.clone();
        paste_btn.connect_clicked(move |_| {
            popover.popdown();
            view_c.emit_paste_clipboard();
        });
    }
    {
        let popover = text_menu.clone();
        let buffer_c = buffer.clone();
        all_btn.connect_clicked(move |_| {
            popover.popdown();
            buffer_c.select_range(&buffer_c.start_iter(), &buffer_c.end_iter());
        });
    }
    {
        // Right-click opens the menu at the pointer; FinnIntelligence then opens the
        // writing bubble for the selection (or the whole note).
        let overlay_ref = root_overlay.clone();
        let popover = text_menu.clone();
        let anchor = last_click.clone();
        let cut = cut_btn.clone();
        let copy = copy_btn.clone();
        view.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
        view.connect_button_press_event(move |view, ev| {
            if ev.button() == 3 {
                let (lx, ly) = (ev.position().0 as i32, ev.position().1 as i32);
                let (x, y) = view
                    .translate_coordinates(&overlay_ref, lx, ly)
                    .unwrap_or((lx, ly));
                anchor.set((x, y));
                let has_sel = view
                    .buffer()
                    .map(|b| b.selection_bounds().is_some())
                    .unwrap_or(false);
                cut.set_sensitive(has_sel);
                copy.set_sensitive(has_sel);
                popover.set_pointing_to(&gdk::Rectangle::new(lx, ly, 1, 1));
                popover.popup();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    editor_scroll.add(&view);
    pane.pack_start(&editor_scroll, true, true, 0);

    // Bottom glass footer
    let footer = Box::new(Orientation::Horizontal, 8);
    style(&footer, "notes-footer");
    let path_hint = Label::new(Some("Fixel Display · Guarded atomic saves"));
    path_hint.set_xalign(0.0);
    let counts_lbl = Label::new(Some("0 words · 0 chars"));
    counts_lbl.set_xalign(1.0);
    footer.pack_start(&path_hint, true, true, 0);
    footer.pack_end(&counts_lbl, false, false, 0);
    pane.pack_end(&footer, false, false, 0);

    root.pack_start(&pane, true, true, 0);
    glass.set_child(&root_overlay);

    let dir = notes_dir();
    if let Some(ref d) = dir {
        let _ = ensure_notes_dir(d);
    }

    let state = AppState {
        window: win.clone(),
        notes_dir: dir,
        current: Rc::new(RefCell::new(None)),
        pending: Rc::new(RefCell::new(None)),
        suppress_dirty: Rc::new(Cell::new(false)),
        suppress_select: Rc::new(Cell::new(false)),
        allow_close: Rc::new(Cell::new(false)),
        confirm_delete_path: Rc::new(RefCell::new(None)),
        buffer: buffer.clone(),
        list: list.clone(),
        search: search.clone(),
        title_lbl,
        badge_lbl,
        counts_lbl,
        confirm_bar,
        confirm_lbl,
        force_save_btn: force_save_btn.clone(),
        conflict_active: Rc::new(Cell::new(false)),
    };

    // Wire buffer updates
    let st_buf = state.clone();
    buffer.connect_changed(move |_| {
        st_buf.update_counts();
        if !st_buf.suppress_dirty.get() {
            st_buf.update_header_title();
            st_buf.set_badge("Unsaved", "dirty");
        }
    });

    // Wire toolbar buttons
    let st = state.clone();
    new_btn.connect_clicked(move |_| st.request_action(PendingAction::NewNote));

    let st = state.clone();
    open_btn.connect_clicked(move |_| st.request_action(PendingAction::OpenDialog));

    let st = state.clone();
    save_btn.connect_clicked(move |_| {
        st.save_current();
    });

    let st = state.clone();
    export_btn.connect_clicked(move |_| st.export_current());

    // Wire inline confirmation bar
    let st = state.clone();
    keep_btn.connect_clicked(move |_| st.hide_confirm());

    let st = state.clone();
    discard_btn.connect_clicked(move |_| {
        let pending = st.pending.borrow_mut().take();
        st.hide_confirm();
        if let Some(action) = pending {
            st.execute_action(action);
        } else if let Some(doc) = st.current.borrow().as_ref() {
            let path = doc.path.clone();
            let managed = doc.managed;
            st.execute_action(PendingAction::OpenPath(path, managed));
        }
    });

    let st = state.clone();
    save_continue_btn.connect_clicked(move |_| {
        let pending = st.pending.borrow().clone();
        if st.save_current() {
            if let Some(action) = pending {
                st.execute_action(action);
            }
        }
    });

    let st = state.clone();
    force_save_btn.connect_clicked(move |_| {
        let text = st.editor_text();
        let res = st
            .current
            .borrow_mut()
            .as_mut()
            .map(|doc| doc.force_save(&text));
        match res {
            Some(Ok(())) => {
                st.buffer.set_modified(false);
                st.hide_confirm();
                st.set_badge("Saved", "");
                st.refresh_sidebar();
            }
            Some(Err(err)) => st.set_badge(&err.to_string(), "error"),
            None => st.hide_confirm(),
        }
    });

    // Wire search and sidebar selection
    let st = state.clone();
    search.connect_search_changed(move |_| st.refresh_sidebar());

    let st = state.clone();
    list.connect_row_selected(move |_, row| {
        if st.suppress_select.get() {
            return;
        }
        let Some(row) = row else { return };
        let path = PathBuf::from(row.widget_name().as_str());
        let same = st.current.borrow().as_ref().is_some_and(|d| d.path == path);
        if same {
            return;
        }
        st.request_action(PendingAction::OpenPath(path, true));
    });

    // Keyboard shortcuts
    let st = state.clone();
    win.connect_key_press_event(move |_, ev| {
        let ctrl = ev.state().contains(gdk::ModifierType::CONTROL_MASK);
        if ctrl {
            match ev.keyval() {
                gdk::keys::constants::s | gdk::keys::constants::S => {
                    st.save_current();
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::n | gdk::keys::constants::N => {
                    st.request_action(PendingAction::NewNote);
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::o | gdk::keys::constants::O => {
                    st.request_action(PendingAction::OpenDialog);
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

    // Guard window close if unsaved
    let st = state.clone();
    win.connect_delete_event(move |_, _| {
        if st.allow_close.get() || !st.buffer.is_modified() {
            glib::Propagation::Proceed
        } else {
            st.request_action(PendingAction::CloseWindow);
            glib::Propagation::Stop
        }
    });

    // Load initial note (CLI arg > most recent library note > clean blank note)
    if let Some(path) = cli_file {
        state.execute_action(PendingAction::OpenPath(path, false));
    } else if let Some(first) = state
        .notes_dir
        .as_deref()
        .and_then(|d| list_notes(d).into_iter().next())
    {
        state.execute_action(PendingAction::OpenPath(first.path, true));
    } else {
        state.refresh_sidebar();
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
