//! Viewer application: one frosted glass window with the Finn-Viewer layout
//! (floating top bar, edge-to-edge stage, bottom HUD pill, Info card) extended
//! with a glass page/gallery rail and a PDF tools panel. Documents are rendered
//! by the existing Rust engine daemon; CraftLibs stay in that backend.

use crate::animation::load_gif;
use crate::content::{self, Chapter, CsvTable};
use crate::pdf_export::save_image_as_pdf;
use crate::video::{load_subtitle_cues, MediaTrack, SubtitleTrack, VideoPlayer};
use crate::document::DocumentKind;
use crate::engine::{
    as_bool_dirty, redo_label, undo_label, EngineClient, TextBox, TextResult,
};
use crate::image_edit::{
    self, burn_strokes, save_image_copy, ImageEdit, PaintStroke,
};
use crate::view_math::{
    clamp_pan, clamp_zoom, collect_neighbors, fit_scale, format_bytes, step_index,
};
use finn_ui::{
    glass::{rounded_rect_path, GlassWindow, WindowControlsPill},
    gtk::{
        prelude::{CellLayoutExt, GtkListStoreExtManual},
        self, gdk, glib, prelude::*, Align, Box, Button, CellRendererText,
        ComboBoxText, Dialog, DrawingArea, Entry, FileChooserAction, FileChooserDialog,
        FileFilter, Label, ListStore, MessageDialog, MessageType, Orientation, Overlay,
        ResponseType, Scale, ScrolledWindow, TextView, TreeView, TreeViewColumn,
    },
    media, preferences,
    spring::{Spring, SpringController},
    style,
};
use serde_json::{json, Value};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    f64::consts::FRAC_PI_2,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

const SIDEBAR_WIDTH: i32 = 248;
const TOOLS_WIDTH: i32 = 308;
const HUD_HEIGHT: f64 = 62.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfTool {
    Select,
    Highlight,
    Underline,
    Strikeout,
    Note,
    TextBox,
    Ink,
    Rect,
    Oval,
    Line,
    Arrow,
    Redact,
    Signature,
}

impl PdfTool {
    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "Select text",
            Self::Highlight => "Highlight",
            Self::Underline => "Underline",
            Self::Strikeout => "Strike out",
            Self::Note => "Note",
            Self::TextBox => "Text box",
            Self::Ink => "Ink pen",
            Self::Rect => "Rectangle",
            Self::Oval => "Ellipse",
            Self::Line => "Line",
            Self::Arrow => "Arrow",
            Self::Redact => "Redact mark",
            Self::Signature => "Signature",
        }
    }

    pub fn all() -> [PdfTool; 13] {
        [
            Self::Select,
            Self::Highlight,
            Self::Underline,
            Self::Strikeout,
            Self::Note,
            Self::TextBox,
            Self::Ink,
            Self::Rect,
            Self::Oval,
            Self::Line,
            Self::Arrow,
            Self::Redact,
            Self::Signature,
        ]
    }
}

#[derive(Clone)]
struct SearchHit {
    page: usize,
    rect: Option<(f64, f64, f64, f64)>,
}

#[derive(Clone, Copy, Debug)]
struct PageLayout {
    page: usize,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    scale: f64,
}

struct ViewerData {
    kind: Cell<DocumentKind>,
    path: RefCell<Option<PathBuf>>,
    format_name: RefCell<String>,
    file_size: Cell<u64>,
    pixbuf: RefCell<Option<gtk::gdk_pixbuf::Pixbuf>>,
    rendered: RefCell<Option<gtk::gdk_pixbuf::Pixbuf>>,
    gallery: RefCell<Vec<PathBuf>>,
    gallery_index: Cell<usize>,
    auto_fit: Cell<bool>,
    target_zoom: Cell<f64>,
    visual_zoom: Cell<f64>,
    rotation: Cell<i32>,
    flip_h: Cell<bool>,
    flip_v: Cell<bool>,
    pan_x: Cell<f64>,
    pan_y: Cell<f64>,
    dragging: Cell<bool>,
    drag_last: Cell<(f64, f64)>,
    slideshow_active: Cell<bool>,
    slideshow_paused: Cell<bool>,
    slideshow_timer: RefCell<Option<glib::SourceId>>,
    info_was_visible: Cell<bool>,
    fullscreen: Cell<bool>,
    slideshow_was_fullscreen: Cell<bool>,
    edit: RefCell<ImageEdit>,
    crop_mode: Cell<bool>,
    crop_rect: Cell<(f32, f32, f32, f32)>,
    crop_start: Cell<Option<(f32, f32)>>,
    crop_move: Cell<bool>,
    crop_move_offset: Cell<(f32, f32)>,
    paint_mode: Cell<bool>,
    paint_color: Cell<(u8, u8, u8, u8)>,
    paint_width: Cell<f32>,
    paint_strokes: RefCell<Vec<PaintStroke>>,
    paint_current: RefCell<Vec<(f32, f32)>>,
    pages: RefCell<Vec<crate::engine::PageSize>>,
    current_page: Cell<usize>,
    two_page: Cell<bool>,
    doc_zoom: Cell<f64>,
    doc_render_scale: Cell<f64>,
    page_images: RefCell<Vec<(usize, gtk::gdk_pixbuf::Pixbuf)>>,
    page_layouts: RefCell<Vec<PageLayout>>,
    dirty: Cell<bool>,
    undo_available: Cell<bool>,
    redo_available: Cell<bool>,
    read_only: Cell<bool>,
    pdf_tool: Cell<PdfTool>,
    annotation_color: Cell<(u8, u8, u8, u8)>,
    drag_start: Cell<Option<(usize, f64, f64)>>,
    drag_current: Cell<Option<(usize, f64, f64)>>,
    ink_points: RefCell<Vec<(f64, f64)>>,
    redact_marks: RefCell<Vec<(usize, (f64, f64, f64, f64))>>,
    annotations: RefCell<Vec<Value>>,
    form_fields: RefCell<Vec<Value>>,
    page_texts: RefCell<HashMap<usize, TextResult>>,
    selected_boxes: RefCell<Vec<TextBox>>,
    selection_page: Cell<usize>,
    selection_anchor: Cell<Option<(usize, f64, f64)>>,
    selecting: Cell<bool>,
    search_query: RefCell<String>,
    search_hits: RefCell<Vec<SearchHit>>,
    search_index: Cell<isize>,
    search_open: Cell<bool>,
    search_highlight: RefCell<Option<SearchHit>>,
    chapters: RefCell<Vec<Chapter>>,
    chapter_index: Cell<usize>,
    csv: RefCell<Option<CsvTable>>,
    sheets: RefCell<Vec<crate::sheet::SheetData>>,
    sheet_index: Cell<usize>,
    sheet_selection: Cell<Option<(usize, usize, usize, usize)>>,
    sheet_dragging: Cell<bool>,
    sheet_scroll: Cell<(f64, f64)>,
    sheet_scroll_drag: Cell<Option<(u8, f64)>>,
    sidebar_visible: Cell<bool>,
    tools_visible: Cell<bool>,
    render_busy: Cell<bool>,
    render_deferred: Cell<bool>,
    tabs: RefCell<Vec<PathBuf>>,
    active_tab: Cell<usize>,
    tab_syncing: Cell<bool>,
    gif_frames: RefCell<Vec<(gtk::gdk_pixbuf::Pixbuf, u32)>>,
    gif_index: Cell<usize>,
    gif_timer: RefCell<Option<glib::SourceId>>,
    gif_playing: Cell<bool>,
    video_player: RefCell<Option<Rc<VideoPlayer>>>,
    video_frame: RefCell<Option<gtk::gdk_pixbuf::Pixbuf>>,
    video_timer: RefCell<Option<glib::SourceId>>,
    video_audio_tracks: RefCell<Vec<MediaTrack>>,
    video_subtitle_tracks: RefCell<Vec<SubtitleTrack>>,
    video_subtitle_index: Cell<isize>,
    video_subtitle_text: RefCell<Option<String>>,
    reading_scale: Cell<i32>,
    reading_paper: RefCell<String>,
    reading_layout: RefCell<String>,
    reading_margins: RefCell<String>,
    reading_book_scale: Cell<i32>,
    reader_text: RefCell<String>,
    reader_title: RefCell<String>,
    reader_pages: RefCell<Vec<Vec<String>>>,
    reader_sel_start: Cell<Option<(usize, usize)>>,
    reader_sel_end: Cell<Option<(usize, usize)>>,
    reader_selection_text: RefCell<String>,
    reader_selecting: Cell<bool>,
    reader_page: Cell<usize>,
    reader_flip_active: Cell<bool>,
    reader_flip_progress: Cell<f64>,
    reader_flip_from: Cell<usize>,
    reader_flip_to: Cell<usize>,
    reader_flip_timer: RefCell<Option<glib::SourceId>>,
    local_slides: Cell<bool>,
    presentation_active: Cell<bool>,
    presentation_was_fullscreen: Cell<bool>,
    presentation_was_two_page: Cell<bool>,
    present_controls_visible: Cell<bool>,
    present_controls_timer: RefCell<Option<glib::SourceId>>,
    video_seeking: Cell<bool>,
}

impl Default for ViewerData {
    fn default() -> Self {
        Self {
            kind: Cell::new(DocumentKind::Unsupported),
            path: RefCell::new(None),
            format_name: RefCell::new(String::new()),
            file_size: Cell::new(0),
            pixbuf: RefCell::new(None),
            rendered: RefCell::new(None),
            gallery: RefCell::new(Vec::new()),
            gallery_index: Cell::new(0),
            auto_fit: Cell::new(true),
            target_zoom: Cell::new(1.0),
            visual_zoom: Cell::new(1.0),
            rotation: Cell::new(0),
            flip_h: Cell::new(false),
            flip_v: Cell::new(false),
            pan_x: Cell::new(0.0),
            pan_y: Cell::new(0.0),
            dragging: Cell::new(false),
            drag_last: Cell::new((0.0, 0.0)),
            slideshow_active: Cell::new(false),
            slideshow_paused: Cell::new(false),
            slideshow_timer: RefCell::new(None),
            info_was_visible: Cell::new(false),
            fullscreen: Cell::new(false),
            slideshow_was_fullscreen: Cell::new(false),
            edit: RefCell::new(ImageEdit::default()),
            crop_mode: Cell::new(false),
            crop_rect: Cell::new((0.1, 0.1, 0.8, 0.8)),
            crop_start: Cell::new(None),
            crop_move: Cell::new(false),
            crop_move_offset: Cell::new((0.0, 0.0)),
            paint_mode: Cell::new(false),
            paint_color: Cell::new((228, 87, 46, 255)),
            paint_width: Cell::new(6.0),
            paint_strokes: RefCell::new(Vec::new()),
            paint_current: RefCell::new(Vec::new()),
            pages: RefCell::new(Vec::new()),
            current_page: Cell::new(0),
            two_page: Cell::new(false),
            doc_zoom: Cell::new(1.0),
            doc_render_scale: Cell::new(1.0),
            page_images: RefCell::new(Vec::new()),
            page_layouts: RefCell::new(Vec::new()),
            dirty: Cell::new(false),
            undo_available: Cell::new(false),
            redo_available: Cell::new(false),
            read_only: Cell::new(false),
            pdf_tool: Cell::new(PdfTool::Select),
            annotation_color: Cell::new((255, 209, 0, 255)),
            drag_start: Cell::new(None),
            drag_current: Cell::new(None),
            ink_points: RefCell::new(Vec::new()),
            redact_marks: RefCell::new(Vec::new()),
            annotations: RefCell::new(Vec::new()),
            form_fields: RefCell::new(Vec::new()),
            page_texts: RefCell::new(HashMap::new()),
            selected_boxes: RefCell::new(Vec::new()),
            selection_page: Cell::new(0),
            selection_anchor: Cell::new(None),
            selecting: Cell::new(false),
            search_query: RefCell::new(String::new()),
            search_hits: RefCell::new(Vec::new()),
            search_index: Cell::new(-1),
            search_open: Cell::new(false),
            search_highlight: RefCell::new(None),
            chapters: RefCell::new(Vec::new()),
            chapter_index: Cell::new(0),
            csv: RefCell::new(None),
            sheets: RefCell::new(Vec::new()),
            sheet_index: Cell::new(0),
            sheet_selection: Cell::new(None),
            sheet_dragging: Cell::new(false),
            sheet_scroll: Cell::new((0.0, 0.0)),
            sheet_scroll_drag: Cell::new(None),
            sidebar_visible: Cell::new(false),
            tools_visible: Cell::new(false),
            render_busy: Cell::new(false),
            render_deferred: Cell::new(false),
            tabs: RefCell::new(Vec::new()),
            active_tab: Cell::new(0),
            tab_syncing: Cell::new(false),
            gif_frames: RefCell::new(Vec::new()),
            gif_index: Cell::new(0),
            gif_timer: RefCell::new(None),
            gif_playing: Cell::new(true),
            video_player: RefCell::new(None),
            video_frame: RefCell::new(None),
            video_timer: RefCell::new(None),
            video_audio_tracks: RefCell::new(Vec::new()),
            video_subtitle_tracks: RefCell::new(Vec::new()),
            video_subtitle_index: Cell::new(-1),
            video_subtitle_text: RefCell::new(None),
            reading_scale: Cell::new(100),
            reading_paper: RefCell::new("system".into()),
            reading_layout: RefCell::new("book".into()),
            reading_margins: RefCell::new("regular".into()),
            reading_book_scale: Cell::new(100),
            reader_text: RefCell::new(String::new()),
            reader_title: RefCell::new(String::new()),
            reader_pages: RefCell::new(Vec::new()),
            reader_sel_start: Cell::new(None),
            reader_sel_end: Cell::new(None),
            reader_selection_text: RefCell::new(String::new()),
            reader_selecting: Cell::new(false),
            reader_page: Cell::new(0),
            reader_flip_active: Cell::new(false),
            reader_flip_progress: Cell::new(1.0),
            reader_flip_from: Cell::new(0),
            reader_flip_to: Cell::new(0),
            reader_flip_timer: RefCell::new(None),
            local_slides: Cell::new(false),
            presentation_active: Cell::new(false),
            presentation_was_fullscreen: Cell::new(false),
            presentation_was_two_page: Cell::new(false),
            present_controls_visible: Cell::new(false),
            present_controls_timer: RefCell::new(None),
            video_seeking: Cell::new(false),
        }
    }
}

#[derive(Clone)]
struct AppState {
    window: gtk::Window,
    canvas: DrawingArea,
    data: Rc<ViewerData>,
    engine: Rc<RefCell<EngineClient>>,
    zoom_spring: SpringController,
    filename_lbl: Label,
    dims_lbl: Label,
    zoom_lbl: Button,
    page_entry: Entry,
    page_total: Label,
    notice_box: Box,
    notice_title: Label,
    notice_body: Label,
    notice_open: Button,
    info_card: Box,
    info_text: Label,
    info_actions: Box,
    info_actions2: Box,
    info_rot_l: Button,
    info_rot_r: Button,
    info_flip_h: Button,
    info_flip_v: Button,
    info_reset: Button,
    info_copy: Button,
    prev_btn: Button,
    next_btn: Button,
    fit_btn: Button,
    rot_l_btn: Button,
    rot_r_btn: Button,
    two_page_btn: Button,
    info_btn: Button,
    zoom_out_btn: Button,
    zoom_in_btn: Button,
    hud: Box,
    slideshow_btn: Button,
    open_btn: Button,
    save_btn: Button,
    print_btn: Button,
    tools_btn: Button,
    sidebar_btn: Button,
    edit_btn: Button,
    find_btn: Button,
    sidebar_root: Box,
    sidebar_list: Box,
    tools_scroll: ScrolledWindow,
    tools_root: Box,
    tools_box: Box,
    text_scroll: ScrolledWindow,
    text_view: TextView,
    reader_area: DrawingArea,
    csv_scroll: ScrolledWindow,
    csv_tree: TreeView,
    search_bar: Box,
    search_entry: Entry,
    search_status: Label,
    search_prev: Button,
    search_next: Button,
    search_close: Button,
    tab_strip: Box,
    tab_bar: Box,
    gallery_strip: Box,
    gallery_box: Box,
    gallery_scroll: ScrolledWindow,
    stage_prev_btn: Button,
    stage_next_btn: Button,
    video_dock: Box,
    video_settings_card: Box,
    video_settings_body: Box,
    video_play_btn: Button,
    video_time_lbl: Label,
    video_seek: gtk::Scale,
    video_mute_btn: Button,
    video_loop_btn: Button,
    video_speed_btn: Button,
    video_audio_btn: Button,
    video_sub_btn: Button,
    overflow_btn: Button,
    _menu_export: Option<Rc<crate::menu_export::MenuExport>>,
    top_eb: gtk::EventBox,
    present_btn: Button,
    present_bar: Box,
    present_label: Label,
    present_prev_btn: Button,
    present_next_btn: Button,
    reading_btn: Button,
    nav_pill: Box,
    zoom_pill: Box,
    left_title_box: Box,
}

fn hide_initially(widget: &impl IsA<gtk::Widget>) {
    widget.set_no_show_all(true);
    widget.set_visible(false);
}

fn reveal(widget: &impl IsA<gtk::Widget>) {
    widget.set_no_show_all(false);
    widget.show_all();
    widget.set_visible(true);
}

fn run_menu_action(st: &AppState, action: &str) {
    match action {
        "open" => st.open_dialog(),
        "closetab" => st.close_tab(st.data.active_tab.get()),
        "save" => match st.data.kind.get() {
            DocumentKind::Image => st.export_image_dialog(),
            DocumentKind::Video => st.save_video_frame(),
            _ => st.save_pdf_copy(),
        },
        "print" => st.print_current(),
        "find" => st.open_search(),
        "sidebar" => st.toggle_sidebar(),
        "tools" => st.toggle_tools(),
        "edit" => {
            if !st.data.tools_visible.get() {
                st.data.tools_visible.set(true);
                reveal(&st.tools_root);
                st.refresh_tools_panel();
            }
        }
        "info" => {
            reveal(&st.info_card);
            st.update_info_card();
        }
        "undo" => st.pdf_undo(),
        "redo" => st.pdf_redo(),
        "fullscreen" => st.toggle_fullscreen(),
        "slideshow" => st.toggle_slideshow(),
        "present" => st.toggle_presentation(),
        "fit" => st.fit_current(),
        "actual" => st.actual_size(),
        "rotate-left" => st.rotate(-1),
        "rotate-right" => st.rotate(1),
        "two-page" => st.toggle_two_page(),
        "about" => show_message(
            &st.window,
            "Viewer",
            "FinnOS Viewer (Rust) 0.1.0\nPDF/Office via finn-doc-engine and CraftLibs; images/text/CSV/EPUB native in Rust.",
            MessageType::Info,
        ),
        "quit" => st.window.close(),
        _ => {}
    }
}

fn rgba_color(color: (u8, u8, u8, u8)) -> String {
    format!("#{:02X}{:02X}{:02X}", color.0, color.1, color.2)
}


fn show_message(parent: &gtk::Window, title: &str, message: &str, kind: MessageType) {
    let dialog = MessageDialog::new(
        Some(parent),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        kind,
        gtk::ButtonsType::Close,
        message,
    );
    dialog.set_title(title);
    dialog.run();
    dialog.close();
}

fn ask_text(parent: &gtk::Window, title: &str, prompt: &str, initial: &str) -> Option<String> {
    let dialog = Dialog::new();
    dialog.set_title(title);
    dialog.set_transient_for(Some(parent));
    dialog.set_modal(true);
    dialog.add_button("Cancel", ResponseType::Cancel);
    dialog.add_button("OK", ResponseType::Accept);
    dialog.set_default_response(ResponseType::Accept);
    let area = dialog.content_area();
    area.set_spacing(8);
    area.set_border_width(16);
    let label = Label::new(Some(prompt));
    label.set_xalign(0.0);
    let entry = Entry::new();
    entry.set_text(initial);
    entry.set_activates_default(true);
    area.pack_start(&label, false, false, 0);
    area.pack_start(&entry, false, false, 0);
    area.show_all();
    let accepted = dialog.run() == ResponseType::Accept;
    let value = entry.text().to_string();
    dialog.close();
    if accepted {
        Some(value)
    } else {
        None
    }
}

fn ask_fields(
    parent: &gtk::Window,
    title: &str,
    fields: &[(&str, &str)],
) -> Option<Vec<String>> {
    let dialog = Dialog::new();
    dialog.set_title(title);
    dialog.set_transient_for(Some(parent));
    dialog.set_modal(true);
    dialog.add_button("Cancel", ResponseType::Cancel);
    dialog.add_button("OK", ResponseType::Accept);
    dialog.set_default_response(ResponseType::Accept);
    let area = dialog.content_area();
    area.set_spacing(8);
    area.set_border_width(16);
    let mut entries = Vec::new();
    for (label_text, initial) in fields {
        let label = Label::new(Some(label_text));
        label.set_xalign(0.0);
        let entry = Entry::new();
        entry.set_text(initial);
        entry.set_activates_default(true);
        area.pack_start(&label, false, false, 0);
        area.pack_start(&entry, false, false, 0);
        entries.push(entry);
    }
    area.show_all();
    let accepted = dialog.run() == ResponseType::Accept;
    let values = entries.iter().map(|entry| entry.text().to_string()).collect();
    dialog.close();
    if accepted {
        Some(values)
    } else {
        None
    }
}

fn choose_open_files(
    parent: &gtk::Window,
    title: &str,
    filter_name: &str,
    extensions: &[&str],
    multiple: bool,
) -> Vec<PathBuf> {
    let dialog = FileChooserDialog::with_buttons(
        Some(title),
        Some(parent),
        FileChooserAction::Open,
        &[("Cancel", ResponseType::Cancel), ("Open", ResponseType::Accept)],
    );
    dialog.set_select_multiple(multiple);
    let filter = FileFilter::new();
    filter.set_name(Some(filter_name));
    for ext in extensions {
        filter.add_pattern(&format!("*.{ext}"));
        filter.add_pattern(&format!("*.{}", ext.to_ascii_uppercase()));
    }
    dialog.add_filter(filter);
    let all = FileFilter::new();
    all.set_name(Some("All files"));
    all.add_pattern("*");
    dialog.add_filter(all);
    let accepted = dialog.run() == ResponseType::Accept;
    let paths = if accepted {
        dialog.filenames()
    } else {
        Vec::new()
    };
    dialog.close();
    paths
}

fn choose_save_file(
    parent: &gtk::Window,
    title: &str,
    suggested_name: &str,
    extensions: &[&str],
) -> Option<PathBuf> {
    let dialog = FileChooserDialog::with_buttons(
        Some(title),
        Some(parent),
        FileChooserAction::Save,
        &[("Cancel", ResponseType::Cancel), ("Save", ResponseType::Accept)],
    );
    dialog.set_do_overwrite_confirmation(true);
    dialog.set_current_name(suggested_name);
    let filter = FileFilter::new();
    filter.set_name(Some("Supported files"));
    for ext in extensions {
        filter.add_pattern(&format!("*.{ext}"));
        filter.add_pattern(&format!("*.{}", ext.to_ascii_uppercase()));
    }
    dialog.add_filter(filter);
    let all = FileFilter::new();
    all.set_name(Some("All files"));
    all.add_pattern("*");
    dialog.add_filter(all);
    let accepted = dialog.run() == ResponseType::Accept;
    let path = if accepted {
        dialog.filename()
    } else {
        None
    };
    dialog.close();
    path
}

fn file_stem_suggestion(path: &Option<PathBuf>, suffix: &str, extension: &str) -> String {
    match path {
        Some(path) => {
            let stem = path
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or("document");
            format!("{stem}{suffix}.{extension}")
        }
        None => format!("document{suffix}.{extension}"),
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn stage_content_height(data: &ViewerData, h: f64) -> f64 {
    let kind = data.kind.get();
    if kind.is_image() && data.gallery.borrow().len() > 1 && !data.slideshow_active.get() {
        (h - 100.0).max(120.0)
    } else if kind == DocumentKind::Video {
        (h - 60.0).max(120.0)
    } else {
        h
    }
}

fn image_scale_for(data: &ViewerData, w: f64, h: f64) -> f64 {
    let h = stage_content_height(data, h);
    let Some(ref pb) = *data.pixbuf.borrow() else {
        return 1.0;
    };
    let iw = f64::from(pb.width());
    let ih = f64::from(pb.height());
    if data.auto_fit.get()
        && (data.visual_zoom.get() - data.target_zoom.get()).abs() < 0.002
    {
        let fit = fit_scale(w, h, iw, ih, data.rotation.get());
        data.target_zoom.set(fit);
        data.visual_zoom.set(fit);
        fit
    } else {
        data.visual_zoom.get()
    }
}

fn image_content_rect(data: &ViewerData, w: f64, h: f64) -> (f64, f64, f64, f64) {
    let Some(ref pb) = *data.pixbuf.borrow() else {
        return (0.0, 0.0, 0.0, 0.0);
    };
    let h = stage_content_height(data, h);
    let iw = f64::from(pb.width());
    let ih = f64::from(pb.height());
    let scale = image_scale_for(data, w, h);
    let quarter = data.rotation.get().rem_euclid(2) == 1;
    let draw_w = (if quarter { ih } else { iw }) * scale;
    let draw_h = (if quarter { iw } else { ih }) * scale;
    let cx = w * 0.5 + data.pan_x.get();
    let cy = h * 0.5 + data.pan_y.get();
    (cx - draw_w * 0.5, cy - draw_h * 0.5, draw_w, draw_h)
}

fn page_indices(data: &ViewerData) -> Vec<usize> {
    let pages = data.pages.borrow();
    if pages.is_empty() {
        return Vec::new();
    }
    let current = data.current_page.get().min(pages.len() - 1);
    if data.two_page.get() && pages.len() > 1 {
        let start = current - (current % 2);
        if start + 1 < pages.len() {
            vec![start, start + 1]
        } else {
            vec![start]
        }
    } else {
        vec![current]
    }
}

fn fit_scale_for_pages(data: &ViewerData, w: f64, h: f64) -> f64 {
    let pages = data.pages.borrow();
    let indices = page_indices(data);
    if indices.is_empty() {
        return 1.0;
    }
    let usable_w = (w - 72.0).max(80.0);
    let usable_h = (h - 48.0).max(80.0);
    let gap = if indices.len() > 1 { 12.0 } else { 0.0 };
    let total_w: f64 = indices
        .iter()
        .filter_map(|&page| pages.get(page))
        .map(|page| page.width)
        .sum::<f64>()
        + gap;
    let max_h = indices
        .iter()
        .filter_map(|&page| pages.get(page))
        .map(|page| page.height)
        .fold(0.0_f64, f64::max);
    if total_w <= 0.0 || max_h <= 0.0 {
        return 1.0;
    }
    (usable_w / total_w).min(usable_h / max_h).max(0.05)
}

fn layout_engine_pages(data: &ViewerData, w: f64, h: f64) -> Vec<PageLayout> {
    let pages = data.pages.borrow();
    let indices = page_indices(data);
    if indices.is_empty() {
        return Vec::new();
    }
    let base_fit = fit_scale_for_pages(data, w, h);
    let zoom = data.doc_zoom.get().clamp(0.05, 60.0);
    let scale = (base_fit * zoom).clamp(0.05, 8.333);
    let gap_pt = if indices.len() > 1 { 12.0 } else { 0.0 };
    let total_w_pt: f64 = indices
        .iter()
        .filter_map(|&page| pages.get(page))
        .map(|page| page.width)
        .sum::<f64>()
        + gap_pt;
    let max_h_pt = indices
        .iter()
        .filter_map(|&page| pages.get(page))
        .map(|page| page.height)
        .fold(0.0_f64, f64::max);
    let total_w = total_w_pt * scale;
    let max_h = max_h_pt * scale;
    let usable_h = h - 24.0;
    let x_start = (w - total_w) * 0.5;
    let y_top = 12.0 + (usable_h - max_h).max(0.0) * 0.5;
    let mut layouts = Vec::new();
    let mut cursor_x = x_start;
    for page in indices {
        let Some(size) = pages.get(page) else {
            continue;
        };
        let pw = size.width * scale;
        let ph = size.height * scale;
        let y = y_top + (max_h - ph) * 0.5;
        layouts.push(PageLayout {
            page,
            x: cursor_x,
            y,
            w: pw,
            h: ph,
            scale,
        });
        cursor_x += pw + gap_pt * scale;
    }
    layouts
}

impl AppState {
    fn set_fullscreen(&self, fullscreen: bool) {
        if fullscreen {
            self.window.fullscreen();
        } else {
            self.window.unfullscreen();
        }
        self.data.fullscreen.set(fullscreen);
    }

    fn toggle_fullscreen(&self) {
        self.set_fullscreen(!self.data.fullscreen.get());
    }

    fn show_notice(&self, title: &str, body: &str) {
        self.notice_title.set_text(title);
        self.notice_body.set_text(body);
        reveal(&self.notice_box);
    }

    fn hide_notice(&self) {
        self.notice_box.set_visible(false);
    }

    fn update_slideshow_label(&self) {
        self.slideshow_btn.set_label(if self.data.slideshow_active.get() {
            "Stop"
        } else {
            "Slideshow"
        });
    }

    fn presentation_step(&self, delta: isize) {
        if !self.data.presentation_active.get() || self.data.kind.get() != DocumentKind::Slides {
            return;
        }
        let count = self.data.pages.borrow().len();
        if count == 0 {
            return;
        }
        let current = self.data.current_page.get().min(count - 1);
        let target = (current as isize + delta).clamp(0, (count - 1) as isize) as usize;
        if target == current {
            return;
        }
        self.data.current_page.set(target);
        self.render_engine_pages();
        self.update_present_label();
        self.show_presentation_controls();
    }

    fn presentation_go(&self, index: usize) {
        if !self.data.presentation_active.get() {
            return;
        }
        let current = self.data.current_page.get() as isize;
        let target = index as isize;
        if target == current {
            return;
        }
        self.presentation_step(target - current);
    }

    fn update_present_label(&self) {
        let count = self.data.pages.borrow().len().max(1);
        let page = self.data.current_page.get().min(count - 1);
        self.present_label.set_text(&format!("{} / {}", page + 1, count));
    }

    fn hide_presentation_controls(&self) {
        self.data.present_controls_visible.set(false);
        self.present_bar.set_visible(false);
        self.present_prev_btn.set_visible(false);
        self.present_next_btn.set_visible(false);
    }

    fn show_presentation_controls(&self) {
        if !self.data.presentation_active.get() {
            return;
        }
        self.data.present_controls_visible.set(true);
        reveal(&self.present_bar);
        reveal(&self.present_prev_btn);
        reveal(&self.present_next_btn);
        if let Some(id) = self.data.present_controls_timer.borrow_mut().take() {
            let _ = id.remove();
        }
        let st = self.clone();
        let id = glib::timeout_add_local(std::time::Duration::from_millis(2600), move || {
            if st.data.presentation_active.get() {
                st.hide_presentation_controls();
            }
            *st.data.present_controls_timer.borrow_mut() = None;
            glib::ControlFlow::Break
        });
        *self.data.present_controls_timer.borrow_mut() = Some(id);
    }

    fn toggle_presentation_controls(&self) {
        if self.data.present_controls_visible.get() {
            if let Some(id) = self.data.present_controls_timer.borrow_mut().take() {
                let _ = id.remove();
            }
            self.hide_presentation_controls();
        } else {
            self.show_presentation_controls();
        }
    }

    fn start_presentation(&self) {
        if self.data.kind.get() != DocumentKind::Slides
            || self.data.presentation_active.get()
            || self.data.pages.borrow().is_empty()
        {
            return;
        }
        self.data.presentation_was_fullscreen.set(self.data.fullscreen.get());
        self.data.presentation_was_two_page.set(self.data.two_page.get());
        self.data.two_page.set(false);
        self.data.presentation_active.set(true);
        self.set_fullscreen(true);
        self.update_nav_controls();
        self.update_present_label();
        self.render_engine_pages();
        self.show_presentation_controls();
        self.canvas.queue_draw();
    }

    fn stop_presentation(&self) {
        if !self.data.presentation_active.get() {
            return;
        }
        self.data.presentation_active.set(false);
        if let Some(id) = self.data.present_controls_timer.borrow_mut().take() {
            let _ = id.remove();
        }
        self.hide_presentation_controls();
        self.top_eb.set_visible(true);
        self.data.two_page.set(self.data.presentation_was_two_page.get());
        if !self.data.presentation_was_fullscreen.get() {
            self.set_fullscreen(false);
        }
        self.rebuild_tab_strip();
        self.update_nav_controls();
        self.schedule_layout_refresh();
        self.canvas.queue_draw();
    }

    fn toggle_presentation(&self) {
        if self.data.presentation_active.get() {
            self.stop_presentation();
        } else {
            self.start_presentation();
        }
    }

    fn toggle_slideshow(&self) {
        if self.data.slideshow_active.get() {
            self.stop_slideshow();
        } else {
            self.start_slideshow();
        }
    }

    fn start_slideshow(&self) {
        if !self.data.kind.get().is_image()
            || self.data.pixbuf.borrow().is_none()
            || self.data.gallery.borrow().len() <= 1
        {
            return;
        }
        self.data.info_was_visible.set(self.info_card.is_visible());
        self.data.slideshow_was_fullscreen.set(self.data.fullscreen.get());
        self.info_card.set_visible(false);
        self.hud.set_visible(false);
        self.sidebar_root.set_visible(false);
        self.tools_root.set_visible(false);
        self.set_fullscreen(true);
        self.data.slideshow_active.set(true);
        self.data.slideshow_paused.set(false);
        self.update_slideshow_label();
        let st = self.clone();
        let id = glib::timeout_add_seconds_local(4, move || {
            if st.data.slideshow_active.get() && !st.data.slideshow_paused.get() {
                st.step_gallery(1);
            }
            glib::ControlFlow::Continue
        });
        if let Some(previous) = self.data.slideshow_timer.borrow_mut().replace(id) {
            previous.remove();
        }
    }

    fn stop_slideshow(&self) {
        if !self.data.slideshow_active.get() {
            return;
        }
        self.data.slideshow_active.set(false);
        self.data.slideshow_paused.set(false);
        if let Some(id) = self.data.slideshow_timer.borrow_mut().take() {
            id.remove();
        }
        if !self.data.slideshow_was_fullscreen.get() {
            self.set_fullscreen(false);
        }
        self.hud.set_visible(true);
        self.update_slideshow_label();
        if self.data.info_was_visible.get() {
            self.info_card.set_visible(true);
            self.update_info_card();
        }
        self.sidebar_root.set_visible(self.data.sidebar_visible.get());
        self.tools_root.set_visible(self.data.tools_visible.get());
        self.update_nav_controls();
        self.canvas.queue_draw();
    }

    fn toggle_slideshow_pause(&self) {
        if self.data.slideshow_active.get() {
            self.data
                .slideshow_paused
                .set(!self.data.slideshow_paused.get());
        }
    }

    fn load_path(&self, path: PathBuf) {
        self.stop_slideshow();
        self.stop_video();
        self.stop_gif_animation();
        self.engine.borrow_mut().close_document();
        self.clear_document_views();
        let kind = DocumentKind::from_path(&path);
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("Untitled")
            .to_string();
        let ext = path
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_uppercase)
            .unwrap_or_default();
        let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        self.data.kind.set(kind);
        *self.data.path.borrow_mut() = Some(path.clone());
        *self.data.format_name.borrow_mut() = ext;
        self.data.file_size.set(size);
        self.filename_lbl.set_text(&name);
        self.dims_lbl.set_text(kind.label());
        self.hide_notice();

        let structured = matches!(
            kind,
            DocumentKind::Pdf
                | DocumentKind::Word
                | DocumentKind::Slides
                | DocumentKind::Epub
        );
        self.data.sidebar_visible.set(structured);
        self.sidebar_root.set_visible(structured);
        self.data.tools_visible.set(false);
        self.tools_root.set_visible(false);
        self.data.gif_frames.borrow_mut().clear();
        self.rebuild_gallery_strip();
        match kind {
            DocumentKind::Image => self.load_image(&path),
            DocumentKind::Pdf
            | DocumentKind::Word => self.open_engine_document(&path, kind),
            DocumentKind::Sheet => self.load_sheet_document(&path, kind),
            DocumentKind::Slides => {
                let ext = path
                    .extension()
                    .and_then(|value| value.to_str())
                    .map(str::to_ascii_lowercase)
                    .unwrap_or_default();
                if ext == "odp" || ext == "fodp" {
                    self.load_odp_document(&path);
                } else {
                    self.open_engine_document(&path, kind);
                }
            }
            DocumentKind::Text | DocumentKind::Markdown | DocumentKind::Html => {
                self.load_text_document(&path, kind)
            }
            DocumentKind::Csv => self.load_sheet_document(&path, kind),
            DocumentKind::Epub => self.load_epub_document(&path),
            DocumentKind::Video => self.load_video_document(&path),
            DocumentKind::Unsupported => {
                self.show_notice(
                    "Unsupported file",
                    "This file type is not supported by the Rust viewer yet.",
                );
                self.update_nav_controls();
            }
        }
        self.refresh_sidebar();
        self.refresh_tools_panel();
        self.update_info_card();
        self.update_nav_controls();
        self.canvas.queue_draw();
    }

    fn clear_document_views(&self) {
        self.stop_video();
        self.stop_gif_animation();
        self.video_dock.set_visible(false);
        self.video_settings_card.set_visible(false);
        self.hud.set_visible(true);
        self.gallery_strip.set_visible(false);
        *self.data.pixbuf.borrow_mut() = None;
        *self.data.rendered.borrow_mut() = None;
        *self.data.pages.borrow_mut() = Vec::new();
        *self.data.page_images.borrow_mut() = Vec::new();
        *self.data.chapters.borrow_mut() = Vec::new();
        *self.data.csv.borrow_mut() = None;
        *self.data.sheets.borrow_mut() = Vec::new();
        self.data.sheet_index.set(0);
        self.data.sheet_selection.set(None);
        self.data.sheet_dragging.set(false);
        self.data.sheet_scroll.set((0.0, 0.0));
        self.data.sheet_scroll_drag.set(None);
        *self.data.redact_marks.borrow_mut() = Vec::new();
        *self.data.annotations.borrow_mut() = Vec::new();
        *self.data.form_fields.borrow_mut() = Vec::new();
        self.data.page_texts.borrow_mut().clear();
        self.data.selected_boxes.borrow_mut().clear();
        self.data.search_hits.borrow_mut().clear();
        *self.data.search_highlight.borrow_mut() = None;
        self.data.search_index.set(-1);
        *self.data.search_query.borrow_mut() = String::new();
        self.data.current_page.set(0);
        self.data.two_page.set(false);
        self.data.doc_zoom.set(1.0);
        self.data.dirty.set(false);
        self.data.undo_available.set(false);
        self.data.redo_available.set(false);
        self.data.read_only.set(false);
        self.data.local_slides.set(false);
        self.data.pdf_tool.set(PdfTool::Select);
        self.data.drag_start.set(None);
        self.data.drag_current.set(None);
        self.data.selection_anchor.set(None);
        self.data.selecting.set(false);
        self.data.crop_mode.set(false);
        self.data.paint_mode.set(false);
        *self.data.edit.borrow_mut() = ImageEdit::default();
        *self.data.paint_strokes.borrow_mut() = Vec::new();
        *self.data.paint_current.borrow_mut() = Vec::new();
        self.data.rotation.set(0);
        self.data.flip_h.set(false);
        self.data.flip_v.set(false);
        self.data.pan_x.set(0.0);
        self.data.pan_y.set(0.0);
        self.data.auto_fit.set(true);
        self.data.target_zoom.set(1.0);
        self.data.visual_zoom.set(1.0);
        self.text_view.buffer().expect("text view buffer").set_text("");
        self.text_scroll.set_visible(false);
        self.reader_area.set_visible(false);
        self.stop_reader_flip();
        *self.data.reader_text.borrow_mut() = String::new();
        *self.data.reader_title.borrow_mut() = String::new();
        self.data.reader_pages.borrow_mut().clear();
        self.data.reader_sel_start.set(None);
        self.data.reader_sel_end.set(None);
        self.data.reader_selection_text.borrow_mut().clear();
        self.data.reader_selecting.set(false);
        self.data.reader_page.set(0);
        self.csv_scroll.set_visible(false);
        self.canvas.set_visible(true);
        self.search_bar.set_visible(false);
        self.data.search_open.set(false);
    }

    fn load_image(&self, path: &Path) {
        match media::load_image_file(path) {
            Ok(pixbuf) => {
                let ext = path
                    .extension()
                    .and_then(|value| value.to_str())
                    .map(str::to_ascii_uppercase)
                    .unwrap_or_else(|| "IMAGE".into());
                *self.data.format_name.borrow_mut() = ext.clone();
                let dims = format!("{} × {} · {ext}", pixbuf.width(), pixbuf.height());
                self.dims_lbl.set_text(&dims);
                *self.data.pixbuf.borrow_mut() = Some(pixbuf.clone());
                *self.data.rendered.borrow_mut() = Some(pixbuf);
                if let Some(animation) = load_gif(path) {
                    let mut frames = Vec::new();
                    for frame in animation.frames {
                        if let Some(pixbuf) = image_edit::rgba_to_pixbuf(&frame.image) {
                            frames.push((pixbuf, frame.delay_ms));
                        }
                    }
                    if frames.len() > 1 {
                        if let Some((first, _)) = frames.first().cloned() {
                            *self.data.rendered.borrow_mut() = Some(first);
                        }
                        *self.data.gif_frames.borrow_mut() = frames;
                        self.data.gif_index.set(0);
                        self.data.gif_playing.set(true);
                        self.start_gif_animation();
                    }
                }
                let (gallery, index) = collect_neighbors(path);
                *self.data.gallery.borrow_mut() = gallery;
                self.data.gallery_index.set(index.unwrap_or(0));
                self.data.auto_fit.set(true);
                self.data.target_zoom.set(1.0);
                self.data.visual_zoom.set(1.0);
                self.data.pan_x.set(0.0);
                self.data.pan_y.set(0.0);
                self.data.rotation.set(0);
                self.data.flip_h.set(false);
                self.data.flip_v.set(false);
                self.hide_notice();
                self.canvas.set_visible(true);
                self.rebuild_gallery_strip();
                self.update_nav_controls();
                self.canvas.queue_draw();
            }
            Err(error) => {
                self.show_notice(
                    "Cannot display this image",
                    &format!("{error}\n\nSupported image formats: PNG, JPEG, WebP, GIF, BMP, TIFF, SVG, SVGZ."),
                );
            }
        }
    }

    fn load_odp_document(&self, path: &Path) {
        match crate::odp::load(path) {
            Ok(deck) => {
                let slides = crate::odp::render_slides(&deck);
                if slides.is_empty() {
                    self.show_notice("Cannot open this presentation", "No slide could be rendered.");
                    return;
                }
                let count = slides.len();
                *self.data.pages.borrow_mut() = (0..count)
                    .map(|_| crate::engine::PageSize {
                        width: 960.0,
                        height: 960.0 / deck.aspect.clamp(1.1, 2.4),
                    })
                    .collect();
                *self.data.page_images.borrow_mut() = slides.into_iter().enumerate().collect();
                self.data.current_page.set(0);
                self.data.two_page.set(false);
                self.data.doc_zoom.set(1.0);
                self.data.read_only.set(true);
                self.data.local_slides.set(true);
                self.canvas.set_visible(true);
                self.hide_notice();
                self.dims_lbl.set_text("ODP");
                self.render_engine_pages();
                self.update_nav_controls();
                self.canvas.queue_draw();
            }
            Err(error) => {
                self.show_notice("Cannot open this presentation", &error);
                self.dims_lbl.set_text("Presentation · not opened");
            }
        }
    }

    fn open_engine_document(&self, path: &Path, kind: DocumentKind) {
        let Some(engine_kind) = kind.engine_kind() else {
            return;
        };
        let path_text = path.to_string_lossy().to_string();
        let mut password: Option<String> = None;
        let opened = loop {
            let result = self
                .engine
                .borrow_mut()
                .open(&path_text, engine_kind, password.as_deref());
            if result.ok {
                break result;
            }
            if result.code == "password_required" && password.is_none() {
                if let Some(value) = ask_text(
                    &self.window,
                    "Password required",
                    "This PDF is password protected. Enter the password:",
                    "",
                ) {
                    password = Some(value);
                    continue;
                }
            }
            self.show_notice("Cannot open this document", &result.error);
            self.dims_lbl
                .set_text(&format!("{} · not opened", kind.label()));
            return;
        };
        *self.data.pages.borrow_mut() = opened.pages.clone();
        self.data.current_page.set(0);
        self.data.two_page.set(false);
        self.data.doc_zoom.set(1.0);
        let editable = opened.doc["editable"].as_bool().unwrap_or(kind == DocumentKind::Pdf);
        let read_only = kind != DocumentKind::Pdf || !editable;
        self.data.read_only.set(read_only);
        let _ = self.engine.borrow_mut().info();
        if self.data.read_only.get() {
            *self.data.annotations.borrow_mut() = Vec::new();
            *self.data.form_fields.borrow_mut() = Vec::new();
        } else {
            if let Ok(result) = self.engine.borrow_mut().tool("annot.list", json!({})) {
                *self.data.annotations.borrow_mut() = result["comments"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
            }
            if let Ok(result) = self.engine.borrow_mut().tool("form.fields", json!({})) {
                *self.data.form_fields.borrow_mut() = result["fields"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
            }
        }
        self.hide_notice();
        self.canvas.set_visible(true);
        self.render_engine_pages();
    }

    fn load_text_document(&self, path: &Path, kind: DocumentKind) {
        match content::read_text_file(path) {
            Ok(source) => {
                let text = match kind {
                    DocumentKind::Markdown => content::markdown_to_text(&source),
                    DocumentKind::Html => content::html_to_text(&source),
                    _ => source,
                };
                let buffer = self.text_view.buffer().expect("text view buffer");
                buffer.set_text(&text);
                *self.data.reader_text.borrow_mut() = text;
                let title = path
                    .file_stem()
                    .and_then(|value| value.to_str())
                    .unwrap_or("Document")
                    .replace(['-', '_'], " ");
                *self.data.reader_title.borrow_mut() = title;
                self.data.reader_page.set(0);
                self.apply_reading_style();
                self.update_reading_view();
                self.dims_lbl.set_text(kind.label());
                self.hide_notice();
            }
            Err(error) => {
                self.show_notice("Cannot read this file", &error);
                self.dims_lbl.set_text(kind.label());
            }
        }
    }

    fn load_sheet_document(&self, path: &Path, kind: DocumentKind) {
        match crate::sheet::load(path, kind) {
            Ok(sheets) => {
                *self.data.sheets.borrow_mut() = sheets;
                self.data.sheet_index.set(0);
                self.data.sheet_selection.set(Some((0, 0, 0, 0)));
                self.data.sheet_scroll.set((0.0, 0.0));
                self.canvas.set_visible(true);
                self.hide_notice();
                self.update_nav_controls();
                self.canvas.queue_draw();
            }
            Err(error) => {
                self.show_notice("Cannot read this spreadsheet", &error);
                self.dims_lbl.set_text(kind.label());
            }
        }
    }

    fn load_csv_document(&self, path: &Path) {
        match content::load_csv(path) {
            Ok(table) => {
                self.populate_csv_view(&table);
                let dims = format!(
                    "{} rows · {} columns{}",
                    table.rows.len(),
                    table.headers.len(),
                    if table.truncated { " · truncated" } else { "" }
                );
                self.dims_lbl.set_text(&dims);
                *self.data.csv.borrow_mut() = Some(table);
                reveal(&self.csv_scroll);
                self.canvas.set_visible(false);
                self.hide_notice();
            }
            Err(error) => {
                self.show_notice("Cannot read this table", &error);
            }
        }
    }

    fn populate_csv_view(&self, table: &CsvTable) {
        let types: Vec<glib::Type> = table
            .headers
            .iter()
            .map(|_| glib::Type::STRING)
            .collect();
        let store = ListStore::new(&types);
        for row in &table.rows {
            let pairs: Vec<(u32, &dyn ToValue)> = row
                .iter()
                .enumerate()
                .map(|(index, value)| (index as u32, value as &dyn ToValue))
                .collect();
            store.insert_with_values(None, &pairs);
        }
        self.csv_tree.set_model(Some(&store));
        while let Some(column) = self.csv_tree.columns().first() {
            self.csv_tree.remove_column(column);
        }
        for (index, header) in table.headers.iter().enumerate() {
            let renderer = CellRendererText::new();
            let column = TreeViewColumn::new();
            column.set_title(header);
            CellLayoutExt::pack_start(&column, &renderer, true);
            CellLayoutExt::add_attribute(&column, &renderer, "text", index as i32);
            column.set_resizable(true);
            self.csv_tree.append_column(&column);
        }
    }

    fn load_epub_document(&self, path: &Path) {
        match content::load_epub(path) {
            Ok(chapters) => {
                *self.data.chapters.borrow_mut() = chapters;
                self.data.chapter_index.set(0);
                self.canvas.set_visible(false);
                self.update_chapter_view();
                self.hide_notice();
            }
            Err(error) => {
                self.show_notice("Cannot read this EPUB", &error);
                self.dims_lbl.set_text("EPUB");
            }
        }
    }

    fn update_chapter_view(&self) {
        let chapters = self.data.chapters.borrow();
        if chapters.is_empty() {
            return;
        }
        let index = self
            .data
            .chapter_index
            .get()
            .min(chapters.len().saturating_sub(1));
        let chapter = &chapters[index];
        let body = chapter.text.trim();
        let title = chapter.title.trim();
        let text = if body.to_lowercase().starts_with(&title.to_lowercase()) {
            body.to_string()
        } else {
            format!("{title}\n\n{body}")
        };
        let buffer = self.text_view.buffer().expect("text view buffer");
        buffer.set_text(&text);
        *self.data.reader_text.borrow_mut() = text;
        let doc_title = self
            .data
            .path
            .borrow()
            .as_ref()
            .and_then(|path| path.file_stem())
            .and_then(|value| value.to_str())
            .unwrap_or("Book")
            .replace(['-', '_'], " ");
        *self.data.reader_title.borrow_mut() = if title.is_empty() {
            format!("{doc_title} · Chapter {}", index + 1)
        } else {
            format!("{doc_title} · {title}")
        };
        self.data.reader_page.set(0);
        self.apply_reading_style();
        self.update_reading_view();
        self.dims_lbl.set_text(&format!(
            "EPUB · Chapter {} of {}",
            index + 1,
            chapters.len()
        ));
    }

    fn settings_action_enabled(&self) -> bool {
        self.data.kind.get().is_pdf() && !self.data.read_only.get()
    }

    fn render_engine_pages(&self) {
        if !self.data.kind.get().is_paged() {
            return;
        }
        if self.data.render_busy.get() {
            return;
        }
        let w = f64::from(self.canvas.allocated_width());
        let h = f64::from(self.canvas.allocated_height());
        if w < 20.0 || h < 20.0 {
            return;
        }
        if self.data.local_slides.get() {
            *self.data.page_layouts.borrow_mut() = layout_engine_pages(&self.data, w, h);
            self.data
                .doc_render_scale
                .set(fit_scale_for_pages(&self.data, w, h) * self.data.doc_zoom.get());
            self.update_nav_controls();
            self.canvas.queue_draw();
            return;
        }
        self.data.render_busy.set(true);
        let display_scale = (fit_scale_for_pages(&self.data, w, h) * self.data.doc_zoom.get())
            .clamp(0.05, 8.333);
        let supersample = if self.data.kind.get().is_pdf() { 1.5 } else { 2.0 };
        let scale = (display_scale * supersample).clamp(0.05, 8.0);
        let indices = page_indices(&self.data);
        let mut images: Vec<(usize, gtk::gdk_pixbuf::Pixbuf)> = Vec::new();
        let mut first_error: Option<String> = None;
        {
            let mut engine = self.engine.borrow_mut();
            for page in indices {
                match engine.render(page, scale) {
                    Ok(result) => match media::load_image_file(&result.path) {
                        Ok(pixbuf) => images.push((page, pixbuf)),
                        Err(error) => {
                            if first_error.is_none() {
                                first_error = Some(error);
                            }
                        }
                    },
                    Err(error) => {
                        if first_error.is_none() {
                            first_error = Some(error);
                        }
                    }
                }
            }
        }
        self.data.render_busy.set(false);
        if let Some(error) = first_error {
            if images.is_empty() {
                self.show_notice("Cannot render this page", &error);
                return;
            }
        }
        *self.data.page_images.borrow_mut() = images;
        self.data.doc_render_scale.set(display_scale);
        *self.data.page_layouts.borrow_mut() =
            layout_engine_pages(&self.data, w, h);
        self.update_nav_controls();
        self.canvas.queue_draw();
    }

    fn schedule_layout_refresh(&self) {
        if self.data.render_deferred.get() {
            return;
        }
        self.data.render_deferred.set(true);
        let st = self.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
            st.data.render_deferred.set(false);
            if st.data.kind.get().is_paged() {
                st.render_engine_pages();
            } else if st.data.kind.get().is_image() {
                st.update_nav_controls();
                st.canvas.queue_draw();
            }
        });
    }

    fn ensure_page_text(&self, page: usize) -> Option<TextResult> {
        if let Some(cached) = self.data.page_texts.borrow().get(&page).cloned() {
            return Some(cached);
        }
        let mut result = self.engine.borrow_mut().text(page).ok()?;
        if result.boxes.is_empty()
            && self.data.kind.get() == DocumentKind::Slides
            && !result.text.trim().is_empty()
        {
            let (pw, ph) = self
                .data
                .pages
                .borrow()
                .get(page)
                .map(|size| (size.width, size.height))
                .unwrap_or((960.0, 540.0));
            let lines: Vec<&str> = result
                .text
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect();
            let count = lines.len().max(1) as f64;
            let line_h = ((ph * 0.72) / count).clamp(18.0, 42.0);
            let mut y = ph * 0.14;
            for line in lines {
                let width = (line.chars().count() as f64 * line_h * 0.52)
                    .clamp(pw * 0.18, pw * 0.84);
                result.boxes.push(TextBox {
                    text: line.to_string(),
                    x: pw * 0.08,
                    y,
                    w: width,
                    h: line_h * 0.86,
                });
                y += line_h;
            }
        }
        self.data.page_texts.borrow_mut().insert(page, result.clone());
        Some(result)
    }

    fn go_to_page(&self, page: usize) {
        let count = self.data.pages.borrow().len();
        if count == 0 {
            return;
        }
        let target = page.min(count - 1);
        if self.data.two_page.get() {
            let start = target - (target % 2);
            if self.data.current_page.get() == start {
                return;
            }
            self.data.current_page.set(start);
        } else {
            if self.data.current_page.get() == target {
                return;
            }
            self.data.current_page.set(target);
        }
        self.data.selected_boxes.borrow_mut().clear();
        *self.data.search_highlight.borrow_mut() = None;
        self.render_engine_pages();
    }

    fn step_page(&self, delta: isize) {
        let count = self.data.pages.borrow().len();
        if count == 0 {
            return;
        }
        let step = if self.data.two_page.get() { 2 } else { 1 };
        let current = self.data.current_page.get() as isize;
        let next = (current + delta * step).clamp(0, count.saturating_sub(1) as isize);
        self.go_to_page(next as usize);
    }

    fn step_gallery(&self, delta: isize) {
        if self.data.kind.get().is_image() {
            let gallery = self.data.gallery.borrow();
            if gallery.is_empty() {
                return;
            }
            let current = self.data.gallery_index.get();
            if let Some(index) = step_index(current, gallery.len(), delta) {
                let path = gallery[index].clone();
                drop(gallery);
                self.load_path(path);
                self.refresh_sidebar();
            }
        } else if self.reader_book_active() {
            self.reader_turn(delta * 2);
        } else if self.data.kind.get() == DocumentKind::Epub {
            let count = self.data.chapters.borrow().len();
            if count == 0 {
                return;
            }
            let current = self.data.chapter_index.get();
            if let Some(index) = step_index(current, count, delta) {
                self.data.chapter_index.set(index);
                self.update_chapter_view();
                self.refresh_sidebar();
                self.update_nav_controls();
            }
        } else if matches!(self.data.kind.get(), DocumentKind::Sheet | DocumentKind::Csv) {
            let count = self.data.sheets.borrow().len();
            if count > 1 {
                let current = self.data.sheet_index.get().min(count - 1);
                if let Some(index) = step_index(current, count, delta) {
                    self.data.sheet_index.set(index);
                    self.data.sheet_selection.set(None);
                    self.data.sheet_scroll.set((0.0, 0.0));
                    self.update_nav_controls();
                    self.canvas.queue_draw();
                }
            }
        } else if self.data.kind.get().is_paged() {
            self.step_page(delta);
        }
    }

    fn zoom_in(&self) {
        if self.data.kind.get().is_image() {
            self.set_image_zoom(self.data.target_zoom.get() * 1.25);
        } else if self.data.kind.get().is_paged() {
            self.data
                .doc_zoom
                .set((self.data.doc_zoom.get() * 1.25).min(60.0));
            self.render_engine_pages();
        }
    }

    fn zoom_out(&self) {
        if self.data.kind.get().is_image() {
            self.set_image_zoom(self.data.target_zoom.get() / 1.25);
        } else if self.data.kind.get().is_paged() {
            self.data
                .doc_zoom
                .set((self.data.doc_zoom.get() / 1.25).max(0.05));
            self.render_engine_pages();
        }
    }

    fn set_image_zoom(&self, zoom: f64) {
        let value = clamp_zoom(zoom);
        self.data.auto_fit.set(false);
        self.data.target_zoom.set(value);
        self.zoom_spring.set_target(value);
        self.clamp_image_pan(value);
        self.update_nav_controls();
        self.update_info_card();
    }

    fn clamp_image_pan(&self, scale: f64) {
        let Some(ref pb) = *self.data.pixbuf.borrow() else {
            return;
        };
        let w = f64::from(self.canvas.allocated_width());
        let h = f64::from(self.canvas.allocated_height());
        let (px, py) = clamp_pan(
            self.data.pan_x.get(),
            self.data.pan_y.get(),
            w,
            h,
            f64::from(pb.width()),
            f64::from(pb.height()),
            scale,
            self.data.rotation.get(),
        );
        self.data.pan_x.set(px);
        self.data.pan_y.set(py);
    }

    fn fit_current(&self) {
        if self.data.kind.get().is_image() {
            if self.data.pixbuf.borrow().is_none() {
                return;
            }
            self.data.auto_fit.set(true);
            self.data.pan_x.set(0.0);
            self.data.pan_y.set(0.0);
            let w = f64::from(self.canvas.allocated_width());
            let h = f64::from(self.canvas.allocated_height());
            let fit = match *self.data.pixbuf.borrow() {
                Some(ref pb) => fit_scale(
                    w,
                    h,
                    f64::from(pb.width()),
                    f64::from(pb.height()),
                    self.data.rotation.get(),
                ),
                None => 1.0,
            };
            self.data.target_zoom.set(fit);
            self.zoom_spring.set_target(fit);
            self.update_nav_controls();
            self.update_info_card();
            self.canvas.queue_draw();
        } else if self.data.kind.get().is_paged() {
            self.data.doc_zoom.set(1.0);
            self.data.pan_x.set(0.0);
            self.data.pan_y.set(0.0);
            self.render_engine_pages();
        }
    }

    fn actual_size(&self) {
        if self.data.kind.get().is_image() {
            let w = f64::from(self.canvas.allocated_width());
            let h = f64::from(self.canvas.allocated_height());
            if let Some(ref pb) = *self.data.pixbuf.borrow() {
                let fit = fit_scale(
                    w,
                    h,
                    f64::from(pb.width()),
                    f64::from(pb.height()),
                    self.data.rotation.get(),
                );
                if fit > 0.0 {
                    self.set_image_zoom(1.0 / fit);
                    self.data.pan_x.set(0.0);
                    self.data.pan_y.set(0.0);
                }
            }
        } else if self.data.kind.get().is_paged() {
            let w = f64::from(self.canvas.allocated_width());
            let h = f64::from(self.canvas.allocated_height());
            let fit = fit_scale_for_pages(&self.data, w, h);
            if fit > 0.0 {
                self.data.doc_zoom.set(1.0 / fit);
                self.render_engine_pages();
            }
        }
    }

    fn rotate(&self, delta: i32) {
        if self.data.kind.get().is_image() {
            if self.data.pixbuf.borrow().is_none() {
                return;
            }
            let next = (self.data.rotation.get() + delta).rem_euclid(4);
            self.data.rotation.set(next);
            if self.data.auto_fit.get() {
                self.fit_current();
            } else {
                self.clamp_image_pan(self.data.target_zoom.get());
                self.update_info_card();
            }
            self.canvas.queue_draw();
        } else if self.settings_action_enabled() {
            let page = self.data.current_page.get();
            let degrees = if delta < 0 { 270 } else { 90 };
            if let Err(error) = self.engine.borrow_mut().tool(
                "page.rotate",
                json!({"pages": [page + 1], "degrees": degrees}),
            ) {
                show_message(&self.window, "Page rotation failed", &error, MessageType::Error);
                return;
            }
            self.after_engine_mutation();
        }
    }

    fn toggle_flip(&self, horizontal: bool) {
        if !self.data.kind.get().is_image() || self.data.pixbuf.borrow().is_none() {
            return;
        }
        if horizontal {
            self.data.flip_h.set(!self.data.flip_h.get());
        } else {
            self.data.flip_v.set(!self.data.flip_v.get());
        }
        self.update_info_card();
        self.canvas.queue_draw();
    }

    fn reset_view(&self) {
        if self.data.kind.get().is_image() {
            if self.data.pixbuf.borrow().is_none() {
                return;
            }
            self.data.rotation.set(0);
            self.data.flip_h.set(false);
            self.data.flip_v.set(false);
            self.data.pan_x.set(0.0);
            self.data.pan_y.set(0.0);
            self.data.auto_fit.set(true);
            self.fit_current();
        } else if self.data.kind.get().is_paged() {
            self.data.doc_zoom.set(1.0);
            self.data.pan_x.set(0.0);
            self.data.pan_y.set(0.0);
            self.render_engine_pages();
        }
    }

    fn copy_image(&self) {
        let clipboard = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
        if let Some(ref pb) = *self.data.rendered.borrow() {
            clipboard.set_image(pb);
        }
    }

    fn copy_selection(&self) {
        if self.is_reader_kind() {
            let text = if self.reader_book_active() {
                let start = self.data.reader_sel_start.get();
                let end = self.data.reader_sel_end.get();
                if let (Some(a), Some(b)) = (start, end) {
                    let pages = self.data.reader_pages.borrow();
                    crate::reader::selection_text(&pages, a, b)
                } else {
                    self.data.reader_selection_text.borrow().clone()
                }
            } else {
                let buffer = self.text_view.buffer().expect("text view buffer");
                if let Some((start, end)) = buffer.selection_bounds() {
                    buffer
                        .text(&start, &end, false)
                        .map(|value| value.to_string())
                        .unwrap_or_default()
                } else {
                    String::new()
                }
            };
            if !text.trim().is_empty() {
                gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(text.trim());
            }
            return;
        }
        if matches!(self.data.kind.get(), DocumentKind::Sheet | DocumentKind::Csv) {
            let sheets = self.data.sheets.borrow();
            let index = self.data.sheet_index.get().min(sheets.len().saturating_sub(1));
            if let Some(sheet) = sheets.get(index) {
                let selection = self.data.sheet_selection.get().unwrap_or((
                    0, 0, sheet.max_row.min(200), sheet.max_col.min(60),
                ));
                let (r0, c0, r1, c1) = (
                    selection.0.min(selection.2),
                    selection.1.min(selection.3),
                    selection.0.max(selection.2),
                    selection.1.max(selection.3),
                );
                let mut lines = Vec::new();
                for row in r0..=r1 {
                    let mut cols = Vec::new();
                    for col in c0..=c1 {
                        cols.push(sheet.get(row, col).unwrap_or(""));
                    }
                    lines.push(cols.join("\t"));
                }
                let text = lines.join("\n");
                if !text.trim().is_empty() {
                    gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(&text);
                }
            }
            return;
        }
        if self.data.kind.get().is_paged() {
            let boxes = self.data.selected_boxes.borrow();
            if !boxes.is_empty() {
                let text = boxes
                    .iter()
                    .map(|item| item.text.trim())
                    .filter(|value| !value.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                if !text.is_empty() {
                    gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(&text);
                }
            }
        }
    }

    fn apply_image_edits(&self) {
        let Some(ref source) = *self.data.pixbuf.borrow() else {
            return;
        };
        let edit = self.data.edit.borrow().clone();
        let strokes = self.data.paint_strokes.borrow().clone();
        if edit.is_identity() && strokes.is_empty() {
            *self.data.rendered.borrow_mut() = Some(source.clone());
        } else if let Some(mut rgba) = image_edit::pixbuf_to_rgba(source) {
            let mut filtered = image_edit::apply_filters(&rgba, &edit);
            if !strokes.is_empty() {
                burn_strokes(&mut filtered, &strokes);
            }
            rgba = filtered;
            if let Some(pixbuf) = image_edit::rgba_to_pixbuf(&rgba) {
                *self.data.rendered.borrow_mut() = Some(pixbuf);
            }
        }
        self.update_info_card();
        self.canvas.queue_draw();
    }

    fn reset_image_edits(&self) {
        *self.data.edit.borrow_mut() = ImageEdit::default();
        self.data.paint_strokes.borrow_mut().clear();
        self.data.paint_current.borrow_mut().clear();
        self.data.crop_mode.set(false);
        self.data.paint_mode.set(false);
        self.apply_image_edits();
        self.refresh_tools_panel();
    }

    fn save_image_copy(&self) {
        let Some(ref rendered) = *self.data.rendered.borrow() else {
            show_message(&self.window, "Nothing to save", "Open an image first.", MessageType::Info);
            return;
        };
        let suggestion = file_stem_suggestion(&self.data.path.borrow(), "-copy", "png");
        let Some(target) = choose_save_file(
            &self.window,
            "Save image copy",
            &suggestion,
            &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff"],
        ) else {
            return;
        };
        let Some(mut rgba) = image_edit::pixbuf_to_rgba(rendered) else {
            show_message(&self.window, "Save failed", "The image could not be read.", MessageType::Error);
            return;
        };
        if self.data.crop_mode.get() {
            rgba = image_edit::crop_normalized(&rgba, self.data.crop_rect.get());
        }
        let transformed = image_edit::transform_view(
            &rgba,
            self.data.rotation.get(),
            self.data.flip_h.get(),
            self.data.flip_v.get(),
        );
        match save_image_copy(&transformed, &target) {
            Ok(()) => {
                self.data.crop_mode.set(false);
                self.refresh_tools_panel();
                self.canvas.queue_draw();
                show_message(
                    &self.window,
                    "Image saved",
                    &format!("Saved a new copy to {}", target.display()),
                    MessageType::Info,
                );
            }
            Err(error) => show_message(&self.window, "Save failed", &error, MessageType::Error),
        }
    }

    fn set_image_edit(&self, key: &str, value: i32) {
        {
            let mut edit = self.data.edit.borrow_mut();
            match key {
                "brightness" => edit.brightness = value,
                "contrast" => edit.contrast = value,
                "saturation" => edit.saturation = value,
                "sharpness" => edit.sharpness = value,
                "shadows" => edit.shadows = value,
                _ => {}
            }
        }
        self.apply_image_edits();
    }

    fn rebuild_gallery_strip(&self) {
        for child in self.gallery_box.children() {
            self.gallery_box.remove(&child);
        }
        let kind = self.data.kind.get();
        let gallery = self.data.gallery.borrow().clone();
        let current = self.data.gallery_index.get();
        let show = kind.is_image() && gallery.len() > 1 && !self.data.slideshow_active.get();
        if show {
            let st = self.clone();
            for (index, path) in gallery.iter().take(200).enumerate() {
                let button = Button::new();
                button.set_relief(gtk::ReliefStyle::None);
                button.set_tooltip_text(path.file_name().and_then(|name| name.to_str()));
                button.style_context().add_class("viewer-gallery-thumb");
                if index == current {
                    button.style_context().add_class("active");
                }
                let image = match media::load_image_file_at_scale(path, 204, 136, true) {
                    Ok(pixbuf) => {
                        let clipped = media::clip_rounded_pixbuf(&pixbuf, 6.0).unwrap_or(pixbuf);
                        gtk::Image::from_pixbuf(Some(&clipped))
                    }
                    Err(_) => gtk::Image::from_icon_name(Some("image-missing"), gtk::IconSize::LargeToolbar),
                };
                image.set_pixel_size(68);
                button.add(&image);
                let st_click = st.clone();
                let target = path.clone();
                button.connect_clicked(move |_| {
                    st_click.load_path(target.clone());
                });
                self.gallery_box.pack_start(&button, false, false, 0);
            }
            self.gallery_box.show_all();
        }
        if show {
            reveal(&self.gallery_strip);
        } else {
            self.gallery_strip.set_visible(false);
        }
    }

    fn update_info_card(&self) {
        let kind = self.data.kind.get();
        let path = self.data.path.borrow().clone();
        let path_text = path
            .as_ref()
            .map(|value| value.display().to_string())
            .unwrap_or_default();
        let text = match kind {
            DocumentKind::Image => {
                let zoom = if self.data.kind.get().is_image() {
                    let w = f64::from(self.canvas.allocated_width().max(1));
                    let h = f64::from(self.canvas.allocated_height().max(1));
                    let scale = image_scale_for(&self.data, w, h);
                    (scale * 100.0).round() as i32
                } else {
                    100
                };
                let dims = self
                    .data
                    .pixbuf
                    .borrow()
                    .as_ref()
                    .map(|pb| format!("{} × {} px", pb.width(), pb.height()))
                    .unwrap_or_else(|| "No image".into());
                if self.data.path.borrow().is_none() {
                    "No image loaded.".into()
                } else {
                    let flips = match (self.data.flip_h.get(), self.data.flip_v.get()) {
                        (true, true) => "Horizontal + vertical",
                        (true, false) => "Horizontal",
                        (false, true) => "Vertical",
                        (false, false) => "None",
                    };
                    let mut extra = String::new();
                    if !self.data.gif_frames.borrow().is_empty() {
                        extra = format!(
                            "\nFrames: {} (frame {} · {})",
                            self.data.gif_frames.borrow().len(),
                            self.data.gif_index.get() + 1,
                            if self.data.gif_playing.get() { "playing" } else { "paused" }
                        );
                    }
                    format!(
                        "File: {}\nFormat: {}\nDimensions: {}\nSize: {}\nZoom: {zoom}%  ·  Rotation: {}°\nFlip: {flips}{extra}\nPath: {}",
                        path.as_ref()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default(),
                        self.data.format_name.borrow(),
                        dims,
                        format_bytes(self.data.file_size.get()),
                        self.data.rotation.get().rem_euclid(4) * 90,
                        path_text
                    )
                }
            }
            kind if kind.is_paged() => {
                let page_count = self.data.pages.borrow().len();
                let engine = self.engine.borrow();
                let doc = &engine.doc;
                let title = doc["title"].as_str().unwrap_or("");
                let author = doc["author"].as_str().unwrap_or("");
                let subject = doc["subject"].as_str().unwrap_or("");
                let mut lines = vec![
                    format!("File: {}", self.filename_lbl.text()),
                    format!("Kind: {}", kind.label()),
                    format!("Pages: {page_count}"),
                    format!("Size: {}", format_bytes(self.data.file_size.get())),
                ];
                if !title.is_empty() {
                    lines.push(format!("Title: {title}"));
                }
                if !author.is_empty() {
                    lines.push(format!("Author: {author}"));
                }
                if !subject.is_empty() {
                    lines.push(format!("Subject: {subject}"));
                }
                lines.push(format!(
                    "Edit state: {}",
                    if self.data.read_only.get() {
                        "read-only"
                    } else if self.data.dirty.get() {
                        "working copy has changes"
                    } else {
                        "unchanged"
                    }
                ));
                for warning in &engine.warnings {
                    lines.push(format!("Note: {warning}"));
                }
                lines.push(format!("Path: {path_text}"));
                lines.join("\n")
            }
            DocumentKind::Video => {
                let mut lines = vec![
                    format!("File: {}", self.filename_lbl.text()),
                    format!("Format: {}", self.data.format_name.borrow()),
                    format!("Size: {}", format_bytes(self.data.file_size.get())),
                ];
                if let Some(player) = self.data.video_player.borrow().as_ref() {
                    lines.push(format!("Resolution: {} × {}", player.info.width, player.info.height));
                    lines.push(format!("Duration: {}", VideoPlayer::format_time(player.info.duration)));
                    lines.push(format!(
                        "Position: {} / {}",
                        VideoPlayer::format_time(player.current_time()),
                        VideoPlayer::format_time(player.info.duration)
                    ));
                    lines.push(format!("Playback: {}", if player.is_playing() { "playing" } else { "paused" }));
                }
                lines.push(format!("Path: {path_text}"));
                lines.join("\n")
            }
            DocumentKind::Epub => {
                let chapters = self.data.chapters.borrow();
                format!(
                    "File: {}\nKind: EPUB\nChapter: {} of {}\nSize: {}\nPath: {}",
                    self.filename_lbl.text(),
                    self.data.chapter_index.get() + 1,
                    chapters.len().max(1),
                    format_bytes(self.data.file_size.get()),
                    path_text
                )
            }
            DocumentKind::Csv => {
                let csv = self.data.csv.borrow();
                let (rows, cols) = csv
                    .as_ref()
                    .map(|table| (table.rows.len(), table.headers.len()))
                    .unwrap_or((0, 0));
                format!(
                    "File: {}\nKind: CSV / TSV\nRows: {rows}\nColumns: {cols}\nSize: {}\nPath: {}",
                    self.filename_lbl.text(),
                    format_bytes(self.data.file_size.get()),
                    path_text
                )
            }
            _ => format!(
                "File: {}\nKind: {}\nSize: {}\nPath: {}",
                self.filename_lbl.text(),
                kind.label(),
                format_bytes(self.data.file_size.get()),
                path_text
            ),
        };
        self.info_text.set_text(&text);
        let image = kind.is_image();
        self.info_actions.set_visible(image);
        self.info_actions2.set_visible(image);
        if image {
            self.info_actions.show_all();
            self.info_actions2.show_all();
        }
    }

    fn update_nav_controls(&self) {
        if self.data.presentation_active.get() {
            self.top_eb.set_visible(false);
            self.tab_strip.set_visible(false);
            self.sidebar_root.set_visible(false);
            self.tools_root.set_visible(false);
            self.gallery_strip.set_visible(false);
            self.stage_prev_btn.set_visible(false);
            self.stage_next_btn.set_visible(false);
            self.video_dock.set_visible(false);
            self.video_settings_card.set_visible(false);
            self.reader_area.set_visible(false);
            self.text_scroll.set_visible(false);
            self.csv_scroll.set_visible(false);
            self.search_bar.set_visible(false);
            self.info_card.set_visible(false);
            self.notice_box.set_visible(false);
            self.nav_pill.set_visible(false);
            self.zoom_pill.set_visible(false);
            return;
        }
        let kind = self.data.kind.get();
        let has_image = kind.is_image() && self.data.pixbuf.borrow().is_some();
        let paged = kind.is_paged();
        let page_count = self.data.pages.borrow().len();
        let chapters = self.data.chapters.borrow().len();
        let structured = paged || kind == DocumentKind::Epub;
        let text_like = kind.is_text_like() || kind == DocumentKind::Epub;
        self.hud.set_visible(false);
        self.video_dock
            .set_visible(kind == DocumentKind::Video && !self.data.slideshow_active.get());
        if kind == DocumentKind::Video {
            self.video_dock.show_all();
        }
        self.video_settings_card
            .set_visible(kind == DocumentKind::Video && self.data.tools_visible.get());
        self.gallery_strip.set_visible(false);
        if has_image && self.data.gallery.borrow().len() > 1 && !self.data.slideshow_active.get() {
            reveal(&self.gallery_strip);
        }
        let show_stage_nav = has_image && self.data.gallery.borrow().len() > 1
            && !self.data.slideshow_active.get();
        self.stage_prev_btn.set_visible(show_stage_nav);
        self.stage_next_btn.set_visible(show_stage_nav);
        if show_stage_nav {
            reveal(&self.stage_prev_btn);
            reveal(&self.stage_next_btn);
        }
        let reader_book = self.reader_book_active();
        let reader_page_count = self.data.reader_pages.borrow().len().max(1);
        let reader_page = self.data.reader_page.get().min(reader_page_count.saturating_sub(1));
        let reader_last_page = (reader_page + 2).min(reader_page_count);
        let reader_label = if reader_last_page > reader_page + 1 {
            format!("{}–{} / {}", reader_page + 1, reader_last_page, reader_page_count)
        } else {
            format!("{} / {}", reader_page + 1, reader_page_count)
        };
        let structured_visible = structured && self.data.sidebar_visible.get()
            && !self.data.slideshow_active.get()
            && !reader_book;
        if structured_visible {
            reveal(&self.sidebar_root);
        } else {
            self.sidebar_root.set_visible(false);
        }
        self.sidebar_btn.set_visible(structured && self.data.kind.get() != DocumentKind::Video && !reader_book);
        self.slideshow_btn
            .set_visible(kind.is_image() && self.data.gallery.borrow().len() > 1);
        self.present_btn.set_visible(kind == DocumentKind::Slides);
        self.edit_btn.set_visible(kind.is_image());
        let tools_visible = kind.is_pdf() && !self.data.read_only.get() || kind == DocumentKind::Video;
        self.tools_btn.set_visible(tools_visible);
        if tools_visible {
            self.tools_btn.set_label(if kind.is_pdf() { "PDF tools" } else { "Player" });
            self.tools_btn.style_context().remove_class("active");
            if self.data.tools_visible.get() {
                self.tools_btn.style_context().add_class("active");
            }
            self.tools_btn.set_tooltip_text(Some(if kind.is_pdf() {
                "Show PDF processing tools"
            } else {
                "Show player settings"
            }));
        }
        self.reading_btn.set_visible(text_like);
        if text_like {
            self.reading_btn.style_context().remove_class("active");
            if self.data.tools_visible.get() {
                self.reading_btn.style_context().add_class("active");
            }
        }
        self.find_btn
            .set_visible(paged || kind == DocumentKind::Epub || kind.is_text_like());
        self.save_btn
            .set_visible(kind.is_image() || (kind.is_pdf() && !self.data.read_only.get()) || kind == DocumentKind::Video);
        self.save_btn.set_sensitive(
            kind.is_image() && has_image
                || kind.is_pdf() && !self.data.read_only.get()
                || kind == DocumentKind::Video,
        );
        self.print_btn.set_visible(has_image || paged);
        self.print_btn.set_sensitive(has_image || paged);
        self.info_btn.set_visible(true);
        let paged_multi = paged && page_count > 1 && !reader_book;
        let show_nav = has_image || paged_multi || reader_book || (kind == DocumentKind::Epub && chapters > 0);
        self.nav_pill.set_visible(show_nav);
        let show_zoom = has_image || paged;
        self.zoom_pill.set_visible(show_zoom);
        self.zoom_out_btn.set_visible(show_zoom);
        self.zoom_lbl.set_visible(show_zoom);
        self.zoom_in_btn.set_visible(show_zoom);
        self.fit_btn.set_visible(show_zoom);
        self.rot_l_btn.set_visible(has_image);
        self.rot_r_btn.set_visible(has_image);
        let show_arrows = paged_multi || reader_book || (kind == DocumentKind::Epub && chapters > 0);
        self.prev_btn.set_visible(show_arrows);
        self.next_btn.set_visible(show_arrows);
        self.page_entry.set_visible(paged_multi);
        self.page_total.set_visible(paged_multi || reader_book);
        let two_page_visible = paged && page_count > 1 && kind != DocumentKind::Slides && !reader_book;
        self.two_page_btn.set_visible(two_page_visible);
        self.two_page_btn.style_context().remove_class("active");
        if two_page_visible && self.data.two_page.get() {
            self.two_page_btn.style_context().add_class("active");
        }
        let reader_has_prev = reader_page > 0;
        let reader_has_next = reader_page + 2 < reader_page_count;
        self.prev_btn.set_sensitive(
            has_image && self.data.gallery.borrow().len() > 1
                || paged && !reader_book && self.data.current_page.get() > 0
                || reader_book && reader_has_prev
                || kind == DocumentKind::Epub && !reader_book && self.data.chapter_index.get() > 0,
        );
        let next_page_ok = if self.data.two_page.get() {
            let current = self.data.current_page.get();
            let start = current - (current % 2);
            start + 2 < page_count
        } else {
            self.data.current_page.get() + 1 < page_count
        };
        self.next_btn.set_sensitive(
            has_image && self.data.gallery.borrow().len() > 1
                || paged && !reader_book && next_page_ok
                || reader_book && reader_has_next
                || kind == DocumentKind::Epub && !reader_book && self.data.chapter_index.get() + 1 < chapters,
        );
        let label = if has_image {
            let w = f64::from(self.canvas.allocated_width().max(1));
            let h = f64::from(self.canvas.allocated_height().max(1));
            format!("{}%", (image_scale_for(&self.data, w, h) * 100.0).round() as i32)
        } else if paged {
            format!("{}%", (self.data.doc_render_scale.get() * 100.0).round() as i32)
        } else {
            String::new()
        };
        self.zoom_lbl.set_label(&label);
        if reader_book {
            self.page_total.set_text(&reader_label);
        } else if paged && page_count > 0 {
            if !self.page_entry.has_focus() {
                self.page_entry
                    .set_text(&(self.data.current_page.get() + 1).to_string());
            }
            self.page_total.set_text(&format!("/ {page_count}"));
        } else {
            self.page_total.set_text("");
        }
        let mut subtitle = if has_image {
            let mut parts = vec![self.data.format_name.borrow().clone()];
            if let Some(ref pb) = *self.data.pixbuf.borrow() {
                parts.push(format!("{} × {}", pb.width(), pb.height()));
            }
            parts.push(format_bytes(self.data.file_size.get()));
            if self.data.gallery.borrow().len() > 1 {
                parts.push(format!("{} of {}", self.data.gallery_index.get() + 1, self.data.gallery.borrow().len()));
            }
            if !self.data.gif_frames.borrow().is_empty() {
                parts.push(format!(
                    "Frame {} of {}",
                    self.data.gif_index.get() + 1,
                    self.data.gif_frames.borrow().len()
                ));
            }
            if self.data.flip_h.get() || self.data.flip_v.get() {
                parts.push("Flipped".into());
            }
            parts.join(" · ")
        } else if paged && page_count > 0 {
            let mut parts = if kind == DocumentKind::Slides {
                vec![
                    format!("{page_count} slide{}", if page_count == 1 { "" } else { "s" }),
                    format_bytes(self.data.file_size.get()),
                ]
            } else {
                vec![
                    kind.label().to_string(),
                    format!("{page_count} page{}", if page_count == 1 { "" } else { "s" }),
                    format_bytes(self.data.file_size.get()),
                ]
            };
            if self.data.dirty.get() {
                parts.push("Edited".into());
            }
            if self.data.pdf_tool.get() != PdfTool::Select {
                parts.push(self.data.pdf_tool.get().label().to_string());
            }
            parts.join(" · ")
        } else if kind == DocumentKind::Epub && chapters > 0 {
            format!(
                "EPUB · Chapter {} of {chapters} · {}",
                self.data.chapter_index.get().min(chapters - 1) + 1,
                format_bytes(self.data.file_size.get())
            )
        } else if matches!(kind, DocumentKind::Sheet | DocumentKind::Csv) {
            let sheets = self.data.sheets.borrow();
            if let Some(sheet) = sheets.get(self.data.sheet_index.get().min(sheets.len().saturating_sub(1))) {
                let mut text = format!(
                    "{} · {} rows · {} columns",
                    kind.label(),
                    sheet.max_row + 1,
                    sheet.max_col + 1
                );
                if sheets.len() > 1 {
                    text.push_str(&format!(" · {} sheets", sheets.len()));
                }
                text.push_str(&format!(" · {}", format_bytes(self.data.file_size.get())));
                text
            } else {
                kind.label().to_string()
            }
        } else if kind == DocumentKind::Video {
            self.dims_lbl.text().to_string()
        } else {
            format!("{} · {}", kind.label(), format_bytes(self.data.file_size.get()))
        };
        if kind.is_image() && self.data.crop_mode.get() {
            subtitle.push_str(" · Cropping");
        }
        if kind == DocumentKind::Video {
            // load_video_document already fills the detailed metadata line.
        } else {
            self.dims_lbl.set_text(&subtitle);
        }
        let title = self
            .data
            .path
            .borrow()
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Viewer")
            .to_string();
        self.filename_lbl.set_text(&title);
        self.top_eb.queue_resize();
        let top = self.top_eb.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(30), move || {
            top.queue_resize();
            top.queue_draw();
        });
    }

    fn refresh_sidebar(&self) {
        if !self.data.sidebar_visible.get() {
            self.sidebar_list.show_all();
            return;
        }
        for child in self.sidebar_list.children() {
            self.sidebar_list.remove(&child);
        }
        let kind = self.data.kind.get();
        let st = self.clone();
        let header_text = if kind.is_paged() {
            "Pages"
        } else if kind == DocumentKind::Epub {
            "Chapters"
        } else {
            "Gallery"
        };
        let header = Label::new(Some(header_text));
        header.set_xalign(0.0);
        header.style_context().add_class("viewer-sidebar-head");
        self.sidebar_list.pack_start(&header, false, false, 0);
        match kind {
            DocumentKind::Image => {
                let gallery = self.data.gallery.borrow().clone();
                let current = self.data.gallery_index.get();
                for (index, path) in gallery.iter().take(160).enumerate() {
                    let button = Button::new();
                    button.set_relief(gtk::ReliefStyle::None);
                    button.set_tooltip_text(path.file_name().and_then(|n| n.to_str()));
                    button.style_context().add_class("viewer-thumb");
                    if index == current {
                        button.style_context().add_class("active");
                    }
                    let column = Box::new(Orientation::Vertical, 4);
                    let image = match media::load_image_file_at_scale(path, 92, 64, true) {
                        Ok(pixbuf) => gtk::Image::from_pixbuf(Some(&pixbuf)),
                        Err(_) => gtk::Image::from_icon_name(Some("image-missing"), gtk::IconSize::LargeToolbar),
                    };
                    image.set_pixel_size(64);
                    let label = Label::new(Some(
                        path.file_name().and_then(|n| n.to_str()).unwrap_or(""),
                    ));
                    label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                    label.set_max_width_chars(22);
                    label.style_context().add_class("viewer-thumb-label");
                    column.pack_start(&image, false, false, 0);
                    column.pack_start(&label, false, false, 0);
                    button.add(&column);
                    let st_load = st.clone();
                    let target = path.clone();
                    button.connect_clicked(move |_| {
                        st_load.load_path(target.clone());
                    });
                    self.sidebar_list.pack_start(&button, false, false, 0);
                }
            }
            kind if kind.is_paged() => {
                let page_count = self.data.pages.borrow().len();
                let current = self.data.current_page.get();
                let show_thumbs = page_count <= 60;
                let page_sizes = self.data.pages.borrow().clone();
                for page in 0..page_count.min(200) {
                    let button = Button::new();
                    button.set_relief(gtk::ReliefStyle::None);
                    button.set_halign(Align::Fill);
                    button.style_context().add_class("viewer-thumb");
                    let is_active = page == current
                        || (self.data.two_page.get()
                            && (page == (current - current % 2) || page == (current - current % 2) + 1));
                    if is_active {
                        button.style_context().add_class("active");
                    }
                    let column = Box::new(Orientation::Vertical, 6);
                    column.set_halign(Align::Fill);
                    if show_thumbs {
                        let page_w = page_sizes.get(page).map(|size| size.width).unwrap_or(612.0);
                        let scale = (176.0 / page_w.max(1.0)).clamp(0.06, 0.5);
                        let thumb = if self.data.local_slides.get() {
                            self.data
                                .page_images
                                .borrow()
                                .iter()
                                .find(|(index, _)| *index == page)
                                .and_then(|(_, pixbuf)| {
                                    let w = f64::from(pixbuf.width().max(1));
                                    let h = f64::from(pixbuf.height().max(1));
                                    let target_h = (h * 168.0 / w).round().max(1.0) as i32;
                                    pixbuf.scale_simple(
                                        168,
                                        target_h,
                                        gtk::gdk_pixbuf::InterpType::Bilinear,
                                    )
                                })
                        } else {
                            let mut engine = self.engine.borrow_mut();
                            engine
                                .render(page, scale)
                                .ok()
                                .and_then(|result| media::load_image_file(&result.path).ok())
                        };
                        let image = match thumb {
                            Some(pixbuf) => gtk::Image::from_pixbuf(Some(&pixbuf)),
                            None => gtk::Image::from_icon_name(Some("x-office-document"), gtk::IconSize::LargeToolbar),
                        };
                        image.set_halign(Align::Center);
                        image.set_pixel_size(168);
                        column.pack_start(&image, false, false, 0);
                    }
                    let label = Label::new(Some(&format!("Page {}", page + 1)));
                    label.set_halign(Align::Center);
                    label.style_context().add_class("viewer-thumb-label");
                    if is_active {
                        label.style_context().add_class("active");
                    }
                    column.pack_start(&label, false, false, 0);
                    button.add(&column);
                    let st_page = st.clone();
                    button.connect_clicked(move |_| st_page.go_to_page(page));
                    self.sidebar_list.pack_start(&button, false, true, 0);
                }
            }
            DocumentKind::Epub => {
                let chapters = self.data.chapters.borrow().clone();
                let current = self.data.chapter_index.get();
                for (index, chapter) in chapters.iter().enumerate() {
                    let button = Button::with_label(&chapter.title);
                    button.set_relief(gtk::ReliefStyle::None);
                    button.style_context().add_class("viewer-thumb");
                    if index == current {
                        button.style_context().add_class("active");
                    }
                    let st_chapter = st.clone();
                    button.connect_clicked(move |_| {
                        st_chapter.data.chapter_index.set(index);
                        st_chapter.update_chapter_view();
                        st_chapter.refresh_sidebar();
                        st_chapter.update_nav_controls();
                    });
                    self.sidebar_list.pack_start(&button, false, true, 0);
                }
            }
            _ => {
                let label = Label::new(Some("No page rail for this document."));
                label.style_context().add_class("viewer-thumb-label");
                self.sidebar_list.pack_start(&label, false, false, 8);
            }
        }
        self.sidebar_list.show_all();
    }

    fn show_overflow_menu(&self, button: &Button) {
        let menu = gtk::Menu::new();
        let st = self.clone();
        let add = |label: &str, action: &'static str| {
            let item = gtk::MenuItem::with_label(label);
            let target = st.clone();
            item.connect_activate(move |_| run_menu_action(&target, action));
            item.show();
            menu.append(&item);
        };
        let sep = |menu: &gtk::Menu| {
            let item = gtk::SeparatorMenuItem::new();
            item.show();
            menu.append(&item);
        };
        let kind = self.data.kind.get();
        let has_image = kind.is_image() && self.data.pixbuf.borrow().is_some();
        let paged = kind.is_paged();
        let page_count = self.data.pages.borrow().len();
        let text_like = kind.is_text_like() || kind == DocumentKind::Epub;
        let pdf_editable = kind.is_pdf() && !self.data.read_only.get();
        let can_tools = pdf_editable || text_like || kind == DocumentKind::Video;
        add("Open…", "open");
        if self.data.tabs.borrow().len() > 1 {
            add("Close tab", "closetab");
        }
        if kind.is_image() || pdf_editable || kind == DocumentKind::Video {
            add("Save copy / Export…", "save");
        }
        if has_image || paged || kind == DocumentKind::Video {
            add("Print…", "print");
        }
        if paged || text_like {
            sep(&menu);
            add("Search…", "find");
        }
        if can_tools {
            add("Tools", "tools");
        }
        if kind.is_image() {
            add("Image editing", "edit");
        }
        if kind.is_image() && self.data.gallery.borrow().len() > 1 {
            add("Slideshow", "slideshow");
        }
        if kind == DocumentKind::Slides {
            add("Present slides", "present");
        }
        if pdf_editable {
            add("Undo", "undo");
            add("Redo", "redo");
        }
        if has_image || paged {
            sep(&menu);
            add("Fit", "fit");
            add("Actual size", "actual");
        }
        if has_image {
            add("Rotate left", "rotate-left");
            add("Rotate right", "rotate-right");
        }
        if paged && page_count > 1 && kind != DocumentKind::Slides {
            add("Two-page spread", "two-page");
        }
        sep(&menu);
        add("Fullscreen", "fullscreen");
        add("Information", "info");
        add("About Viewer", "about");
        menu.show_all();
        menu.popup_at_widget(button, gdk::Gravity::SouthEast, gdk::Gravity::NorthEast, None);
    }

    fn toggle_sidebar(&self) {
        let visible = !self.data.sidebar_visible.get();
        self.data.sidebar_visible.set(visible);
        self.sidebar_root.set_visible(visible);
        if visible {
            reveal(&self.sidebar_root);
            self.refresh_sidebar();
        }
        self.update_nav_controls();
        self.canvas.queue_draw();
        if self.data.kind.get().is_paged() {
            self.render_engine_pages();
        }
    }

    fn toggle_video_settings(&self) {
        let visible = !self.data.tools_visible.get();
        self.data.tools_visible.set(visible);
        if visible {
            self.refresh_tools_panel();
            reveal(&self.video_settings_card);
        } else {
            self.video_settings_card.set_visible(false);
        }
        self.update_nav_controls();
    }

    fn toggle_tools(&self) {
        if self.data.kind.get() == DocumentKind::Video {
            self.toggle_video_settings();
            return;
        }
        let visible = !self.data.tools_visible.get();
        self.data.tools_visible.set(visible);
        self.tools_root.set_visible(visible);
        if visible {
            reveal(&self.tools_root);
            self.refresh_tools_panel();
        }
        self.update_nav_controls();
        if self.data.kind.get().is_paged() {
            self.schedule_layout_refresh();
        }
    }

    fn after_engine_mutation(&self) {
        let refresh = {
            let mut engine = self.engine.borrow_mut();
            engine.info().ok()
        };
        let _ = refresh;
        self.data.dirty.set(true);
        self.data
            .undo_available
            .set(!self.data.read_only.get());
        self.data
            .redo_available
            .set(!self.data.read_only.get());
        self.data.page_texts.borrow_mut().clear();
        self.data.selected_boxes.borrow_mut().clear();
        if !self.data.read_only.get() {
            let mut engine = self.engine.borrow_mut();
            if let Ok(result) = engine.tool("annot.list", json!({})) {
                *self.data.annotations.borrow_mut() = result["comments"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
            }
            if let Ok(result) = engine.tool("form.fields", json!({})) {
                *self.data.form_fields.borrow_mut() = result["fields"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
            }
        }
        let page_count = self.data.pages.borrow().len();
        if self.data.current_page.get() >= page_count.max(1) {
            self.data.current_page.set(page_count.saturating_sub(1));
        }
        self.refresh_sidebar();
        self.refresh_tools_panel();
        self.update_info_card();
        self.render_engine_pages();
    }
}

fn parse_page_list(input: &str, count: usize) -> Option<Vec<usize>> {
    let mut pages = Vec::new();
    for part in input.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((start, end)) = part.split_once('-') {
            let start: usize = start.trim().parse().ok()?;
            let end: usize = end.trim().parse().ok()?;
            if start == 0 || end < start || end > count {
                return None;
            }
            for page in start..=end {
                pages.push(page - 1);
            }
        } else {
            let page: usize = part.parse().ok()?;
            if page == 0 || page > count {
                return None;
            }
            pages.push(page - 1);
        }
    }
    pages.sort_unstable();
    pages.dedup();
    if pages.is_empty() {
        None
    } else {
        Some(pages)
    }
}

fn color_palette() -> [(&'static str, (u8, u8, u8, u8)); 6] {
    [
        ("Orange", (228, 87, 46, 255)),
        ("Yellow", (255, 209, 0, 255)),
        ("Red", (220, 38, 38, 255)),
        ("Blue", (0, 123, 255, 255)),
        ("Green", (22, 163, 74, 255)),
        ("Black", (27, 30, 34, 255)),
    ]
}

fn color_swatch_button(color: (u8, u8, u8, u8), active: bool) -> Button {
    let button = Button::new();
    button.set_relief(gtk::ReliefStyle::None);
    button.set_focus_on_click(false);
    button.style_context().add_class("viewer-swatch-btn");
    if active {
        button.style_context().add_class("active");
    }
    button.set_tooltip_text(Some("Annotation colour"));
    let area = DrawingArea::new();
    area.set_size_request(22, 22);
    area.connect_draw(move |_, cr| {
        let center_x = 11.0;
        let center_y = 11.0;
        cr.arc(center_x, center_y, 8.0, 0.0, std::f64::consts::TAU);
        set_rgba(cr, color, 1.0);
        let _ = cr.fill_preserve();
        set_rgba(cr, (0, 0, 0, 255), 0.18);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
        glib::Propagation::Proceed
    });
    button.add(&area);
    button
}

fn icon_button(icon_name: &str, tip: &str) -> Button {
    let button = Button::new();
    button.set_relief(gtk::ReliefStyle::None);
    button.set_image(Some(&gtk::Image::from_icon_name(
        Some(icon_name),
        gtk::IconSize::Menu,
    )));
    button.set_focus_on_click(false);
    button.set_tooltip_text(Some(tip));
    button.style_context().add_class("viewer-icon-btn");
    button
}

fn tool_button(label: &str, tip: &str) -> Button {
    let button = Button::with_label(label);
    button.set_relief(gtk::ReliefStyle::None);
    button.set_focus_on_click(false);
    button.set_tooltip_text(Some(tip));
    button.style_context().add_class("viewer-btn");
    button
}

fn round_tool_button(label: &str, tip: &str) -> Button {
    let button = tool_button(label, tip);
    button.style_context().add_class("viewer-round-btn");
    button
}

fn player_section(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.style_context().add_class("viewer-player-section");
    label
}

fn player_row(label_text: &str, control: &impl IsA<gtk::Widget>) -> Box {
    let row = Box::new(Orientation::Horizontal, 10);
    row.style_context().add_class("viewer-player-row");
    let label = Label::new(Some(label_text));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.style_context().add_class("viewer-player-label");
    row.pack_start(&label, true, true, 0);
    row.pack_start(control, false, false, 0);
    row
}

fn player_select_button(label: &str) -> Button {
    let button = Button::new();
    button.set_relief(gtk::ReliefStyle::None);
    button.set_focus_on_click(false);
    button.style_context().add_class("viewer-select-btn");
    let row = Box::new(Orientation::Horizontal, 6);
    let text = Label::new(Some(label));
    text.set_xalign(0.0);
    text.set_hexpand(true);
    text.set_ellipsize(gtk::pango::EllipsizeMode::End);
    text.set_max_width_chars(20);
    let chevron = Label::new(Some("⌄"));
    chevron.style_context().add_class("viewer-select-chevron");
    row.pack_start(&text, true, true, 0);
    row.pack_start(&chevron, false, false, 0);
    button.add(&row);
    button
}

fn viewer_logo() -> DrawingArea {
    let area = DrawingArea::new();
    area.set_size_request(24, 24);
    area.set_valign(Align::Center);
    area.style_context().add_class("viewer-app-icon");
    area.connect_draw(|_, cr| {
        rounded_rect_path(cr, 1.0, 1.0, 22.0, 22.0, 6.0);
        cr.set_source_rgb(0.0, 123.0 / 255.0, 1.0);
        let _ = cr.fill();
        rounded_rect_path(cr, 6.5, 4.5, 11.0, 15.0, 2.0);
        cr.set_source_rgb(1.0, 1.0, 1.0);
        let _ = cr.fill();
        cr.set_source_rgb(0.0, 123.0 / 255.0, 1.0);
        for y in [8.0, 11.0, 14.0] {
            rounded_rect_path(cr, 8.5, y, 7.0, 1.5, 0.75);
            let _ = cr.fill();
        }
        glib::Propagation::Proceed
    });
    area
}

fn reading_icon_button() -> Button {
    let button = Button::new();
    button.set_relief(gtk::ReliefStyle::None);
    button.set_focus_on_click(false);
    button.set_tooltip_text(Some("Reading settings"));
    button.style_context().add_class("viewer-btn");
    button.style_context().add_class("viewer-round-btn");
    button.style_context().add_class("viewer-reading-btn");
    let area = DrawingArea::new();
    area.set_size_request(28, 18);
    area.set_halign(Align::Center);
    area.set_valign(Align::Center);
    area.connect_draw(|_, cr| {
        cr.select_font_face("Sans", gtk::cairo::FontSlant::Normal, gtk::cairo::FontWeight::Bold);
        cr.set_font_size(12.0);
        cr.set_source_rgb(15.0 / 255.0, 20.0 / 255.0, 26.0 / 255.0);
        if let Ok(extents) = cr.text_extents("Aa") {
            let x = (28.0 - extents.width()) * 0.5 - extents.x_bearing();
            let _ = cr.move_to(x, 13.5);
            let _ = cr.show_text("Aa");
        }
        glib::Propagation::Proceed
    });
    button.add(&area);
    button
}

fn margin_icon_button(mode: &str, tip: &str, active: bool) -> Button {
    let button = Button::new();
    button.set_relief(gtk::ReliefStyle::None);
    button.set_focus_on_click(false);
    button.set_tooltip_text(Some(tip));
    button.style_context().add_class("viewer-btn");
    button.style_context().add_class("viewer-round-btn");
    button.style_context().add_class("viewer-margin-btn");
    if active {
        button.style_context().add_class("active");
    }
    let area = DrawingArea::new();
    area.set_size_request(28, 18);
    area.set_halign(Align::Center);
    area.set_valign(Align::Center);
    let mode = mode.to_string();
    area.connect_draw(move |_, cr| {
        let page_x = 5.0;
        let page_y = 1.5;
        let page_w = 18.0;
        let page_h = 15.0;
        rounded_rect_path(cr, page_x, page_y, page_w, page_h, 2.0);
        cr.set_source_rgb(1.0, 1.0, 1.0);
        let _ = cr.fill_preserve();
        cr.set_source_rgb(0.35, 0.40, 0.47);
        cr.set_line_width(1.0);
        let _ = cr.stroke();
        let margin = match mode.as_str() {
            "narrow" => 2.2,
            "wide" => 5.2,
            _ => 3.6,
        };
        cr.set_source_rgba(0.0, 123.0 / 255.0, 1.0, 0.22);
        cr.rectangle(page_x + 1.0, page_y + 1.0, margin - 0.5, page_h - 2.0);
        let _ = cr.fill();
        cr.rectangle(page_x + page_w - margin + 0.5, page_y + 1.0, margin - 0.5, page_h - 2.0);
        let _ = cr.fill();
        cr.set_source_rgba(0.22, 0.25, 0.30, 0.55);
        for row in 0..3 {
            let y = page_y + 4.0 + row as f64 * 3.4;
            rounded_rect_path(cr, page_x + margin, y, page_w - margin * 2.0, 1.2, 0.6);
            let _ = cr.fill();
        }
        glib::Propagation::Proceed
    });
    button.add(&area);
    button
}

fn section_label(text: &str) -> Label {
    let label = Label::new(Some(text));
    label.set_xalign(0.0);
    label.style_context().add_class("viewer-section-title");
    label
}

impl AppState {
    fn refresh_tools_panel(&self) {
        for child in self.tools_box.children() {
            self.tools_box.remove(&child);
        }
        let kind = self.data.kind.get();
        if kind.is_image() {
            self.build_image_tools();
        } else if kind.is_pdf() && !self.data.read_only.get() {
            self.build_pdf_tools();
        } else if kind.is_text_like() || kind == DocumentKind::Epub {
            self.build_reading_tools();
        } else if kind == DocumentKind::Video {
            for child in self.video_settings_body.children() {
                self.video_settings_body.remove(&child);
            }
            self.build_video_tools();
            if self.data.tools_visible.get() {
                self.video_settings_body.show_all();
                reveal(&self.video_settings_card);
            } else {
                self.video_settings_card.set_visible(false);
            }
            return;
        } else if kind.is_paged() {
            let label = Label::new(Some(if self.data.read_only.get() {
                "This document is read-only. The document engine displays it with our Rust Office/CraftLibs crates; editing tools are available for PDF only."
            } else {
                "No tools for this document."
            }));
            label.set_line_wrap(true);
            label.set_xalign(0.0);
            self.tools_box.pack_start(&label, false, false, 8);
        } else {
            let label = Label::new(Some("No side tools for this document type."));
            label.set_xalign(0.0);
            self.tools_box.pack_start(&label, false, false, 8);
        }
        if self.data.tools_visible.get() {
            self.tools_box.show_all();
            if !self.data.kind.get().is_image() {
                self.info_actions.set_visible(false);
            }
        }
    }

    fn build_image_tools(&self) {
        let header = Label::new(Some("Image tools"));
        header.set_xalign(0.0);
        header.style_context().add_class("viewer-section-title");
        self.tools_box.pack_start(&header, false, false, 4);

        let status = Label::new(Some(
            "Non-destructive: the source file is never changed. Edits apply to Save copy.",
        ));
        status.set_line_wrap(true);
        status.set_xalign(0.0);
        status.style_context().add_class("viewer-panel-hint");
        self.tools_box.pack_start(&status, false, false, 4);

        for (key, label) in [
            ("brightness", "Brightness"),
            ("contrast", "Contrast"),
            ("saturation", "Saturation"),
            ("sharpness", "Sharpness"),
            ("shadows", "Shadows"),
        ] {
            let row = Box::new(Orientation::Horizontal, 6);
            let name = Label::new(Some(label));
            name.set_width_request(78);
            name.set_xalign(0.0);
            let slider = Scale::with_range(Orientation::Horizontal, -100.0, 100.0, 1.0);
            slider.set_hexpand(true);
            slider.set_value(f64::from({
                let edit = self.data.edit.borrow();
                match key {
                    "brightness" => edit.brightness,
                    "contrast" => edit.contrast,
                    "saturation" => edit.saturation,
                    "sharpness" => edit.sharpness,
                    _ => edit.shadows,
                }
            }));
            slider.set_draw_value(true);
            slider.set_value_pos(gtk::PositionType::Right);
            slider.set_digits(0);
            slider.style_context().add_class("viewer-slider");
            let st = self.clone();
            slider.connect_value_changed(move |scale| {
                st.set_image_edit(key, scale.value().round() as i32);
            });
            row.pack_start(&name, false, false, 0);
            row.pack_start(&slider, true, true, 0);
            self.tools_box.pack_start(&row, false, false, 2);
        }

        let reset_filters = tool_button("Reset filters", "Reset brightness, contrast and colour adjustments");
        let st = self.clone();
        reset_filters.connect_clicked(move |_| {
            *st.data.edit.borrow_mut() = ImageEdit::default();
            st.apply_image_edits();
            st.refresh_tools_panel();
        });
        self.tools_box.pack_start(&reset_filters, false, false, 4);

        self.tools_box
            .pack_start(&gtk::Separator::new(Orientation::Horizontal), false, false, 8);

        let crop_label = section_label("Crop");
        self.tools_box.pack_start(&crop_label, false, false, 4);
        let crop_btn = tool_button(
            if self.data.crop_mode.get() { "Cancel crop" } else { "Crop image" },
            "Drag a crop frame on the image, then save a copy",
        );
        let st = self.clone();
        crop_btn.connect_clicked(move |_| {
            if st.data.pixbuf.borrow().is_none() {
                return;
            }
            let enable = !st.data.crop_mode.get();
            st.data.crop_mode.set(enable);
            st.data.paint_mode.set(false);
            if enable {
                st.data.crop_rect.set((0.1, 0.1, 0.8, 0.8));
            }
            st.refresh_tools_panel();
            st.canvas.queue_draw();
        });
        self.tools_box.pack_start(&crop_btn, false, false, 2);
        let crop_save = tool_button("Save cropped copy…", "Save the crop and view transforms to a new image");
        crop_save.set_sensitive(self.data.crop_mode.get());
        let st = self.clone();
        crop_save.connect_clicked(move |_| st.save_image_copy());
        self.tools_box.pack_start(&crop_save, false, false, 2);

        self.tools_box
            .pack_start(&gtk::Separator::new(Orientation::Horizontal), false, false, 8);

        let paint_label = section_label("Paint");
        self.tools_box.pack_start(&paint_label, false, false, 4);
        let paint_btn = tool_button(
            if self.data.paint_mode.get() { "Stop painting" } else { "Paint on image" },
            "Draw freehand strokes; they are burned into the exported copy",
        );
        let st = self.clone();
        paint_btn.connect_clicked(move |_| {
            if st.data.pixbuf.borrow().is_none() {
                return;
            }
            if st.data.rotation.get().rem_euclid(4) != 0 || st.data.flip_h.get() || st.data.flip_v.get() {
                show_message(
                    &st.window,
                    "Paint unavailable",
                    "Reset rotation and flips before painting on the image.",
                    MessageType::Info,
                );
                return;
            }
            let enable = !st.data.paint_mode.get();
            st.data.paint_mode.set(enable);
            st.data.crop_mode.set(false);
            st.refresh_tools_panel();
            st.canvas.queue_draw();
        });
        self.tools_box.pack_start(&paint_btn, false, false, 2);

        let color_row = Box::new(Orientation::Horizontal, 6);
        let color_label = Label::new(Some("Colour"));
        color_label.set_xalign(0.0);
        color_row.pack_start(&color_label, false, false, 0);
        for (_, swatch_color) in color_palette() {
            let active = self.data.paint_color.get() == swatch_color;
            let button = color_swatch_button(swatch_color, active);
            let st = self.clone();
            button.connect_clicked(move |_| {
                st.data.paint_color.set(swatch_color);
                st.refresh_tools_panel();
            });
            color_row.pack_start(&button, false, false, 0);
        }
        self.tools_box.pack_start(&color_row, false, false, 2);

        let width_row = Box::new(Orientation::Horizontal, 6);
        let width_label = Label::new(Some("Width"));
        width_label.set_xalign(0.0);
        let width_scale = Scale::with_range(Orientation::Horizontal, 1.0, 24.0, 1.0);
        width_scale.set_hexpand(true);
        width_scale.set_draw_value(true);
        width_scale.style_context().add_class("viewer-slider");
        width_scale.set_value(f64::from(self.data.paint_width.get()));
        let st = self.clone();
        width_scale.connect_value_changed(move |scale| {
            st.data.paint_width.set(scale.value() as f32);
        });
        width_row.pack_start(&width_label, false, false, 0);
        width_row.pack_start(&width_scale, true, true, 0);
        self.tools_box.pack_start(&width_row, false, false, 2);

        let paint_buttons = Box::new(Orientation::Horizontal, 6);
        let undo_stroke = tool_button("Undo stroke", "Remove the last paint stroke");
        let st = self.clone();
        undo_stroke.connect_clicked(move |_| {
            st.data.paint_strokes.borrow_mut().pop();
            st.apply_image_edits();
        });
        let clear_paint = tool_button("Clear paint", "Remove all paint strokes");
        let st = self.clone();
        clear_paint.connect_clicked(move |_| {
            st.data.paint_strokes.borrow_mut().clear();
            st.data.paint_current.borrow_mut().clear();
            st.apply_image_edits();
        });
        paint_buttons.pack_start(&undo_stroke, false, false, 0);
        paint_buttons.pack_start(&clear_paint, false, false, 0);
        self.tools_box.pack_start(&paint_buttons, false, false, 2);

        if self.data.crop_mode.get() {
            let ratios_label = section_label("Crop ratio");
            self.tools_box.pack_start(&ratios_label, false, false, 4);
            let ratios = Box::new(Orientation::Horizontal, 4);
            for (label, ratio) in [
                ("Free", 0.0_f64),
                ("Original", -1.0),
                ("1:1", 1.0),
                ("4:3", 4.0 / 3.0),
                ("3:2", 1.5),
                ("16:9", 16.0 / 9.0),
                ("3:4", 0.75),
                ("9:16", 9.0 / 16.0),
            ] {
                let button = tool_button(label, "Set crop ratio");
                let st = self.clone();
                let pixbuf_dims = st
                    .data
                    .pixbuf
                    .borrow()
                    .as_ref()
                    .map(|pb| (f64::from(pb.width()), f64::from(pb.height())))
                    .unwrap_or((1.0, 1.0));
                button.connect_clicked(move |_| {
                    let target_ratio = if ratio < 0.0 {
                        pixbuf_dims.0 / pixbuf_dims.1.max(1.0)
                    } else if ratio == 0.0 {
                        0.0
                    } else {
                        ratio
                    };
                    if target_ratio > 0.0 {
                        let image_aspect = pixbuf_dims.0 / pixbuf_dims.1.max(1.0);
                        let (nw, nh) = if target_ratio >= image_aspect {
                            (0.82, (0.82 * image_aspect / target_ratio).min(0.9))
                        } else {
                            ((0.82 * target_ratio / image_aspect).min(0.9), 0.82)
                        };
                        st.data.crop_rect.set((
                            ((1.0 - nw) * 0.5) as f32,
                            ((1.0 - nh) * 0.5) as f32,
                            nw as f32,
                            nh as f32,
                        ));
                    }
                    st.canvas.queue_draw();
                });
                ratios.pack_start(&button, false, false, 0);
            }
            self.tools_box.pack_start(&ratios, false, false, 2);
        }
        let frames = self.data.gif_frames.borrow().len();
        if frames > 1 {
            self.tools_box
                .pack_start(&gtk::Separator::new(Orientation::Horizontal), false, false, 8);
            self.tools_box
                .pack_start(&section_label("Animation"), false, false, 4);
            let row = Box::new(Orientation::Horizontal, 4);
            let play = tool_button(
                if self.data.gif_playing.get() { "Pause" } else { "Play" },
                "Toggle animated GIF playback",
            );
            let st = self.clone();
            play.connect_clicked(move |_| st.toggle_gif_play());
            let prev = tool_button("Prev", "Previous frame");
            let st = self.clone();
            prev.connect_clicked(move |_| {
                st.data.gif_playing.set(false);
                if let Some(id) = st.data.gif_timer.borrow_mut().take() {
                    id.remove();
                }
                let count = st.data.gif_frames.borrow().len();
                if count > 1 {
                    let index = (st.data.gif_index.get() + count - 1) % count;
                    st.data.gif_index.set(index);
                    if let Some((frame, _)) = st.data.gif_frames.borrow().get(index).cloned() {
                        *st.data.rendered.borrow_mut() = Some(frame);
                    }
                    st.canvas.queue_draw();
                    st.refresh_tools_panel();
                }
            });
            let next = tool_button("Next", "Next frame");
            let st = self.clone();
            next.connect_clicked(move |_| {
                st.data.gif_playing.set(false);
                if let Some(id) = st.data.gif_timer.borrow_mut().take() {
                    id.remove();
                }
                st.gif_next_frame(false);
                st.refresh_tools_panel();
            });
            let count_label = Label::new(Some(&format!(
                "{} / {}",
                self.data.gif_index.get() + 1,
                frames
            )));
            row.pack_start(&play, false, false, 0);
            row.pack_start(&prev, false, false, 0);
            row.pack_start(&next, false, false, 0);
            row.pack_start(&count_label, false, false, 4);
            self.tools_box.pack_start(&row, false, false, 2);
        }
        self.tools_box
            .pack_start(&gtk::Separator::new(Orientation::Horizontal), false, false, 8);
        let export = tool_button("Export with size/quality…", "Resize, choose JPEG/WebP quality or export as PDF");
        let st = self.clone();
        export.connect_clicked(move |_| st.export_image_dialog());
        self.tools_box.pack_start(&export, false, false, 2);
        let save = tool_button("Save copy…", "Save edits, crop and view transforms to a new image");
        let st = self.clone();
        save.connect_clicked(move |_| st.save_image_copy());
        self.tools_box.pack_start(&save, false, false, 2);
        let reset_all = tool_button("Reset all edits", "Reset filters, paint and crop");
        let st = self.clone();
        reset_all.connect_clicked(move |_| st.reset_image_edits());
        self.tools_box.pack_start(&reset_all, false, false, 2);
    }

    fn build_video_tools(&self) {
        let body = &self.video_settings_body;
        body.pack_start(&player_section("VOLUME"), false, false, 2);
        let Some(player) = self.data.video_player.borrow().clone() else {
            let label = Label::new(Some("Open a video to adjust playback settings."));
            label.set_xalign(0.0);
            label.set_line_wrap(true);
            label.style_context().add_class("viewer-player-label");
            body.pack_start(&label, false, false, 6);
            return;
        };

        // Volume row: speaker glyph, slider and percentage.
        let volume_slider = Scale::with_range(Orientation::Horizontal, 0.0, 100.0, 1.0);
        volume_slider.set_value((player.volume.get() * 100.0).clamp(0.0, 100.0));
        volume_slider.set_draw_value(false);
        volume_slider.set_hexpand(true);
        volume_slider.style_context().add_class("viewer-slider");
        volume_slider.style_context().add_class("viewer-player-slider");
        let volume_value = Label::new(Some(&format!("{}%", (player.volume.get() * 100.0).round() as i32)));
        volume_value.set_xalign(1.0);
        volume_value.set_size_request(40, -1);
        volume_value.style_context().add_class("viewer-player-value");
        let st = self.clone();
        let value_label = volume_value.clone();
        volume_slider.connect_value_changed(move |scale| {
            let value = scale.value().round().clamp(0.0, 100.0);
            value_label.set_text(&format!("{value:.0}%"));
            if let Some(player) = st.data.video_player.borrow().clone() {
                player.volume.set(value / 100.0);
                if value > 0.0 && player.muted.get() {
                    player.muted.set(false);
                    st.video_mute_btn.set_label("Vol");
                    st.video_mute_btn.style_context().remove_class("active");
                }
            }
        });
        let volume_row = Box::new(Orientation::Horizontal, 8);
        volume_row.style_context().add_class("viewer-player-row");
        let speaker = Label::new(Some("♪"));
        speaker.style_context().add_class("viewer-player-icon");
        volume_row.pack_start(&speaker, false, false, 0);
        volume_row.pack_start(&volume_slider, true, true, 0);
        volume_row.pack_start(&volume_value, false, false, 0);
        body.pack_start(&volume_row, false, false, 2);
        let output_value = Label::new(Some("Built-in audio"));
        output_value.style_context().add_class("viewer-player-value");
        body.pack_start(&player_row("Output", &output_value), false, false, 0);

        body.pack_start(&player_section("PLAYBACK"), false, false, 4);
        let speed_row = Box::new(Orientation::Horizontal, 4);
        speed_row.style_context().add_class("viewer-segment-group");
        for (value, label) in [(0.5, "0.5×"), (1.0, "1×"), (1.5, "1.5×"), (2.0, "2×")] {
            let button = tool_button(label, &format!("Playback speed {value}x"));
            button.style_context().add_class("viewer-segment");
            if (player.speed() - value).abs() < 1e-3 {
                button.style_context().add_class("active");
            }
            let st = self.clone();
            button.connect_clicked(move |_| {
                if let Some(player) = st.data.video_player.borrow().clone() {
                    player.set_speed(value);
                    st.refresh_tools_panel();
                }
            });
            speed_row.pack_start(&button, true, true, 0);
        }
        body.pack_start(&player_row("Speed", &speed_row), false, false, 0);
        let quality = Label::new(Some(&format!(
            "{} · {} fps",
            player.resolution_text(),
            player.info.fps.round()
        )));
        quality.style_context().add_class("viewer-player-value");
        body.pack_start(&player_row("Quality", &quality), false, false, 0);
        let loop_switch = gtk::Switch::new();
        loop_switch.style_context().add_class("viewer-player-switch");
        loop_switch.set_active(player.loop_enabled().get());
        loop_switch.set_valign(Align::Center);
        let st = self.clone();
        loop_switch.connect_state_set(move |_, enabled| {
            if let Some(player) = st.data.video_player.borrow().clone() {
                player.loop_enabled().set(enabled);
                st.video_loop_btn.style_context().remove_class("active");
                if enabled {
                    st.video_loop_btn.style_context().add_class("active");
                }
            }
            glib::Propagation::Proceed
        });
        body.pack_start(&player_row("Loop video", &loop_switch), false, false, 0);

        body.pack_start(&player_section("AUDIO & CAPTIONS"), false, false, 4);
        let audio_tracks = self.data.video_audio_tracks.borrow().clone();
        let current_audio = audio_tracks
            .iter()
            .find(|track| track.ordinal == player.audio_track())
            .map(|track| track.label.clone())
            .unwrap_or_else(|| "No audio track".into());
        let audio_button = player_select_button(&current_audio);
        let st = self.clone();
        let options = audio_tracks.clone();
        audio_button.connect_clicked(move |button| {
            let menu = gtk::Menu::new();
            for track in options.iter() {
                let item = gtk::MenuItem::with_label(&track.label);
                let st = st.clone();
                let ordinal = track.ordinal;
                item.connect_activate(move |_| {
                    if let Some(player) = st.data.video_player.borrow().clone() {
                        player.set_audio_track(ordinal);
                        st.refresh_tools_panel();
                    }
                });
                menu.append(&item);
            }
            menu.show_all();
            menu.popup_at_widget(button, gdk::Gravity::SouthEast, gdk::Gravity::NorthEast, None);
        });
        audio_button.set_sensitive(!audio_tracks.is_empty());
        body.pack_start(&player_row("Audio track", &audio_button), false, false, 0);

        let subtitle_tracks = self.data.video_subtitle_tracks.borrow().clone();
        let sub_index = self.data.video_subtitle_index.get();
        let sub_label = if sub_index >= 0 {
            subtitle_tracks
                .get(sub_index as usize)
                .map(|track| track.label.clone())
                .unwrap_or_else(|| "Off".into())
        } else {
            "Off".into()
        };
        let sub_button = player_select_button(&sub_label);
        let st = self.clone();
        let options = subtitle_tracks.clone();
        sub_button.connect_clicked(move |button| {
            let menu = gtk::Menu::new();
            let off = gtk::MenuItem::with_label("Off");
            {
                let st = st.clone();
                off.connect_activate(move |_| {
                    if let Some(player) = st.data.video_player.borrow().clone() {
                        player.set_subtitles(Vec::new());
                        *st.data.video_subtitle_text.borrow_mut() = None;
                        st.data.video_subtitle_index.set(-1);
                        st.video_sub_btn.set_label("CC");
                        st.video_sub_btn.style_context().remove_class("active");
                        st.canvas.queue_draw();
                        st.refresh_tools_panel();
                    }
                });
            }
            menu.append(&off);
            for (index, track) in options.iter().enumerate() {
                let item = gtk::MenuItem::with_label(&track.label);
                let st = st.clone();
                let source = track.source.clone();
                item.connect_activate(move |_| {
                    if let Some(player) = st.data.video_player.borrow().clone() {
                        let cues = load_subtitle_cues(&player.path, &source);
                        player.set_subtitles(cues);
                        st.data.video_subtitle_index.set(index as isize);
                        st.video_sub_btn.set_label(&format!("CC {}", index + 1));
                        st.video_sub_btn.style_context().add_class("active");
                        st.canvas.queue_draw();
                        st.refresh_tools_panel();
                    }
                });
                menu.append(&item);
            }
            menu.show_all();
            menu.popup_at_widget(button, gdk::Gravity::SouthEast, gdk::Gravity::NorthEast, None);
        });
        sub_button.set_sensitive(!subtitle_tracks.is_empty());
        body.pack_start(&player_row("Subtitles", &sub_button), false, false, 0);
    }

    fn build_reading_tools(&self) {
        self.tools_box
            .pack_start(&section_label("Reading settings"), false, false, 4);
        let hint = Label::new(Some("Book view, text size and paper colour for reading."));
        hint.set_line_wrap(true);
        hint.set_xalign(0.0);
        hint.style_context().add_class("viewer-panel-hint");
        self.tools_box.pack_start(&hint, false, false, 4);

        self.tools_box
            .pack_start(&section_label("BOOK VIEW"), false, false, 2);
        let layout_row = Box::new(Orientation::Horizontal, 4);
        for (id, label) in [("book", "Book"), ("single", "Single"), ("scroll", "Scroll")] {
            let button = tool_button(label, "Reading layout");
            button.set_hexpand(true);
            if self.data.reading_layout.borrow().as_str() == id {
                button.style_context().add_class("active");
            }
            let st = self.clone();
            button.connect_clicked(move |_| {
                *st.data.reading_layout.borrow_mut() = id.to_string();
                st.data.reader_page.set(0);
                st.apply_reading_style();
                st.update_reading_view();
                st.refresh_tools_panel();
            });
            layout_row.pack_start(&button, true, true, 0);
        }
        self.tools_box.pack_start(&layout_row, false, false, 3);

        let size_row = Box::new(Orientation::Horizontal, 6);
        let size_label = Label::new(Some(&format!("Size: {}%", self.data.reading_book_scale.get())));
        size_label.set_xalign(0.0);
        size_label.set_hexpand(true);
        size_row.pack_start(&size_label, true, true, 0);
        self.tools_box.pack_start(&size_row, false, false, 1);
        let size_slider = Scale::with_range(Orientation::Horizontal, 50.0, 150.0, 5.0);
        size_slider.set_value(f64::from(self.data.reading_book_scale.get()));
        size_slider.set_draw_value(false);
        size_slider.set_hexpand(true);
        size_slider.style_context().add_class("viewer-slider");
        let st = self.clone();
        size_slider.connect_value_changed(move |scale| {
            let value = scale.value().round() as i32;
            st.data.reading_book_scale.set(value);
            st.apply_reading_style();
            st.queue_reader_reflow();
        });
        self.tools_box.pack_start(&size_slider, false, false, 2);

        let margins_row = Box::new(Orientation::Horizontal, 4);
        for (id, label) in [
            ("narrow", "Narrow margins"),
            ("regular", "Regular margins"),
            ("wide", "Wide margins"),
        ] {
            let button = margin_icon_button(id, label, self.data.reading_margins.borrow().as_str() == id);
            button.set_hexpand(true);
            let st = self.clone();
            button.connect_clicked(move |_| {
                *st.data.reading_margins.borrow_mut() = id.to_string();
                st.apply_reading_style();
                st.queue_reader_reflow();
                st.refresh_tools_panel();
            });
            margins_row.pack_start(&button, true, true, 0);
        }
        self.tools_box.pack_start(&margins_row, false, false, 4);

        self.tools_box
            .pack_start(&section_label("TEXT"), false, false, 2);
        let text_row = Box::new(Orientation::Horizontal, 6);
        let minus = tool_button("A−", "Smaller text");
        let size_value = Label::new(Some(&format!("{}%", self.data.reading_scale.get())));
        size_value.set_hexpand(true);
        let plus = tool_button("A+", "Larger text");
        let st = self.clone();
        let value_label = size_value.clone();
        minus.connect_clicked(move |_| {
            let next = (st.data.reading_scale.get() - 10).clamp(70, 200);
            st.data.reading_scale.set(next);
            value_label.set_text(&format!("{next}%"));
            st.apply_reading_style();
        });
        let st = self.clone();
        let value_label = size_value.clone();
        plus.connect_clicked(move |_| {
            let next = (st.data.reading_scale.get() + 10).clamp(70, 200);
            st.data.reading_scale.set(next);
            value_label.set_text(&format!("{next}%"));
            st.apply_reading_style();
        });
        text_row.pack_start(&minus, false, false, 0);
        text_row.pack_start(&size_value, true, true, 0);
        text_row.pack_start(&plus, false, false, 0);
        self.tools_box.pack_start(&text_row, false, false, 4);

        let paper_label = Label::new(Some("Paper"));
        paper_label.set_xalign(0.0);
        paper_label.style_context().add_class("viewer-panel-hint");
        self.tools_box.pack_start(&paper_label, false, false, 2);
        let buttons = Box::new(Orientation::Horizontal, 6);
        for (id, label) in [
            ("system", "System"),
            ("light", "Light"),
            ("sepia", "Sepia"),
            ("dark", "Dark"),
        ] {
            let button = tool_button(label, "Reading paper colour");
            if self.data.reading_paper.borrow().as_str() == id {
                button.style_context().add_class("active");
            }
            let st = self.clone();
            button.connect_clicked(move |_| {
                *st.data.reading_paper.borrow_mut() = id.to_string();
                st.apply_reading_style();
                st.refresh_tools_panel();
            });
            buttons.pack_start(&button, true, true, 0);
        }
        self.tools_box.pack_start(&buttons, false, false, 4);
    }

    fn build_pdf_tools(&self) {
        let header = Box::new(Orientation::Horizontal, 6);
        let title = Label::new(Some("PDF tools"));
        title.set_xalign(0.0);
        title.set_hexpand(true);
        title.style_context().add_class("viewer-section-title");
        let dirty = Label::new(Some(if self.data.dirty.get() {
            "Edited working copy"
        } else {
            "Original unchanged"
        }));
        dirty.style_context().add_class("viewer-panel-hint");
        header.pack_start(&title, true, true, 0);
        header.pack_start(&dirty, false, false, 0);
        self.tools_box.pack_start(&header, false, false, 4);

        let history = Box::new(Orientation::Horizontal, 6);
        let undo = tool_button("Undo", "Undo the last PDF edit");
        undo.set_sensitive(self.data.undo_available.get() || self.data.dirty.get());
        let st = self.clone();
        undo.connect_clicked(move |_| st.pdf_undo());
        let redo = tool_button("Redo", "Redo the last undone PDF edit");
        redo.set_sensitive(self.data.redo_available.get());
        let st = self.clone();
        redo.connect_clicked(move |_| st.pdf_redo());
        let save = tool_button("Save copy…", "Save the working copy as a new PDF; the original is never changed");
        let st = self.clone();
        save.connect_clicked(move |_| st.save_pdf_copy());
        history.pack_start(&undo, false, false, 0);
        history.pack_start(&redo, false, false, 0);
        history.pack_start(&save, false, false, 0);
        self.tools_box.pack_start(&history, false, false, 4);

        let hint = Label::new(Some(
            "Edits run through finn-doc-engine (PdfCraft/CraftLibs) on a working copy. Save copy writes a new file.",
        ));
        hint.set_line_wrap(true);
        hint.set_xalign(0.0);
        hint.style_context().add_class("viewer-panel-hint");
        self.tools_box.pack_start(&hint, false, false, 4);
        self.tools_box
            .pack_start(&gtk::Separator::new(Orientation::Horizontal), false, false, 8);

        self.tools_box
            .pack_start(&section_label("Annotation tool"), false, false, 4);
        let tool_grid = gtk::Grid::new();
        tool_grid.set_column_homogeneous(true);
        tool_grid.set_column_spacing(4);
        tool_grid.set_row_spacing(4);
        for (index, tool) in PdfTool::all().iter().enumerate() {
            let button = tool_button(tool.label(), "Choose this PDF tool");
            button.set_hexpand(true);
            if *tool == self.data.pdf_tool.get() {
                button.style_context().add_class("active");
            }
            let st = self.clone();
            let chosen = *tool;
            button.connect_clicked(move |_| {
                st.data.pdf_tool.set(chosen);
                st.data.drag_start.set(None);
                st.data.drag_current.set(None);
                st.update_nav_controls();
                st.refresh_tools_panel();
                st.canvas.queue_draw();
            });
            tool_grid.attach(&button, (index % 2) as i32, (index / 2) as i32, 1, 1);
        }
        self.tools_box.pack_start(&tool_grid, false, false, 2);

        let color_row = Box::new(Orientation::Horizontal, 6);
        let color_label = Label::new(Some("Colour"));
        color_label.set_xalign(0.0);
        color_row.pack_start(&color_label, false, false, 0);
        for (_, swatch_color) in color_palette() {
            let active = self.data.annotation_color.get() == swatch_color;
            let button = color_swatch_button(swatch_color, active);
            let st = self.clone();
            button.connect_clicked(move |_| {
                st.data.annotation_color.set(swatch_color);
                st.refresh_tools_panel();
            });
            color_row.pack_start(&button, false, false, 0);
        }
        self.tools_box.pack_start(&color_row, false, false, 2);

        let tip = Label::new(Some(match self.data.pdf_tool.get() {
            PdfTool::Select => "Drag across text boxes to select text; Ctrl+C copies it.",
            PdfTool::Note => "Click on the page to place a note.",
            PdfTool::Ink => "Drag to draw a freehand stroke.",
            PdfTool::Redact => "Drag rectangles on the page, then press Apply redaction.",
            PdfTool::Signature => "Drag the signature area on the page, then draw your signature.",
            _ => "Drag a rectangle on the page to place the annotation.",
        }));
        tip.set_line_wrap(true);
        tip.set_xalign(0.0);
        tip.style_context().add_class("viewer-panel-hint");
        self.tools_box.pack_start(&tip, false, false, 4);

        let apply_redact = tool_button(
            &format!("Apply redaction… ({} marks)", self.data.redact_marks.borrow().len()),
            "Apply marked redaction areas to a new PDF copy",
        );
        apply_redact.set_sensitive(!self.data.redact_marks.borrow().is_empty());
        let st = self.clone();
        apply_redact.connect_clicked(move |_| st.pdf_apply_redactions());
        self.tools_box.pack_start(&apply_redact, false, false, 2);

        self.tools_box
            .pack_start(&gtk::Separator::new(Orientation::Horizontal), false, false, 8);
        self.tools_box.pack_start(&section_label("Pages"), false, false, 4);
        let page_grid = gtk::Grid::new();
        page_grid.set_column_spacing(6);
        page_grid.set_row_spacing(6);
        let rotate_left = tool_button("↺ Rotate left", "Rotate the current page left");
        let rotate_right = tool_button("↻ Rotate right", "Rotate the current page right");
        let delete_page = tool_button("Delete page", "Delete the current page from the working copy");
        let move_up = tool_button("Move up", "Move the current page one position up");
        let move_down = tool_button("Move down", "Move the current page one position down");
        let insert_blank = tool_button("Insert blank", "Insert a blank page after the current page");
        let insert_file = tool_button("Insert pages…", "Insert pages from another PDF after the current page");
        let extract = tool_button("Extract pages…", "Extract selected pages to a new PDF");
        let swap = tool_button("Swap pages…", "Swap two pages in the working copy");
        page_grid.attach(&rotate_left, 0, 0, 1, 1);
        page_grid.attach(&rotate_right, 1, 0, 1, 1);
        page_grid.attach(&delete_page, 0, 1, 1, 1);
        page_grid.attach(&swap, 1, 1, 1, 1);
        page_grid.attach(&move_up, 0, 2, 1, 1);
        page_grid.attach(&move_down, 1, 2, 1, 1);
        page_grid.attach(&insert_blank, 0, 3, 1, 1);
        page_grid.attach(&insert_file, 1, 3, 1, 1);
        page_grid.attach(&extract, 0, 4, 2, 1);
        self.tools_box.pack_start(&page_grid, false, false, 2);
        let st = self.clone();
        rotate_left.connect_clicked(move |_| st.rotate(-1));
        let st = self.clone();
        rotate_right.connect_clicked(move |_| st.rotate(1));
        let st = self.clone();
        delete_page.connect_clicked(move |_| st.pdf_delete_page());
        let st = self.clone();
        move_up.connect_clicked(move |_| st.pdf_move_page(-1));
        let st = self.clone();
        move_down.connect_clicked(move |_| st.pdf_move_page(1));
        let st = self.clone();
        insert_blank.connect_clicked(move |_| st.pdf_insert_blank());
        let st = self.clone();
        insert_file.connect_clicked(move |_| st.pdf_insert_file());
        let st = self.clone();
        extract.connect_clicked(move |_| st.pdf_extract_pages());
        let st = self.clone();
        swap.connect_clicked(move |_| st.pdf_swap_pages());

        self.tools_box
            .pack_start(&gtk::Separator::new(Orientation::Horizontal), false, false, 8);
        self.tools_box
            .pack_start(&section_label("Document"), false, false, 4);
        let metadata = tool_button("Metadata…", "Edit title, author, subject and keywords");
        let watermark = tool_button("Watermark…", "Add a text watermark");
        let compress = tool_button("Compress copy…", "Create a reduced copy without changing the working copy");
        let protect = tool_button("Protected copy…", "Create a password-protected copy");
        let merge = tool_button("Merge PDFs…", "Merge PDFs into a new file based on this working copy");
        let forms = tool_button("Form fields…", "View and fill PDF form fields");
        let form_reset = tool_button("Reset form fields", "Reset filled PDF form fields");
        let page_numbers = tool_button("Page numbers…", "Add page numbers to the working copy");
        let crop_page = tool_button("Crop page…", "Set the crop box of the current page");
        let delete_annot = tool_button("Copy selected text", "Copy the selected text boxes to the clipboard");
        for button in [
            &metadata,
            &watermark,
            &compress,
            &protect,
            &merge,
            &forms,
            &form_reset,
            &page_numbers,
            &crop_page,
            &delete_annot,
        ] {
            self.tools_box.pack_start(button, false, false, 2);
        }
        let st = self.clone();
        metadata.connect_clicked(move |_| st.pdf_metadata_dialog());
        let st = self.clone();
        watermark.connect_clicked(move |_| st.pdf_watermark_dialog());
        let st = self.clone();
        compress.connect_clicked(move |_| st.pdf_compress_copy());
        let st = self.clone();
        protect.connect_clicked(move |_| st.pdf_protected_copy());
        let st = self.clone();
        merge.connect_clicked(move |_| st.pdf_merge_dialog());
        let st = self.clone();
        forms.connect_clicked(move |_| st.pdf_forms_dialog());
        let st = self.clone();
        form_reset.connect_clicked(move |_| {
            st.pdf_direct_tool("form.reset", json!({}));
        });
        let st = self.clone();
        page_numbers.connect_clicked(move |_| st.pdf_page_numbers_dialog());
        let st = self.clone();
        crop_page.connect_clicked(move |_| st.pdf_crop_page_dialog());
        let st = self.clone();
        delete_annot.connect_clicked(move |_| st.copy_selection());

        let annotations = self.data.annotations.borrow().clone();
        if !annotations.is_empty() {
            self.tools_box
                .pack_start(&gtk::Separator::new(Orientation::Horizontal), false, false, 8);
            self.tools_box
                .pack_start(&section_label("Annotations"), false, false, 4);
            for (index, comment) in annotations.iter().take(80).enumerate() {
                let row = Box::new(Orientation::Horizontal, 6);
                let page = comment["page"].as_u64().unwrap_or(1);
                let kind = comment["type"].as_str().unwrap_or("annotation");
                let contents = comment["contents"].as_str().unwrap_or("");
                let text = if contents.is_empty() {
                    format!("Page {page}: {kind}")
                } else {
                    format!("Page {page}: {kind} · {contents}")
                };
                let label = Label::new(Some(&text));
                label.set_xalign(0.0);
                label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                label.set_max_width_chars(30);
                label.set_tooltip_text(Some(&text));
                label.set_hexpand(true);
                let remove = tool_button("×", "Delete this annotation");
                let st = self.clone();
                let comment_clone = comment.clone();
                remove.connect_clicked(move |_| st.pdf_delete_annotation(&comment_clone));
                row.pack_start(&label, true, true, 0);
                row.pack_start(&remove, false, false, 0);
                self.tools_box.pack_start(&row, false, false, 2);
                let _ = index;
            }
        }
    }

    fn pdf_direct_tool(&self, name: &str, args: Value) -> bool {
        if !self.settings_action_enabled() {
            return false;
        }
        match self.engine.borrow_mut().tool(name, args) {
            Ok(_) => {
                self.after_engine_mutation();
                true
            }
            Err(error) => {
                show_message(&self.window, "PDF edit failed", &error, MessageType::Error);
                false
            }
        }
    }

    fn pdf_undo(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        match self.engine.borrow_mut().undo() {
            Ok(result) => {
                self.data.dirty.set(as_bool_dirty(&result) || self.data.dirty.get());
                self.data.undo_available.set(undo_label(&result).is_some());
                self.data.redo_available.set(redo_label(&result).is_some());
                self.after_engine_mutation();
            }
            Err(error) => show_message(&self.window, "Undo failed", &error, MessageType::Info),
        }
    }

    fn pdf_redo(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        match self.engine.borrow_mut().redo() {
            Ok(result) => {
                self.data.dirty.set(as_bool_dirty(&result) || self.data.dirty.get());
                self.data.undo_available.set(undo_label(&result).is_some());
                self.data.redo_available.set(redo_label(&result).is_some());
                self.after_engine_mutation();
            }
            Err(error) => show_message(&self.window, "Redo failed", &error, MessageType::Info),
        }
    }

    fn save_pdf_copy(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let original = self.data.path.borrow().clone();
        let suggestion = file_stem_suggestion(&original, "-edited", "pdf");
        let Some(target) = choose_save_file(
            &self.window,
            "Save PDF copy",
            &suggestion,
            &["pdf"],
        ) else {
            return;
        };
        if let Some(ref orig) = original {
            if same_file(orig, &target) {
                show_message(
                    &self.window,
                    "Original file protected",
                    "The opened PDF is never overwritten. Choose a different file name.",
                    MessageType::Info,
                );
                return;
            }
        }
        let target_text = target.to_string_lossy().to_string();
        let target_is_copy = {
            let engine = self.engine.borrow();
            !engine.open_path.is_empty() && Path::new(&engine.open_path) == target
        };
        match self.engine.borrow_mut().save(&target_text, target_is_copy) {
            Ok(_) => {
                self.data.dirty.set(false);
                self.data.undo_available.set(false);
                self.data.redo_available.set(false);
                let _ = self.engine.borrow_mut().info();
                self.after_engine_mutation_keep_dirty();
                show_message(
                    &self.window,
                    "PDF copy saved",
                    &format!("Saved a new copy to {}", target.display()),
                    MessageType::Info,
                );
            }
            Err(error) => show_message(&self.window, "Save failed", &error, MessageType::Error),
        }
    }

    fn after_engine_mutation_keep_dirty(&self) {
        self.data.page_texts.borrow_mut().clear();
        self.data.selected_boxes.borrow_mut().clear();
        if !self.data.read_only.get() {
            let mut engine = self.engine.borrow_mut();
            if let Ok(result) = engine.tool("annot.list", json!({})) {
                *self.data.annotations.borrow_mut() = result["comments"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
            }
            if let Ok(result) = engine.tool("form.fields", json!({})) {
                *self.data.form_fields.borrow_mut() = result["fields"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
            }
        }
        self.refresh_sidebar();
        self.refresh_tools_panel();
        self.update_info_card();
        self.render_engine_pages();
    }

    fn pdf_delete_page(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let count = self.data.pages.borrow().len();
        if count <= 1 {
            show_message(&self.window, "Cannot delete", "A PDF must keep at least one page.", MessageType::Info);
            return;
        }
        let page = self.data.current_page.get();
        self.pdf_direct_tool("page.delete", json!({"pages": [page + 1]}));
    }

    fn pdf_move_page(&self, delta: isize) {
        if !self.settings_action_enabled() {
            return;
        }
        let count = self.data.pages.borrow().len();
        let current = self.data.current_page.get() as isize;
        let target = current + delta;
        if target < 0 || target >= count as isize {
            return;
        }
        if self.pdf_direct_tool(
            "page.move",
            json!({"pages": [current + 1], "to": target + 1}),
        ) {
            self.data.current_page.set(target as usize);
            self.render_engine_pages();
        }
    }

    fn pdf_insert_blank(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let page = self.data.current_page.get();
        self.pdf_direct_tool("page.insert_blank", json!({"at": page + 1}));
    }

    fn pdf_insert_file(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let paths = choose_open_files(&self.window, "Insert PDF pages", "PDF documents", &["pdf"], false);
        let Some(source) = paths.first() else {
            return;
        };
        let at = self.data.current_page.get() + 1;
        if self.pdf_direct_tool(
            "page.insert_file",
            json!({"path": source.to_string_lossy(), "at": at}),
        ) {}
    }

    fn pdf_extract_pages(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let count = self.data.pages.borrow().len();
        let Some(input) = ask_text(
            &self.window,
            "Extract pages",
            &format!("Pages from 1 to {count} (example: 1-2,4):"),
            &(self.data.current_page.get() + 1).to_string(),
        ) else {
            return;
        };
        let Some(pages) = parse_page_list(&input, count) else {
            show_message(&self.window, "Extract pages", "Enter pages in ascending order, for example 1-2,4.", MessageType::Info);
            return;
        };
        let suggestion = file_stem_suggestion(&self.data.path.borrow(), "-extract", "pdf");
        let Some(target) = choose_save_file(&self.window, "Save extracted pages", &suggestion, &["pdf"]) else {
            return;
        };
        if let Some(ref orig) = *self.data.path.borrow() {
            if same_file(orig, &target) {
                show_message(&self.window, "Extract pages", "The opened PDF is never modified. Choose a different file.", MessageType::Info);
                return;
            }
        }
        let wire: Vec<u32> = pages.iter().map(|page| (*page + 1) as u32).collect();
        match self.engine.borrow_mut().tool(
            "page.extract",
            json!({"pages": wire, "out": target.to_string_lossy()}),
        ) {
            Ok(_) => show_message(
                &self.window,
                "Pages extracted",
                &format!("Saved {} page(s) to {}", pages.len(), target.display()),
                MessageType::Info,
            ),
            Err(error) => show_message(&self.window, "Extract failed", &error, MessageType::Error),
        }
    }

    fn pdf_swap_pages(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let count = self.data.pages.borrow().len();
        let first = self.data.current_page.get() + 1;
        let Some(values) = ask_fields(
            &self.window,
            "Swap pages",
            &[
                ("First page", &first.to_string()),
                ("Second page", &(first + 1).min(count).to_string()),
            ],
        ) else {
            return;
        };
        let Ok(mut a) = values[0].trim().parse::<usize>() else {
            return;
        };
        let Ok(mut b) = values[1].trim().parse::<usize>() else {
            return;
        };
        if a == 0 || b == 0 || a > count || b > count || a == b {
            show_message(&self.window, "Swap pages", "Enter two different valid page numbers.", MessageType::Info);
            return;
        }
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        let first_result = self.engine.borrow_mut().tool(
            "page.move",
            json!({"pages": [b], "to": a}),
        );
        if let Err(error) = first_result {
            show_message(&self.window, "Swap failed", &error, MessageType::Error);
            return;
        }
        if let Err(error) = self.engine.borrow_mut().tool(
            "page.move",
            json!({"pages": [a + 1], "to": b}),
        ) {
            show_message(&self.window, "Swap failed", &error, MessageType::Error);
            return;
        }
        self.after_engine_mutation();
    }

    fn pdf_metadata_dialog(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let doc = self.engine.borrow().doc.clone();
        let fields = [
            ("Title", doc["title"].as_str().unwrap_or("")),
            ("Author", doc["author"].as_str().unwrap_or("")),
            ("Subject", doc["subject"].as_str().unwrap_or("")),
            ("Keywords", doc["keywords"].as_str().unwrap_or("")),
            ("Creator", doc["creator"].as_str().unwrap_or("")),
            ("Producer", doc["producer"].as_str().unwrap_or("")),
        ];
        let Some(values) = ask_fields(&self.window, "Document metadata", &fields) else {
            return;
        };
        let keys = ["Title", "Author", "Subject", "Keywords", "Creator", "Producer"];
        let mut changed = false;
        for ((_, initial), (key, value)) in fields.iter().zip(keys.iter().zip(values.iter())) {
            if initial != value {
                if let Err(error) = self.engine.borrow_mut().tool(
                    "doc.set_info",
                    json!({"key": key, "value": value}),
                ) {
                    show_message(&self.window, "Metadata failed", &error, MessageType::Error);
                    return;
                }
                changed = true;
            }
        }
        if changed {
            self.after_engine_mutation();
        }
    }

    fn pdf_watermark_dialog(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let Some(text) = ask_text(&self.window, "Watermark", "Watermark text:", "") else {
            return;
        };
        if text.trim().is_empty() {
            show_message(&self.window, "Watermark", "Watermark text is empty.", MessageType::Info);
            return;
        }
        self.pdf_direct_tool("doc.watermark", json!({"text": text.trim()}));
    }

    fn pdf_compress_copy(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let suggestion = file_stem_suggestion(&self.data.path.borrow(), "-compressed", "pdf");
        let Some(target) = choose_save_file(&self.window, "Save compressed copy", &suggestion, &["pdf"]) else {
            return;
        };
        if let Some(ref orig) = *self.data.path.borrow() {
            if same_file(orig, &target) {
                show_message(&self.window, "Compress copy", "The opened PDF is never modified. Choose a different file.", MessageType::Info);
                return;
            }
        }
        let target_text = target.to_string_lossy().to_string();
        let result = self.engine.borrow_mut().tool("doc.reduce", json!({"path": target_text}));
        match result {
            Ok(value) if value["written"].as_bool().unwrap_or(false) && target.is_file() => {
                show_message(
                    &self.window,
                    "Compressed copy saved",
                    &format!("Saved the compressed copy to {}", target.display()),
                    MessageType::Info,
                );
            }
            _ => {
                let count = self.data.pages.borrow().len();
                let all: Vec<u32> = (1..=count as u32).collect();
                match self.engine.borrow_mut().tool(
                    "page.extract",
                    json!({"pages": all, "out": target_text}),
                ) {
                    Ok(_) => show_message(
                        &self.window,
                        "Copy saved",
                        &format!("Saved the working copy to {}", target.display()),
                        MessageType::Info,
                    ),
                    Err(error) => show_message(&self.window, "Compress failed", &error, MessageType::Error),
                }
            }
        }
    }

    fn export_working_copy_to(&self, target: &Path) -> Result<(), String> {
        let count = self.data.pages.borrow().len();
        let all: Vec<u32> = (1..=count as u32).collect();
        self.engine.borrow_mut().tool(
            "page.extract",
            json!({"pages": all, "out": target.to_string_lossy()}),
        )?;
        Ok(())
    }

    fn pdf_protected_copy(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let Some(values) = ask_fields(
            &self.window,
            "Protected copy",
            &[("User password (to open)", ""), ("Owner password (permissions)", "")],
        ) else {
            return;
        };
        if values[0].is_empty() || values[1].is_empty() {
            show_message(&self.window, "Protected copy", "Enter both a user and an owner password.", MessageType::Info);
            return;
        }
        let suggestion = file_stem_suggestion(&self.data.path.borrow(), "-protected", "pdf");
        let Some(target) = choose_save_file(&self.window, "Save protected copy", &suggestion, &["pdf"]) else {
            return;
        };
        if let Some(ref orig) = *self.data.path.borrow() {
            if same_file(orig, &target) {
                show_message(&self.window, "Protected copy", "The opened PDF is never modified. Choose a different file.", MessageType::Info);
                return;
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "finn-rust-protect-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0)
        ));
        if let Err(error) = fs::create_dir_all(&temp_dir) {
            show_message(&self.window, "Protected copy", &format!("A temporary workspace could not be created: {error}"), MessageType::Error);
            return;
        }
        let base = temp_dir.join("protect-base.pdf");
        if let Err(error) = self.export_working_copy_to(&base) {
            let _ = fs::remove_dir_all(&temp_dir);
            show_message(&self.window, "Protected copy", &error, MessageType::Error);
            return;
        }
        let result = (|| -> Result<(), String> {
            let mut helper = EngineClient::new();
            let opened = helper.open(&base.to_string_lossy(), "pdf", None);
            if !opened.ok {
                return Err(opened.error);
            }
            helper.tool(
                "doc.protect",
                json!({"open_password": values[0], "permissions_password": values[1]}),
            )?;
            helper.save(&target.to_string_lossy(), false)?;
            helper.close_document();
            Ok(())
        })();
        let _ = fs::remove_dir_all(&temp_dir);
        match result {
            Ok(()) => show_message(
                &self.window,
                "Protected copy saved",
                &format!("Saved the protected copy to {}", target.display()),
                MessageType::Info,
            ),
            Err(error) => show_message(&self.window, "Protected copy failed", &error, MessageType::Error),
        }
    }

    fn pdf_merge_dialog(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let sources = choose_open_files(&self.window, "Merge PDFs", "PDF documents", &["pdf"], true);
        if sources.is_empty() {
            return;
        }
        let suggestion = file_stem_suggestion(&self.data.path.borrow(), "-merged", "pdf");
        let Some(target) = choose_save_file(&self.window, "Save merged PDF", &suggestion, &["pdf"]) else {
            return;
        };
        if let Some(ref orig) = *self.data.path.borrow() {
            if same_file(orig, &target) {
                show_message(&self.window, "Merge PDFs", "The opened PDF is never modified. Choose a different file.", MessageType::Info);
                return;
            }
        }
        let temp_dir = std::env::temp_dir().join(format!(
            "finn-rust-merge-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|value| value.as_nanos())
                .unwrap_or(0)
        ));
        if let Err(error) = fs::create_dir_all(&temp_dir) {
            show_message(&self.window, "Merge PDFs", &format!("A temporary workspace could not be created: {error}"), MessageType::Error);
            return;
        }
        let base = temp_dir.join("merge-base.pdf");
        let mut count = 0usize;
        let result = (|| -> Result<(), String> {
            self.export_working_copy_to(&base)?;
            let mut helper = EngineClient::new();
            let opened = helper.open(&base.to_string_lossy(), "pdf", None);
            if !opened.ok {
                return Err(opened.error);
            }
            count = opened.pages.len();
            for source in &sources {
                if same_file(source, &target) {
                    return Err("The merged PDF would overwrite one of its inputs.".into());
                }
                let value = helper.tool(
                    "page.insert_file",
                    json!({"path": source.to_string_lossy(), "at": count + 1}),
                )?;
                count = value["pages"].as_u64().unwrap_or(count as u64 + 1) as usize;
            }
            helper.save(&target.to_string_lossy(), false)?;
            helper.close_document();
            Ok(())
        })();
        let _ = fs::remove_dir_all(&temp_dir);
        match result {
            Ok(()) => show_message(
                &self.window,
                "Merged PDF saved",
                &format!("Merged {} page(s) into {}", count, target.display()),
                MessageType::Info,
            ),
            Err(error) => show_message(&self.window, "Merge failed", &error, MessageType::Error),
        }
    }

    fn pdf_apply_redactions(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let marks = self.data.redact_marks.borrow().clone();
        if marks.is_empty() {
            show_message(&self.window, "Redaction", "Mark at least one area to redact first.", MessageType::Info);
            return;
        }
        let suggestion = file_stem_suggestion(&self.data.path.borrow(), "-redacted", "pdf");
        let Some(target) = choose_save_file(&self.window, "Save redacted copy", &suggestion, &["pdf"]) else {
            return;
        };
        if let Some(ref orig) = *self.data.path.borrow() {
            if same_file(orig, &target) {
                show_message(&self.window, "Redaction", "The opened PDF is never modified. Choose a different file.", MessageType::Info);
                return;
            }
        }
        let result = (|| -> Result<(), String> {
            for (page, (x, y, w, h)) in &marks {
                self.engine.borrow_mut().tool(
                    "redact.mark",
                    json!({"page": page + 1, "rect": [x, y, x + w, y + h]}),
                )?;
            }
            self.engine.borrow_mut().tool("redact.apply", json!({}))?;
            let _ = self.engine.borrow_mut().info();
            self.engine.borrow_mut().save(&target.to_string_lossy(), false)?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                self.data.redact_marks.borrow_mut().clear();
                self.data.dirty.set(true);
                self.after_engine_mutation();
                show_message(
                    &self.window,
                    "Redacted copy saved",
                    &format!("Saved the redacted copy to {}", target.display()),
                    MessageType::Info,
                );
            }
            Err(error) => show_message(&self.window, "Redaction failed", &error, MessageType::Error),
        }
    }

    fn pdf_forms_dialog(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let fields = self.data.form_fields.borrow().clone();
        if fields.is_empty() {
            show_message(&self.window, "Form fields", "This PDF has no detected form fields.", MessageType::Info);
            return;
        }
        let dialog = Dialog::new();
        dialog.set_title("Form fields");
        dialog.set_transient_for(Some(&self.window));
        dialog.set_modal(true);
        dialog.add_button("Cancel", ResponseType::Cancel);
        dialog.add_button("Apply", ResponseType::Accept);
        dialog.set_default_response(ResponseType::Accept);
        let area = dialog.content_area();
        area.set_spacing(6);
        area.set_border_width(14);
        enum FieldWidget {
            Entry(Entry),
            Check(gtk::CheckButton),
            Choice(ComboBoxText, Vec<String>),
        }
        let mut widgets: Vec<(String, FieldWidget)> = Vec::new();
        for field in fields.iter().take(60) {
            let name = field["name"].as_str().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let label_text = field["label"].as_str().filter(|s| !s.is_empty()).unwrap_or(&name);
            let label = Label::new(Some(label_text));
            label.set_xalign(0.0);
            area.pack_start(&label, false, false, 0);
            let kind = field["type"].as_str().unwrap_or("text");
            let value = field["value"].as_str().unwrap_or("");
            if kind == "checkbox" {
                let check = gtk::CheckButton::with_label(if value == "true" || field["checked"].as_bool().unwrap_or(false) { "Checked" } else { "Unchecked" });
                check.set_active(value == "true" || field["checked"].as_bool().unwrap_or(false));
                area.pack_start(&check, false, false, 0);
                widgets.push((name, FieldWidget::Check(check)));
            } else if kind == "choice" || kind == "combo" || kind == "list" {
                let combo = ComboBoxText::new();
                let mut choices = Vec::new();
                if let Some(options) = field["options"].as_array() {
                    for option in options {
                        let text = if let Some(object) = option.as_object() {
                            object
                                .get("value")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty())
                                .or_else(|| object.get("label").and_then(|v| v.as_str()))
                                .unwrap_or("")
                        } else {
                            option.as_str().unwrap_or("")
                        };
                        combo.append_text(text);
                        choices.push(text.to_string());
                    }
                }
                if choices.is_empty() {
                    choices.push(value.to_string());
                    combo.append_text(value);
                }
                if let Some(index) = choices.iter().position(|choice| choice == value) {
                    combo.set_active(Some(index as u32));
                } else if choices.len() == 1 {
                    combo.set_active(Some(0));
                }
                area.pack_start(&combo, false, false, 0);
                widgets.push((name, FieldWidget::Choice(combo, choices)));
            } else {
                let entry = Entry::new();
                entry.set_text(value);
                area.pack_start(&entry, false, false, 0);
                widgets.push((name, FieldWidget::Entry(entry)));
            }
        }
        area.show_all();
        let accepted = dialog.run() == ResponseType::Accept;
        let mut values = serde_json::Map::new();
        for (name, widget) in widgets {
            let value = match widget {
                FieldWidget::Entry(entry) => Value::String(entry.text().to_string()),
                FieldWidget::Check(check) => Value::Bool(check.is_active()),
                FieldWidget::Choice(combo, choices) => Value::String(
                    combo
                        .active()
                        .and_then(|index| choices.get(index as usize).cloned())
                        .unwrap_or_default(),
                ),
            };
            values.insert(name, value);
        }
        dialog.close();
        if accepted {
            self.pdf_direct_tool("form.fill", json!({"values": Value::Object(values)}));
        }
    }

    fn pdf_page_numbers_dialog(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let Some(values) = ask_fields(
            &self.window,
            "Page numbers",
            &[
                ("Format ({page}, {total}, {pages})", "{page} / {total}"),
                ("Position (top|bottom)-(left|center|right)", "bottom-center"),
                ("Start number", "1"),
            ],
        ) else {
            return;
        };
        let format = values[0].trim();
        let position = values[1].trim().to_lowercase();
        let start: u32 = values[2].trim().parse().unwrap_or(1).max(1);
        if format.is_empty() || !(position.starts_with("top") || position.starts_with("bottom")) {
            show_message(&self.window, "Page numbers", "Enter a format and a position starting with top or bottom.", MessageType::Info);
            return;
        }
        let count = self.data.pages.borrow().len();
        let selected: Vec<u32> = (1..=count as u32).collect();
        let mut text = format.to_string();
        text = text.replace("{page}", "<<1>>");
        text = text.replace("{total}", "<<n>>");
        text = text.replace("{pages}", &selected.len().to_string());
        let side = if position.starts_with("top") { "header_" } else { "footer_" };
        let edge = if position.ends_with("left") {
            "left"
        } else if position.ends_with("right") {
            "right"
        } else {
            "center"
        };
        let mut args = serde_json::Map::new();
        args.insert("pages".into(), json!(selected));
        args.insert(format!("{side}{edge}"), Value::String(text));
        args.insert("font".into(), Value::String("Helvetica".into()));
        args.insert("font_size".into(), json!(10));
        args.insert("start_number".into(), json!(start));
        self.pdf_direct_tool("doc.header_footer", Value::Object(args));
    }

    fn pdf_crop_page_dialog(&self) {
        if !self.settings_action_enabled() {
            return;
        }
        let page = self.data.current_page.get();
        let size = self
            .data
            .pages
            .borrow()
            .get(page)
            .map(|value| format!("{}, {}, {}, {}", 36.0, 36.0, value.width - 36.0, value.height - 36.0))
            .unwrap_or_else(|| "36, 36, 576, 756".into());
        let Some(values) = ask_fields(
            &self.window,
            "Crop page",
            &[("Crop box as x0, y0, x1, y1 (points)", &size)],
        ) else {
            return;
        };
        let numbers: Vec<f64> = values[0]
            .split(',')
            .filter_map(|part| part.trim().parse::<f64>().ok())
            .collect();
        if numbers.len() != 4 || numbers[2] <= numbers[0] || numbers[3] <= numbers[1] {
            show_message(&self.window, "Crop page", "Enter four comma-separated points: x0, y0, x1, y1.", MessageType::Info);
            return;
        }
        self.pdf_direct_tool(
            "page.set_box",
            json!({"pages": [page + 1], "box": "crop", "rect": numbers}),
        );
    }

    fn pdf_delete_annotation(&self, comment: &Value) {
        if !self.settings_action_enabled() {
            return;
        }
        let id = comment["id"].as_str().unwrap_or("");
        let args = if !id.is_empty() {
            json!({"id": id})
        } else {
            json!({
                "page": comment["page"].as_u64().unwrap_or(1),
                "index": comment["index"].as_u64().unwrap_or(0)
            })
        };
        self.pdf_direct_tool("annot.delete", args);
    }
}

fn set_rgba(cr: &gtk::cairo::Context, color: (u8, u8, u8, u8), alpha: f64) {
    cr.set_source_rgba(
        f64::from(color.0) / 255.0,
        f64::from(color.1) / 255.0,
        f64::from(color.2) / 255.0,
        f64::from(color.3) / 255.0 * alpha,
    );
}

fn draw_page_overlay(
    cr: &gtk::cairo::Context,
    data: &ViewerData,
    layout: PageLayout,
    is_current: bool,
) {
    if is_current {
        let selected = data.selected_boxes.borrow();
        if data.selection_page.get() == layout.page {
            for item in selected.iter() {
                cr.rectangle(
                    layout.x + item.x * layout.scale,
                    layout.y + item.y * layout.scale,
                    item.w * layout.scale,
                    item.h * layout.scale,
                );
                set_rgba(cr, (0, 102, 219, 255), 0.22);
                let _ = cr.fill_preserve();
                set_rgba(cr, (0, 102, 219, 255), 0.75);
                cr.set_line_width(1.0);
                let _ = cr.stroke();
            }
        }
    }
    if let Some(hit) = data.search_highlight.borrow().as_ref() {
        if hit.page == layout.page {
            if let Some((x, y, w, h)) = hit.rect {
                cr.rectangle(
                    layout.x + x * layout.scale,
                    layout.y + y * layout.scale,
                    w * layout.scale,
                    h * layout.scale,
                );
                set_rgba(cr, (255, 209, 0, 255), 0.45);
                let _ = cr.fill_preserve();
                set_rgba(cr, (184, 134, 11, 255), 0.9);
                cr.set_line_width(1.5);
                let _ = cr.stroke();
            }
        }
    }
    let marks = data.redact_marks.borrow();
    for (page, (x, y, w, h)) in marks.iter() {
        if *page == layout.page {
            cr.rectangle(
                layout.x + x * layout.scale,
                layout.y + y * layout.scale,
                w * layout.scale,
                h * layout.scale,
            );
            set_rgba(cr, (20, 20, 24, 255), 0.72);
            let _ = cr.fill_preserve();
            set_rgba(cr, (220, 60, 60, 255), 0.95);
            cr.set_line_width(1.5);
            let _ = cr.stroke();
        }
    }
    if let (Some((page, x0, y0)), Some((page2, x1, y1))) =
        (data.drag_start.get(), data.drag_current.get())
    {
        if page == layout.page && page2 == layout.page {
            let rx = x0.min(x1);
            let ry = y0.min(y1);
            let rw = (x1 - x0).abs();
            let rh = (y1 - y0).abs();
            let tool = data.pdf_tool.get();
            let accent = if tool == PdfTool::Redact {
                (220, 60, 60, 255)
            } else {
                data.annotation_color.get()
            };
            cr.rectangle(
                layout.x + rx * layout.scale,
                layout.y + ry * layout.scale,
                rw * layout.scale,
                rh * layout.scale,
            );
            set_rgba(cr, accent, 0.18);
            let _ = cr.fill_preserve();
            set_rgba(cr, accent, 0.95);
            cr.set_line_width(1.5);
            let _ = cr.stroke();
        }
    }
    let ink = data.ink_points.borrow();
    if !ink.is_empty() {
        if let Some((page, _, _)) = data.drag_start.get() {
            if page == layout.page {
                cr.new_path();
                for (index, (x, y)) in ink.iter().enumerate() {
                    let sx = layout.x + x * layout.scale;
                    let sy = layout.y + y * layout.scale;
                    if index == 0 {
                        cr.move_to(sx, sy);
                    } else {
                        cr.line_to(sx, sy);
                    }
                }
                set_rgba(cr, data.annotation_color.get(), 0.95);
                cr.set_line_width(2.0);
                cr.set_line_cap(gtk::cairo::LineCap::Round);
                cr.set_line_join(gtk::cairo::LineJoin::Round);
                let _ = cr.stroke();
            }
        }
    }
}

fn draw_soft_shadow(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, radius: f64, dark: bool) {
    let layers = 5;
    let base = if dark { 0.10 } else { 0.055 };
    for index in (0..layers).rev() {
        let spread = index as f64 * 2.0;
        let alpha = base * (1.0 - index as f64 / layers as f64);
        set_rgba(cr, (0, 0, 0, 255), alpha);
        rounded_rect_path(cr, x - spread, y + 2.0 - spread * 0.4, w + spread * 2.0, h + spread * 1.2, radius + spread);
        let _ = cr.fill();
    }
}

fn draw_video_subtitle(cr: &gtk::cairo::Context, x: f64, y: f64, dw: f64, dh: f64, text: &str) {
    cr.save().ok();
    cr.select_font_face("Sans", gtk::cairo::FontSlant::Normal, gtk::cairo::FontWeight::Bold);
    cr.set_font_size(20.0);
    let max_width = (dw * 0.82).max(120.0);
    let mut lines: Vec<String> = Vec::new();
    for paragraph in text.split('\n') {
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            let width = cr
                .text_extents(&candidate)
                .map(|extents| extents.width())
                .unwrap_or(0.0);
            if width > max_width && !current.is_empty() {
                lines.push(std::mem::take(&mut current));
                current = word.to_string();
            } else {
                current = candidate;
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    if lines.is_empty() {
        cr.restore().ok();
        return;
    }
    let line_height = 27.0;
    let padding_x = 14.0;
    let padding_y = 8.0;
    let mut box_width = 0.0_f64;
    for line in &lines {
        if let Ok(extents) = cr.text_extents(line) {
            box_width = box_width.max(extents.width());
        }
    }
    let box_height = lines.len() as f64 * line_height + padding_y * 2.0 - 5.0;
    let box_x = x + (dw - box_width - padding_x * 2.0) * 0.5;
    let box_y = y + dh - box_height - 22.0;
    cr.set_source_rgba(8.0 / 255.0, 10.0 / 255.0, 14.0 / 255.0, 0.78);
    rounded_rect_path(cr, box_x, box_y, box_width + padding_x * 2.0, box_height, 8.0);
    let _ = cr.fill();
    cr.set_source_rgb(1.0, 1.0, 1.0);
    for (index, line) in lines.iter().enumerate() {
        if let Ok(extents) = cr.text_extents(line) {
            let line_x = x + (dw - extents.width()) * 0.5 - extents.x_bearing();
            let line_y = box_y + padding_y + 20.0 + index as f64 * line_height;
            let _ = cr.move_to(line_x, line_y);
            let _ = cr.show_text(line);
        }
    }
    cr.restore().ok();
}

fn draw_presentation(cr: &gtk::cairo::Context, w: f64, h: f64, data: &ViewerData) {
    cr.set_source_rgb(0.0, 0.0, 0.0);
    let _ = cr.paint();
    let page = data.current_page.get();
    let current = data
        .page_images
        .borrow()
        .iter()
        .find(|(index, _)| *index == page)
        .map(|(_, pixbuf)| pixbuf.clone());
    if let Some(pixbuf) = current {
        let iw = f64::from(pixbuf.width());
        let ih = f64::from(pixbuf.height());
        if iw > 0.0 && ih > 0.0 {
            let scale = (w / iw).min(h / ih);
            let x = (w - iw * scale) * 0.5;
            let y = (h - ih * scale) * 0.5;
            cr.save().ok();
            cr.translate(x, y);
            cr.scale(scale, scale);
            cr.set_source_pixbuf(&pixbuf, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
    }
}

const SHEET_HEADER_W: f64 = 54.0;
const SHEET_HEADER_H: f64 = 28.0;
const SHEET_ROW_H: f64 = 26.0;
const SHEET_TABS_H: f64 = 34.0;
const SHEET_SCROLLBAR: f64 = 11.0;

fn sheet_column_widths(sheet: &crate::sheet::SheetData, available: f64) -> Vec<f64> {
    let used = (sheet.max_col + 1).max(8);
    let mut widths = Vec::new();
    for col in 0..used.min(160) {
        let mut chars = 3usize;
        for row in 0..=sheet.max_row.min(160) {
            if let Some(text) = sheet.get(row, col) {
                chars = chars.max(text.chars().count().min(30));
            }
        }
        widths.push((chars as f64 * 7.2 + 22.0).clamp(78.0, 270.0));
    }
    while widths.iter().sum::<f64>() < available + 320.0 && widths.len() < 200 {
        widths.push(104.0);
    }
    widths
}

struct SheetLayout {
    card_x: f64,
    card_y: f64,
    card_w: f64,
    card_h: f64,
    grid_x: f64,
    grid_y: f64,
    grid_w: f64,
    grid_h: f64,
    tabs_y: f64,
    scroll: (f64, f64),
    max_scroll_x: f64,
    max_scroll_y: f64,
    total_rows: usize,
    widths: Vec<f64>,
    total_w: f64,
    v_track: (f64, f64, f64, f64),
    v_thumb: (f64, f64, f64, f64),
    h_track: (f64, f64, f64, f64),
    h_thumb: (f64, f64, f64, f64),
}

fn sheet_layout(sheet: &crate::sheet::SheetData, w: f64, h: f64, scroll: (f64, f64)) -> SheetLayout {
    let card_x = 12.0;
    let card_y = 12.0;
    let card_w = (w - 24.0).max(120.0);
    let card_h = (h - 24.0).max(120.0);
    let grid_x = card_x + SHEET_HEADER_W;
    let grid_y = card_y + SHEET_HEADER_H;
    let grid_w = (card_w - SHEET_HEADER_W - SHEET_SCROLLBAR).max(20.0);
    let grid_h = (card_h - SHEET_HEADER_H - SHEET_TABS_H - SHEET_SCROLLBAR).max(20.0);
    let widths = sheet_column_widths(sheet, grid_w);
    let total_w: f64 = widths.iter().sum();
    let min_rows = (grid_h / SHEET_ROW_H).ceil() as usize + 1;
    let total_rows = ((sheet.max_row + 1).max(min_rows) + 10).max(2);
    let total_h = total_rows as f64 * SHEET_ROW_H;
    let max_scroll_x = (total_w - grid_w).max(0.0);
    let max_scroll_y = (total_h - grid_h).max(0.0);
    let scroll = (
        scroll.0.clamp(0.0, max_scroll_x),
        scroll.1.clamp(0.0, max_scroll_y),
    );
    let v_track = (card_x + card_w - SHEET_SCROLLBAR + 1.0, grid_y, 7.0, grid_h);
    let v_thumb_h = if max_scroll_y > 0.0 {
        ((grid_h * grid_h / total_h).max(30.0)).min(grid_h)
    } else {
        grid_h
    };
    let v_thumb_y = if max_scroll_y > 0.0 {
        v_track.1 + (scroll.1 / max_scroll_y) * (v_track.3 - v_thumb_h)
    } else {
        v_track.1
    };
    let v_thumb = (v_track.0, v_thumb_y, v_track.2, v_thumb_h);
    let h_track = (grid_x, grid_y + grid_h + 2.0, grid_w, 7.0);
    let h_thumb_w = if max_scroll_x > 0.0 {
        ((grid_w * grid_w / total_w).max(34.0)).min(grid_w)
    } else {
        grid_w
    };
    let h_thumb_x = if max_scroll_x > 0.0 {
        h_track.0 + (scroll.0 / max_scroll_x) * (h_track.2 - h_thumb_w)
    } else {
        h_track.0
    };
    let h_thumb = (h_thumb_x, h_track.1, h_thumb_w, h_track.3);
    SheetLayout {
        card_x, card_y, card_w, card_h, grid_x, grid_y, grid_w, grid_h,
        tabs_y: card_y + card_h - SHEET_TABS_H,
        scroll, max_scroll_x, max_scroll_y, total_rows, widths, total_w,
        v_track, v_thumb, h_track, h_thumb,
    }
}

fn sheet_tab_rects(sheets: &[crate::sheet::SheetData], w: f64, h: f64) -> Vec<(usize, f64, f64)> {
    let mut rects = Vec::new();
    let card_x = 12.0;
    let card_w = (w - 24.0).max(120.0);
    let _ = h;
    let mut x = card_x + 12.0;
    for (index, sheet) in sheets.iter().enumerate() {
        let chars = sheet.name.chars().count().min(22) as f64;
        let tab_w = (chars * 7.0 + 30.0).clamp(76.0, 190.0);
        if x + tab_w > card_x + card_w - 12.0 {
            break;
        }
        rects.push((index, x, tab_w));
        x += tab_w + 4.0;
    }
    rects
}

fn sheet_tab_at(sheets: &[crate::sheet::SheetData], w: f64, h: f64, x: f64, y: f64) -> Option<usize> {
    let card_y = 12.0;
    let card_h = (h - 24.0).max(120.0);
    let tabs_y = card_y + card_h - SHEET_TABS_H;
    if y < tabs_y || y > card_y + card_h {
        return None;
    }
    for (index, left, width) in sheet_tab_rects(sheets, w, h) {
        if x >= left && x <= left + width {
            return Some(index);
        }
    }
    None
}

fn sheet_cell_at(
    sheet: &crate::sheet::SheetData,
    w: f64,
    h: f64,
    scroll: (f64, f64),
    x: f64,
    y: f64,
) -> Option<(usize, usize)> {
    let layout = sheet_layout(sheet, w, h, scroll);
    if x < layout.grid_x || x >= layout.grid_x + layout.grid_w
        || y < layout.grid_y || y >= layout.grid_y + layout.grid_h
    {
        return None;
    }
    let mut cursor = layout.grid_x - layout.scroll.0;
    let mut col = 0usize;
    for width in layout.widths.iter() {
        if cursor + width > x {
            break;
        }
        cursor += width;
        col += 1;
    }
    if col >= layout.widths.len() {
        return None;
    }
    let first_row = (layout.scroll.1 / SHEET_ROW_H).floor().max(0.0) as usize;
    let row_top = layout.grid_y + first_row as f64 * SHEET_ROW_H - layout.scroll.1;
    let row = first_row + ((y - row_top) / SHEET_ROW_H).floor().max(0.0) as usize;
    if row >= layout.total_rows {
        return None;
    }
    Some((row, col))
}

fn point_in_rect(x: f64, y: f64, rect: (f64, f64, f64, f64), pad: f64) -> bool {
    x >= rect.0 - pad && x <= rect.0 + rect.2 + pad
        && y >= rect.1 - pad && y <= rect.1 + rect.3 + pad
}

fn sheet_scrollbar_hit(layout: &SheetLayout, x: f64, y: f64) -> Option<(u8, f64, bool)> {
    if point_in_rect(x, y, layout.v_thumb, 3.0) {
        return Some((0, y - layout.v_thumb.1, true));
    }
    if layout.max_scroll_y > 0.0 && point_in_rect(x, y, layout.v_track, 4.0) {
        return Some((0, layout.v_thumb.3 * 0.5, false));
    }
    if point_in_rect(x, y, layout.h_thumb, 3.0) {
        return Some((1, x - layout.h_thumb.0, true));
    }
    if layout.max_scroll_x > 0.0 && point_in_rect(x, y, layout.h_track, 4.0) {
        return Some((1, layout.h_thumb.2 * 0.5, false));
    }
    None
}

fn sheet_col_letter(mut col: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push((b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    out.iter().rev().collect()
}

fn draw_sheet_grid(cr: &gtk::cairo::Context, w: f64, h: f64, data: &ViewerData) {
    let dark = preferences::is_dark();
    let sheets = data.sheets.borrow();
    cr.save().ok();
    stage_path(cr, w, h, 12.0, 12.0);
    cr.clip();
    if dark {
        cr.set_source_rgb(17.0 / 255.0, 19.0 / 255.0, 25.0 / 255.0);
    } else {
        cr.set_source_rgb(242.0 / 255.0, 244.0 / 255.0, 248.0 / 255.0);
    }
    let _ = cr.paint();
    if sheets.is_empty() {
        cr.restore().ok();
        return;
    }
    let index = data.sheet_index.get().min(sheets.len() - 1);
    let sheet = &sheets[index];
    let layout = sheet_layout(sheet, w, h, data.sheet_scroll.get());
    let (bg, header_bg, line, text, muted, accent, border, track, thumb) = if dark {
        (
            (24.0 / 255.0, 28.0 / 255.0, 37.0 / 255.0),
            (32.0 / 255.0, 37.0 / 255.0, 49.0 / 255.0),
            (50.0 / 255.0, 58.0 / 255.0, 72.0 / 255.0),
            (234.0 / 255.0, 240.0 / 255.0, 248.0 / 255.0),
            (154.0 / 255.0, 165.0 / 255.0, 182.0 / 255.0),
            (59.0 / 255.0, 155.0 / 255.0, 255.0 / 255.0),
            (1.0, 1.0, 1.0),
            (40.0 / 255.0, 46.0 / 255.0, 59.0 / 255.0),
            (125.0 / 255.0, 137.0 / 255.0, 156.0 / 255.0),
        )
    } else {
        (
            (1.0, 1.0, 1.0),
            (246.0 / 255.0, 247.0 / 255.0, 250.0 / 255.0),
            (228.0 / 255.0, 232.0 / 255.0, 238.0 / 255.0),
            (28.0 / 255.0, 38.0 / 255.0, 52.0 / 255.0),
            (116.0 / 255.0, 126.0 / 255.0, 141.0 / 255.0),
            (0.0, 123.0 / 255.0, 1.0),
            (0.0, 0.0, 0.0),
            (235.0 / 255.0, 238.0 / 255.0, 243.0 / 255.0),
            (158.0 / 255.0, 168.0 / 255.0, 181.0 / 255.0),
        )
    };

    draw_soft_shadow(cr, layout.card_x, layout.card_y, layout.card_w, layout.card_h, 12.0, dark);
    cr.save().ok();
    rounded_rect_path(cr, layout.card_x, layout.card_y, layout.card_w, layout.card_h, 12.0);
    cr.clip();
    cr.set_source_rgb(bg.0, bg.1, bg.2);
    let _ = cr.paint();

    let selection = data.sheet_selection.get();
    let normalized = selection.map(|(r0, c0, r1, c1)| (r0.min(r1), c0.min(c1), r0.max(r1), c0.max(c1)));
    let active = selection.map(|(r0, c0, _, _)| (r0, c0));
    let scroll = layout.scroll;

    cr.save().ok();
    cr.rectangle(layout.grid_x, layout.grid_y, layout.grid_w, layout.grid_h);
    cr.clip();

    let mut col_positions: Vec<(usize, f64, f64)> = Vec::new();
    let mut cursor = layout.grid_x - scroll.0;
    for (col, width) in layout.widths.iter().enumerate() {
        if cursor + width > layout.grid_x && cursor < layout.grid_x + layout.grid_w {
            col_positions.push((col, cursor, *width));
        }
        cursor += width;
        if cursor > layout.grid_x + layout.grid_w + 100.0 {
            break;
        }
    }
    let first_row = (scroll.1 / SHEET_ROW_H).floor().max(0.0) as usize;
    let row_y_start = layout.grid_y + first_row as f64 * SHEET_ROW_H - scroll.1;
    let visible_rows = ((layout.grid_h + SHEET_ROW_H) / SHEET_ROW_H).ceil().max(1.0) as usize + 1;
    let last_row = (first_row + visible_rows).min(layout.total_rows.saturating_sub(1));

    if let Some((r0, c0, r1, c1)) = normalized {
        for (col, cx, cw) in &col_positions {
            if *col < c0 || *col > c1 {
                continue;
            }
            let row_start = first_row.max(r0);
            let row_end = last_row.min(r1);
            if row_start <= row_end {
                let cy = row_y_start + (row_start - first_row) as f64 * SHEET_ROW_H;
                let hh = (row_end - row_start + 1) as f64 * SHEET_ROW_H;
                cr.set_source_rgba(accent.0, accent.1, accent.2, 0.14);
                cr.rectangle(*cx, cy, *cw, hh);
                let _ = cr.fill();
            }
        }
    }

    cr.select_font_face("Fixel Display", gtk::cairo::FontSlant::Normal, gtk::cairo::FontWeight::Normal);
    cr.set_font_size(12.0);
    for (col, cx, cw) in &col_positions {
        let col_num = *col;
        for row in first_row..=last_row {
            let cy = row_y_start + (row - first_row) as f64 * SHEET_ROW_H;
            if cy + SHEET_ROW_H < layout.grid_y || cy > layout.grid_y + layout.grid_h {
                continue;
            }
            cr.set_source_rgba(line.0, line.1, line.2, if dark { 0.85 } else { 1.0 });
            cr.set_line_width(1.0);
            cr.move_to(*cx + *cw, cy);
            cr.line_to(*cx + *cw, cy + SHEET_ROW_H);
            cr.move_to(*cx, cy + SHEET_ROW_H);
            cr.line_to(*cx + *cw, cy + SHEET_ROW_H);
            let _ = cr.stroke();
            if let Some(value) = sheet.get(row, col_num) {
                if value.is_empty() {
                    continue;
                }
                cr.save().ok();
                cr.rectangle(*cx + 2.0, cy, (*cw - 5.0).max(4.0), SHEET_ROW_H - 1.0);
                cr.clip();
                cr.set_source_rgb(text.0, text.1, text.2);
                cr.select_font_face("Fixel Display", gtk::cairo::FontSlant::Normal, gtk::cairo::FontWeight::Normal);
                cr.set_font_size(12.0);
                let numeric = value.trim().parse::<f64>().is_ok();
                let baseline = cy + 17.5;
                if numeric {
                    let width = cr.text_extents(value).map(|e| e.width()).unwrap_or(0.0);
                    let _ = cr.move_to(*cx + *cw - 9.0 - width, baseline);
                } else {
                    let _ = cr.move_to(*cx + 8.0, baseline);
                }
                let _ = cr.show_text(value);
                cr.restore().ok();
            }
        }
    }

    if let Some((r0, c0, r1, c1)) = normalized {
        if let Some((_, cx, cw)) = col_positions.iter().find(|(col, _, _)| *col == c0) {
            if r0 >= first_row && r0 <= last_row {
                let cy = row_y_start + (r0 - first_row) as f64 * SHEET_ROW_H;
                cr.set_source_rgb(accent.0, accent.1, accent.2);
                cr.set_line_width(2.0);
                cr.rectangle(*cx + 1.0, cy + 1.0, *cw - 2.0, SHEET_ROW_H - 2.0);
                let _ = cr.stroke();
            }
        }
        let left = col_positions.iter().find(|(col, _, _)| *col == c0).map(|(_, x, _)| *x);
        let right = col_positions
            .iter()
            .rev()
            .find(|(col, _, _)| *col <= c1)
            .map(|(col, x, cw)| (*col, *x + *cw));
        if let (Some(left), Some((right_col, right))) = (left, right) {
            let top_row = first_row.max(r0);
            let bottom_row = last_row.min(r1);
            if right_col >= c0 && top_row <= bottom_row {
                let top = row_y_start + (top_row - first_row) as f64 * SHEET_ROW_H;
                let bottom = row_y_start + (bottom_row - first_row + 1) as f64 * SHEET_ROW_H;
                cr.set_source_rgba(accent.0, accent.1, accent.2, 0.85);
                cr.set_line_width(1.2);
                cr.rectangle(left, top, (right - left).max(1.0), (bottom - top).max(1.0));
                let _ = cr.stroke();
            }
        }
    }
    cr.restore().ok();

    // Column header.
    cr.set_source_rgb(header_bg.0, header_bg.1, header_bg.2);
    cr.rectangle(layout.card_x, layout.card_y, layout.card_w, SHEET_HEADER_H);
    let _ = cr.fill();
    cr.save().ok();
    cr.rectangle(layout.grid_x, layout.card_y, layout.grid_w, SHEET_HEADER_H);
    cr.clip();
    for (col, cx, cw) in &col_positions {
        if normalized.map(|(_, c0, _, c1)| *col >= c0 && *col <= c1).unwrap_or(false) {
            cr.set_source_rgba(accent.0, accent.1, accent.2, 0.13);
            cr.rectangle(*cx, layout.card_y, *cw, SHEET_HEADER_H);
            let _ = cr.fill();
        }
        cr.set_source_rgb(line.0, line.1, line.2);
        cr.set_line_width(1.0);
        cr.move_to(*cx + *cw, layout.card_y);
        cr.line_to(*cx + *cw, layout.card_y + SHEET_HEADER_H);
        let _ = cr.stroke();
        cr.set_source_rgb(muted.0, muted.1, muted.2);
        cr.set_font_size(11.0);
        let label = sheet_col_letter(*col);
        let tw = cr.text_extents(&label).map(|e| e.width()).unwrap_or(0.0);
        let _ = cr.move_to(*cx + (*cw - tw) * 0.5, layout.card_y + SHEET_HEADER_H - 9.0);
        let _ = cr.show_text(&label);
    }
    cr.restore().ok();

    // Row header.
    cr.set_source_rgb(header_bg.0, header_bg.1, header_bg.2);
    cr.rectangle(layout.card_x, layout.grid_y, SHEET_HEADER_W, layout.grid_h);
    let _ = cr.fill();
    cr.save().ok();
    cr.rectangle(layout.card_x, layout.grid_y, SHEET_HEADER_W, layout.grid_h);
    cr.clip();
    for row in first_row..=last_row {
        let cy = row_y_start + (row - first_row) as f64 * SHEET_ROW_H;
        if normalized.map(|(r0, _, r1, _)| row >= r0 && row <= r1).unwrap_or(false) {
            cr.set_source_rgba(accent.0, accent.1, accent.2, 0.13);
            cr.rectangle(layout.card_x, cy, SHEET_HEADER_W, SHEET_ROW_H);
            let _ = cr.fill();
        }
        cr.set_source_rgb(line.0, line.1, line.2);
        cr.set_line_width(1.0);
        cr.move_to(layout.card_x, cy + SHEET_ROW_H);
        cr.line_to(layout.card_x + SHEET_HEADER_W, cy + SHEET_ROW_H);
        let _ = cr.stroke();
        cr.set_source_rgb(muted.0, muted.1, muted.2);
        cr.set_font_size(11.0);
        let label = (row + 1).to_string();
        let tw = cr.text_extents(&label).map(|e| e.width()).unwrap_or(0.0);
        let _ = cr.move_to(layout.card_x + SHEET_HEADER_W - 10.0 - tw, cy + 17.0);
        cr.show_text(&label).ok();
        let _ = active;
    }
    cr.restore().ok();

    // Corner box + separators.
    cr.set_source_rgb(header_bg.0, header_bg.1, header_bg.2);
    cr.rectangle(layout.card_x, layout.card_y, SHEET_HEADER_W, SHEET_HEADER_H);
    let _ = cr.fill();
    cr.set_source_rgb(line.0, line.1, line.2);
    cr.set_line_width(1.0);
    cr.move_to(layout.card_x + SHEET_HEADER_W, layout.card_y);
    cr.line_to(layout.card_x + SHEET_HEADER_W, layout.card_y + layout.card_h - SHEET_TABS_H);
    cr.move_to(layout.card_x, layout.card_y + SHEET_HEADER_H);
    cr.line_to(layout.card_x + layout.card_w, layout.card_y + SHEET_HEADER_H);
    let _ = cr.stroke();

    // Scrollbars.
    let dragging = data.sheet_scroll_drag.get();
    cr.set_source_rgb(track.0, track.1, track.2);
    rounded_rect_path(cr, layout.v_track.0, layout.v_track.1, layout.v_track.2, layout.v_track.3, 3.5);
    let _ = cr.fill();
    rounded_rect_path(cr, layout.h_track.0, layout.h_track.1, layout.h_track.2, layout.h_track.3, 3.5);
    let _ = cr.fill();
    if layout.max_scroll_y > 0.0 {
        if dragging.map(|(axis, _)| axis == 0).unwrap_or(false) {
            cr.set_source_rgb(accent.0, accent.1, accent.2);
        } else {
            cr.set_source_rgb(thumb.0, thumb.1, thumb.2);
        }
        rounded_rect_path(cr, layout.v_thumb.0, layout.v_thumb.1, layout.v_thumb.2, layout.v_thumb.3, 3.5);
        let _ = cr.fill();
    }
    if layout.max_scroll_x > 0.0 {
        if dragging.map(|(axis, _)| axis == 1).unwrap_or(false) {
            cr.set_source_rgb(accent.0, accent.1, accent.2);
        } else {
            cr.set_source_rgb(thumb.0, thumb.1, thumb.2);
        }
        rounded_rect_path(cr, layout.h_thumb.0, layout.h_thumb.1, layout.h_thumb.2, layout.h_thumb.3, 3.5);
        let _ = cr.fill();
    }

    // Sheet tabs.
    cr.set_source_rgb(header_bg.0, header_bg.1, header_bg.2);
    cr.rectangle(layout.card_x, layout.tabs_y, layout.card_w, SHEET_TABS_H);
    let _ = cr.fill();
    cr.set_source_rgb(line.0, line.1, line.2);
    cr.set_line_width(1.0);
    cr.move_to(layout.card_x, layout.tabs_y);
    cr.line_to(layout.card_x + layout.card_w, layout.tabs_y);
    let _ = cr.stroke();
    cr.set_font_size(12.0);
    for (tab_index, left, tab_w) in sheet_tab_rects(&sheets, w, h) {
        let current = tab_index == index;
        if current {
            cr.set_source_rgb(bg.0, bg.1, bg.2);
            cr.rectangle(left, layout.tabs_y + 4.0, tab_w, SHEET_TABS_H - 4.0);
            let _ = cr.fill();
            cr.set_source_rgb(accent.0, accent.1, accent.2);
            cr.rectangle(left, layout.tabs_y + SHEET_TABS_H - 3.0, tab_w, 3.0);
            let _ = cr.fill();
        }
        let name = &sheets[tab_index].name;
        cr.set_source_rgb(
            if current { text.0 } else { muted.0 },
            if current { text.1 } else { muted.1 },
            if current { text.2 } else { muted.2 },
        );
        let _ = cr.move_to(left + 14.0, layout.tabs_y + 22.0);
        let _ = cr.show_text(name);
    }
    cr.restore().ok();

    if dark {
        cr.set_source_rgba(border.0, border.1, border.2, 0.10);
    } else {
        cr.set_source_rgba(border.0, border.1, border.2, 0.08);
    }
    cr.set_line_width(1.0);
    rounded_rect_path(cr, layout.card_x + 0.5, layout.card_y + 0.5, layout.card_w - 1.0, layout.card_h - 1.0, 12.0);
    let _ = cr.stroke();
    cr.restore().ok();
}

fn stage_path(cr: &gtk::cairo::Context, w: f64, h: f64, bottom_left: f64, bottom_right: f64) {
    let bl = bottom_left.clamp(0.0, w * 0.5).min(h * 0.5);
    let br = bottom_right.clamp(0.0, w * 0.5).min(h * 0.5);
    cr.new_sub_path();
    cr.move_to(0.0, 0.0);
    cr.line_to(w, 0.0);
    if br > 0.0 {
        cr.arc(w - br, h - br, br, 0.0, std::f64::consts::FRAC_PI_2);
    } else {
        cr.line_to(w, h);
    }
    if bl > 0.0 {
        cr.arc(bl, h - bl, bl, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
    } else {
        cr.line_to(0.0, h);
    }
    cr.close_path();
}

fn draw_canvas(cr: &gtk::cairo::Context, w: f64, h: f64, data: &ViewerData) {
    if data.presentation_active.get() {
        draw_presentation(cr, w, h, data);
        return;
    }
    let dark = preferences::is_dark();
    let kind = data.kind.get();
    if matches!(kind, DocumentKind::Sheet | DocumentKind::Csv) {
        draw_sheet_grid(cr, w, h, data);
        return;
    }
    let reader_book = kind.is_text_like() || kind == DocumentKind::Epub;
    let left_panel = data.sidebar_visible.get()
        && !reader_book
        && !data.slideshow_active.get()
        && !data.presentation_active.get()
        && matches!(
            kind,
            DocumentKind::Pdf
                | DocumentKind::Word
                | DocumentKind::Sheet
                | DocumentKind::Slides
                | DocumentKind::Epub
        );
    let right_panel = data.tools_visible.get()
        && !data.presentation_active.get()
        && (kind.is_pdf() || kind.is_image() || kind.is_text_like() || kind == DocumentKind::Epub);
    let bl = if left_panel { 0.0 } else { 12.0 };
    let br = if right_panel { 0.0 } else { 12.0 };
    cr.save().ok();
    stage_path(cr, w, h, bl, br);
    if dark {
        cr.set_source_rgb(17.0 / 255.0, 19.0 / 255.0, 25.0 / 255.0);
    } else {
        cr.set_source_rgb(242.0 / 255.0, 244.0 / 255.0, 248.0 / 255.0);
    }
    let _ = cr.fill();
    cr.restore().ok();

    if kind == DocumentKind::Video {
        cr.save().ok();
        stage_path(cr, w, h - 56.0, 12.0, 12.0);
        cr.set_source_rgb(11.0 / 255.0, 14.0 / 255.0, 20.0 / 255.0);
        let _ = cr.fill();
        cr.restore().ok();
        let mut frame_rect = None;
        if let Some(frame) = data.video_frame.borrow().clone() {
            let iw = f64::from(frame.width());
            let ih = f64::from(frame.height());
            let avail_w = (w - 80.0).max(160.0);
            let avail_h = (h - 56.0 - 48.0).max(120.0);
            let scale = (avail_w / iw).min(avail_h / ih);
            let dw = iw * scale;
            let dh = ih * scale;
            let x = (w - dw) * 0.5;
            let y = (h - 56.0 - dh) * 0.5;
            frame_rect = Some((x, y, dw, dh));
            draw_soft_shadow(cr, x, y, dw, dh, 12.0, true);
            cr.save().ok();
            rounded_rect_path(cr, x, y, dw, dh, 12.0);
            cr.clip();
            cr.translate(x, y);
            cr.scale(scale, scale);
            cr.set_source_pixbuf(&frame, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        if let Some(text) = data.video_subtitle_text.borrow().clone() {
            if let Some((x, y, dw, dh)) = frame_rect {
                draw_video_subtitle(cr, x, y, dw, dh, &text);
            }
        }
        return;
    }

    let stage_h = stage_content_height(data, h);
    if data.kind.get().is_image() {
        let Some(pixbuf) = data
            .rendered
            .borrow()
            .clone()
            .or_else(|| data.pixbuf.borrow().clone())
        else {
            return;
        };
        let iw = f64::from(pixbuf.width());
        let ih = f64::from(pixbuf.height());
        let px = data.pan_x.get();
        let py = data.pan_y.get();
        let turns = data.rotation.get().rem_euclid(4);
        let flip_x = if data.flip_h.get() { -1.0 } else { 1.0 };
        let flip_y = if data.flip_v.get() { -1.0 } else { 1.0 };
        let scale = image_scale_for(data, w, stage_h);
        let (cx, cy, cw, ch) = image_content_rect(data, w, if data.gallery.borrow().len() > 1 { h } else { stage_h });
        if cw > 4.0 && ch > 4.0 {
            draw_soft_shadow(cr, cx, cy, cw, ch, 10.0, dark);
            cr.save().ok();
            rounded_rect_path(cr, cx, cy, cw, ch, 10.0);
            cr.clip();
        } else {
            cr.save().ok();
        }
        cr.translate(w * 0.5 + px, stage_h * 0.5 + py);
        cr.scale(flip_x, flip_y);
        cr.rotate(f64::from(turns) * FRAC_PI_2);
        cr.scale(scale, scale);
        cr.translate(-iw * 0.5, -ih * 0.5);
        cr.set_source_pixbuf(&pixbuf, 0.0, 0.0);
        let _ = cr.paint();
        cr.restore().ok();

        if data.crop_mode.get() {
            let (cx, cy, cw, ch) = image_content_rect(data, w, h);
            let (nx, ny, nw, nh) = data.crop_rect.get();
            let rx = cx + f64::from(nx) * cw;
            let ry = cy + f64::from(ny) * ch;
            let rw = f64::from(nw) * cw;
            let rh = f64::from(nh) * ch;
            set_rgba(cr, (0, 0, 0, 255), 0.42);
            cr.rectangle(cx, cy, cw, f64::from(ny.max(0.0)) * ch);
            let _ = cr.fill();
            cr.rectangle(cx, cy + f64::from(ny + nh), cw, ch - f64::from(ny + nh) * ch);
            let _ = cr.fill();
            cr.rectangle(cx, ry, f64::from(nx) * cw, rh);
            let _ = cr.fill();
            cr.rectangle(rx + rw, ry, cw - f64::from(nx + nw) * cw, rh);
            let _ = cr.fill();
            cr.save().ok();
            set_rgba(cr, (0, 0, 0, 255), 0.35);
            cr.rectangle(cx, cy, cw, ch);
            cr.clip();
            set_rgba(cr, (255, 255, 255, 255), 0.55);
            cr.set_line_width(0.8);
            for step in [1.0 / 3.0, 2.0 / 3.0] {
                cr.move_to(cx + cw * step, cy);
                cr.line_to(cx + cw * step, cy + ch);
                cr.move_to(cx, cy + ch * step);
                cr.line_to(cx + cw, cy + ch * step);
                let _ = cr.stroke();
            }
            cr.restore().ok();
            cr.rectangle(rx, ry, rw, rh);
            set_rgba(cr, (0, 123, 255, 255), 0.0);
            cr.set_source_rgb(0.0, 0.48, 1.0);
            cr.set_line_width(2.0);
            let _ = cr.stroke();
            let handles = [
                (rx, ry), (rx + rw * 0.5, ry), (rx + rw, ry),
                (rx, ry + rh * 0.5), (rx + rw, ry + rh * 0.5),
                (rx, ry + rh), (rx + rw * 0.5, ry + rh), (rx + rw, ry + rh),
            ];
            for (hx, hy) in handles {
                cr.rectangle(hx - 4.0, hy - 4.0, 8.0, 8.0);
                cr.set_source_rgb(1.0, 1.0, 1.0);
                let _ = cr.fill_preserve();
                cr.set_source_rgb(0.0, 0.48, 1.0);
                cr.set_line_width(1.5);
                let _ = cr.stroke();
            }
        }
        let strokes = data.paint_strokes.borrow();
        let current = data.paint_current.borrow();
        if !strokes.is_empty() || !current.is_empty() {
            let (cx, cy, cw, ch) = image_content_rect(data, w, h);
            let draw_stroke = |points: &[(f32, f32)], color: (u8, u8, u8, u8), width: f32| {
                if points.len() < 2 {
                    return;
                }
                cr.new_path();
                for (index, (nx, ny)) in points.iter().enumerate() {
                    let sx = cx + f64::from(*nx) * cw;
                    let sy = cy + f64::from(*ny) * ch;
                    if index == 0 {
                        cr.move_to(sx, sy);
                    } else {
                        cr.line_to(sx, sy);
                    }
                }
                set_rgba(cr, color, 0.92);
                let scale_factor = if pixbuf.width() > 0 {
                    cw / f64::from(pixbuf.width())
                } else {
                    1.0
                };
                cr.set_line_width((f64::from(width) * scale_factor * scale).max(1.0));
                cr.set_line_cap(gtk::cairo::LineCap::Round);
                cr.set_line_join(gtk::cairo::LineJoin::Round);
                let _ = cr.stroke();
            };
            for stroke in strokes.iter() {
                draw_stroke(
                    &stroke.points,
                    (stroke.color[0], stroke.color[1], stroke.color[2], stroke.color[3]),
                    stroke.width,
                );
            }
            let color = data.paint_color.get();
            draw_stroke(&current, color, data.paint_width.get());
        }
    } else if data.kind.get().is_paged() {
        let layouts = layout_engine_pages(data, w, h);
        *data.page_layouts.borrow_mut() = layouts.clone();
        let images = data.page_images.borrow();
        for layout in layouts {
            draw_soft_shadow(cr, layout.x, layout.y, layout.w, layout.h, 6.0, dark);
            rounded_rect_path(cr, layout.x, layout.y, layout.w, layout.h, 6.0);
            cr.set_source_rgb(1.0, 1.0, 1.0);
            let _ = cr.fill();
            if let Some((_, pixbuf)) = images.iter().find(|(page, _)| *page == layout.page) {
                cr.save().ok();
                rounded_rect_path(cr, layout.x, layout.y, layout.w, layout.h, 6.0);
                cr.clip();
                cr.translate(layout.x, layout.y);
                cr.scale(
                    layout.w / f64::from(pixbuf.width()),
                    layout.h / f64::from(pixbuf.height()),
                );
                cr.set_source_pixbuf(pixbuf, 0.0, 0.0);
                let _ = cr.paint();
                cr.restore().ok();
            }
            rounded_rect_path(cr, layout.x, layout.y, layout.w, layout.h, 6.0);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.14);
            cr.set_line_width(0.8);
            let _ = cr.stroke();
            draw_page_overlay(cr, data, layout, true);
        }
    }
}

fn page_point_from_screen(
    data: &ViewerData,
    w: f64,
    h: f64,
    x: f64,
    y: f64,
) -> Option<(usize, f64, f64, PageLayout)> {
    let layouts = layout_engine_pages(data, w, h);
    for layout in layouts {
        if x >= layout.x && x <= layout.x + layout.w && y >= layout.y && y <= layout.y + layout.h {
            return Some((
                layout.page,
                (x - layout.x) / layout.scale,
                (y - layout.y) / layout.scale,
                layout,
            ));
        }
    }
    None
}

fn signature_pad_dialog(parent: &gtk::Window) -> Option<PathBuf> {
    let dialog = Dialog::new();
    dialog.set_title("Draw signature");
    dialog.set_transient_for(Some(parent));
    dialog.set_modal(true);
    dialog.add_button("Cancel", ResponseType::Cancel);
    dialog.add_button("Clear", ResponseType::No);
    dialog.add_button("Use signature", ResponseType::Accept);
    dialog.set_default_response(ResponseType::Accept);
    let area = dialog.content_area();
    area.set_spacing(8);
    area.set_border_width(14);
    let hint = Label::new(Some("Draw with the mouse inside the box, then press Use signature."));
    hint.set_xalign(0.0);
    area.pack_start(&hint, false, false, 0);
    let drawing = DrawingArea::new();
    drawing.set_size_request(420, 150);
    drawing.add_events(
        gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK
            | gdk::EventMask::POINTER_MOTION_MASK
            | gdk::EventMask::BUTTON1_MOTION_MASK,
    );
    let strokes: Rc<RefCell<Vec<Vec<(f32, f32)>>>> = Rc::new(RefCell::new(Vec::new()));
    let drawing_down: Rc<Cell<bool>> = Rc::new(Cell::new(false));
    let strokes_draw = strokes.clone();
    drawing.connect_draw(move |w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        cr.set_source_rgb(1.0, 1.0, 1.0);
        let _ = cr.paint();
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.9);
        cr.set_line_width(3.0);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        for stroke in strokes_draw.borrow().iter() {
            cr.new_path();
            for (index, (nx, ny)) in stroke.iter().enumerate() {
                let x = f64::from(*nx) * width;
                let y = f64::from(*ny) * height;
                if index == 0 {
                    cr.move_to(x, y);
                } else {
                    cr.line_to(x, y);
                }
            }
            let _ = cr.stroke();
        }
        glib::Propagation::Proceed
    });
    let strokes_press = strokes.clone();
    let down_press = drawing_down.clone();
    drawing.connect_button_press_event(move |w, event| {
        if event.button() == 1 {
            let width = f64::from(w.allocated_width()).max(1.0);
            let height = f64::from(w.allocated_height()).max(1.0);
            let (x, y) = event.position();
            down_press.set(true);
            strokes_press
                .borrow_mut()
                .push(vec![((x / width) as f32, (y / height) as f32)]);
            w.queue_draw();
        }
        glib::Propagation::Proceed
    });
    let down_release = drawing_down.clone();
    drawing.connect_button_release_event(move |_, _| {
        down_release.set(false);
        glib::Propagation::Proceed
    });
    let strokes_motion = strokes.clone();
    let drawing_motion = drawing.clone();
    let down_motion = drawing_down.clone();
    drawing.connect_motion_notify_event(move |w, event| {
        if !down_motion.get() {
            return glib::Propagation::Proceed;
        }
        let width = f64::from(w.allocated_width()).max(1.0);
        let height = f64::from(w.allocated_height()).max(1.0);
        let (x, y) = event.position();
        if let Some(last) = strokes_motion.borrow_mut().last_mut() {
            last.push(((x / width) as f32, (y / height) as f32));
            drawing_motion.queue_draw();
        }
        glib::Propagation::Proceed
    });
    area.pack_start(&drawing, false, false, 0);
    area.show_all();

    let mut result: Option<PathBuf> = None;
    loop {
        let response = dialog.run();
        match response {
            ResponseType::No => {
                strokes.borrow_mut().clear();
                drawing.queue_draw();
                dialog.hide();
                dialog.show_all();
                continue;
            }
            ResponseType::Accept => {
                let path = std::env::temp_dir().join(format!(
                    "finn-rust-signature-{}-{}.png",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|value| value.as_nanos())
                        .unwrap_or(0)
                ));
                let mut image = image::RgbaImage::from_pixel(420, 150, image::Rgba([255, 255, 255, 0]));
                let paint_strokes: Vec<PaintStroke> = strokes
                    .borrow()
                    .iter()
                    .map(|stroke| PaintStroke {
                        points: stroke
                            .iter()
                            .map(|(x, y)| (*x, *y))
                            .collect::<Vec<(f32, f32)>>(),
                        color: image::Rgba([15, 20, 26, 255]),
                        width: 4.0,
                    })
                    .collect();
                burn_strokes(&mut image, &paint_strokes);
                if save_image_copy(&image, &path).is_ok() {
                    result = Some(path);
                }
                break;
            }
            _ => break,
        }
    }
    dialog.close();
    result
}

impl AppState {
    fn handle_modifier_scroll(&self, event: &gdk::Event) -> glib::Propagation {
        let Some(scroll) = event.downcast_ref::<gdk::EventScroll>() else {
            return glib::Propagation::Proceed;
        };
        let state = scroll.state();
        let alt = state.contains(gdk::ModifierType::MOD1_MASK);
        let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
        if !alt && !ctrl {
            return glib::Propagation::Proceed;
        }
        let up = match scroll.direction() {
            gdk::ScrollDirection::Up => true,
            gdk::ScrollDirection::Down => false,
            gdk::ScrollDirection::Smooth => scroll.delta().1 < 0.0,
            _ => return glib::Propagation::Proceed,
        };
        if alt {
            self.step_gallery(if up { -1 } else { 1 });
            return glib::Propagation::Stop;
        }
        let factor = if up { 1.12 } else { 1.0 / 1.12 };
        if self.data.kind.get().is_image() {
            self.canvas_zoom_at(factor);
        } else if self.data.kind.get().is_paged() {
            self.canvas_zoom_at(factor);
        } else if self.is_reader_kind() {
            let next = (self.data.reading_scale.get()
                + if up { 5 } else { -5 })
            .clamp(70, 200);
            if next != self.data.reading_scale.get() {
                self.data.reading_scale.set(next);
                self.apply_reading_style();
                self.refresh_tools_panel();
            }
        }
        glib::Propagation::Stop
    }

    fn canvas_zoom_at(&self, factor: f64) {
        if self.data.kind.get().is_image() {
            self.set_image_zoom(self.data.target_zoom.get() * factor);
        } else if self.data.kind.get().is_paged() {
            self.data.doc_zoom.set(
                (self.data.doc_zoom.get() * factor).clamp(0.05, 60.0),
            );
            self.render_engine_pages();
        }
    }

    fn canvas_handle_press(&self, x: f64, y: f64) {
        let kind = self.data.kind.get();
        if matches!(kind, DocumentKind::Sheet | DocumentKind::Csv) {
            let w = f64::from(self.canvas.allocated_width().max(1));
            let h = f64::from(self.canvas.allocated_height().max(1));
            let sheets = self.data.sheets.borrow();
            let count = sheets.len();
            if count == 0 {
                return;
            }
            let index = self.data.sheet_index.get().min(count - 1);
            let layout = sheet_layout(&sheets[index], w, h, self.data.sheet_scroll.get());
            if let Some((axis, grab, on_thumb)) = sheet_scrollbar_hit(&layout, x, y) {
                let mut scroll = layout.scroll;
                if !on_thumb {
                    if axis == 0 && layout.max_scroll_y > 0.0 {
                        let track = (layout.v_track.3 - layout.v_thumb.3).max(1.0);
                        let ratio = ((y - grab - layout.v_track.1) / track).clamp(0.0, 1.0);
                        scroll.1 = ratio * layout.max_scroll_y;
                    } else if axis == 1 && layout.max_scroll_x > 0.0 {
                        let track = (layout.h_track.2 - layout.h_thumb.2).max(1.0);
                        let ratio = ((x - grab - layout.h_track.0) / track).clamp(0.0, 1.0);
                        scroll.0 = ratio * layout.max_scroll_x;
                    }
                    self.data.sheet_scroll.set(scroll);
                }
                self.data.sheet_scroll_drag.set(Some((axis, grab)));
                self.canvas.queue_draw();
                return;
            }
            if let Some(tab) = sheet_tab_at(&sheets, w, h, x, y) {
                if tab < count {
                    self.data.sheet_index.set(tab);
                    self.data.sheet_selection.set(Some((0, 0, 0, 0)));
                    self.data.sheet_scroll.set((0.0, 0.0));
                    self.update_nav_controls();
                    self.canvas.queue_draw();
                }
                return;
            }
            if let Some((row, col)) = sheet_cell_at(&sheets[index], w, h, self.data.sheet_scroll.get(), x, y) {
                self.data.sheet_selection.set(Some((row, col, row, col)));
                self.data.sheet_dragging.set(true);
                self.canvas.queue_draw();
            }
            return;
        }
        if kind.is_image() {
            if self.data.pixbuf.borrow().is_none() {
                return;
            }
            let w = f64::from(self.canvas.allocated_width().max(1));
            let h = f64::from(self.canvas.allocated_height().max(1));
            let (cx, cy, cw, ch) = image_content_rect(&self.data, w, h);
            if self.data.crop_mode.get() && cw > 0.0 && ch > 0.0 {
                let nx = ((x - cx) / cw).clamp(0.0, 1.0) as f32;
                let ny = ((y - cy) / ch).clamp(0.0, 1.0) as f32;
                let (rx, ry, rw, rh) = self.data.crop_rect.get();
                if nx >= rx && nx <= rx + rw && ny >= ry && ny <= ry + rh && rw > 0.01 && rh > 0.01 {
                    self.data.crop_move.set(true);
                    self.data.crop_move_offset.set((nx - rx, ny - ry));
                } else {
                    self.data.crop_move.set(false);
                    self.data.crop_start.set(Some((nx, ny)));
                    self.data.crop_rect.set((nx, ny, 0.0, 0.0));
                }
                self.canvas.queue_draw();
                return;
            }
            if self.data.paint_mode.get() && cw > 0.0 && ch > 0.0 {
                let nx = ((x - cx) / cw).clamp(0.0, 1.0) as f32;
                let ny = ((y - cy) / ch).clamp(0.0, 1.0) as f32;
                *self.data.paint_current.borrow_mut() = vec![(nx, ny)];
                self.canvas.queue_draw();
                return;
            }
            self.data.dragging.set(true);
            self.data.drag_last.set((x, y));
            return;
        }
        if kind.is_paged() {
            let w = f64::from(self.canvas.allocated_width().max(1));
            let h = f64::from(self.canvas.allocated_height().max(1));
            let Some((page, px, py, _)) = page_point_from_screen(&self.data, w, h, x, y) else {
                return;
            };
            let tool = self.data.pdf_tool.get();
            if tool == PdfTool::Select {
                self.data.selection_page.set(page);
                self.data.selection_anchor.set(Some((page, px, py)));
                self.data.selecting.set(true);
                self.data.drag_start.set(None);
                self.data.drag_current.set(None);
                self.data.selected_boxes.borrow_mut().clear();
                *self.data.search_highlight.borrow_mut() = None;
                self.canvas.queue_draw();
            } else if tool == PdfTool::Ink {
                self.data.drag_start.set(Some((page, px, py)));
                self.data.drag_current.set(Some((page, px, py)));
                *self.data.ink_points.borrow_mut() = vec![(px, py)];
                self.canvas.queue_draw();
            } else {
                self.data.drag_start.set(Some((page, px, py)));
                self.data.drag_current.set(Some((page, px, py)));
                self.canvas.queue_draw();
            }
        }
    }

    fn canvas_handle_motion(&self, x: f64, y: f64) {
        let kind = self.data.kind.get();
        if matches!(kind, DocumentKind::Sheet | DocumentKind::Csv) {
            let w = f64::from(self.canvas.allocated_width().max(1));
            let h = f64::from(self.canvas.allocated_height().max(1));
            let sheets = self.data.sheets.borrow();
            let count = sheets.len();
            if count == 0 {
                return;
            }
            let index = self.data.sheet_index.get().min(count - 1);
            if let Some((axis, grab)) = self.data.sheet_scroll_drag.get() {
                let layout = sheet_layout(&sheets[index], w, h, self.data.sheet_scroll.get());
                let mut scroll = layout.scroll;
                if axis == 0 && layout.max_scroll_y > 0.0 {
                    let track = (layout.v_track.3 - layout.v_thumb.3).max(1.0);
                    let ratio = ((y - grab - layout.v_track.1) / track).clamp(0.0, 1.0);
                    scroll.1 = ratio * layout.max_scroll_y;
                } else if axis == 1 && layout.max_scroll_x > 0.0 {
                    let track = (layout.h_track.2 - layout.h_thumb.2).max(1.0);
                    let ratio = ((x - grab - layout.h_track.0) / track).clamp(0.0, 1.0);
                    scroll.0 = ratio * layout.max_scroll_x;
                }
                self.data.sheet_scroll.set(scroll);
                self.canvas.queue_draw();
                return;
            }
            if !self.data.sheet_dragging.get() {
                return;
            }
            if let (Some(sheet), Some(selection)) = (sheets.get(index), self.data.sheet_selection.get()) {
                if let Some((row, col)) = sheet_cell_at(sheet, w, h, self.data.sheet_scroll.get(), x, y) {
                    let next = (selection.0, selection.1, row, col);
                    if next != selection {
                        self.data.sheet_selection.set(Some(next));
                        self.canvas.queue_draw();
                    }
                }
            }
            return;
        }
        if kind.is_image() {
            let w = f64::from(self.canvas.allocated_width().max(1));
            let h = f64::from(self.canvas.allocated_height().max(1));
            if self.data.crop_mode.get() {
                let (cx, cy, cw, ch) = image_content_rect(&self.data, w, h);
                if cw <= 0.0 || ch <= 0.0 {
                    return;
                }
                let nx = ((x - cx) / cw).clamp(0.0, 1.0) as f32;
                let ny = ((y - cy) / ch).clamp(0.0, 1.0) as f32;
                if self.data.crop_move.get() {
                    let (ox, oy) = self.data.crop_move_offset.get();
                    let (_, _, rw, rh) = self.data.crop_rect.get();
                    let rx = (nx - ox).clamp(0.0, (1.0 - rw).max(0.0));
                    let ry = (ny - oy).clamp(0.0, (1.0 - rh).max(0.0));
                    self.data.crop_rect.set((rx, ry, rw, rh));
                } else if let Some((sx, sy)) = self.data.crop_start.get() {
                    let rx = sx.min(nx);
                    let ry = sy.min(ny);
                    let rw = (nx - sx).abs();
                    let rh = (ny - sy).abs();
                    self.data.crop_rect.set((rx, ry, rw, rh));
                }
                self.canvas.queue_draw();
                return;
            }
            if self.data.paint_mode.get() {
                let (cx, cy, cw, ch) = image_content_rect(&self.data, w, h);
                if cw <= 0.0 || ch <= 0.0 {
                    return;
                }
                let nx = ((x - cx) / cw).clamp(0.0, 1.0) as f32;
                let ny = ((y - cy) / ch).clamp(0.0, 1.0) as f32;
                let mut current = self.data.paint_current.borrow_mut();
                let add = current
                    .last()
                    .map(|(lx, ly)| ((nx - lx).powi(2) + (ny - ly).powi(2)).sqrt() > 0.001)
                    .unwrap_or(true);
                if add {
                    current.push((nx, ny));
                    drop(current);
                    self.canvas.queue_draw();
                }
                return;
            }
            if self.data.dragging.get() && self.data.pixbuf.borrow().is_some() {
                let (lx, ly) = self.data.drag_last.get();
                self.data.drag_last.set((x, y));
                self.data.pan_x.set(self.data.pan_x.get() + (x - lx));
                self.data.pan_y.set(self.data.pan_y.get() + (y - ly));
                self.clamp_image_pan(self.data.target_zoom.get());
                self.canvas.queue_draw();
            }
            return;
        }
        if kind.is_paged() {
            let w = f64::from(self.canvas.allocated_width().max(1));
            let h = f64::from(self.canvas.allocated_height().max(1));
            if self.data.pdf_tool.get() == PdfTool::Ink {
                if let Some((page, _, _)) = self.data.drag_start.get() {
                    if let Some((found_page, px, py, _)) = page_point_from_screen(&self.data, w, h, x, y) {
                        if found_page == page {
                            self.data.drag_current.set(Some((page, px, py)));
                            self.data.ink_points.borrow_mut().push((px, py));
                            self.canvas.queue_draw();
                        }
                    }
                }
                return;
            }
            if let Some((page, _, _)) = self.data.drag_start.get() {
                if let Some((found_page, px, py, _)) = page_point_from_screen(&self.data, w, h, x, y) {
                    if found_page == page {
                        self.data.drag_current.set(Some((page, px, py)));
                        self.canvas.queue_draw();
                    }
                }
            } else if self.data.selecting.get() {
                if let Some((page, _, _)) = self.data.selection_anchor.get() {
                    if let Some((found_page, px, py, _)) = page_point_from_screen(&self.data, w, h, x, y) {
                        if found_page == page {
                            self.data.drag_current.set(Some((page, px, py)));
                            self.canvas.queue_draw();
                        }
                    }
                }
            }
        }
    }

    fn canvas_handle_release(&self, x: f64, y: f64) {
        let kind = self.data.kind.get();
        if matches!(kind, DocumentKind::Sheet | DocumentKind::Csv) {
            if self.data.sheet_scroll_drag.take().is_some() {
                self.canvas.queue_draw();
                return;
            }
            self.data.sheet_dragging.set(false);
            let _ = (x, y);
            return;
        }
        if kind.is_image() {
            if self.data.crop_mode.get() {
                let (_, _, rw, rh) = self.data.crop_rect.get();
                if rw < 0.01 || rh < 0.01 {
                    self.data.crop_rect.set((0.1, 0.1, 0.8, 0.8));
                }
                self.data.crop_start.set(None);
                self.data.crop_move.set(false);
                self.refresh_tools_panel();
                self.canvas.queue_draw();
                return;
            }
            if self.data.paint_mode.get() {
                let points = std::mem::take(&mut *self.data.paint_current.borrow_mut());
                if points.len() >= 2 {
                    let color = self.data.paint_color.get();
                    self.data.paint_strokes.borrow_mut().push(PaintStroke {
                        points,
                        color: image::Rgba([color.0, color.1, color.2, color.3]),
                        width: self.data.paint_width.get(),
                    });
                    self.apply_image_edits();
                }
                self.canvas.queue_draw();
                return;
            }
            self.data.dragging.set(false);
            return;
        }
        if kind.is_paged() {
            let w = f64::from(self.canvas.allocated_width().max(1));
            let h = f64::from(self.canvas.allocated_height().max(1));
            if self.data.selecting.get() {
                self.data.selecting.set(false);
                let anchor = self.data.selection_anchor.get();
                let current = self.data.drag_current.get();
                self.data.selection_anchor.set(None);
                self.data.drag_current.set(None);
                if let (Some((page, x0, y0)), Some((page2, x1, y1))) = (anchor, current) {
                    if page == page2 {
                        let left = x0.min(x1);
                        let right = x0.max(x1);
                        let top = y0.min(y1);
                        let bottom = y0.max(y1);
                        if let Some(text) = self.ensure_page_text(page) {
                            let selected: Vec<TextBox> = text
                                .boxes
                                .into_iter()
                                .filter(|item| {
                                    let cx = item.x + item.w * 0.5;
                                    let cy = item.y + item.h * 0.5;
                                    cx >= left && cx <= right && cy >= top && cy <= bottom
                                })
                                .collect();
                            *self.data.selected_boxes.borrow_mut() = selected;
                            self.data.selection_page.set(page);
                        }
                    }
                }
                self.canvas.queue_draw();
                return;
            }
            let tool = self.data.pdf_tool.get();
            let start = self.data.drag_start.get();
            let current = self.data.drag_current.get();
            if tool == PdfTool::Ink {
                let page = start.map(|(page, _, _)| page);
                let points = std::mem::take(&mut *self.data.ink_points.borrow_mut());
                self.data.drag_start.set(None);
                self.data.drag_current.set(None);
                if let Some(page) = page {
                    if points.len() >= 2 {
                        let wire: Vec<Vec<f64>> = points.iter().map(|(px, py)| vec![*px, *py]).collect();
                        let color = rgba_color(self.data.annotation_color.get());
                        if self.pdf_direct_tool(
                            "annot.add",
                            json!({
                                "page": page + 1,
                                "author": "Finn Viewer",
                                "type": "ink",
                                "strokes": [wire],
                                "color": color,
                                "width": 2.0
                            }),
                        ) {}
                    }
                }
                self.canvas.queue_draw();
                return;
            }
            self.data.drag_start.set(None);
            self.data.drag_current.set(None);
            if let (Some((page, x0, y0)), Some((page2, x1, y1))) = (start, current) {
                if page == page2 {
                    let rx = x0.min(x1);
                    let ry = y0.min(y1);
                    let rw = (x1 - x0).abs();
                    let rh = (y1 - y0).abs();
                    self.perform_pdf_tool(tool, page, rx, ry, rw, rh, (x1, y1));
                }
            }
            let _ = (x, y, w, h);
            self.canvas.queue_draw();
        }
    }

    fn perform_pdf_tool(
        &self,
        tool: PdfTool,
        page: usize,
        rx: f64,
        ry: f64,
        rw: f64,
        rh: f64,
        end: (f64, f64),
    ) {
        if !self.settings_action_enabled() {
            return;
        }
        let color = rgba_color(self.data.annotation_color.get());
        let rect_array = json!([rx, ry, rx + rw, ry + rh]);
        let small = rw < 2.0 || rh < 2.0;
        match tool {
            PdfTool::Select | PdfTool::Ink => {}
            PdfTool::Note => {
                if small {
                    let Some(text) = ask_text(&self.window, "Note", "Note text:", "") else {
                        return;
                    };
                    if text.trim().is_empty() {
                        return;
                    }
                    self.pdf_direct_tool(
                        "annot.add",
                        json!({
                            "page": page + 1,
                            "author": "Finn Viewer",
                            "type": "note",
                            "at": [rx, ry],
                            "contents": text
                        }),
                    );
                }
            }
            PdfTool::Redact => {
                if !small {
                    self.data.redact_marks.borrow_mut().push((page, (rx, ry, rw, rh)));
                    self.refresh_tools_panel();
                    self.canvas.queue_draw();
                }
            }
            PdfTool::Highlight | PdfTool::Underline | PdfTool::Strikeout => {
                if small {
                    return;
                }
                let kind = match tool {
                    PdfTool::Highlight => "highlight",
                    PdfTool::Underline => "underline",
                    _ => "strikeout",
                };
                let quad = json!([rx, ry, rx + rw, ry, rx + rw, ry + rh, rx, ry + rh]);
                self.pdf_direct_tool(
                    "annot.add",
                    json!({
                        "page": page + 1,
                        "author": "Finn Viewer",
                        "type": kind,
                        "quads": [quad],
                        "color": color
                    }),
                );
            }
            PdfTool::Rect | PdfTool::Oval => {
                if small {
                    return;
                }
                let kind = if tool == PdfTool::Oval { "oval" } else { "rectangle" };
                self.pdf_direct_tool(
                    "annot.add",
                    json!({
                        "page": page + 1,
                        "author": "Finn Viewer",
                        "type": kind,
                        "rect": rect_array,
                        "color": color,
                        "width": 2.0,
                        "fill": color,
                        "fill_opacity": 0.3
                    }),
                );
            }
            PdfTool::Line | PdfTool::Arrow => {
                if small {
                    return;
                }
                let kind = if tool == PdfTool::Arrow { "arrow" } else { "line" };
                self.pdf_direct_tool(
                    "annot.add",
                    json!({
                        "page": page + 1,
                        "author": "Finn Viewer",
                        "type": kind,
                        "from": [rx, ry],
                        "to": [end.0, end.1],
                        "color": color,
                        "width": 2.0
                    }),
                );
            }
            PdfTool::TextBox => {
                let Some(text) = ask_text(&self.window, "Text box", "Text:", "") else {
                    return;
                };
                if text.trim().is_empty() {
                    return;
                }
                let width = if small { 180.0 } else { rw };
                let height = if small { 36.0 } else { rh };
                self.pdf_direct_tool(
                    "annot.add",
                    json!({
                        "page": page + 1,
                        "author": "Finn Viewer",
                        "type": "textbox",
                        "rect": [rx, ry, rx + width, ry + height],
                        "contents": text,
                        "color": "#1B1E22"
                    }),
                );
            }
            PdfTool::Signature => {
                let Some(path) = signature_pad_dialog(&self.window) else {
                    return;
                };
                let width = if small { 160.0 } else { rw };
                let height = if small { 60.0 } else { rh };
                let result = self.pdf_direct_tool(
                    "annot.stamp_image",
                    json!({
                        "page": page + 1,
                        "author": "Finn Viewer",
                        "path": path.to_string_lossy(),
                        "rect": [rx, ry, rx + width, ry + height],
                        "name": "Signature"
                    }),
                );
                let _ = fs::remove_file(&path);
                let _ = result;
            }
        }
    }

    fn open_search(&self) {
        self.data.search_open.set(!self.data.search_open.get());
        let open = self.data.search_open.get();
        self.search_bar.set_visible(open);
        if open {
            reveal(&self.search_bar);
            self.search_entry.grab_focus();
        }
    }

    fn close_search(&self) {
        self.data.search_open.set(false);
        self.search_bar.set_visible(false);
        *self.data.search_highlight.borrow_mut() = None;
        self.data.search_hits.borrow_mut().clear();
        self.data.search_index.set(-1);
        self.canvas.queue_draw();
    }

    fn run_search(&self) {
        let query = self.search_entry.text().trim().to_string();
        *self.data.search_query.borrow_mut() = query.clone();
        self.data.search_hits.borrow_mut().clear();
        self.data.search_index.set(-1);
        *self.data.search_highlight.borrow_mut() = None;
        if query.is_empty() {
            self.search_status.set_text("");
            self.canvas.queue_draw();
            return;
        }
        let kind = self.data.kind.get();
        if kind.is_paged() {
            let count = self.data.pages.borrow().len();
            let lower = query.to_lowercase();
            let mut hits = Vec::new();
            for page in 0..count.min(400) {
                let Some(text) = self.ensure_page_text(page) else {
                    continue;
                };
                let mut found_boxes = false;
                for item in &text.boxes {
                    if item.text.to_lowercase().contains(&lower) {
                        found_boxes = true;
                        hits.push(SearchHit {
                            page,
                            rect: Some((item.x, item.y, item.w, item.h)),
                        });
                        if hits.len() >= 2000 {
                            break;
                        }
                    }
                }
                if !found_boxes && text.text.to_lowercase().contains(&lower) {
                    hits.push(SearchHit {
                        page,
                        rect: None,
                    });
                }
                if hits.len() >= 2000 {
                    break;
                }
            }
            *self.data.search_hits.borrow_mut() = hits;
        } else {
            let buffer = self.text_view.buffer().expect("text view buffer");
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).unwrap_or_default();
            let lower = text.to_lowercase();
            let needle = query.to_lowercase();
            let mut hits = Vec::new();
            let mut offset = 0usize;
            let mut char_offset = 0usize;
            while let Some(pos) = lower[offset..].find(&needle) {
                let start = offset + pos;
                char_offset += lower[offset..start].chars().count();
                hits.push(SearchHit {
                    page: char_offset,
                    rect: None,
                });
                char_offset += needle.chars().count();
                offset = start + needle.len().max(1);
                if hits.len() >= 2000 {
                    break;
                }
            }
            *self.data.search_hits.borrow_mut() = hits;
        }
        let count = self.data.search_hits.borrow().len();
        if count > 0 {
            self.data.search_index.set(0);
            self.search_status.set_text(&format!("1 of {count}"));
            self.apply_search_step();
        } else {
            self.search_status.set_text("No matches");
        }
    }

    fn step_search(&self, delta: isize) {
        let count = self.data.search_hits.borrow().len() as isize;
        if count <= 0 {
            return;
        }
        let current = self.data.search_index.get();
        let next = (current + delta).rem_euclid(count);
        self.data.search_index.set(next);
        self.search_status
            .set_text(&format!("{} of {count}", next + 1));
        self.apply_search_step();
    }

    fn apply_search_step(&self) {
        let index = self.data.search_index.get();
        if index < 0 {
            return;
        }
        let Some(hit) = self.data.search_hits.borrow().get(index as usize).cloned() else {
            return;
        };
        let kind = self.data.kind.get();
        if kind.is_paged() {
            self.go_to_page(hit.page);
            *self.data.search_highlight.borrow_mut() = Some(hit);
            self.canvas.queue_draw();
        } else {
            let buffer = self.text_view.buffer().expect("text view buffer");
            let needle_len = self.data.search_query.borrow().chars().count() as i32;
            let start = hit.page as i32;
            let mut start_iter = buffer.iter_at_offset(start);
            let mut end_iter = buffer.iter_at_offset(start + needle_len);
            buffer.select_range(&start_iter, &end_iter);
            self.text_view
                .scroll_to_iter(&mut start_iter, 0.15, false, 0.0, 0.0);
            let _ = &mut end_iter;
        }
    }
}

impl AppState {
    fn print_current(&self) {
        let kind = self.data.kind.get();
        let pixbuf: Option<gtk::gdk_pixbuf::Pixbuf> = if kind.is_image() {
            let rendered = self
                .data
                .rendered
                .borrow()
                .clone()
                .or_else(|| self.data.pixbuf.borrow().clone());
            rendered.and_then(|pb| {
                let mut rgba = image_edit::pixbuf_to_rgba(&pb)?;
                if self.data.crop_mode.get() {
                    rgba = image_edit::crop_normalized(&rgba, self.data.crop_rect.get());
                }
                let view = image_edit::transform_view(
                    &rgba,
                    self.data.rotation.get(),
                    self.data.flip_h.get(),
                    self.data.flip_v.get(),
                );
                image_edit::rgba_to_pixbuf(&view)
            })
        } else if kind.is_paged() {
            self.data
                .page_images
                .borrow()
                .iter()
                .find(|(page, _)| *page == self.data.current_page.get())
                .map(|(_, pixbuf)| pixbuf.clone())
        } else {
            None
        };
        let Some(pixbuf) = pixbuf else {
            show_message(&self.window, "Print", "There is no page or image to print.", MessageType::Info);
            return;
        };
        let operation = gtk::PrintOperation::new();
        let name = self
            .data
            .path
            .borrow()
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or("Viewer")
            .to_string();
        operation.set_job_name(&format!("{name} - Viewer"));
        operation.set_n_pages(1);
        operation.connect_draw_page(move |operation, context, _page| {
            let Some(cr) = context.cairo_context() else {
                return;
            };
            let page_w = context.width();
            let page_h = context.height();
            let _ = operation;
            cr.set_source_rgb(1.0, 1.0, 1.0);
            let _ = cr.paint();
            let iw = f64::from(pixbuf.width()).max(1.0);
            let ih = f64::from(pixbuf.height()).max(1.0);
            let margin = (page_w.min(page_h) * 0.03).max(8.0);
            let scale = ((page_w - margin * 2.0) / iw)
                .min((page_h - margin * 2.0) / ih)
                .max(0.01);
            let draw_w = iw * scale;
            let draw_h = ih * scale;
            cr.translate((page_w - draw_w) * 0.5, (page_h - draw_h) * 0.5);
            cr.scale(scale, scale);
            cr.set_source_pixbuf(&pixbuf, 0.0, 0.0);
            let _ = cr.paint();
        });
        if let Err(error) = operation.run(
            gtk::PrintOperationAction::PrintDialog,
            Some(&self.window),
        ) {
            show_message(&self.window, "Print failed", &error.to_string(), MessageType::Error);
        }
    }

    fn open_dialog(&self) {
        let extensions = [
            "pdf", "png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "svg", "svgz",
            "docx", "docm", "doc", "odt", "rtf", "xlsx", "xlsm", "ods", "pptx", "ppt", "pot",
            "pps", "txt", "log", "md", "markdown", "html", "htm", "csv", "tsv", "epub", "mp4",
            "mkv", "webm", "mov", "avi", "m4v", "ogv",
        ];
        let paths = choose_open_files(
            &self.window,
            "Open document",
            "Documents and images",
            &extensions,
            false,
        );
        if let Some(path) = paths.first() {
            self.open_path_in_tab(path.clone());
        }
    }

    fn toggle_two_page(&self) {
        if !self.data.kind.get().is_paged() {
            return;
        }
        let enable = !self.data.two_page.get();
        self.data.two_page.set(enable);
        if enable {
            let current = self.data.current_page.get();
            if current % 2 == 1 {
                self.data.current_page.set(current - 1);
            }
        }
        self.data.doc_zoom.set(1.0);
        self.render_engine_pages();
        self.update_nav_controls();
    }
}

fn install_css(window: &gtk::Window) {
    let build = |pref: &preferences::Preferences| -> String {
        let accent = pref.accent.as_deref().unwrap_or("#007BFF");
        if pref.dark {
            format!(
                r#"
.viewer-topbar {{
    background-color: rgba(22, 25, 34, 0.22);
    border-bottom: 1px solid rgba(255, 255, 255, 0.09);
    border-top-left-radius: 12px;
    border-top-right-radius: 12px;
}}
.viewer-sidebar-panel {{
    background-color: rgba(11, 13, 18, 0.34);
    border-right: 1px solid rgba(255, 255, 255, 0.10);
    border-bottom-left-radius: 12px;
}}
.viewer-tools-panel {{
    background-color: rgba(11, 13, 18, 0.34);
    border-left: 1px solid rgba(255, 255, 255, 0.10);
    border-bottom-right-radius: 12px;
}}
.viewer-tabstrip {{
    background-color: rgba(22, 25, 34, 0.28);
    border-bottom: 1px solid rgba(255, 255, 255, 0.07);
    padding: 4px 12px;
}}
.viewer-tab {{
    background: transparent;
    color: #9EA6B5;
    border: none;
    border-radius: 6px;
    padding: 4px 10px;
    min-height: 24px;
    font-size: 12px;
    font-weight: 500;
}}
.viewer-tab:hover {{ background-color: rgba(255, 255, 255, 0.07); }}
.viewer-tab.active {{ background-color: #223B61; color: #DCEBFF; }}
.viewer-app-icon {{ font-size: 14px; color: #007BFF; padding: 0 4px; }}
.viewer-title {{ font-size: 16px; font-weight: 600; color: #F2F4F8; }}
.viewer-dims {{ font-size: 12px; color: #868E9B; }}
.viewer-icon-btn {{
    background: transparent;
    border: none;
    border-radius: 6px;
    min-height: 28px;
    min-width: 28px;
    padding: 2px;
    color: #F2F4F8;
}}
.viewer-icon-btn:hover {{ background-color: rgba(255, 255, 255, 0.10); }}
.viewer-pill-group {{
    background-color: rgba(28, 32, 43, 0.92);
    border: 1px solid rgba(255, 255, 255, 0.11);
    border-radius: 999px;
    padding: 3px 4px;
}}
.viewer-pill-group .viewer-btn {{
    min-height: 26px;
    min-width: 26px;
    padding: 0 6px;
    font-size: 12px;
    border-radius: 999px;
    background-color: rgba(255, 255, 255, 0.10);
    border: 1px solid rgba(255, 255, 255, 0.12);
    color: #F2F4F8;
}}
.viewer-pill-group .viewer-btn:hover {{ background-color: rgba(255, 255, 255, 0.18); }}
.viewer-pill-label {{ font-size: 12px; color: #9EA6B5; padding: 0 6px; }}
.viewer-btn {{
    background: transparent;
    border: none;
    border-radius: 6px;
    min-height: 28px;
    min-width: 28px;
    padding: 0 8px;
    font-size: 13px;
    font-weight: 500;
    color: #F2F4F8;
    box-shadow: none;
}}
.viewer-btn:hover {{ background-color: rgba(255, 255, 255, 0.10); }}
.viewer-btn:disabled {{ opacity: 0.38; }}
.viewer-btn.accent {{ background-color: {accent}; color: #FFFFFF; }}
.viewer-btn.active {{ background-color: #223B61; color: #DCEBFF; }}
.viewer-page-entry {{
    min-height: 22px;
    min-width: 34px;
    padding: 0 4px;
    border-radius: 999px;
    border: none;
    background-color: rgba(255, 255, 255, 0.12);
    color: #F2F4F8;
}}
.viewer-searchbar {{
    background-color: #161922;
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 12px;
    padding: 4px 8px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.28);
}}
.viewer-notice {{
    background-color: rgba(22, 25, 34, 0.94);
    border-radius: 12px;
    padding: 24px 28px;
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.32);
}}
.viewer-notice-title {{ font-size: 16px; font-weight: 600; color: #F2F4F8; }}
.viewer-notice-body {{ font-size: 14px; color: #9EA6B5; }}
.viewer-info {{
    background-color: #161922;
    border-radius: 12px;
    padding: 14px 16px;
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.30);
}}
.viewer-info label {{ font-size: 12px; color: #F2F4F8; }}
.viewer-tools {{
    background-color: transparent;
    padding: 12px 14px;
}}
.viewer-tools label {{ font-size: 13px; color: #F2F4F8; }}
.viewer-section-title {{ font-size: 11px; font-weight: 600; color: #9EA6B5; margin-top: 4px; }}
.viewer-panel-hint {{ font-size: 11px; color: #868E9B; }}
.viewer-sidebar-head {{ font-size: 11px; font-weight: 600; color: #9EA6B5; padding: 12px 14px 6px 14px; }}
.viewer-thumb {{
    background: transparent;
    border: 1px solid transparent;
    border-radius: 8px;
    padding: 6px;
    margin: 2px 4px;
}}
.viewer-thumb:hover {{ background-color: rgba(255, 255, 255, 0.07); }}
.viewer-thumb.active {{ background-color: #223B61; border-color: {accent}; }}
.viewer-thumb-label {{ font-size: 11px; color: #9EA6B5; }}
.viewer-thumb-label.active {{ color: #DCEBFF; font-weight: 600; }}
.viewer-tools button {{ margin: 1px 0; }}
.viewer-gallery-strip {{
    background-color: #111319;
    border-top: 1px solid rgba(255, 255, 255, 0.09);
    padding: 8px 12px;
}}
.viewer-gallery-thumb {{
    background: transparent;
    border: 2px solid transparent;
    border-radius: 8px;
    padding: 2px;
    min-height: 68px;
    min-width: 96px;
}}
.viewer-gallery-thumb:hover {{ background-color: rgba(255, 255, 255, 0.08); }}
.viewer-gallery-thumb.active {{ border-color: {accent}; background-color: #223B61; }}
.viewer-gallery-nav {{
    background-color: rgba(255, 255, 255, 0.08);
    border: none;
    border-radius: 999px;
    min-height: 26px;
    min-width: 26px;
    padding: 0 6px;
    color: #F2F4F8;
}}
.viewer-stage-nav {{
    background-color: rgba(22, 25, 34, 0.88);
    border: 1px solid rgba(255, 255, 255, 0.22);
    border-radius: 999px;
    min-height: 38px;
    min-width: 38px;
    padding: 0;
    font-size: 19px;
    font-weight: 700;
    color: #FFFFFF;
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.34);
}}
.viewer-stage-nav:hover {{ background-color: #1C202B; }}
.viewer-video-dock {{
    background-color: #0B0E14;
    border-top: 1px solid rgba(255, 255, 255, 0.09);
    border-bottom-left-radius: 12px;
    border-bottom-right-radius: 12px;
    padding: 6px 16px;
}}
.viewer-video-dock label {{ color: #E6EDF5; font-size: 12px; }}
.viewer-dock-btn {{
    background-color: rgba(255, 255, 255, 0.08);
    background-image: none;
    border: none;
    box-shadow: none;
    outline: none;
    border-radius: 999px;
    min-height: 30px;
    min-width: 30px;
    padding: 0 8px;
    color: #F2F4F8;
}}
.viewer-dock-btn:hover {{ background-color: rgba(255, 255, 255, 0.10); }}
.viewer-dock-btn.active {{ background-color: #007BFF; color: #FFFFFF; }}
.viewer-video-dock scale trough {{ background-color: rgba(255, 255, 255, 0.22); min-height: 4px; border-radius: 4px; }}
.viewer-video-dock scale highlight {{ background-color: #007BFF; min-height: 4px; border-radius: 4px; }}
.viewer-video-dock scale slider {{ background-color: #FFFFFF; min-height: 12px; min-width: 12px; border-radius: 999px; }}

.viewer-video-dock .viewer-dock-btn {{
    min-height: 32px;
    min-width: 32px;
    padding: 0 11px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.10);
    background-color: rgba(255, 255, 255, 0.08);
    color: #E6EDF5;
    font-size: 12px;
    box-shadow: none;
}}
.viewer-video-dock .viewer-dock-btn:hover {{ background-color: rgba(255, 255, 255, 0.16); }}
.viewer-video-dock .viewer-dock-btn.active {{ background-color: #0A7CFF; border-color: #0A7CFF; color: #FFFFFF; }}
.viewer-video-dock .viewer-dock-play {{
    min-width: 34px;
    min-height: 34px;
    padding: 0;
    background-color: #F5F7FA;
    border-color: transparent;
    color: #0B0E14;
    font-size: 13px;
}}
.viewer-video-dock .viewer-dock-play:hover {{ background-color: #FFFFFF; }}
.viewer-video-dock .viewer-dock-time {{ color: #C9D2DE; font-size: 12px; padding: 0 4px; }}
.viewer-video-dock .viewer-video-seek {{ padding: 0 4px; }}
.viewer-video-dock scale trough {{ min-height: 4px; border-radius: 999px; }}
.viewer-video-dock scale highlight {{ min-height: 4px; border-radius: 999px; }}

.viewer-player-settings {{
    background-color: rgba(27, 31, 41, 0.985);
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 12px;
    box-shadow: 0 14px 36px rgba(0, 0, 0, 0.46), 0 2px 8px rgba(0, 0, 0, 0.24);
    color: #F2F4F8;
}}
.viewer-player-header {{
    padding: 14px 16px 10px 16px;
    border-bottom: 1px solid rgba(255, 255, 255, 0.09);
}}
.viewer-player-title {{ font-size: 16px; font-weight: 700; color: #F2F4F8; }}
.viewer-player-close {{
    min-height: 24px; min-width: 24px; padding: 0; font-size: 16px;
    color: #9EA6B5; background-color: transparent; border: none; box-shadow: none;
}}
.viewer-player-close:hover {{ background-color: rgba(255, 255, 255, 0.10); }}
.viewer-player-body {{ padding: 12px 16px 16px 16px; }}
.viewer-player-section {{
    font-size: 10px; font-weight: 700; letter-spacing: 0.08em;
    color: #8E98A8; margin-top: 4px;
}}
.viewer-player-row {{ min-height: 34px; }}
.viewer-player-label {{ font-size: 12px; color: #C6CEDB; }}
.viewer-player-value {{ font-size: 12px; color: #8E98A8; }}
.viewer-player-icon {{ font-size: 12px; color: #9EA6B5; }}
.viewer-player-slider trough {{ background-color: rgba(255, 255, 255, 0.18); min-height: 4px; border-radius: 999px; }}
.viewer-player-slider highlight {{ background-color: #3B9BFF; min-height: 4px; border-radius: 999px; }}
.viewer-player-slider slider {{ background-color: #3B9BFF; border: none; min-width: 13px; min-height: 13px; border-radius: 999px; }}
.viewer-select-btn {{
    background-color: rgba(255, 255, 255, 0.07); border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 8px; padding: 5px 10px; min-height: 28px;
    color: #F2F4F8; font-size: 12px; box-shadow: none;
}}
.viewer-select-btn:hover {{ background-color: rgba(255, 255, 255, 0.12); }}
.viewer-select-btn label {{ color: #F2F4F8; font-size: 12px; }}
.viewer-select-chevron {{ color: #9EA6B5; font-size: 11px; }}
.viewer-select-btn:disabled {{ opacity: 0.45; }}
.viewer-segment-group {{ background-color: rgba(255, 255, 255, 0.07); border-radius: 8px; padding: 2px; }}
.viewer-player-settings .viewer-segment {{
    background-color: transparent; border: 1px solid transparent; border-radius: 6px;
    padding: 4px 8px; min-height: 24px; min-width: 40px; color: #C6CEDB;
    font-size: 11px; box-shadow: none;
}}
.viewer-player-settings .viewer-segment:hover {{ background-color: rgba(255, 255, 255, 0.10); }}
.viewer-player-settings .viewer-segment.active {{ background-color: #3B9BFF; border-color: #3B9BFF; }}
.viewer-player-settings .viewer-segment.active label {{ color: #FFFFFF; }}
.viewer-player-switch slider {{
    min-width: 16px; min-height: 16px; border-radius: 999px;
    background-color: #FFFFFF; border: 1px solid rgba(0, 0, 0, 0.12);
}}
.viewer-player-switch trough {{ background-color: rgba(255, 255, 255, 0.20); border-radius: 999px; }}
.viewer-player-switch:checked trough {{ background-color: #3B9BFF; }}
.viewer-text-view {{
    background-color: rgba(17, 19, 25, 0.96);
    color: #E6EDF5;
    font-family: Fixel Display;
    font-size: 14px;
}}
.viewer-text-view text {{ background-color: rgba(17, 19, 25, 0.96); color: #E6EDF5; }}
.viewer-text-view selection {{ background-color: rgba(0, 123, 255, 0.40); color: #FFFFFF; }}
.viewer-text-view.viewer-paper-sepia {{ background-color: #F2E8D5; color: #3A2E22; }}
.viewer-text-view.viewer-paper-sepia text {{ background-color: #F2E8D5; color: #3A2E22; }}
.viewer-text-view.viewer-paper-light {{ background-color: #FFFFFF; color: #14181F; }}
.viewer-text-view.viewer-paper-light text {{ background-color: #FFFFFF; color: #14181F; }}
.viewer-text-view.viewer-paper-dark {{ background-color: #111319; color: #E6EDF5; }}
.viewer-text-view.viewer-paper-dark text {{ background-color: #111319; color: #E6EDF5; }}
.viewer-tree-view {{
    background-color: #111319;
    color: #E6EDF5;
    font-size: 13px;
}}
.viewer-tree-view:selected {{ background-color: rgba(0, 123, 255, 0.40); color: #FFFFFF; }}

.viewer-rail-scroll, .viewer-rail-scroll viewport {{ background-color: transparent; }}
.viewer-btn, .viewer-icon-btn, .viewer-swatch-btn, .viewer-tools-btn {{
    background-image: none; box-shadow: none; border-image: none; text-shadow: none; outline: none;
}}
.viewer-btn:focus, .viewer-icon-btn:focus, .viewer-swatch-btn:focus {{ outline: none; box-shadow: none; }}
.viewer-swatch-btn {{
    background: transparent; border: 2px solid transparent; border-radius: 999px; padding: 2px; min-width: 28px; min-height: 28px;
}}
.viewer-swatch-btn:hover {{ background-color: rgba(255, 255, 255, 0.08); }}
.viewer-swatch-btn.active {{ border-color: #007BFF; background-color: rgba(0, 123, 255, 0.18); }}
.viewer-slider trough {{ background-color: rgba(255, 255, 255, 0.14); min-height: 4px; border-radius: 4px; border: none; }}
.viewer-slider highlight {{ background-color: #007BFF; min-height: 4px; border-radius: 4px; }}
.viewer-slider slider {{ background-color: #FFFFFF; border: 1px solid rgba(0, 0, 0, 0.18); min-height: 14px; min-width: 14px; border-radius: 999px; box-shadow: 0 1px 3px rgba(0, 0, 0, 0.25); }}
.viewer-tree-view, .viewer-tree-view.view {{ background-color: #111319; color: #E6EDF5; }}
.viewer-tree-view button {{ background-image: none; box-shadow: none; border: none; background-color: transparent; color: #E6EDF5; }}
.viewer-text-view, .viewer-text-view text {{ font-family: Fixel Display; }}
menu, .menu {{ background-color: #161922; border: 1px solid rgba(255, 255, 255, 0.12); border-radius: 12px; padding: 5px; }}
menuitem {{ background-color: transparent; border-radius: 6px; padding: 5px 12px; color: #F2F4F8; font-size: 13px; }}
menuitem:hover {{ background-color: #223B61; color: #DCEBFF; }}
dialog, messagedialog, .background {{ background-color: #161922; color: #F2F4F8; }}
dialog button, messagedialog button {{ background-image: none; box-shadow: none; border: 1px solid rgba(255, 255, 255, 0.14); border-radius: 6px; padding: 5px 12px; background-color: rgba(255, 255, 255, 0.08); color: #F2F4F8; }}
dialog button:hover, messagedialog button:hover {{ background-color: rgba(255, 255, 255, 0.14); }}
entry, dialog entry, messagedialog entry {{ background-image: none; box-shadow: none; border: 1px solid rgba(255, 255, 255, 0.14); border-radius: 6px; background-color: #1C202B; color: #F2F4F8; min-height: 28px; padding: 0 8px; }}
entry:focus {{ border-color: #007BFF; }}
combobox button, combobox box {{ background-image: none; box-shadow: none; border: 1px solid rgba(255, 255, 255, 0.14); border-radius: 6px; background-color: #1C202B; color: #F2F4F8; }}
checkbutton check {{ background-image: none; box-shadow: none; border: 1px solid rgba(255, 255, 255, 0.20); border-radius: 4px; background-color: #1C202B; }}
checkbutton check:checked {{ background-color: #007BFF; border-color: #007BFF; color: white; }}
.viewer-reader-bar {{
    background-color: rgba(255, 255, 255, 0.96);
    border: 1px solid rgba(0, 0, 0, 0.08);
    border-radius: 999px;
    padding: 4px 6px;
    box-shadow: 0 4px 14px rgba(0, 0, 0, 0.12);
}}
.viewer-reader-bar .viewer-btn {{
    min-height: 26px;
    min-width: 26px;
    padding: 0 6px;
    font-size: 12px;
    border-radius: 999px;
    background-color: #D3E0F2;
    border: 1px solid #B5C6DD;
    color: #0F141A;
    font-weight: 600;
}}
.viewer-reader-bar .viewer-btn:hover {{ background-color: #C3D4EB; }}
.viewer-reader-label {{ font-size: 11px; font-weight: 600; color: #0F141A; padding: 0 6px; }}
.viewer-reader-progress trough {{ background-color: #E3E7EE; border-radius: 999px; min-height: 3px; border: none; }}
.viewer-reader-progress progress {{ background-color: #007BFF; border-radius: 999px; min-height: 3px; }}
.viewer-present-bar {{
    background-color: rgba(16, 19, 27, 0.86);
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: 999px;
    padding: 8px 12px;
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.42);
}}
.viewer-present-bar .viewer-btn {{
    background-color: rgba(255, 255, 255, 0.10);
    background-image: none;
    border: none;
    border-radius: 999px;
    box-shadow: none;
    color: #F2F4F8;
    min-height: 26px;
    min-width: 26px;
    padding: 0 8px;
}}
.viewer-present-bar .viewer-btn:hover {{ background-color: rgba(255, 255, 255, 0.12); }}
.viewer-present-label {{ color: #F2F4F8; font-size: 12px; font-weight: 600; min-width: 40px; }}
.viewer-present-btn {{ color: inherit; }}
.viewer-thumb {{ border-width: 2px; }}

.viewer-tools .viewer-btn {{ background-color: rgba(255, 255, 255, 0.06); border: 1px solid rgba(255, 255, 255, 0.10); padding: 4px 8px; }}
.viewer-tools .viewer-btn:hover {{ background-color: rgba(255, 255, 255, 0.12); }}
.viewer-tools .viewer-btn.active {{ background-color: rgba(0, 123, 255, 0.28); border-color: #007BFF; color: #DCEBFF; }}
.viewer-rail-scroll scrollbar slider {{ background-color: rgba(255, 255, 255, 0.20); min-width: 6px; border-radius: 3px; min-height: 24px; }}
.viewer-rail-scroll scrollbar trough {{ background-color: transparent; }}

.viewer-round-btn {{
    border-radius: 999px;
    min-height: 28px;
    min-width: 28px;
    padding: 0 9px;
    font-weight: 600;
    background-color: rgba(255, 255, 255, 0.10);
    border: 1px solid rgba(255, 255, 255, 0.12);
    color: #F2F4F8;
}}
.viewer-round-btn:hover {{ background-color: rgba(255, 255, 255, 0.18); }}
.viewer-round-btn.active {{
    background-color: rgba(0, 123, 255, 0.38);
    border-color: #4D9FFF;
    color: #DCEBFF;
}}
.viewer-reader-bar .viewer-round-btn {{
    background-color: #D3E0F2;
    border: 1px solid #B5C6DD;
    color: #0F141A;
}}
.viewer-reader-bar .viewer-round-btn:hover {{ background-color: #C3D4EB; }}
.viewer-present-bar .viewer-round-btn {{
    background-color: rgba(255, 255, 255, 0.12);
    border: 1px solid rgba(255, 255, 255, 0.12);
    color: #F2F4F8;
}}
.viewer-present-corner {{
    background-color: rgba(16, 19, 27, 0.62);
    border: 1px solid rgba(255, 255, 255, 0.16);
    color: #FFFFFF;
    min-height: 32px;
    min-width: 32px;
    padding: 0;
}}
.viewer-present-corner:hover {{ background-color: rgba(16, 19, 27, 0.82); }}
.viewer-tools-btn label {{ color: #0F141A; font-weight: 700; }}
scrollbar button {{
    -gtk-icon-source: none;
    min-width: 0;
    min-height: 0;
    padding: 0;
    margin: 0;
    border: none;
    background: transparent;
    box-shadow: none;
}}
scrollbar.vertical {{
    -GtkScrollbar-has-backward-stepper: false;
    -GtkScrollbar-has-forward-stepper: false;
}}
scrollbar.horizontal {{
    -GtkScrollbar-has-backward-stepper: false;
    -GtkScrollbar-has-forward-stepper: false;
}}
scrollbar slider {{
    min-width: 6px;
    min-height: 24px;
    border-radius: 999px;
}}


.viewer-pill-group {{
    background: transparent;
    background-image: none;
    border: none;
    border-radius: 0;
    box-shadow: none;
    padding: 0;
    outline: none;
}}
.viewer-pill-group .viewer-btn {{
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: 8px;
    box-shadow: none;
    padding: 0 9px;
    min-height: 28px;
    min-width: 28px;
    font-weight: 600;
}}
.viewer-pill-group .viewer-btn:hover {{ background-color: rgba(127, 127, 127, 0.16); }}
.viewer-pill-group .viewer-btn.active {{ background-color: rgba(0, 123, 255, 0.24); }}
.viewer-flat-btn {{
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: 8px;
    box-shadow: none;
    padding: 0 9px;
    min-height: 28px;
    min-width: 28px;
}}
.viewer-flat-btn:hover {{ background-color: rgba(127, 127, 127, 0.16); }}
"#
            )
        } else {
            format!(
                r#"
.viewer-topbar {{
    background-color: rgba(251, 251, 253, 0.22);
    border-bottom: 1px solid rgba(0, 0, 0, 0.07);
    border-top-left-radius: 12px;
    border-top-right-radius: 12px;
}}
.viewer-sidebar-panel {{
    background-color: rgba(251, 251, 253, 0.36);
    border-right: 1px solid rgba(0, 0, 0, 0.08);
    border-bottom-left-radius: 12px;
}}
.viewer-tools-panel {{
    background-color: rgba(251, 251, 253, 0.36);
    border-left: 1px solid rgba(0, 0, 0, 0.08);
    border-bottom-right-radius: 12px;
}}
.viewer-tabstrip {{
    background-color: rgba(251, 251, 253, 0.28);
    border-bottom: 1px solid rgba(0, 0, 0, 0.06);
    padding: 4px 12px;
}}
.viewer-tab {{
    background: transparent;
    color: #525866;
    border: none;
    border-radius: 6px;
    padding: 4px 10px;
    min-height: 24px;
    font-size: 12px;
    font-weight: 500;
}}
.viewer-tab:hover {{ background-color: rgba(0, 0, 0, 0.05); }}
.viewer-tab.active {{ background-color: #DCEBFF; color: #0056B3; }}
.viewer-app-icon {{ font-size: 14px; color: #007BFF; padding: 0 4px; }}
.viewer-title {{ font-size: 16px; font-weight: 600; color: #0F141A; }}
.viewer-dims {{ font-size: 12px; color: #868E9B; }}
.viewer-icon-btn {{
    background: transparent;
    border: none;
    border-radius: 6px;
    min-height: 28px;
    min-width: 28px;
    padding: 2px;
    color: #0F141A;
}}
.viewer-icon-btn:hover {{ background-color: rgba(0, 0, 0, 0.06); }}
.viewer-pill-group {{
    background-color: #FFFFFF;
    border: 1px solid rgba(0, 0, 0, 0.08);
    border-radius: 999px;
    padding: 3px 4px;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.06);
}}
.viewer-pill-group .viewer-btn {{
    min-height: 26px;
    min-width: 26px;
    padding: 0 6px;
    font-size: 12px;
    border-radius: 999px;
    background-color: #EEF1F5;
    border: 1px solid #D8DEE7;
    color: #0F141A;
    font-weight: 600;
}}
.viewer-pill-group .viewer-btn:hover {{ background-color: #E2E8F0; }}
.viewer-pill-label {{ font-size: 12px; color: #525866; padding: 0 6px; }}
.viewer-btn {{
    background: transparent;
    border: none;
    border-radius: 6px;
    min-height: 28px;
    min-width: 28px;
    padding: 0 8px;
    font-size: 13px;
    font-weight: 500;
    color: #0F141A;
    box-shadow: none;
}}
.viewer-btn:hover {{ background-color: rgba(0, 0, 0, 0.06); }}
.viewer-btn:disabled {{ opacity: 0.38; }}
.viewer-btn.accent {{ background-color: {accent}; color: #FFFFFF; }}
.viewer-btn.active {{ background-color: #DCEBFF; color: #0056B3; }}
.viewer-page-entry {{
    min-height: 22px;
    min-width: 34px;
    padding: 0 4px;
    border-radius: 999px;
    border: none;
    background-color: #EEF3FF;
    color: #0056B3;
}}
.viewer-searchbar {{
    background-color: #FFFFFF;
    border: 1px solid rgba(0, 0, 0, 0.08);
    border-radius: 12px;
    padding: 4px 8px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.12);
}}
.viewer-notice {{
    background-color: rgba(255, 255, 255, 0.96);
    border-radius: 12px;
    padding: 24px 28px;
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.12);
}}
.viewer-notice-title {{ font-size: 16px; font-weight: 600; color: #0F141A; }}
.viewer-notice-body {{ font-size: 14px; color: #525866; }}
.viewer-info {{
    background-color: #FFFFFF;
    border-radius: 12px;
    padding: 14px 16px;
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.12);
}}
.viewer-info label {{ font-size: 12px; color: #0F141A; }}
.viewer-tools {{
    background-color: transparent;
    padding: 12px 14px;
}}
.viewer-tools label {{ font-size: 13px; color: #0F141A; }}
.viewer-section-title {{ font-size: 11px; font-weight: 600; color: #525866; margin-top: 4px; }}
.viewer-panel-hint {{ font-size: 11px; color: #868E9B; }}
.viewer-sidebar-head {{ font-size: 11px; font-weight: 600; color: #525866; padding: 12px 14px 6px 14px; }}
.viewer-thumb {{
    background: transparent;
    border: 1px solid transparent;
    border-radius: 8px;
    padding: 6px;
    margin: 2px 4px;
}}
.viewer-thumb:hover {{ background-color: rgba(0, 0, 0, 0.05); }}
.viewer-thumb.active {{ background-color: #EEF3FF; border-color: {accent}; }}
.viewer-thumb-label {{ font-size: 11px; color: #525866; }}
.viewer-thumb-label.active {{ color: #0056B3; font-weight: 600; }}
.viewer-tools button {{ margin: 1px 0; }}
.viewer-gallery-strip {{
    background-color: #FBFBFD;
    border-top: 1px solid rgba(0, 0, 0, 0.07);
    padding: 8px 12px;
}}
.viewer-gallery-thumb {{
    background: transparent;
    border: 2px solid transparent;
    border-radius: 8px;
    padding: 2px;
    min-height: 68px;
    min-width: 96px;
}}
.viewer-gallery-thumb:hover {{ background-color: rgba(0, 0, 0, 0.05); }}
.viewer-gallery-thumb.active {{ border-color: {accent}; background-color: #EEF3FF; }}
.viewer-gallery-nav {{
    background-color: #F4F6FA;
    border: none;
    border-radius: 999px;
    min-height: 26px;
    min-width: 26px;
    padding: 0 6px;
    color: #0F141A;
}}
.viewer-stage-nav {{
    background-color: #FFFFFF;
    border: 1px solid rgba(0, 0, 0, 0.14);
    border-radius: 999px;
    min-height: 38px;
    min-width: 38px;
    padding: 0;
    font-size: 19px;
    font-weight: 700;
    color: #0F141A;
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.20);
}}
.viewer-stage-nav:hover {{ background-color: #FFFFFF; }}
.viewer-video-dock {{
    background-color: #0B0E14;
    border-top: 1px solid rgba(255, 255, 255, 0.09);
    border-bottom-left-radius: 12px;
    border-bottom-right-radius: 12px;
    padding: 6px 16px;
}}
.viewer-video-dock label {{ color: #E6EDF5; font-size: 12px; }}
.viewer-dock-btn {{
    background-color: rgba(255, 255, 255, 0.08);
    background-image: none;
    border: none;
    box-shadow: none;
    outline: none;
    border-radius: 999px;
    min-height: 30px;
    min-width: 30px;
    padding: 0 8px;
    color: #F2F4F8;
}}
.viewer-dock-btn:hover {{ background-color: rgba(255, 255, 255, 0.10); }}
.viewer-dock-btn.active {{ background-color: #007BFF; color: #FFFFFF; }}
.viewer-video-dock scale trough {{ background-color: rgba(255, 255, 255, 0.22); min-height: 4px; border-radius: 4px; }}
.viewer-video-dock scale highlight {{ background-color: #007BFF; min-height: 4px; border-radius: 4px; }}
.viewer-video-dock scale slider {{ background-color: #FFFFFF; min-height: 12px; min-width: 12px; border-radius: 999px; }}

.viewer-video-dock .viewer-dock-btn {{
    min-height: 32px;
    min-width: 32px;
    padding: 0 11px;
    border-radius: 999px;
    border: 1px solid rgba(255, 255, 255, 0.10);
    background-color: rgba(255, 255, 255, 0.08);
    color: #E6EDF5;
    font-size: 12px;
    box-shadow: none;
}}
.viewer-video-dock .viewer-dock-btn:hover {{ background-color: rgba(255, 255, 255, 0.16); }}
.viewer-video-dock .viewer-dock-btn.active {{ background-color: #0A7CFF; border-color: #0A7CFF; color: #FFFFFF; }}
.viewer-video-dock .viewer-dock-play {{
    min-width: 34px;
    min-height: 34px;
    padding: 0;
    background-color: #F5F7FA;
    border-color: transparent;
    color: #0B0E14;
    font-size: 13px;
}}
.viewer-video-dock .viewer-dock-play:hover {{ background-color: #FFFFFF; }}
.viewer-video-dock .viewer-dock-time {{ color: #C9D2DE; font-size: 12px; padding: 0 4px; }}
.viewer-video-dock .viewer-video-seek {{ padding: 0 4px; }}
.viewer-video-dock scale trough {{ min-height: 4px; border-radius: 999px; }}
.viewer-video-dock scale highlight {{ min-height: 4px; border-radius: 999px; }}

.viewer-player-settings {{
    background-color: rgba(255, 255, 255, 0.985);
    border: 1px solid rgba(0, 0, 0, 0.10);
    border-radius: 12px;
    box-shadow: 0 14px 36px rgba(0, 0, 0, 0.26), 0 2px 8px rgba(0, 0, 0, 0.12);
    color: #0F141A;
}}
.viewer-player-header {{
    padding: 14px 16px 10px 16px;
    border-bottom: 1px solid rgba(0, 0, 0, 0.07);
}}
.viewer-player-title {{ font-size: 16px; font-weight: 700; color: #0F141A; }}
.viewer-player-close {{
    min-height: 24px; min-width: 24px; padding: 0; font-size: 16px;
    color: #6B7280; background-color: transparent; border: none; box-shadow: none;
}}
.viewer-player-close:hover {{ background-color: rgba(0, 0, 0, 0.06); }}
.viewer-player-body {{ padding: 12px 16px 16px 16px; }}
.viewer-player-section {{
    font-size: 10px; font-weight: 700; letter-spacing: 0.08em;
    color: #8A92A0; margin-top: 4px;
}}
.viewer-player-row {{ min-height: 34px; }}
.viewer-player-label {{ font-size: 12px; color: #3C4350; }}
.viewer-player-value {{ font-size: 12px; color: #77808E; }}
.viewer-player-icon {{ font-size: 12px; color: #6B7280; }}
.viewer-player-slider trough {{ background-color: #E4E8EF; min-height: 4px; border-radius: 999px; }}
.viewer-player-slider highlight {{ background-color: #0A7CFF; min-height: 4px; border-radius: 999px; }}
.viewer-player-slider slider {{ background-color: #0A7CFF; border: none; min-width: 13px; min-height: 13px; border-radius: 999px; }}
.viewer-select-btn {{
    background-color: #F7F8FA; border: 1px solid rgba(0, 0, 0, 0.10);
    border-radius: 8px; padding: 5px 10px; min-height: 28px;
    color: #0F141A; font-size: 12px; box-shadow: none;
}}
.viewer-select-btn:hover {{ background-color: #EEF1F5; }}
.viewer-select-btn label {{ color: #0F141A; font-size: 12px; }}
.viewer-select-chevron {{ color: #8A92A0; font-size: 11px; }}
.viewer-select-btn:disabled {{ opacity: 0.45; }}
.viewer-segment-group {{ background-color: rgba(0, 0, 0, 0.05); border-radius: 8px; padding: 2px; }}
.viewer-player-settings .viewer-segment {{
    background-color: transparent; border: 1px solid transparent; border-radius: 6px;
    padding: 4px 8px; min-height: 24px; min-width: 40px; color: #3C4350;
    font-size: 11px; box-shadow: none;
}}
.viewer-player-settings .viewer-segment:hover {{ background-color: rgba(0, 0, 0, 0.06); }}
.viewer-player-settings .viewer-segment.active {{ background-color: #0A7CFF; border-color: #0A7CFF; }}
.viewer-player-settings .viewer-segment.active label {{ color: #FFFFFF; }}
.viewer-player-switch slider {{
    min-width: 16px; min-height: 16px; border-radius: 999px;
    background-color: #FFFFFF; border: 1px solid rgba(0, 0, 0, 0.12);
}}
.viewer-player-switch trough {{ background-color: #D7DDE6; border-radius: 999px; }}
.viewer-player-switch:checked trough {{ background-color: #0A7CFF; }}
.viewer-text-view {{
    background-color: rgba(255, 255, 255, 0.94);
    color: #14181F;
    font-family: Fixel Display;
    font-size: 14px;
}}
.viewer-text-view text {{ background-color: rgba(255, 255, 255, 0.94); color: #14181F; }}
.viewer-text-view selection {{ background-color: rgba(0, 123, 255, 0.22); color: #14181F; }}
.viewer-text-view.viewer-paper-sepia {{ background-color: #F2E8D5; color: #3A2E22; }}
.viewer-text-view.viewer-paper-sepia text {{ background-color: #F2E8D5; color: #3A2E22; }}
.viewer-text-view.viewer-paper-dark {{ background-color: #111319; color: #E6EDF5; }}
.viewer-text-view.viewer-paper-dark text {{ background-color: #111319; color: #E6EDF5; }}
.viewer-tree-view {{
    background-color: #FFFFFF;
    color: #14181F;
    font-size: 13px;
}}
.viewer-tree-view:selected {{ background-color: #DCEBFF; color: #0056B3; }}

.viewer-rail-scroll, .viewer-rail-scroll viewport {{ background-color: transparent; }}
.viewer-btn, .viewer-icon-btn, .viewer-swatch-btn, .viewer-tools-btn {{
    background-image: none; box-shadow: none; border-image: none; text-shadow: none; outline: none;
}}
.viewer-btn:focus, .viewer-icon-btn:focus, .viewer-swatch-btn:focus {{ outline: none; box-shadow: none; }}
.viewer-swatch-btn {{
    background: transparent; border: 2px solid transparent; border-radius: 999px; padding: 2px; min-width: 28px; min-height: 28px;
}}
.viewer-swatch-btn:hover {{ background-color: rgba(0, 0, 0, 0.05); }}
.viewer-swatch-btn.active {{ border-color: #007BFF; background-color: #EEF3FF; }}
.viewer-slider trough {{ background-color: #E5E9F0; min-height: 4px; border-radius: 4px; border: none; }}
.viewer-slider highlight {{ background-color: #007BFF; min-height: 4px; border-radius: 4px; }}
.viewer-slider slider {{ background-color: #FFFFFF; border: 1px solid rgba(0, 0, 0, 0.16); min-height: 14px; min-width: 14px; border-radius: 999px; box-shadow: 0 1px 3px rgba(0, 0, 0, 0.18); }}
.viewer-tree-view, .viewer-tree-view.view {{ background-color: #FFFFFF; color: #14181F; }}
.viewer-tree-view button {{ background-image: none; box-shadow: none; border: none; background-color: transparent; color: #14181F; }}
.viewer-text-view, .viewer-text-view text {{ font-family: Fixel Display; }}
menu, .menu {{ background-color: #FFFFFF; border: 1px solid rgba(0, 0, 0, 0.09); border-radius: 12px; padding: 5px; box-shadow: 0 8px 24px rgba(0, 0, 0, 0.12); }}
menuitem {{ background-color: transparent; border-radius: 6px; padding: 5px 12px; color: #0F141A; font-size: 13px; }}
menuitem:hover {{ background-color: #EEF3FF; color: #0056B3; }}
dialog, messagedialog, .background {{ background-color: #FBFBFD; color: #0F141A; }}
dialog button, messagedialog button {{ background-image: none; box-shadow: none; border: 1px solid rgba(0, 0, 0, 0.12); border-radius: 6px; padding: 5px 12px; background-color: #FFFFFF; color: #0F141A; }}
dialog button:hover, messagedialog button:hover {{ background-color: #F4F6FA; }}
entry, dialog entry, messagedialog entry {{ background-image: none; box-shadow: none; border: 1px solid rgba(0, 0, 0, 0.12); border-radius: 6px; background-color: #FFFFFF; color: #0F141A; min-height: 28px; padding: 0 8px; }}
entry:focus {{ border-color: #007BFF; }}
combobox button, combobox box {{ background-image: none; box-shadow: none; border: 1px solid rgba(0, 0, 0, 0.12); border-radius: 6px; background-color: #FFFFFF; color: #0F141A; }}
checkbutton check {{ background-image: none; box-shadow: none; border: 1px solid rgba(0, 0, 0, 0.20); border-radius: 4px; background-color: #FFFFFF; }}
checkbutton check:checked {{ background-color: #007BFF; border-color: #007BFF; color: white; }}
.viewer-reader-bar {{
    background-color: rgba(255, 255, 255, 0.96);
    border: 1px solid rgba(0, 0, 0, 0.08);
    border-radius: 999px;
    padding: 4px 6px;
    box-shadow: 0 4px 14px rgba(0, 0, 0, 0.12);
}}
.viewer-reader-bar .viewer-btn {{
    min-height: 26px;
    min-width: 26px;
    padding: 0 6px;
    font-size: 12px;
    font-weight: 600;
    border-radius: 999px;
    background-color: #D3E0F2;
    border: 1px solid #B5C6DD;
    color: #0F141A;
}}
.viewer-reader-bar .viewer-btn:hover {{ background-color: #C3D4EB; }}
.viewer-reader-label {{ font-size: 11px; font-weight: 600; color: #0F141A; padding: 0 6px; }}
.viewer-reader-progress trough {{ background-color: #E3E7EE; border-radius: 999px; min-height: 3px; border: none; }}
.viewer-reader-progress progress {{ background-color: #007BFF; border-radius: 999px; min-height: 3px; }}
.viewer-present-bar {{
    background-color: rgba(16, 19, 27, 0.86);
    border: 1px solid rgba(255, 255, 255, 0.14);
    border-radius: 999px;
    padding: 8px 12px;
    box-shadow: 0 8px 28px rgba(0, 0, 0, 0.42);
}}
.viewer-present-bar .viewer-btn {{
    background-color: rgba(255, 255, 255, 0.10);
    background-image: none;
    border: none;
    border-radius: 999px;
    box-shadow: none;
    color: #F2F4F8;
    min-height: 26px;
    min-width: 26px;
    padding: 0 8px;
}}
.viewer-present-bar .viewer-btn:hover {{ background-color: rgba(255, 255, 255, 0.12); }}
.viewer-present-label {{ color: #F2F4F8; font-size: 12px; font-weight: 600; min-width: 40px; }}
.viewer-present-btn {{ color: inherit; }}
.viewer-thumb {{ border-width: 2px; }}

.viewer-tools .viewer-btn {{ background-color: rgba(255, 255, 255, 0.72); border: 1px solid rgba(0, 0, 0, 0.08); padding: 4px 8px; }}
.viewer-tools .viewer-btn:hover {{ background-color: #F4F6FA; }}
.viewer-tools .viewer-btn.active {{ background-color: #EEF3FF; border-color: #007BFF; color: #0056B3; }}
.viewer-rail-scroll scrollbar slider {{ background-color: rgba(0, 0, 0, 0.18); min-width: 6px; border-radius: 3px; min-height: 24px; }}
.viewer-rail-scroll scrollbar trough {{ background-color: transparent; }}

.viewer-round-btn {{
    border-radius: 999px;
    min-height: 28px;
    min-width: 28px;
    padding: 0 9px;
    font-weight: 600;
    background-color: #EEF1F5;
    border: 1px solid #D8DEE7;
    color: #0F141A;
}}
.viewer-round-btn:hover {{ background-color: #E2E8F0; }}
.viewer-round-btn.active {{
    background-color: #DCEBFF;
    border-color: #007BFF;
    color: #0056B3;
}}
.viewer-round-btn.active:hover {{ background-color: #CDE2FF; }}
.viewer-present-bar .viewer-round-btn {{
    background-color: rgba(255, 255, 255, 0.12);
    border: 1px solid rgba(255, 255, 255, 0.12);
    color: #F2F4F8;
}}
.viewer-present-corner {{
    background-color: rgba(16, 19, 27, 0.62);
    border: 1px solid rgba(255, 255, 255, 0.16);
    color: #FFFFFF;
    min-height: 32px;
    min-width: 32px;
    padding: 0;
}}
.viewer-present-corner:hover {{ background-color: rgba(16, 19, 27, 0.82); }}
.viewer-tools-btn label {{ color: #0F141A; font-weight: 700; }}
scrollbar button {{
    -gtk-icon-source: none;
    min-width: 0;
    min-height: 0;
    padding: 0;
    margin: 0;
    border: none;
    background: transparent;
    box-shadow: none;
}}
scrollbar.vertical {{
    -GtkScrollbar-has-backward-stepper: false;
    -GtkScrollbar-has-forward-stepper: false;
}}
scrollbar.horizontal {{
    -GtkScrollbar-has-backward-stepper: false;
    -GtkScrollbar-has-forward-stepper: false;
}}
scrollbar slider {{
    min-width: 6px;
    min-height: 24px;
    border-radius: 999px;
}}


.viewer-pill-group {{
    background: transparent;
    background-image: none;
    border: none;
    border-radius: 0;
    box-shadow: none;
    padding: 0;
    outline: none;
}}
.viewer-pill-group .viewer-btn {{
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: 8px;
    box-shadow: none;
    padding: 0 9px;
    min-height: 28px;
    min-width: 28px;
    font-weight: 600;
}}
.viewer-pill-group .viewer-btn:hover {{ background-color: rgba(127, 127, 127, 0.16); }}
.viewer-pill-group .viewer-btn.active {{ background-color: rgba(0, 123, 255, 0.24); }}
.viewer-flat-btn {{
    background-color: transparent;
    border: 1px solid transparent;
    border-radius: 8px;
    box-shadow: none;
    padding: 0 9px;
    min-height: 28px;
    min-width: 28px;
}}
.viewer-flat-btn:hover {{ background-color: rgba(127, 127, 127, 0.16); }}
"#
            )
        }
    };
    let provider = gtk::CssProvider::new();
    let _ = provider.load_from_data(build(&preferences::current()).as_bytes());
    if let Some(screen) = gtk::gdk::Screen::default() {
        gtk::StyleContext::add_provider_for_screen(
            &screen,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 1,
        );
    }
    preferences::subscribe_widget(window, move |_, pref| {
        let _ = provider.load_from_data(build(pref).as_bytes());
    });
}

pub fn build_ui(initial: Option<PathBuf>) -> GlassWindow {
    let glass = GlassWindow::new("Viewer", 1120, 720, 12.0);
    glass.set_tint_alpha(0.45);
    let win = glass.window().clone();
    win.set_size_request(780, 520);
    install_css(&win);

    let root = Box::new(Orientation::Vertical, 0);

    // ---- 48 px frosted top bar with grouped pills ----
    let top_eb = gtk::EventBox::new();
    top_eb.set_visible_window(false);
    top_eb.set_size_request(-1, 48);
    let topbar = Overlay::new();
    style(&topbar, "viewer-topbar");
    top_eb.add(&topbar);

    let left_box = Box::new(Orientation::Horizontal, 8);
    left_box.set_halign(Align::Start);
    left_box.set_margin_start(12);
    left_box.set_valign(Align::Center);
    let app_icon = viewer_logo();
    let title_col = Box::new(Orientation::Vertical, 0);
    let filename_lbl = Label::new(Some("Viewer"));
    filename_lbl.set_xalign(0.0);
    filename_lbl.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    filename_lbl.set_max_width_chars(22);
    style(&filename_lbl, "viewer-title");
    let dims_lbl = Label::new(Some("Open a document"));
    dims_lbl.set_xalign(0.0);
    dims_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    dims_lbl.set_max_width_chars(40);
    style(&dims_lbl, "viewer-dims");
    title_col.pack_start(&filename_lbl, false, false, 0);
    title_col.pack_start(&dims_lbl, false, false, 0);
    let open_btn = icon_button("document-open", "Open a document or image (Ctrl+O)");
    let sidebar_btn = icon_button("view-list", "Show or hide the page rail");
    let title_drag = gtk::EventBox::new();
    title_drag.set_visible_window(false);
    title_drag.add(&title_col);
    GlassWindow::attach_drag_handle(&win, &title_drag);
    left_box.pack_start(&app_icon, false, false, 0);
    left_box.pack_start(&open_btn, false, false, 0);
    left_box.pack_start(&sidebar_btn, false, false, 0);
    left_box.pack_start(&title_drag, false, false, 0);
    topbar.add_overlay(&left_box);

    let nav_pill = Box::new(Orientation::Horizontal, 4);
    style(&nav_pill, "viewer-pill-group");
    let prev_btn = round_tool_button("‹", "Previous image, page or chapter (Left)");
    let rot_l_btn = round_tool_button("↺", "Rotate left (Shift+R)");
    let rot_r_btn = round_tool_button("↻", "Rotate right (R)");
    let page_entry = Entry::new();
    page_entry.set_width_chars(3);
    page_entry.set_max_width_chars(4);
    page_entry.set_has_frame(false);
    page_entry.set_alignment(0.5);
    page_entry.style_context().add_class("viewer-page-entry");
    page_entry.set_tooltip_text(Some("Jump to page"));
    let page_total = Label::new(Some("/ 0"));
    page_total.set_width_chars(10);
    page_total.set_max_width_chars(12);
    page_total.set_xalign(0.5);
    page_total.style_context().add_class("viewer-pill-label");
    let next_btn = round_tool_button("›", "Next image, page or chapter (Right)");
    let two_page_btn = round_tool_button("2P", "Toggle two-page book view");
    for w in [&prev_btn, &rot_l_btn, &rot_r_btn] {
        nav_pill.pack_start(w, false, false, 0);
    }
    nav_pill.pack_start(&page_entry, false, false, 2);
    nav_pill.pack_start(&page_total, false, false, 0);
    nav_pill.pack_start(&next_btn, false, false, 0);
    nav_pill.pack_start(&two_page_btn, false, false, 0);

    let zoom_pill = Box::new(Orientation::Horizontal, 4);
    style(&zoom_pill, "viewer-pill-group");
    let zoom_out_btn = round_tool_button("−", "Zoom out (-)");
    let zoom_lbl = round_tool_button("100%", "Actual size (0)");
    let zoom_in_btn = round_tool_button("+", "Zoom in (+)");
    let fit_btn = round_tool_button("Fit", "Fit to window or page (F)");
    for w in [&zoom_out_btn, &zoom_lbl, &zoom_in_btn, &fit_btn] {
        zoom_pill.pack_start(w, false, false, 0);
    }
    let center_box = Box::new(Orientation::Horizontal, 12);
    center_box.set_halign(Align::Center);
    center_box.set_valign(Align::Center);
    center_box.pack_start(&nav_pill, false, false, 0);
    center_box.pack_start(&zoom_pill, false, false, 0);
    topbar.add_overlay(&center_box);

    let right_box = Box::new(Orientation::Horizontal, 2);
    right_box.set_halign(Align::End);
    right_box.set_valign(Align::Center);
    right_box.set_margin_end(10);
    let edit_btn = icon_button("document-edit", "Show image editing tools");
    let tools_btn = round_tool_button("PDF tools", "Show PDF processing tools");
    tools_btn.style_context().add_class("viewer-tools-btn");
    tools_btn.style_context().add_class("viewer-flat-btn");
    let reading_btn = reading_icon_button();
    reading_btn.style_context().add_class("viewer-flat-btn");
    let find_btn = icon_button("edit-find", "Search in this document (Ctrl+F)");
    let save_btn = icon_button("document-save", "Export or save a new copy; the source file is never changed");
    let print_btn = icon_button("document-print", "Print the current page or image");
    let slideshow_btn = icon_button("media-playback-start", "Start a slideshow of the folder images");
    let present_btn = icon_button("media-playback-start", "Present slides full screen (F5)");
    present_btn.style_context().add_class("viewer-present-btn");
    let info_btn = icon_button("dialog-information", "Toggle document information (I)");
    let overflow_btn = round_tool_button("⋯", "More actions");
    overflow_btn.style_context().add_class("viewer-flat-btn");
    let controls = WindowControlsPill::new(&win);
    for b in [&find_btn, &tools_btn, &reading_btn, &edit_btn, &save_btn, &present_btn, &slideshow_btn, &overflow_btn] {
        right_box.pack_start(b, false, false, 0);
    }
    right_box.pack_start(controls.widget(), false, false, 4);
    topbar.add_overlay(&right_box);
    root.pack_start(&top_eb, false, false, 0);

    // ---- conditional 36 px tab strip ----
    let tab_strip = Box::new(Orientation::Horizontal, 0);
    tab_strip.set_size_request(-1, 36);
    style(&tab_strip, "viewer-tabstrip");
    let tab_bar = Box::new(Orientation::Horizontal, 4);
    tab_bar.set_margin_start(12);
    tab_bar.set_valign(Align::Center);
    tab_strip.pack_start(&tab_bar, true, true, 0);
    hide_initially(&tab_strip);
    root.pack_start(&tab_strip, false, false, 0);

    let content = Box::new(Orientation::Horizontal, 0);
    content.set_vexpand(true);

    // ---- left rail only for structured documents ----
    let sidebar_root = Box::new(Orientation::Vertical, 0);
    sidebar_root.set_width_request(SIDEBAR_WIDTH);
    sidebar_root.style_context().add_class("viewer-sidebar-panel");
    let sidebar_scroll = ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
    sidebar_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    sidebar_scroll.set_vexpand(true);
    sidebar_scroll.style_context().add_class("viewer-rail-scroll");
    let sidebar_list = Box::new(Orientation::Vertical, 2);
    sidebar_list.set_margin_bottom(8);
    sidebar_list.set_margin_start(4);
    sidebar_list.set_margin_end(4);
    sidebar_scroll.add(&sidebar_list);
    sidebar_root.pack_start(&sidebar_scroll, true, true, 0);
    sidebar_root.set_hexpand(false);
    sidebar_root.set_halign(Align::Start);
    hide_initially(&sidebar_root);
    content.pack_start(&sidebar_root, false, false, 0);

    // ---- central stage ----
    let overlay = Overlay::new();
    overlay.set_hexpand(true);
    overlay.set_vexpand(true);
    let canvas = DrawingArea::new();
    canvas.set_hexpand(true);
    canvas.set_vexpand(true);
    canvas.add_events(
        gdk::EventMask::SCROLL_MASK
            | gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK
            | gdk::EventMask::POINTER_MOTION_MASK
            | gdk::EventMask::BUTTON1_MOTION_MASK,
    );
    overlay.add(&canvas);

    let text_view = TextView::new();
    text_view.set_editable(false);
    text_view.set_cursor_visible(false);
    text_view.set_wrap_mode(gtk::WrapMode::WordChar);
    text_view.set_left_margin(48);
    text_view.set_right_margin(48);
    text_view.set_top_margin(32);
    text_view.set_bottom_margin(32);
    text_view.style_context().add_class("viewer-text-view");
    let text_scroll = ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
    text_scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    text_scroll.add(&text_view);
    hide_initially(&text_scroll);
    overlay.add_overlay(&text_scroll);

    let reader_area = DrawingArea::new();
    reader_area.set_hexpand(true);
    reader_area.set_vexpand(true);
    reader_area.style_context().add_class("viewer-reader");
    hide_initially(&reader_area);
    overlay.add_overlay(&reader_area);

    let csv_tree = TreeView::new();
    csv_tree.style_context().add_class("viewer-tree-view");
    let csv_scroll = ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
    csv_scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    csv_scroll.add(&csv_tree);
    hide_initially(&csv_scroll);
    overlay.add_overlay(&csv_scroll);

    // ---- floating find bar ----
    let search_bar = Box::new(Orientation::Horizontal, 6);
    search_bar.set_halign(Align::Center);
    search_bar.set_valign(Align::Start);
    search_bar.set_margin_top(12);
    search_bar.style_context().add_class("viewer-searchbar");
    let search_entry = Entry::new();
    search_entry.set_placeholder_text(Some("Find in document"));
    search_entry.set_width_chars(26);
    let search_status = Label::new(Some(""));
    let search_prev = tool_button("‹", "Previous match");
    let search_next = tool_button("›", "Next match");
    let search_close = tool_button("×", "Close search");
    search_bar.pack_start(&search_entry, false, false, 0);
    search_bar.pack_start(&search_status, false, false, 0);
    search_bar.pack_start(&search_prev, false, false, 0);
    search_bar.pack_start(&search_next, false, false, 0);
    search_bar.pack_start(&search_close, false, false, 0);
    hide_initially(&search_bar);
    overlay.add_overlay(&search_bar);

    // ---- info card ----
    let info_card = Box::new(Orientation::Vertical, 6);
    info_card.set_halign(Align::End);
    info_card.set_valign(Align::Start);
    info_card.set_margin_top(14);
    info_card.set_margin_end(14);
    style(&info_card, "viewer-info");
    let info_text = Label::new(Some("No document loaded."));
    info_text.set_xalign(0.0);
    info_text.set_selectable(true);
    info_text.set_line_wrap(true);
    info_text.set_max_width_chars(44);
    info_text.show();
    info_card.pack_start(&info_text, false, false, 0);
    let info_actions = Box::new(Orientation::Horizontal, 4);
    let info_rot_l = tool_button("↺", "Rotate left (Shift+R)");
    let info_rot_r = tool_button("↻", "Rotate right (R)");
    let info_flip_h = tool_button("⇄", "Flip horizontal (H)");
    let info_flip_v = tool_button("⇅", "Flip vertical (V)");
    for b in [&info_rot_l, &info_rot_r, &info_flip_h, &info_flip_v] {
        info_actions.pack_start(b, false, false, 0);
    }
    info_actions.show_all();
    info_card.pack_start(&info_actions, false, false, 4);
    let info_actions2 = Box::new(Orientation::Horizontal, 4);
    let info_reset = tool_button("Reset view", "Reset zoom, rotation and flips (Ctrl+0)");
    let info_copy = tool_button("Copy image", "Copy the image to the clipboard");
    info_actions2.pack_start(&info_reset, false, false, 0);
    info_actions2.pack_start(&info_copy, false, false, 0);
    info_actions2.show_all();
    info_card.pack_start(&info_actions2, false, false, 0);
    info_card.set_no_show_all(true);
    info_card.show_all();
    info_card.set_visible(false);
    overlay.add_overlay(&info_card);

    // ---- empty / error notice ----
    let notice_box = Box::new(Orientation::Vertical, 10);
    notice_box.set_halign(Align::Center);
    notice_box.set_valign(Align::Center);
    notice_box.set_size_request(400, -1);
    style(&notice_box, "viewer-notice");
    let notice_title = Label::new(Some("No document open"));
    style(&notice_title, "viewer-notice-title");
    let notice_body = Label::new(Some(
        "Open an image, PDF, Office document, text, CSV, EPUB or video.\nImages are decoded in Rust; documents render through finn-doc-engine and CraftLibs.",
    ));
    notice_body.set_line_wrap(true);
    notice_body.set_justify(gtk::Justification::Center);
    style(&notice_body, "viewer-notice-body");
    let notice_open = Button::with_label("Choose a file…");
    notice_open.set_halign(Align::Center);
    notice_open.set_focus_on_click(false);
    style(&notice_open, "viewer-btn");
    style(&notice_open, "accent");
    notice_box.pack_start(&notice_title, false, false, 0);
    notice_box.pack_start(&notice_body, false, false, 0);
    notice_box.pack_start(&notice_open, false, false, 4);
    notice_box.set_no_show_all(true);
    notice_box.show_all();
    notice_box.set_visible(false);
    overlay.add_overlay(&notice_box);

    // ---- bottom photo gallery strip ----
    let gallery_strip = Box::new(Orientation::Horizontal, 6);
    gallery_strip.set_halign(Align::Fill);
    gallery_strip.set_valign(Align::End);
    gallery_strip.set_size_request(-1, 100);
    style(&gallery_strip, "viewer-gallery-strip");
    let gallery_left = Button::with_label("‹");
    gallery_left.style_context().add_class("viewer-gallery-nav");
    gallery_left.set_valign(Align::Center);
    gallery_left.set_tooltip_text(Some("Scroll gallery left"));
    let gallery_box = Box::new(Orientation::Horizontal, 8);
    let gallery_scroll = ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
    gallery_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Never);
    gallery_scroll.set_propagate_natural_width(true);
    gallery_scroll.set_hexpand(true);
    gallery_scroll.add(&gallery_box);
    let gallery_right = Button::with_label("›");
    gallery_right.style_context().add_class("viewer-gallery-nav");
    gallery_right.set_valign(Align::Center);
    gallery_right.set_tooltip_text(Some("Scroll gallery right"));
    gallery_strip.pack_start(&gallery_left, false, false, 0);
    gallery_strip.pack_start(&gallery_scroll, true, true, 0);
    gallery_strip.pack_start(&gallery_right, false, false, 0);
    {
        let adj = gallery_scroll.hadjustment();
        gallery_left.connect_clicked(move |_| {
            adj.set_value((adj.value() - 260.0).max(adj.lower()));
        });
    }
    {
        let adj = gallery_scroll.hadjustment();
        gallery_right.connect_clicked(move |_| {
            adj.set_value((adj.value() + 260.0).min(adj.upper() - adj.page_size()));
        });
    }
    gallery_strip.set_no_show_all(true);
    gallery_strip.show_all();
    gallery_strip.set_visible(false);
    overlay.add_overlay(&gallery_strip);

    // ---- on-image circular prev/next ----
    let stage_prev_btn = Button::with_label("‹");
    stage_prev_btn.style_context().add_class("viewer-stage-nav");
    stage_prev_btn.set_halign(Align::Start);
    stage_prev_btn.set_valign(Align::Center);
    stage_prev_btn.set_margin_start(28);
    stage_prev_btn.set_tooltip_text(Some("Previous image (Left)"));
    let stage_next_btn = Button::with_label("›");
    stage_next_btn.style_context().add_class("viewer-stage-nav");
    stage_next_btn.set_halign(Align::End);
    stage_next_btn.set_valign(Align::Center);
    stage_next_btn.set_margin_end(28);
    stage_next_btn.set_tooltip_text(Some("Next image (Right)"));
    hide_initially(&stage_prev_btn);
    hide_initially(&stage_next_btn);
    overlay.add_overlay(&stage_prev_btn);
    overlay.add_overlay(&stage_next_btn);

    // ---- video transport dock: flat solid bar below the 16:9 stage ----
    let video_dock = Box::new(Orientation::Horizontal, 10);
    video_dock.set_halign(Align::Fill);
    video_dock.set_valign(Align::End);
    video_dock.set_size_request(-1, 56);
    video_dock.style_context().add_class("viewer-video-dock");
    let video_play_btn = Button::with_label("▶");
    video_play_btn.style_context().add_class("viewer-dock-btn");
    video_play_btn.style_context().add_class("viewer-dock-play");
    video_play_btn.set_tooltip_text(Some("Play or pause video (Space)"));
    let video_back = Button::with_label("−10");
    video_back.style_context().add_class("viewer-dock-btn");
    video_back.set_tooltip_text(Some("Back 10 seconds"));
    let video_fwd = Button::with_label("+10");
    video_fwd.style_context().add_class("viewer-dock-btn");
    video_fwd.set_tooltip_text(Some("Forward 10 seconds"));
    let video_time_lbl = Label::new(Some("0:00 / 0:00"));
    video_time_lbl.style_context().add_class("viewer-dock-time");
    let video_seek = Scale::with_range(Orientation::Horizontal, 0.0, 100.0, 0.1);
    video_seek.style_context().add_class("viewer-video-seek");
    let video_mute_btn = Button::with_label("Vol");
    video_mute_btn.style_context().add_class("viewer-dock-btn");
    video_mute_btn.set_tooltip_text(Some("Mute or unmute audio"));
    let video_loop_btn = Button::with_label("Loop");
    video_loop_btn.style_context().add_class("viewer-dock-btn");
    video_loop_btn.set_tooltip_text(Some("Loop video"));
    let video_speed_btn = Button::with_label("1.0×");
    video_speed_btn.style_context().add_class("viewer-dock-btn");
    hide_initially(&video_speed_btn);
    let video_audio_btn = Button::with_label("Audio");
    video_audio_btn.style_context().add_class("viewer-dock-btn");
    hide_initially(&video_audio_btn);
    let video_sub_btn = Button::with_label("CC");
    video_sub_btn.style_context().add_class("viewer-dock-btn");
    video_sub_btn.set_tooltip_text(Some("Subtitles"));
    let video_settings_btn = Button::with_label("⚙");
    video_settings_btn.style_context().add_class("viewer-dock-btn");
    video_settings_btn.set_tooltip_text(Some("Player settings"));
    let video_full = Button::with_label("⛶");
    video_full.style_context().add_class("viewer-dock-btn");
    video_full.set_tooltip_text(Some("Fullscreen (F11)"));
    video_dock.pack_start(&video_play_btn, false, false, 0);
    video_dock.pack_start(&video_back, false, false, 0);
    video_dock.pack_start(&video_fwd, false, false, 0);
    video_dock.pack_start(&video_time_lbl, false, false, 4);
    video_dock.pack_start(&video_seek, true, true, 6);
    video_dock.pack_start(&video_mute_btn, false, false, 0);
    video_dock.pack_start(&video_sub_btn, false, false, 0);
    video_dock.pack_start(&video_settings_btn, false, false, 0);
    video_dock.pack_start(&video_full, false, false, 0);
    video_dock.set_no_show_all(true);
    video_dock.show_all();
    video_dock.set_visible(false);
    overlay.add_overlay(&video_dock);

    // ---- Player settings floating card (video only, above the dock) ----
    let video_settings_card = Box::new(Orientation::Vertical, 0);
    video_settings_card.set_halign(Align::End);
    video_settings_card.set_valign(Align::End);
    video_settings_card.set_margin_end(24);
    video_settings_card.set_margin_bottom(72);
    video_settings_card.set_size_request(316, -1);
    video_settings_card.style_context().add_class("viewer-player-settings");
    let settings_header = Box::new(Orientation::Horizontal, 8);
    settings_header.style_context().add_class("viewer-player-header");
    let settings_title = Label::new(Some("Player settings"));
    settings_title.set_xalign(0.0);
    settings_title.set_hexpand(true);
    settings_title.style_context().add_class("viewer-player-title");
    let video_settings_close = round_tool_button("×", "Close player settings");
    video_settings_close.style_context().add_class("viewer-player-close");
    settings_header.pack_start(&settings_title, true, true, 0);
    settings_header.pack_start(&video_settings_close, false, false, 0);
    video_settings_card.pack_start(&settings_header, false, false, 0);
    let video_settings_body = Box::new(Orientation::Vertical, 8);
    video_settings_body.style_context().add_class("viewer-player-body");
    video_settings_card.pack_start(&video_settings_body, false, false, 0);
    hide_initially(&video_settings_card);
    overlay.add_overlay(&video_settings_card);

    // ---- presentation controls: hideable pill and PowerPoint-style corner arrows ----
    let present_bar = Box::new(Orientation::Horizontal, 8);
    present_bar.set_halign(Align::Center);
    present_bar.set_valign(Align::End);
    present_bar.set_margin_bottom(22);
    present_bar.style_context().add_class("viewer-present-bar");
    let present_label = Label::new(Some("1 / 1"));
    present_label.style_context().add_class("viewer-present-label");
    let present_exit = round_tool_button("Exit", "Exit presentation (Esc)");
    present_bar.pack_start(&present_label, false, false, 2);
    present_bar.pack_start(&present_exit, false, false, 6);
    hide_initially(&present_bar);
    overlay.add_overlay(&present_bar);
    let present_prev_btn = round_tool_button("‹", "Previous slide (Left)");
    present_prev_btn.style_context().add_class("viewer-present-corner");
    present_prev_btn.set_halign(Align::Start);
    present_prev_btn.set_valign(Align::End);
    present_prev_btn.set_margin_start(22);
    present_prev_btn.set_margin_bottom(18);
    hide_initially(&present_prev_btn);
    overlay.add_overlay(&present_prev_btn);
    let present_next_btn = round_tool_button("›", "Next slide (Right or Space)");
    present_next_btn.style_context().add_class("viewer-present-corner");
    present_next_btn.set_halign(Align::End);
    present_next_btn.set_valign(Align::End);
    present_next_btn.set_margin_end(22);
    present_next_btn.set_margin_bottom(18);
    hide_initially(&present_next_btn);
    overlay.add_overlay(&present_next_btn);

    // hidden legacy HUD container (controls now live in the top bar)
    let hud_empty = Box::new(Orientation::Horizontal, 0);
    hud_empty.set_no_show_all(true);
    hud_empty.set_visible(false);

    content.pack_start(&overlay, true, true, 0);

    // ---- docked right tools / inspector panel ----
    let tools_root = Box::new(Orientation::Vertical, 0);
    tools_root.set_width_request(TOOLS_WIDTH);
    tools_root.style_context().add_class("viewer-tools-panel");
    let tools_scroll = ScrolledWindow::new(None::<&gtk::Adjustment>, None::<&gtk::Adjustment>);
    tools_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    tools_scroll.set_vexpand(true);
    tools_scroll.set_overlay_scrolling(false);
    tools_scroll.style_context().add_class("viewer-rail-scroll");
    let tools_box = Box::new(Orientation::Vertical, 6);
    tools_box.style_context().add_class("viewer-tools");
    tools_scroll.add(&tools_box);
    tools_root.pack_start(&tools_scroll, true, true, 0);
    tools_root.set_hexpand(false);
    tools_root.set_halign(Align::End);
    hide_initially(&tools_root);
    content.pack_start(&tools_root, false, false, 0);

    root.pack_start(&content, true, true, 0);
    glass.set_child(&root);

    let data = Rc::new(ViewerData::default());
    let engine = Rc::new(RefCell::new(EngineClient::new()));
    let data_anim = data.clone();
    let weak_canvas = canvas.downgrade();
    let zoom_spring = SpringController::new(&canvas, Spring::control(1.0), move |value| {
        data_anim.visual_zoom.set(value);
        if let Some(area) = weak_canvas.upgrade() {
            area.queue_draw();
        }
    })
    .with_epsilon(0.0005);

    let (menu_export, menu_receiver) = crate::menu_export::start();

    let state = AppState {
        window: win.clone(),
        canvas: canvas.clone(),
        data: data.clone(),
        engine,
        zoom_spring,
        filename_lbl,
        dims_lbl,
        zoom_lbl: zoom_lbl.clone(),
        page_entry: page_entry.clone(),
        page_total,
        notice_box,
        notice_title,
        notice_body,
        notice_open,
        info_card,
        info_text,
        info_actions,
        info_actions2,
        info_rot_l: info_rot_l.clone(),
        info_rot_r: info_rot_r.clone(),
        info_flip_h: info_flip_h.clone(),
        info_flip_v: info_flip_v.clone(),
        info_reset: info_reset.clone(),
        info_copy: info_copy.clone(),
        prev_btn,
        next_btn,
        fit_btn,
        rot_l_btn,
        rot_r_btn,
        two_page_btn,
        info_btn,
        zoom_out_btn,
        zoom_in_btn,
        hud: hud_empty,
        slideshow_btn,
        open_btn,
        save_btn,
        print_btn,
        tools_btn,
        sidebar_btn,
        edit_btn,
        find_btn,
        sidebar_root,
        sidebar_list,
        tools_scroll,
        tools_root,
        tools_box,
        text_scroll,
        text_view,
        reader_area: reader_area.clone(),
        csv_scroll,
        csv_tree,
        search_bar,
        search_entry,
        search_status,
        search_prev: search_prev.clone(),
        search_next: search_next.clone(),
        search_close: search_close.clone(),
        tab_strip,
        tab_bar,
        gallery_strip,
        gallery_box,
        gallery_scroll,
        stage_prev_btn,
        stage_next_btn,
        video_dock,
        video_settings_card: video_settings_card.clone(),
        video_settings_body: video_settings_body.clone(),
        video_play_btn: video_play_btn.clone(),
        video_time_lbl: video_time_lbl.clone(),
        video_seek: video_seek.clone(),
        video_mute_btn: video_mute_btn.clone(),
        video_loop_btn: video_loop_btn.clone(),
        video_speed_btn: video_speed_btn.clone(),
        video_audio_btn: video_audio_btn.clone(),
        video_sub_btn: video_sub_btn.clone(),
        overflow_btn: overflow_btn.clone(),
        _menu_export: menu_export.map(Rc::new),
        top_eb: top_eb.clone(),
        present_btn: present_btn.clone(),
        present_bar: present_bar.clone(),
        present_label: present_label.clone(),
        present_prev_btn: present_prev_btn.clone(),
        present_next_btn: present_next_btn.clone(),
        reading_btn: reading_btn.clone(),
        nav_pill,
        zoom_pill,
        left_title_box: title_col,
    };
    state.update_nav_controls();
    state.apply_reading_style();

    // Presentation controls
    {
        let st = state.clone();
        present_btn.connect_clicked(move |_| st.toggle_presentation());
        let st = state.clone();
        present_prev_btn.connect_clicked(move |_| st.presentation_step(-1));
        let st = state.clone();
        present_next_btn.connect_clicked(move |_| st.presentation_step(1));
        let st = state.clone();
        present_exit.connect_clicked(move |_| st.stop_presentation());
        let st = state.clone();
        reading_btn.connect_clicked(move |_| st.toggle_tools());
    }

    // Modifier wheel: Ctrl+wheel zoom and Alt+wheel page change everywhere
    {
        let st = state.clone();
        win.add_events(gdk::EventMask::SCROLL_MASK);
        win.connect_scroll_event(move |_, event| st.handle_modifier_scroll(event));
        for widget in [
            state.reader_area.clone().upcast::<gtk::Widget>(),
            state.text_scroll.clone().upcast::<gtk::Widget>(),
            state.csv_scroll.clone().upcast::<gtk::Widget>(),
        ] {
            let st = state.clone();
            widget.add_events(gdk::EventMask::SCROLL_MASK);
            widget.connect_scroll_event(move |_, event| st.handle_modifier_scroll(event));
        }
    }

    // Reader mode rendering and controls
    {
        let st = state.clone();
        reader_area.connect_draw(move |area, cr| {
            if !st.is_reader_kind() {
                glib::Propagation::Proceed
            } else {
                let w = f64::from(area.allocated_width());
                let h = f64::from(area.allocated_height());
                let pages = st.data.reader_pages.borrow();
                let style = crate::reader::BookStyle {
                    font_size: st.reading_font_size(),
                    margin_ratio: crate::reader::margin_ratio(&st.data.reading_margins.borrow()),
                    paper: st.data.reading_paper.borrow().clone(),
                    dark_theme: preferences::is_dark(),
                    bottom_left: 12.0,
                    bottom_right: if st.data.tools_visible.get() { 0.0 } else { 12.0 },
                };
                let selection = match (
                    st.data.reader_sel_start.get(),
                    st.data.reader_sel_end.get(),
                ) {
                    (Some(start), Some(end)) => Some((start, end)),
                    _ => None,
                };
                if st.data.reader_flip_active.get() {
                    crate::reader::draw_book_transition(
                        cr,
                        w,
                        h,
                        &pages,
                        &st.data.reader_title.borrow(),
                        st.data.reader_flip_from.get(),
                        st.data.reader_flip_to.get(),
                        st.data.reader_flip_progress.get(),
                        &style,
                        selection,
                    );
                } else {
                    crate::reader::draw_book(
                        cr,
                        w,
                        h,
                        &pages,
                        &st.data.reader_title.borrow(),
                        st.data.reader_page.get(),
                        &style,
                        selection,
                    );
                }
                glib::Propagation::Stop
            }
        });
        let st = state.clone();
        reader_area.connect_size_allocate(move |area, _| {
            let w = f64::from(area.allocated_width());
            let h = f64::from(area.allocated_height());
            if w > 2.0 && h > 2.0 {
                st.reflow_reader(w, h);
            }
        });
        reader_area.add_events(
            gdk::EventMask::BUTTON_PRESS_MASK
                | gdk::EventMask::BUTTON_RELEASE_MASK
                | gdk::EventMask::POINTER_MOTION_MASK
                | gdk::EventMask::BUTTON1_MOTION_MASK,
        );
        let st = state.clone();
        reader_area.connect_button_press_event(move |area, event| {
            if event.button() != 1 || !st.reader_book_active() {
                return glib::Propagation::Proceed;
            }
            let w = f64::from(area.allocated_width().max(1));
            let h = f64::from(area.allocated_height().max(1));
            let (x, y) = event.position();
            let style = crate::reader::BookStyle {
                font_size: st.reading_font_size(),
                margin_ratio: crate::reader::margin_ratio(&st.data.reading_margins.borrow()),
                paper: st.data.reading_paper.borrow().clone(),
                dark_theme: preferences::is_dark(),
                bottom_left: 12.0,
                bottom_right: if st.data.tools_visible.get() { 0.0 } else { 12.0 },
            };
            let pages = st.data.reader_pages.borrow();
            if let Some(pos) = crate::reader::hit_test(
                w,
                h,
                &style,
                &pages,
                st.data.reader_page.get(),
                x,
                y,
            ) {
                st.data.reader_sel_start.set(Some(pos));
                st.data.reader_sel_end.set(Some(pos));
                st.data.reader_selection_text.borrow_mut().clear();
                st.data.reader_selecting.set(true);
                area.queue_draw();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        let st = state.clone();
        reader_area.connect_motion_notify_event(move |area, event| {
            if !st.data.reader_selecting.get() || !st.reader_book_active() {
                return glib::Propagation::Proceed;
            }
            let w = f64::from(area.allocated_width().max(1));
            let h = f64::from(area.allocated_height().max(1));
            let (x, y) = event.position();
            let style = crate::reader::BookStyle {
                font_size: st.reading_font_size(),
                margin_ratio: crate::reader::margin_ratio(&st.data.reading_margins.borrow()),
                paper: st.data.reading_paper.borrow().clone(),
                dark_theme: preferences::is_dark(),
                bottom_left: 12.0,
                bottom_right: if st.data.tools_visible.get() { 0.0 } else { 12.0 },
            };
            let pages = st.data.reader_pages.borrow();
            if let Some(pos) = crate::reader::hit_test(
                w,
                h,
                &style,
                &pages,
                st.data.reader_page.get(),
                x,
                y,
            ) {
                if st.data.reader_sel_end.get() != Some(pos) {
                    st.data.reader_sel_end.set(Some(pos));
                    if let Some(start) = st.data.reader_sel_start.get() {
                        *st.data.reader_selection_text.borrow_mut() =
                            crate::reader::selection_text(&pages, start, pos);
                    }
                    area.queue_draw();
                }
            }
            glib::Propagation::Stop
        });
        let st = state.clone();
        reader_area.connect_button_release_event(move |area, _| {
            if st.data.reader_selecting.get() && st.reader_book_active() {
                st.data.reader_selecting.set(false);
                let pages = st.data.reader_pages.borrow();
                if let (Some(start), Some(end)) = (
                    st.data.reader_sel_start.get(),
                    st.data.reader_sel_end.get(),
                ) {
                    *st.data.reader_selection_text.borrow_mut() =
                        crate::reader::selection_text(&pages, start, end);
                }
                area.queue_draw();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }

    // Canvas draw + pointer handlers
    let data_draw = data.clone();
    canvas.connect_draw(move |area, cr| {
        let w = f64::from(area.allocated_width());
        let h = f64::from(area.allocated_height());
        draw_canvas(cr, w, h, &data_draw);
        glib::Propagation::Proceed
    });
    let st = state.clone();
    canvas.connect_scroll_event(move |_, event| {
        if event.state().contains(gdk::ModifierType::MOD1_MASK)
            || event.state().contains(gdk::ModifierType::CONTROL_MASK)
        {
            return st.handle_modifier_scroll(event);
        }
        if matches!(st.data.kind.get(), DocumentKind::Sheet | DocumentKind::Csv) {
            let w = f64::from(st.canvas.allocated_width().max(1));
            let h = f64::from(st.canvas.allocated_height().max(1));
            let sheets = st.data.sheets.borrow();
            if let Some(sheet) = sheets.get(st.data.sheet_index.get().min(sheets.len().saturating_sub(1))) {
                let layout = sheet_layout(sheet, w, h, st.data.sheet_scroll.get());
                let (dx, dy) = match event.direction() {
                    gdk::ScrollDirection::Up => (0.0, -30.0),
                    gdk::ScrollDirection::Down => (0.0, 30.0),
                    gdk::ScrollDirection::Left => (-40.0, 0.0),
                    gdk::ScrollDirection::Right => (40.0, 0.0),
                    gdk::ScrollDirection::Smooth => {
                        let (ddx, ddy) = event.delta();
                        (ddx * 40.0, ddy * 30.0)
                    }
                    _ => (0.0, 0.0),
                };
                let shift = event.state().contains(gdk::ModifierType::SHIFT_MASK);
                let scroll = if shift {
                    (layout.scroll.0 + if dx != 0.0 { dx } else { dy * 1.6 }, layout.scroll.1)
                } else {
                    (layout.scroll.0 + dx, layout.scroll.1 + dy)
                };
                st.data.sheet_scroll.set((
                    scroll.0.clamp(0.0, layout.max_scroll_x),
                    scroll.1.clamp(0.0, layout.max_scroll_y),
                ));
                st.canvas.queue_draw();
            }
            return glib::Propagation::Stop;
        }
        let factor: f64 = match event.direction() {
            gdk::ScrollDirection::Up => 1.15,
            gdk::ScrollDirection::Down => 1.0 / 1.15,
            gdk::ScrollDirection::Smooth => {
                let (_, dy) = event.delta();
                if dy < 0.0 { 1.12 } else if dy > 0.0 { 1.0 / 1.12 } else { 1.0 }
            }
            _ => 1.0,
        };
        if (factor - 1.0).abs() > 1e-4 {
            st.canvas_zoom_at(factor);
        }
        glib::Propagation::Stop
    });
    let st = state.clone();
    canvas.connect_button_press_event(move |_, event| {
        if event.button() != 1 {
            return glib::Propagation::Proceed;
        }
        if st.data.presentation_active.get() {
            st.presentation_step(1);
            return glib::Propagation::Stop;
        }
        let (x, y) = event.position();
        if event.event_type() == gdk::EventType::DoubleButtonPress {
            if st.data.kind.get().is_image() && st.data.pixbuf.borrow().is_some() {
                if st.data.auto_fit.get() { st.actual_size(); } else { st.fit_current(); }
                return glib::Propagation::Stop;
            }
        }
        st.canvas_handle_press(x, y);
        glib::Propagation::Stop
    });
    let st = state.clone();
    canvas.connect_motion_notify_event(move |_, event| {
        if st.data.presentation_active.get() && !st.data.present_controls_visible.get() {
            st.show_presentation_controls();
        }
        let (x, y) = event.position();
        st.canvas_handle_motion(x, y);
        glib::Propagation::Proceed
    });
    let st = state.clone();
    canvas.connect_button_release_event(move |_, event| {
        if event.button() == 1 {
            let (x, y) = event.position();
            st.canvas_handle_release(x, y);
        }
        glib::Propagation::Proceed
    });
    let st = state.clone();
    canvas.connect_size_allocate(move |_, _| st.schedule_layout_refresh());

    // Top bar actions
    let st = state.clone();
    state.open_btn.connect_clicked(move |_| st.open_dialog());
    let st = state.clone();
    state.notice_open.connect_clicked(move |_| st.open_dialog());
    let st = state.clone();
    state.save_btn.connect_clicked(move |_| {
        match st.data.kind.get() {
            DocumentKind::Image => st.export_image_dialog(),
            DocumentKind::Video => st.save_video_frame(),
            _ if st.data.kind.get().is_pdf() => st.save_pdf_copy(),
            _ => {}
        }
    });
    let st = state.clone();
    state.print_btn.connect_clicked(move |_| st.print_current());
    let st = state.clone();
    state.sidebar_btn.connect_clicked(move |_| st.toggle_sidebar());
    let st = state.clone();
    state.tools_btn.connect_clicked(move |_| st.toggle_tools());
    let st = state.clone();
    state.edit_btn.connect_clicked(move |_| {
        if !st.data.tools_visible.get() {
            st.data.tools_visible.set(true);
            reveal(&st.tools_root);
        } else {
            st.data.tools_visible.set(false);
            st.tools_root.set_visible(false);
            st.update_nav_controls();
            return;
        }
        st.refresh_tools_panel();
    });
    let st = state.clone();
    state.find_btn.connect_clicked(move |_| st.open_search());
    let st = state.clone();
    state.slideshow_btn.connect_clicked(move |_| st.toggle_slideshow());

    // Pill / navigation controls
    let st = state.clone();
    state.prev_btn.connect_clicked(move |_| st.step_gallery(-1));
    let st = state.clone();
    state.next_btn.connect_clicked(move |_| st.step_gallery(1));
    let st = state.clone();
    state.stage_prev_btn.connect_clicked(move |_| st.step_gallery(-1));
    let st = state.clone();
    state.stage_next_btn.connect_clicked(move |_| st.step_gallery(1));
    let st = state.clone();
    state.zoom_out_btn.connect_clicked(move |_| st.zoom_out());
    let st = state.clone();
    state.zoom_in_btn.connect_clicked(move |_| st.zoom_in());
    let st = state.clone();
    state.zoom_lbl.connect_clicked(move |_| st.actual_size());
    let st = state.clone();
    state.fit_btn.connect_clicked(move |_| st.fit_current());
    let st = state.clone();
    state.rot_l_btn.connect_clicked(move |_| st.rotate(-1));
    let st = state.clone();
    state.rot_r_btn.connect_clicked(move |_| st.rotate(1));
    let st = state.clone();
    state.two_page_btn.connect_clicked(move |_| st.toggle_two_page());
    let st = state.clone();
    state.page_entry.connect_activate(move |entry| {
        if let Ok(value) = entry.text().trim().parse::<usize>() {
            if value > 0 {
                st.go_to_page(value - 1);
            }
        }
        st.update_nav_controls();
    });
    let st = state.clone();
    state.info_btn.connect_clicked(move |_| {
        let show = !st.info_card.is_visible();
        if show {
            reveal(&st.info_card);
            st.update_info_card();
        } else {
            st.info_card.set_visible(false);
        }
    });

    // Info card actions
    let st = state.clone();
    state.info_rot_l.connect_clicked(move |_| st.rotate(-1));
    let st = state.clone();
    state.info_rot_r.connect_clicked(move |_| st.rotate(1));
    let st = state.clone();
    state.info_flip_h.connect_clicked(move |_| st.toggle_flip(true));
    let st = state.clone();
    state.info_flip_v.connect_clicked(move |_| st.toggle_flip(false));
    let st = state.clone();
    state.info_reset.connect_clicked(move |_| st.reset_view());
    let st = state.clone();
    state.info_copy.connect_clicked(move |_| st.copy_image());

    // Search bar
    let st = state.clone();
    state.search_entry.connect_activate(move |_| st.run_search());
    let st = state.clone();
    state.search_close.connect_clicked(move |_| st.close_search());
    let st = state.clone();
    state.search_prev.connect_clicked(move |_| st.step_search(-1));
    let st = state.clone();
    state.search_next.connect_clicked(move |_| st.step_search(1));

    // Video transport
    {
        let st = state.clone();
        video_play_btn.connect_clicked(move |_| {
            if let Some(player) = st.data.video_player.borrow().clone() {
                player.toggle();
                st.video_play_btn.set_label(if player.is_playing() { "❚❚" } else { "▶" });
            }
        });
        let st = state.clone();
        video_back.connect_clicked(move |_| {
            if let Some(player) = st.data.video_player.borrow().clone() {
                player.seek((player.current_time() - 10.0).max(0.0));
            }
        });
        let st = state.clone();
        video_fwd.connect_clicked(move |_| {
            if let Some(player) = st.data.video_player.borrow().clone() {
                let target = (player.current_time() + 10.0).min(player.duration());
                player.seek(target);
            }
        });
        let st = state.clone();
        video_mute_btn.connect_clicked(move |_| {
            if let Some(player) = st.data.video_player.borrow().clone() {
                let muted = !player.muted.get();
                player.muted.set(muted);
                st.video_mute_btn.set_label(if muted { "Mute" } else { "Vol" });
                st.video_mute_btn.set_tooltip_text(Some(if muted { "Unmute audio" } else { "Mute audio" }));
            }
        });
        let st = state.clone();
        video_loop_btn.connect_clicked(move |_| {
            if let Some(player) = st.data.video_player.borrow().clone() {
                let loop_enabled = !player.loop_enabled().get();
                player.loop_enabled().set(loop_enabled);
                st.video_loop_btn.style_context().remove_class("active");
                if loop_enabled {
                    st.video_loop_btn.style_context().add_class("active");
                }
            }
        });
        let st = state.clone();
        video_speed_btn.connect_clicked(move |_| {
            if let Some(player) = st.data.video_player.borrow().clone() {
                const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
                let current = player.speed();
                let next = SPEEDS
                    .iter()
                    .copied()
                    .find(|value| *value > current + 1e-3)
                    .unwrap_or(SPEEDS[0]);
                player.set_speed(next);
                let label = if (next - 1.0).abs() < 1e-3 {
                    "1.0×".to_string()
                } else {
                    format!("{next:.2}×").replace("0×", "×")
                };
                st.video_speed_btn.set_label(&label);
                st.video_speed_btn.set_tooltip_text(Some(&format!("Playback speed {next}x")));
            }
        });
        let st = state.clone();
        video_audio_btn.connect_clicked(move |_| {
            if let Some(player) = st.data.video_player.borrow().clone() {
                let tracks = st.data.video_audio_tracks.borrow().clone();
                if tracks.is_empty() {
                    return;
                }
                let current = player.audio_track();
                let index = tracks
                    .iter()
                    .position(|track| track.ordinal == current)
                    .unwrap_or(0);
                let next = (index + 1) % tracks.len();
                player.set_audio_track(tracks[next].ordinal);
                st.video_audio_btn.set_label(&format!("Audio {}", next + 1));
                st.video_audio_btn.set_tooltip_text(Some(&tracks[next].label));
            }
        });
        let st = state.clone();
        video_sub_btn.connect_clicked(move |_| {
            if let Some(player) = st.data.video_player.borrow().clone() {
                let tracks = st.data.video_subtitle_tracks.borrow().clone();
                if tracks.is_empty() {
                    return;
                }
                let current = st.data.video_subtitle_index.get();
                let next = if current + 1 >= tracks.len() as isize { -1 } else { current + 1 };
                st.data.video_subtitle_index.set(next);
                if next < 0 {
                    player.set_subtitles(Vec::new());
                    *st.data.video_subtitle_text.borrow_mut() = None;
                    st.video_sub_btn.set_label("CC");
                    st.video_sub_btn.set_tooltip_text(Some("Subtitles off"));
                    st.video_sub_btn.style_context().remove_class("active");
                } else {
                    let track = &tracks[next as usize];
                    let cues = load_subtitle_cues(&player.path, &track.source);
                    player.set_subtitles(cues);
                    st.video_sub_btn.set_label(&format!("CC {}", next + 1));
                    st.video_sub_btn.set_tooltip_text(Some(&track.label));
                    st.video_sub_btn.style_context().add_class("active");
                }
                st.canvas.queue_draw();
            }
        });
        let st = state.clone();
        video_settings_btn.connect_clicked(move |_| st.toggle_video_settings());
        let st = state.clone();
        video_settings_close.connect_clicked(move |_| {
            st.data.tools_visible.set(false);
            st.video_settings_card.set_visible(false);
            st.update_nav_controls();
        });
        let st = state.clone();
        video_full.connect_clicked(move |_| st.toggle_fullscreen());
        let st = state.clone();
        video_seek.connect_button_press_event(move |_, _| {
            st.data.video_seeking.set(true);
            glib::Propagation::Proceed
        });
        let st = state.clone();
        video_seek.connect_button_release_event(move |scale, _| {
            if let Some(player) = st.data.video_player.borrow().clone() {
                let value = scale.value();
                player.seek(value);
            }
            st.data.video_seeking.set(false);
            glib::Propagation::Proceed
        });
        let st = state.clone();
        state.video_seek.connect_value_changed(move |scale| {
            if st.data.video_seeking.get() {
                return;
            }
            if let Some(player) = st.data.video_player.borrow().clone() {
                let current = player.current_time();
                if (scale.value() - current).abs() > 1.2 && scale.value() > 0.0 {
                    st.data.video_seeking.set(true);
                    st.data.video_seeking.set(false);
                }
            }
        });
    }

    // Overflow menu is rebuilt per open so it only lists actions valid for the current document.
    {
        let st = state.clone();
        state.overflow_btn.connect_clicked(move |button| st.show_overflow_menu(button));
    }

    // Native global menu actions (only active when the session bus exports it)
    {
        let st = state.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
            while let Ok(action) = menu_receiver.try_recv() {
                let command = match action {
                    crate::menu_export::MenuAction::Open => "open",
                    crate::menu_export::MenuAction::CloseTab => "closetab",
                    crate::menu_export::MenuAction::Save => "save",
                    crate::menu_export::MenuAction::Print => "print",
                    crate::menu_export::MenuAction::Find => "find",
                    crate::menu_export::MenuAction::Tools => "tools",
                    crate::menu_export::MenuAction::Edit => "edit",
                    crate::menu_export::MenuAction::Info => "info",
                    crate::menu_export::MenuAction::Undo => "undo",
                    crate::menu_export::MenuAction::Redo => "redo",
                    crate::menu_export::MenuAction::Fullscreen => "fullscreen",
                    crate::menu_export::MenuAction::Slideshow => "slideshow",
                    crate::menu_export::MenuAction::Present => "present",
                    crate::menu_export::MenuAction::Fit => "fit",
                    crate::menu_export::MenuAction::Actual => "actual",
                    crate::menu_export::MenuAction::RotateLeft => "rotate-left",
                    crate::menu_export::MenuAction::RotateRight => "rotate-right",
                    crate::menu_export::MenuAction::TwoPage => "two-page",
                    crate::menu_export::MenuAction::Sidebar => "sidebar",
                    crate::menu_export::MenuAction::About => "about",
                    crate::menu_export::MenuAction::Quit => "quit",
                };
                run_menu_action(&st, command);
            }
            glib::ControlFlow::Continue
        });
    }

    // Keyboard shortcuts
    let st = state.clone();
    win.connect_key_press_event(move |_, event| {
        let ctrl = event.state().contains(gdk::ModifierType::CONTROL_MASK);
        let shift = event.state().contains(gdk::ModifierType::SHIFT_MASK);
        let key = event.keyval();
        if !ctrl && st.reader_book_active() {
            match key {
                gdk::keys::constants::Left | gdk::keys::constants::Page_Up => {
                    st.reader_turn(-2);
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::Right | gdk::keys::constants::Page_Down | gdk::keys::constants::space => {
                    st.reader_turn(2);
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
        }
        if st.data.presentation_active.get() {
            match key {
                gdk::keys::constants::Escape | gdk::keys::constants::F5 => st.stop_presentation(),
                gdk::keys::constants::Right
                | gdk::keys::constants::Page_Down
                | gdk::keys::constants::space
                | gdk::keys::constants::Return
                | gdk::keys::constants::KP_Enter => st.presentation_step(1),
                gdk::keys::constants::Left
                | gdk::keys::constants::Page_Up
                | gdk::keys::constants::BackSpace => st.presentation_step(-1),
                gdk::keys::constants::Home => st.presentation_go(0),
                gdk::keys::constants::End => {
                    let last = st.data.pages.borrow().len().saturating_sub(1);
                    st.presentation_go(last);
                }
                gdk::keys::constants::h | gdk::keys::constants::H => st.toggle_presentation_controls(),
                _ => {}
            }
            return glib::Propagation::Stop;
        }
        if key == gdk::keys::constants::F5 {
            if st.data.kind.get() == DocumentKind::Slides {
                st.toggle_presentation();
            }
            return glib::Propagation::Stop;
        }
        if ctrl && matches!(key, gdk::keys::constants::o | gdk::keys::constants::O)
            || ctrl && matches!(key, gdk::keys::constants::t | gdk::keys::constants::T)
        {
            st.open_dialog();
            return glib::Propagation::Stop;
        }
        if ctrl && matches!(key, gdk::keys::constants::w | gdk::keys::constants::W) {
            st.close_tab(st.data.active_tab.get());
            return glib::Propagation::Stop;
        }
        if ctrl && matches!(key, gdk::keys::constants::Tab) {
            let count = st.data.tabs.borrow().len();
            if count > 1 {
                let next = if shift {
                    (st.data.active_tab.get() + count - 1) % count
                } else {
                    (st.data.active_tab.get() + 1) % count
                };
                st.activate_tab(next);
            }
            return glib::Propagation::Stop;
        }
        if ctrl && matches!(key, gdk::keys::constants::p | gdk::keys::constants::P) {
            st.print_current();
            return glib::Propagation::Stop;
        }
        if ctrl && matches!(key, gdk::keys::constants::f | gdk::keys::constants::F) {
            st.open_search();
            return glib::Propagation::Stop;
        }
        if ctrl && matches!(key, gdk::keys::constants::c | gdk::keys::constants::C) {
            if st.data.kind.get().is_paged()
                || matches!(st.data.kind.get(), DocumentKind::Sheet | DocumentKind::Csv)
                || st.is_reader_kind()
            {
                st.copy_selection();
            } else if st.data.kind.get().is_image() {
                st.copy_image();
            }
            return glib::Propagation::Stop;
        }
        if ctrl && matches!(key, gdk::keys::constants::a | gdk::keys::constants::A) {
            if matches!(st.data.kind.get(), DocumentKind::Sheet | DocumentKind::Csv) {
                let sheets = st.data.sheets.borrow();
                if let Some(sheet) = sheets.get(st.data.sheet_index.get()) {
                    st.data.sheet_selection.set(Some((0, 0, sheet.max_row, sheet.max_col)));
                    st.canvas.queue_draw();
                }
                return glib::Propagation::Stop;
            }
        }
        if ctrl && matches!(key, gdk::keys::constants::z | gdk::keys::constants::Z) {
            if shift { st.pdf_redo(); } else { st.pdf_undo(); }
            return glib::Propagation::Stop;
        }
        if ctrl && matches!(key, gdk::keys::constants::y | gdk::keys::constants::Y) {
            st.pdf_redo();
            return glib::Propagation::Stop;
        }
        if ctrl && matches!(key, gdk::keys::constants::_0 | gdk::keys::constants::KP_0) {
            st.reset_view();
            return glib::Propagation::Stop;
        }
        if ctrl && matches!(key, gdk::keys::constants::plus | gdk::keys::constants::equal | gdk::keys::constants::KP_Add) {
            st.zoom_in();
            return glib::Propagation::Stop;
        }
        if ctrl && matches!(key, gdk::keys::constants::minus | gdk::keys::constants::KP_Subtract) {
            st.zoom_out();
            return glib::Propagation::Stop;
        }
        match key {
            gdk::keys::constants::Left => { st.step_gallery(-1); glib::Propagation::Stop }
            gdk::keys::constants::Right => { st.step_gallery(1); glib::Propagation::Stop }
            gdk::keys::constants::Page_Down => {
                if st.data.kind.get().is_paged() { st.step_page(1); } else { st.step_gallery(1); }
                glib::Propagation::Stop
            }
            gdk::keys::constants::Page_Up => {
                if st.data.kind.get().is_paged() { st.step_page(-1); } else { st.step_gallery(-1); }
                glib::Propagation::Stop
            }
            gdk::keys::constants::plus | gdk::keys::constants::equal | gdk::keys::constants::KP_Add => {
                st.zoom_in(); glib::Propagation::Stop
            }
            gdk::keys::constants::minus | gdk::keys::constants::KP_Subtract => {
                st.zoom_out(); glib::Propagation::Stop
            }
            gdk::keys::constants::_0 | gdk::keys::constants::KP_0 => { st.actual_size(); glib::Propagation::Stop }
            gdk::keys::constants::f | gdk::keys::constants::F => { st.fit_current(); glib::Propagation::Stop }
            gdk::keys::constants::r | gdk::keys::constants::R => {
                st.rotate(if shift { -1 } else { 1 }); glib::Propagation::Stop
            }
            gdk::keys::constants::h | gdk::keys::constants::H => { st.toggle_flip(true); glib::Propagation::Stop }
            gdk::keys::constants::v | gdk::keys::constants::V => { st.toggle_flip(false); glib::Propagation::Stop }
            gdk::keys::constants::i | gdk::keys::constants::I => {
                let show = !st.info_card.is_visible();
                if show { reveal(&st.info_card); st.update_info_card(); } else { st.info_card.set_visible(false); }
                glib::Propagation::Stop
            }
            gdk::keys::constants::space => {
                if st.data.slideshow_active.get() {
                    st.toggle_slideshow_pause();
                    return glib::Propagation::Stop;
                }
                if st.data.kind.get() == DocumentKind::Video {
                    if let Some(player) = st.data.video_player.borrow().clone() {
                        player.toggle();
                        st.video_play_btn.set_label(if player.is_playing() { "❚❚" } else { "▶" });
                    }
                    return glib::Propagation::Stop;
                }
                if !st.data.gif_frames.borrow().is_empty() {
                    st.toggle_gif_play();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
            gdk::keys::constants::Escape => {
                if st.data.slideshow_active.get() { st.stop_slideshow(); return glib::Propagation::Stop; }
                if st.data.search_open.get() { st.close_search(); return glib::Propagation::Stop; }
                if st.info_card.is_visible() { st.info_card.set_visible(false); return glib::Propagation::Stop; }
                glib::Propagation::Proceed
            }
            gdk::keys::constants::F11 => { st.toggle_fullscreen(); glib::Propagation::Stop }
            _ => glib::Propagation::Proceed,
        }
    });

    let targets = gtk::TargetList::new(&[gtk::TargetEntry::new("text/uri-list", gtk::TargetFlags::empty(), 0)]);
    win.drag_dest_set_target_list(Some(&targets));
    let st = state.clone();
    win.connect_drag_data_received(move |_, _, _, _, data, _, _| {
        if let Some(uri) = data.uris().first() {
            if let Ok((path, _)) = glib::filename_from_uri(uri) {
                st.open_path_in_tab(path);
            }
        }
    });

    preferences::repaint_on_change(&canvas);
    preferences::repaint_on_change(&root);

    if let Some(path) = initial {
        let st = state.clone();
        glib::idle_add_local_once(move || {
            st.data.tab_syncing.set(false);
            st.open_path_in_tab(path);
        });
    } else {
        let st = state.clone();
        glib::idle_add_local_once(move || st.restore_session());
    }

    glass
}

impl AppState {
    fn stop_gif_animation(&self) {
        if let Some(id) = self.data.gif_timer.borrow_mut().take() {
            id.remove();
        }
        self.data.gif_frames.borrow_mut().clear();
        self.data.gif_index.set(0);
        self.data.gif_playing.set(true);
    }

    fn start_gif_animation(&self) {
        let delay = self
            .data
            .gif_frames
            .borrow()
            .get(self.data.gif_index.get())
            .map(|(_, delay)| *delay)
            .unwrap_or(100);
        if !self.data.gif_playing.get() {
            return;
        }
        let st = self.clone();
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(u64::from(delay.max(20))), move || {
            st.gif_next_frame(true);
        });
        if let Some(previous) = self.data.gif_timer.borrow_mut().replace(id) {
            previous.remove();
        }
    }

    fn gif_next_frame(&self, schedule: bool) {
        let count = self.data.gif_frames.borrow().len();
        if count == 0 {
            return;
        }
        let index = (self.data.gif_index.get() + 1) % count;
        self.data.gif_index.set(index);
        if self.data.edit.borrow().is_identity() && self.data.paint_strokes.borrow().is_empty() {
            if let Some((frame, _)) = self.data.gif_frames.borrow().get(index).cloned() {
                *self.data.rendered.borrow_mut() = Some(frame);
            }
        }
        self.canvas.queue_draw();
        self.update_nav_controls();
        if schedule {
            self.start_gif_animation();
        }
    }

    fn toggle_gif_play(&self) {
        if self.data.gif_frames.borrow().is_empty() {
            return;
        }
        let playing = !self.data.gif_playing.get();
        self.data.gif_playing.set(playing);
        if playing {
            self.start_gif_animation();
        } else if let Some(id) = self.data.gif_timer.borrow_mut().take() {
            id.remove();
        }
        self.refresh_tools_panel();
    }

    fn stop_video(&self) {
        if let Some(id) = self.data.video_timer.borrow_mut().take() {
            id.remove();
        }
        if let Some(player) = self.data.video_player.borrow_mut().take() {
            player.pause();
        }
        *self.data.video_frame.borrow_mut() = None;
        self.data.video_audio_tracks.borrow_mut().clear();
        self.data.video_subtitle_tracks.borrow_mut().clear();
        self.data.video_subtitle_index.set(-1);
        *self.data.video_subtitle_text.borrow_mut() = None;
    }

    fn load_video_document(&self, path: &Path) {
        self.stop_video();
        match VideoPlayer::open(path) {
            Ok(player) => {
                let player = Rc::new(player);
                let (audio_tracks, subtitle_tracks) = crate::video::probe_streams(path);
                *self.data.video_audio_tracks.borrow_mut() = audio_tracks;
                *self.data.video_subtitle_tracks.borrow_mut() = subtitle_tracks;
                self.data.video_subtitle_index.set(-1);
                *self.data.video_subtitle_text.borrow_mut() = None;
                let audio_count = self.data.video_audio_tracks.borrow().len();
                let subtitle_count = self.data.video_subtitle_tracks.borrow().len();
                if audio_count > 0 {
                    reveal(&self.video_audio_btn);
                    self.video_audio_btn.set_label("Audio 1");
                    let label = self.data.video_audio_tracks.borrow()[0].label.clone();
                    self.video_audio_btn.set_tooltip_text(Some(&label));
                } else {
                    self.video_audio_btn.set_visible(false);
                }
                if subtitle_count > 0 {
                    reveal(&self.video_sub_btn);
                    self.video_sub_btn.set_label("CC");
                    self.video_sub_btn.set_tooltip_text(Some("Subtitles off"));
                    self.video_sub_btn.style_context().remove_class("active");
                } else {
                    self.video_sub_btn.set_visible(false);
                }
                reveal(&self.video_speed_btn);
                self.video_speed_btn.set_label("1.0×");
                *self.data.video_player.borrow_mut() = Some(player.clone());
                self.video_seek.set_range(0.0, player.duration().max(1.0));
                self.video_seek.set_value(0.0);
                player.play();
                self.canvas.set_visible(true);
                reveal(&self.video_dock);
                self.sidebar_root.set_visible(false);
                self.tools_root.set_visible(false);
                let st = self.clone();
                let id = glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
                    let Some(player) = st.data.video_player.borrow().clone() else {
                        return glib::ControlFlow::Break;
                    };
                    if let Some(frame) = player.peek_frame() {
                        *st.data.video_frame.borrow_mut() = Some(frame);
                        st.canvas.queue_draw();
                    }
                    let time = player.current_time();
                    let subtitle = player.subtitle_at(time);
                    {
                        let mut slot = st.data.video_subtitle_text.borrow_mut();
                        if *slot != subtitle {
                            *slot = subtitle;
                            st.canvas.queue_draw();
                        }
                    }
                    if !st.data.video_seeking.get() {
                        st.video_seek.set_value(time);
                    }
                    st.video_time_lbl.set_text(&format!(
                        "{} / {}",
                        VideoPlayer::format_time(time),
                        VideoPlayer::format_time(player.duration())
                    ));
                    let playing = player.is_playing();
                    st.video_play_btn.set_label(if playing { "❚❚" } else { "▶" });
                    if !playing && player.duration() > 0.0 && time >= player.duration() - 0.15 && player.loop_enabled().get() {
                        player.restart_at(0.0);
                        player.play();
                    }
                    glib::ControlFlow::Continue
                });
                if let Some(previous) = self.data.video_timer.borrow_mut().replace(id) {
                    previous.remove();
                }
                self.dims_lbl.set_text(&format!(
                    "{} · {} · {} · {}",
                    player.format_name(),
                    player.resolution_text(),
                    VideoPlayer::format_time(player.duration()),
                    format_bytes(self.data.file_size.get())
                ));
                if self.data.gif_frames.borrow().is_empty() {
                    self.hide_notice();
                }
                self.update_info_card();
                self.update_nav_controls();
            }
            Err(error) => self.show_notice("Cannot play this video", &error),
        }
    }

    fn save_video_frame(&self) {
        let Some(frame) = self.data.video_frame.borrow().clone() else {
            show_message(&self.window, "Save frame", "No video frame is available yet.", MessageType::Info);
            return;
        };
        let suggestion = file_stem_suggestion(&self.data.path.borrow(), "-frame", "png");
        let Some(target) = choose_save_file(&self.window, "Save video frame", &suggestion, &["png", "jpg", "jpeg", "webp"]) else {
            return;
        };
        if let Some(rgba) = image_edit::pixbuf_to_rgba(&frame) {
            match image_edit::save_image_copy(&rgba, &target) {
                Ok(()) => show_message(&self.window, "Frame saved", &format!("Saved the frame to {}", target.display()), MessageType::Info),
                Err(error) => show_message(&self.window, "Save frame failed", &error, MessageType::Error),
            }
        }
    }

    fn apply_reading_style(&self) {
        let scale = self.data.reading_scale.get().clamp(70, 200);
        let paper = self.data.reading_paper.borrow().clone();
        let layout = self.data.reading_layout.borrow().clone();
        let size = (14.0 * f64::from(scale) / 100.0).round().max(9.0);
        let buffer = self.text_view.buffer().expect("text view buffer");
        let table = buffer.tag_table().expect("tag table");
        if let Some(old) = table.lookup("finn-size") {
            table.remove(&old);
        }
        let tag = gtk::TextTag::new(Some("finn-size"));
        tag.set_size_points(size);
        table.add(&tag);
        let start = buffer.start_iter();
        let end = buffer.end_iter();
        buffer.apply_tag(&tag, &start, &end);
        let (left, right, top, bottom) = if layout == "single" {
            (110, 110, 36, 36)
        } else {
            (48, 48, 32, 32)
        };
        self.text_view.set_left_margin(left);
        self.text_view.set_right_margin(right);
        self.text_view.set_top_margin(top);
        self.text_view.set_bottom_margin(bottom);
        let ctx = self.text_view.style_context();
        for class in ["viewer-paper-system", "viewer-paper-light", "viewer-paper-sepia", "viewer-paper-dark"] {
            ctx.remove_class(class);
        }
        ctx.add_class(&format!("viewer-paper-{paper}"));
        if self.is_reader_kind() {
            self.queue_reader_reflow();
        }
    }

    fn is_reader_kind(&self) -> bool {
        let kind = self.data.kind.get();
        kind.is_text_like() || kind == DocumentKind::Epub
    }

    fn reader_book_active(&self) -> bool {
        self.is_reader_kind() && self.data.reading_layout.borrow().as_str() == "book"
    }

    fn reading_font_size(&self) -> f64 {
        let text_scale = f64::from(self.data.reading_scale.get().clamp(70, 200)) / 100.0;
        let book_scale = f64::from(self.data.reading_book_scale.get().clamp(80, 140)) / 100.0;
        (15.0 * text_scale * book_scale).clamp(9.0, 48.0)
    }

    fn queue_reader_reflow(&self) {
        if !self.reader_book_active() {
            self.reader_area.queue_draw();
            return;
        }
        let w = f64::from(self.reader_area.allocated_width());
        let h = f64::from(self.reader_area.allocated_height());
        if w > 2.0 && h > 2.0 {
            self.reflow_reader(w, h);
        } else {
            self.reader_area.queue_draw();
        }
    }

    fn reflow_reader(&self, w: f64, h: f64) {
        if !self.reader_book_active() {
            return;
        }
        let (_, _, page_w, page_h) = crate::reader::book_geometry(w, h);
        let text = self.data.reader_text.borrow().clone();
        let margin = crate::reader::margin_ratio(&self.data.reading_margins.borrow());
        let pages = crate::reader::build_pages(&text, self.reading_font_size(), page_w, page_h, margin);
        let count = pages.len().max(1);
        let mut page = self.data.reader_page.get();
        if page >= count {
            page = ((count - 1) / 2) * 2;
        }
        page -= page % 2;
        self.data.reader_page.set(page);
        *self.data.reader_pages.borrow_mut() = pages;
        self.update_reader_bar();
        self.reader_area.queue_draw();
    }

    fn update_reader_bar(&self) {
        self.update_nav_controls();
    }

    fn stop_reader_flip(&self) {
        self.data.reader_flip_active.set(false);
        self.data.reader_flip_progress.set(1.0);
        if let Some(id) = self.data.reader_flip_timer.borrow_mut().take() {
            let _ = id.remove();
        }
    }

    fn reader_turn(&self, delta: isize) {
        let count = self.data.reader_pages.borrow().len().max(1);
        let current = self.data.reader_page.get() as isize;
        let target = (current + delta).clamp(0, ((count - 1) / 2 * 2) as isize) as usize;
        if target != self.data.reader_page.get() {
            let from = self.data.reader_page.get();
            self.data.reader_flip_from.set(from);
            self.data.reader_flip_to.set(target);
            self.data.reader_flip_progress.set(0.0);
            self.data.reader_flip_active.set(true);
            self.data.reader_page.set(target - target % 2);
            self.update_reader_bar();
            if let Some(id) = self.data.reader_flip_timer.borrow_mut().take() {
                let _ = id.remove();
            }
            let st = self.clone();
            let id = glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
                if !st.data.reader_flip_active.get() {
                    return glib::ControlFlow::Break;
                }
                let next = (st.data.reader_flip_progress.get() + 0.075).min(1.0);
                st.data.reader_flip_progress.set(next);
                st.reader_area.queue_draw();
                if next >= 1.0 {
                    st.data.reader_flip_active.set(false);
                    *st.data.reader_flip_timer.borrow_mut() = None;
                    glib::ControlFlow::Break
                } else {
                    glib::ControlFlow::Continue
                }
            });
            *self.data.reader_flip_timer.borrow_mut() = Some(id);
            self.reader_area.queue_draw();
        }
    }

    fn update_reading_view(&self) {
        if !self.is_reader_kind() {
            return;
        }
        if self.data.reading_layout.borrow().as_str() == "book" {
            self.text_scroll.set_visible(false);
            reveal(&self.reader_area);
            self.canvas.set_visible(false);
            self.queue_reader_reflow();
            self.reader_area.queue_draw();
        } else {
            self.reader_area.set_visible(false);
            self.text_scroll.set_no_show_all(false);
            reveal(&self.text_scroll);
            self.canvas.set_visible(false);
        }
        self.update_nav_controls();
    }

    fn session_file() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .unwrap_or_else(std::env::temp_dir);
        base.join("finn").join("viewer-session")
    }

    fn save_session(&self) {
        let tabs = self.data.tabs.borrow();
        let path = Self::session_file();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut text = format!("{}\n", self.data.active_tab.get());
        for tab in tabs.iter() {
            text.push_str(&tab.to_string_lossy());
            text.push('\n');
        }
        let _ = fs::write(path, text);
    }

    fn restore_session(&self) {
        let Ok(text) = fs::read_to_string(Self::session_file()) else {
            return;
        };
        let mut lines = text.lines();
        let active: usize = lines.next().and_then(|line| line.trim().parse().ok()).unwrap_or(0);
        let paths: Vec<PathBuf> = lines
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_file())
            .collect();
        if paths.is_empty() {
            return;
        }
        *self.data.tabs.borrow_mut() = paths.clone();
        let active = active.min(paths.len() - 1);
        self.data.active_tab.set(active);
        self.rebuild_tab_strip();
        self.load_path(paths[active].clone());
        self.refresh_sidebar();
        self.refresh_tools_panel();
        self.update_nav_controls();
    }

    fn rebuild_tab_strip(&self) {
        for child in self.tab_bar.children() {
            self.tab_bar.remove(&child);
        }
        let tabs = self.data.tabs.borrow().clone();
        let active = self.data.active_tab.get();
        let show = tabs.len() > 1;
        if show {
            reveal(&self.tab_strip);
        } else {
            self.tab_strip.set_visible(false);
        }
        if !show {
            return;
        }
        for (index, path) in tabs.iter().enumerate() {
            let row = Box::new(Orientation::Horizontal, 4);
            let title = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("Document")
                .to_string();
            let label = if index == active && self.data.dirty.get() {
                format!("• {title}")
            } else {
                title
            };
            let button = Button::with_label(&label);
            button.set_relief(gtk::ReliefStyle::None);
            button.set_tooltip_text(Some(&path.to_string_lossy()));
            button.style_context().add_class("viewer-tab");
            if index == active {
                button.style_context().add_class("active");
            }
            let st = self.clone();
            button.connect_clicked(move |_| st.activate_tab(index));
            let close = tool_button("×", "Close tab");
            let st_close = self.clone();
            close.connect_clicked(move |_| st_close.close_tab(index));
            row.pack_start(&button, true, true, 0);
            row.pack_start(&close, false, false, 0);
            row.show_all();
            self.tab_bar.pack_start(&row, false, false, 0);
        }
        self.tab_bar.show_all();
    }

    fn dirty_confirm_discard(&self, action: &str) -> bool {
        if !(self.data.kind.get().is_pdf() && self.data.dirty.get()) {
            return true;
        }
        let dialog = MessageDialog::new(
            Some(&self.window),
            gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
            MessageType::Question,
            gtk::ButtonsType::None,
            &format!("This PDF working copy has unsaved changes. Discard them before {action}?"),
        );
        dialog.set_title("Unsaved changes");
        dialog.add_button("Cancel", ResponseType::Cancel);
        dialog.add_button("Discard changes", ResponseType::Accept);
        let accepted = dialog.run() == ResponseType::Accept;
        dialog.close();
        accepted
    }

    fn open_path_in_tab(&self, path: PathBuf) {
        if !self.dirty_confirm_discard("opening another document") {
            return;
        }
        if self.data.tab_syncing.get() {
            self.load_path(path);
            return;
        }
        let existing = self.data.tabs.borrow().iter().position(|tab| tab == &path);
        let index = if let Some(index) = existing {
            index
        } else {
            let mut tabs = self.data.tabs.borrow_mut();
            tabs.push(path.clone());
            tabs.len() - 1
        };
        self.data.active_tab.set(index);
        self.data.tab_syncing.set(true);
        self.load_path(path);
        self.data.tab_syncing.set(false);
        self.rebuild_tab_strip();
        self.save_session();
    }

    fn activate_tab(&self, index: usize) {
        if index == self.data.active_tab.get() {
            return;
        }
        let Some(path) = self.data.tabs.borrow().get(index).cloned() else {
            return;
        };
        if !self.dirty_confirm_discard("switching tabs") {
            return;
        }
        self.data.active_tab.set(index);
        self.data.tab_syncing.set(true);
        self.load_path(path);
        self.data.tab_syncing.set(false);
        self.rebuild_tab_strip();
        self.save_session();
    }

    fn close_tab(&self, index: usize) {
        if !self.dirty_confirm_discard("closing the tab") {
            return;
        }
        let active = self.data.active_tab.get();
        let mut tabs = self.data.tabs.borrow_mut();
        if index >= tabs.len() {
            return;
        }
        tabs.remove(index);
        let remaining = tabs.len();
        drop(tabs);
        if remaining == 0 {
            self.stop_slideshow();
            self.stop_video();
            self.stop_gif_animation();
            self.engine.borrow_mut().close_document();
            self.clear_document_views();
            *self.data.path.borrow_mut() = None;
            self.data.kind.set(DocumentKind::Unsupported);
            self.filename_lbl.set_text("Viewer");
            self.dims_lbl.set_text("Open a document");
            self.show_notice("No document open", "Open an image, PDF, Office document, text, CSV, EPUB or video.");
            self.rebuild_tab_strip();
            self.update_nav_controls();
            self.save_session();
            return;
        }
        let new_index = if index < active {
            active - 1
        } else if active >= remaining {
            remaining - 1
        } else {
            active
        };
        self.data.active_tab.set(new_index);
        let path = self.data.tabs.borrow()[new_index].clone();
        self.data.tab_syncing.set(true);
        self.load_path(path);
        self.data.tab_syncing.set(false);
        self.rebuild_tab_strip();
        self.save_session();
    }

    fn export_image_dialog(&self) {
        let Some(rendered) = self.data.rendered.borrow().clone() else {
            show_message(&self.window, "Export", "Open an image first.", MessageType::Info);
            return;
        };
        let (orig_w, orig_h) = (rendered.width().max(1), rendered.height().max(1));
        let Some(values) = ask_fields(
            &self.window,
            "Export image",
            &[
                ("Resize width in px (0 = keep)", &orig_w.to_string()),
                ("Resize height in px (0 = keep)", &orig_h.to_string()),
                ("Quality for JPEG/WebP (1-100)", "90"),
            ],
        ) else {
            return;
        };
        let width: u32 = values[0].trim().parse().unwrap_or(0);
        let height: u32 = values[1].trim().parse().unwrap_or(0);
        let quality: u8 = values[2].trim().parse().unwrap_or(90).clamp(1, 100);
        let suggestion = file_stem_suggestion(&self.data.path.borrow(), "-export", "png");
        let Some(target) = choose_save_file(
            &self.window,
            "Export image",
            &suggestion,
            &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "pdf"],
        ) else {
            return;
        };
        let Some(mut rgba) = image_edit::pixbuf_to_rgba(&rendered) else {
            show_message(&self.window, "Export failed", "The image could not be read.", MessageType::Error);
            return;
        };
        if self.data.crop_mode.get() {
            rgba = image_edit::crop_normalized(&rgba, self.data.crop_rect.get());
        }
        let mut image = image_edit::transform_view(
            &rgba,
            self.data.rotation.get(),
            self.data.flip_h.get(),
            self.data.flip_v.get(),
        );
        if width > 0 || height > 0 {
            let (ow, oh) = image.dimensions();
            let (nw, nh) = match (width > 0, height > 0) {
                (true, true) => (width, height),
                (true, false) => (width, ((oh as f64) * (width as f64) / (ow as f64)).round().max(1.0) as u32),
                (false, true) => (((ow as f64) * (height as f64) / (oh as f64)).round().max(1.0) as u32, height),
                _ => (ow, oh),
            };
            if nw != ow || nh != oh {
                image = image::imageops::resize(&image, nw.max(1), nh.max(1), image::imageops::FilterType::Lanczos3);
            }
        }
        let is_pdf = target
            .extension()
            .and_then(|value| value.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("pdf"))
            .unwrap_or(false);
        let result = if is_pdf {
            save_image_as_pdf(&image, &target)
        } else {
            image_edit::save_image_with_options(&image, &target, quality)
        };
        match result {
            Ok(()) => {
                self.data.crop_mode.set(false);
                self.refresh_tools_panel();
                self.canvas.queue_draw();
                show_message(
                    &self.window,
                    "Export complete",
                    &format!("Saved a new file to {}", target.display()),
                    MessageType::Info,
                );
            }
            Err(error) => show_message(&self.window, "Export failed", &error, MessageType::Error),
        }
    }
}
