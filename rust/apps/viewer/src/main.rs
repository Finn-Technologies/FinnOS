//! FinnOS Viewer — pure-Rust frosted glass image viewer with spring zoom and HUD overlays.

mod view_math;

use finn_ui::{
    glass::{rounded_rect_path, GlassWindow, WindowControlsPill},
    gtk::{
        self, gdk, gdk_pixbuf::Pixbuf, glib, prelude::*, Align, Box, Button, DrawingArea,
        EventBox, FileChooserAction, FileChooserDialog, FileFilter, Label, Orientation, Overlay,
        ResponseType,
    },
    media, preferences,
    spring::{Spring, SpringController},
    style,
};
use std::{
    cell::{Cell, RefCell},
    f64::consts::FRAC_PI_2,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};
use view_math::{
    clamp_pan, clamp_zoom, collect_neighbors, fit_scale, format_bytes, is_pdf, step_index,
    SUPPORTED_EXTENSIONS,
};

struct ViewerData {
    pixbuf: RefCell<Option<Pixbuf>>,
    path: RefCell<Option<PathBuf>>,
    format_name: RefCell<String>,
    file_size: Cell<u64>,
    neighbors: RefCell<Vec<PathBuf>>,
    neighbor_idx: Cell<Option<usize>>,
    auto_fit: Cell<bool>,
    target_zoom: Cell<f64>,
    visual_zoom: Cell<f64>,
    rotation: Cell<i32>, // quarter turns (0..=3)
    pan_x: Cell<f64>,
    pan_y: Cell<f64>,
    dragging: Cell<bool>,
    drag_last: Cell<(f64, f64)>,
}

impl Default for ViewerData {
    fn default() -> Self {
        Self {
            pixbuf: RefCell::new(None),
            path: RefCell::new(None),
            format_name: RefCell::new(String::new()),
            file_size: Cell::new(0),
            neighbors: RefCell::new(Vec::new()),
            neighbor_idx: Cell::new(None),
            auto_fit: Cell::new(true),
            target_zoom: Cell::new(1.0),
            visual_zoom: Cell::new(1.0),
            rotation: Cell::new(0),
            pan_x: Cell::new(0.0),
            pan_y: Cell::new(0.0),
            dragging: Cell::new(false),
            drag_last: Cell::new((0.0, 0.0)),
        }
    }
}

#[derive(Clone)]
struct AppState {
    window: gtk::Window,
    canvas: DrawingArea,
    data: Rc<ViewerData>,
    zoom_spring: SpringController,
    filename_lbl: Label,
    dims_lbl: Label,
    zoom_lbl: Button,
    notice_box: Box,
    notice_title: Label,
    notice_body: Label,
    info_card: Box,
    info_text: Label,
    prev_btn: Button,
    next_btn: Button,
    nav_sensitive: Vec<Button>,
}

impl AppState {
    fn current_fit(&self) -> f64 {
        let Some(ref pb) = *self.data.pixbuf.borrow() else {
            return 1.0;
        };
        fit_scale(
            f64::from(self.canvas.allocated_width()),
            f64::from(self.canvas.allocated_height()),
            f64::from(pb.width()),
            f64::from(pb.height()),
            self.data.rotation.get(),
        )
    }

    fn sync_zoom_label(&self) {
        let pct = (self.data.target_zoom.get() * 100.0).round() as i32;
        self.zoom_lbl.set_label(&format!("{pct}%"));
    }

    fn sync_info_card(&self) {
        let text = match (self.data.path.borrow().as_ref(), self.data.pixbuf.borrow().as_ref()) {
            (Some(path), Some(pb)) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let deg = self.data.rotation.get().rem_euclid(4) * 90;
                let pct = (self.data.target_zoom.get() * 100.0).round() as i32;
                format!(
                    "File: {name}\nFormat: {}\nDimensions: {} × {} px\nSize: {}\nZoom: {pct}%  ·  Rotation: {deg}°\nPath: {}",
                    self.data.format_name.borrow(),
                    pb.width(),
                    pb.height(),
                    format_bytes(self.data.file_size.get()),
                    path.display(),
                )
            }
            (Some(path), None) => format!("Path: {}", path.display()),
            _ => "No image loaded.".into(),
        };
        self.info_text.set_text(&text);
    }

    fn set_zoom_fit(&self) {
        self.data.auto_fit.set(true);
        self.data.pan_x.set(0.0);
        self.data.pan_y.set(0.0);
        let z = self.current_fit();
        self.data.target_zoom.set(z);
        self.zoom_spring.set_target(z);
        self.sync_zoom_label();
        self.sync_info_card();
    }

    fn set_zoom_manual(&self, zoom: f64) {
        let z = clamp_zoom(zoom);
        self.data.auto_fit.set(false);
        self.data.target_zoom.set(z);
        self.zoom_spring.set_target(z);
        self.clamp_current_pan(z);
        self.sync_zoom_label();
        self.sync_info_card();
    }

    fn clamp_current_pan(&self, scale: f64) {
        if let Some(ref pb) = *self.data.pixbuf.borrow() {
            let (px, py) = clamp_pan(
                self.data.pan_x.get(),
                self.data.pan_y.get(),
                f64::from(self.canvas.allocated_width()),
                f64::from(self.canvas.allocated_height()),
                f64::from(pb.width()),
                f64::from(pb.height()),
                scale,
                self.data.rotation.get(),
            );
            self.data.pan_x.set(px);
            self.data.pan_y.set(py);
        }
    }

    fn rotate(&self, delta: i32) {
        if self.data.pixbuf.borrow().is_none() {
            return;
        }
        let next = (self.data.rotation.get() + delta).rem_euclid(4);
        self.data.rotation.set(next);
        if self.data.auto_fit.get() {
            self.set_zoom_fit();
        } else {
            self.clamp_current_pan(self.data.target_zoom.get());
            self.sync_info_card();
        }
        self.canvas.queue_draw();
    }

    fn update_nav_buttons(&self) {
        let count = self.data.neighbors.borrow().len();
        let has_image = self.data.pixbuf.borrow().is_some();
        self.prev_btn.set_sensitive(count > 1);
        self.next_btn.set_sensitive(count > 1);
        for btn in &self.nav_sensitive {
            btn.set_sensitive(has_image);
        }
    }

    fn show_notice(&self, title: &str, body: &str) {
        self.notice_title.set_text(title);
        self.notice_body.set_text(body);
        self.notice_box.set_visible(true);
    }

    fn load_path(&self, path: PathBuf) {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let (neighbors, idx) = collect_neighbors(&path);
        *self.data.neighbors.borrow_mut() = neighbors;
        self.data.neighbor_idx.set(idx);
        *self.data.path.borrow_mut() = Some(path.clone());

        if is_pdf(&path) {
            *self.data.pixbuf.borrow_mut() = None;
            self.filename_lbl.set_text(&name);
            self.dims_lbl.set_text("PDF document");
            self.show_notice(
                "PDF preview is not supported",
                "Viewer decodes SVG, PNG, JPEG, WebP, and GIF images natively in Rust. PDF rendering is not implemented here yet.",
            );
            self.update_nav_buttons();
            self.sync_info_card();
            self.canvas.queue_draw();
            return;
        }

        match media::load_image_file(&path) {
            Ok(pb) => {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_uppercase())
                    .unwrap_or_else(|| "IMAGE".into());
                let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                self.filename_lbl.set_text(&name);
                self.dims_lbl
                    .set_text(&format!("{} × {} · {ext}", pb.width(), pb.height()));
                *self.data.format_name.borrow_mut() = ext;
                self.data.file_size.set(size);
                self.data.rotation.set(0);
                self.data.pan_x.set(0.0);
                self.data.pan_y.set(0.0);
                self.data.auto_fit.set(true);
                *self.data.pixbuf.borrow_mut() = Some(pb);
                self.notice_box.set_visible(false);
                let fit = self.current_fit();
                self.data.target_zoom.set(fit);
                self.data.visual_zoom.set(fit);
                self.zoom_spring.snap_to(fit);
                self.sync_zoom_label();
                self.update_nav_buttons();
                self.sync_info_card();
                self.canvas.queue_draw();
            }
            Err(err) => {
                *self.data.pixbuf.borrow_mut() = None;
                self.filename_lbl.set_text(&name);
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| format!(".{}", e.to_ascii_lowercase()))
                    .unwrap_or_else(|| "unknown format".into());
                self.dims_lbl.set_text("Cannot preview");
                self.show_notice(
                    &format!("Unsupported or unreadable file ({ext})"),
                    &format!("{err}\n\nSupported formats: PNG, JPEG, WebP, GIF, SVG, SVGZ."),
                );
                self.update_nav_buttons();
                self.sync_info_card();
                self.canvas.queue_draw();
            }
        }
    }

    fn step_neighbor(&self, delta: isize) {
        let next_path = {
            let neighbors = self.data.neighbors.borrow();
            let cur = self.data.neighbor_idx.get().unwrap_or(0);
            step_index(cur, neighbors.len(), delta).and_then(|i| neighbors.get(i).cloned())
        };
        if let Some(p) = next_path {
            self.load_path(p);
        }
    }

    fn open_dialog(&self) {
        let dialog = FileChooserDialog::with_buttons(
            Some("Open image"),
            Some(&self.window),
            FileChooserAction::Open,
            &[
                ("Cancel", ResponseType::Cancel),
                ("Open", ResponseType::Accept),
            ],
        );
        let filter = FileFilter::new();
        filter.set_name(Some("Supported Images (PNG, JPEG, WebP, GIF, SVG)"));
        for ext in SUPPORTED_EXTENSIONS {
            filter.add_pattern(&format!("*.{ext}"));
            filter.add_pattern(&format!("*.{}", ext.to_ascii_uppercase()));
        }
        dialog.add_filter(filter);
        let all = FileFilter::new();
        all.set_name(Some("All files"));
        all.add_pattern("*");
        dialog.add_filter(all);
        if let Some(ref cur) = *self.data.path.borrow() {
            if let Some(parent) = cur.parent() {
                dialog.set_current_folder(parent);
            }
        }
        let chosen = (dialog.run() == ResponseType::Accept)
            .then(|| dialog.filename())
            .flatten();
        dialog.close();
        if let Some(p) = chosen {
            self.load_path(p);
        }
    }
}

fn install_css(window: &gtk::Window) {
    let build = |pref: &preferences::Preferences| -> String {
        let accent = pref.accent.as_deref().unwrap_or("#0066DB");
        if pref.dark {
            format!(
                r#"
.viewer-pill {{
    background: rgba(20, 24, 34, 0.78);
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 100px;
    padding: 4px 10px;
}}
.viewer-topbar {{
    background: rgba(20, 24, 34, 0.72);
    border-bottom: 1px solid rgba(255, 255, 255, 0.09);
    padding: 6px 12px;
}}
.viewer-title {{ font-size: 14px; font-weight: 600; color: #F5F7FA; }}
.viewer-dims {{ font-size: 12px; color: #9BA4B5; }}
.viewer-btn {{
    background: transparent;
    color: #F5F7FA;
    border: none;
    border-radius: 100px;
    min-height: 28px;
    min-width: 28px;
    padding: 0 9px;
    font-size: 13px;
    font-weight: 500;
    box-shadow: none;
}}
.viewer-btn:hover {{ background: rgba(255, 255, 255, 0.12); }}
.viewer-btn:disabled {{ opacity: 0.4; }}
.viewer-btn.accent {{
    background: {accent};
    color: #FFFFFF;
}}
.viewer-btn.accent:hover {{ background: shade({accent}, 1.12); }}
.viewer-notice {{
    background: rgba(23, 27, 36, 0.86);
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 14px;
    padding: 20px 24px;
}}
.viewer-notice-title {{ font-size: 17px; font-weight: 600; color: #F5F7FA; }}
.viewer-notice-body {{ font-size: 13px; color: #A6B0C0; }}
.viewer-info {{
    background: rgba(20, 24, 34, 0.86);
    border: 1px solid rgba(255, 255, 255, 0.12);
    border-radius: 12px;
    padding: 12px 14px;
}}
.viewer-info label {{ font-size: 12px; color: #E2E8F0; }}
"#
            )
        } else {
            format!(
                r#"
.viewer-pill {{
    background: rgba(255, 255, 255, 0.82);
    border: 1px solid rgba(0, 0, 0, 0.08);
    border-radius: 100px;
    padding: 4px 10px;
}}
.viewer-topbar {{
    background: rgba(255, 255, 255, 0.72);
    border-bottom: 1px solid rgba(0, 0, 0, 0.07);
    padding: 6px 12px;
}}
.viewer-title {{ font-size: 14px; font-weight: 600; color: #0F141A; }}
.viewer-dims {{ font-size: 12px; color: #5B6472; }}
.viewer-btn {{
    background: transparent;
    color: #0F141A;
    border: none;
    border-radius: 100px;
    min-height: 28px;
    min-width: 28px;
    padding: 0 9px;
    font-size: 13px;
    font-weight: 500;
    box-shadow: none;
}}
.viewer-btn:hover {{ background: rgba(0, 0, 0, 0.07); }}
.viewer-btn:disabled {{ opacity: 0.38; }}
.viewer-btn.accent {{
    background: {accent};
    color: #FFFFFF;
}}
.viewer-btn.accent:hover {{ background: shade({accent}, 0.90); }}
.viewer-notice {{
    background: rgba(255, 255, 255, 0.88);
    border: 1px solid rgba(0, 0, 0, 0.08);
    border-radius: 14px;
    padding: 20px 24px;
}}
.viewer-notice-title {{ font-size: 17px; font-weight: 600; color: #0F141A; }}
.viewer-notice-body {{ font-size: 13px; color: #4B5563; }}
.viewer-info {{
    background: rgba(255, 255, 255, 0.88);
    border: 1px solid rgba(0, 0, 0, 0.08);
    border-radius: 12px;
    padding: 12px 14px;
}}
.viewer-info label {{ font-size: 12px; color: #1F2937; }}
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
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }
    preferences::subscribe_widget(window, move |_, pref| {
        let _ = provider.load_from_data(build(pref).as_bytes());
    });
}

fn build_ui(initial: Option<PathBuf>) -> GlassWindow {
    let glass = GlassWindow::new("Viewer", 900, 600, 12.0);
    glass.set_tint_alpha(0.72);
    let win = glass.window().clone();
    win.set_size_request(560, 400);
    install_css(&win);

    let overlay = Overlay::new();

    // Edge-to-edge media stage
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

    let data = Rc::new(ViewerData::default());
    let data_draw = data.clone();
    canvas.connect_draw(move |area, cr| {
        let w = f64::from(area.allocated_width());
        let h = f64::from(area.allocated_height());
        let dark = preferences::is_dark();

        // Subtle recessed stage backdrop so images float crisply on glass.
        rounded_rect_path(cr, 0.0, 0.0, w, h, 12.0);
        if dark {
            cr.set_source_rgba(0.04, 0.05, 0.08, 0.34);
        } else {
            cr.set_source_rgba(0.93, 0.95, 0.98, 0.28);
        }
        let _ = cr.fill();

        if let Some(ref pb) = *data_draw.pixbuf.borrow() {
            let iw = f64::from(pb.width());
            let ih = f64::from(pb.height());
            let scale = if data_draw.auto_fit.get() && (data_draw.visual_zoom.get() - data_draw.target_zoom.get()).abs() < 0.002 {
                let fit = fit_scale(w, h, iw, ih, data_draw.rotation.get());
                data_draw.target_zoom.set(fit);
                data_draw.visual_zoom.set(fit);
                fit
            } else {
                data_draw.visual_zoom.get()
            };
            let px = data_draw.pan_x.get();
            let py = data_draw.pan_y.get();
            let turns = data_draw.rotation.get().rem_euclid(4);

            cr.save().ok();
            cr.translate(w * 0.5 + px, h * 0.5 + py);
            cr.rotate(f64::from(turns) * FRAC_PI_2);
            cr.scale(scale, scale);
            cr.translate(-iw * 0.5, -ih * 0.5);
            cr.set_source_pixbuf(pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });

    // Floating frosted top bar
    let top_eb = EventBox::new();
    top_eb.set_visible_window(false);
    top_eb.set_valign(Align::Start);
    let topbar = Box::new(Orientation::Horizontal, 10);
    style(&topbar, "viewer-topbar");
    top_eb.add(&topbar);
    GlassWindow::attach_drag_handle(&win, &top_eb);

    let title_col = Box::new(Orientation::Vertical, 0);
    let filename_lbl = Label::new(Some("Viewer"));
    filename_lbl.set_xalign(0.0);
    filename_lbl.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    style(&filename_lbl, "viewer-title");
    let dims_lbl = Label::new(Some("Open an image to preview"));
    dims_lbl.set_xalign(0.0);
    style(&dims_lbl, "viewer-dims");
    title_col.pack_start(&filename_lbl, false, false, 0);
    title_col.pack_start(&dims_lbl, false, false, 0);
    topbar.pack_start(&title_col, true, true, 4);

    let open_btn = Button::with_label("Open");
    open_btn.set_focus_on_click(false);
    style(&open_btn, "viewer-btn");
    style(&open_btn, "accent");
    topbar.pack_start(&open_btn, false, false, 0);

    let controls = WindowControlsPill::new(&win);
    topbar.pack_start(controls.widget(), false, false, 0);
    overlay.add_overlay(&top_eb);

    // Center notice card (empty / PDF / unsupported format)
    let notice_box = Box::new(Orientation::Vertical, 10);
    notice_box.set_halign(Align::Center);
    notice_box.set_valign(Align::Center);
    notice_box.set_size_request(380, -1);
    style(&notice_box, "viewer-notice");
    let notice_title = Label::new(Some("No image open"));
    style(&notice_title, "viewer-notice-title");
    let notice_body = Label::new(Some(
        "Open a PNG, JPEG, WebP, GIF, or SVG file.\nImages are decoded natively in Rust with zero subprocesses.",
    ));
    notice_body.set_line_wrap(true);
    notice_body.set_justify(gtk::Justification::Center);
    style(&notice_body, "viewer-notice-body");
    let notice_open = Button::with_label("Choose image…");
    notice_open.set_halign(Align::Center);
    notice_open.set_focus_on_click(false);
    style(&notice_open, "viewer-btn");
    style(&notice_open, "accent");
    notice_box.pack_start(&notice_title, false, false, 0);
    notice_box.pack_start(&notice_body, false, false, 0);
    notice_box.pack_start(&notice_open, false, false, 4);
    overlay.add_overlay(&notice_box);

    // Floating Info card (top-right, toggled from HUD pill)
    let info_card = Box::new(Orientation::Vertical, 4);
    info_card.set_halign(Align::End);
    info_card.set_valign(Align::Start);
    info_card.set_margin_top(60);
    info_card.set_margin_end(16);
    info_card.set_no_show_all(true);
    style(&info_card, "viewer-info");
    let info_text = Label::new(Some("No image loaded."));
    info_text.set_xalign(0.0);
    info_text.set_selectable(true);
    info_text.set_line_wrap(true);
    info_text.set_max_width_chars(44);
    info_text.show();
    info_card.pack_start(&info_text, false, false, 0);
    overlay.add_overlay(&info_card);

    // Floating frosted bottom HUD pill
    let hud = Box::new(Orientation::Horizontal, 2);
    hud.set_halign(Align::Center);
    hud.set_valign(Align::End);
    hud.set_margin_bottom(16);
    style(&hud, "viewer-pill");

    let mk_btn = |lbl: &str, tip: &str| {
        let b = Button::with_label(lbl);
        b.set_focus_on_click(false);
        b.set_tooltip_text(Some(tip));
        style(&b, "viewer-btn");
        b
    };
    let prev_btn = mk_btn("◀", "Previous image (Left)");
    let next_btn = mk_btn("▶", "Next image (Right)");
    let zoom_out_btn = mk_btn("−", "Zoom out (-)");
    let zoom_lbl = mk_btn("100%", "Set zoom to 100% (0)");
    let zoom_in_btn = mk_btn("+", "Zoom in (+)");
    let fit_btn = mk_btn("Fit", "Fit to window (F)");
    let rot_l_btn = mk_btn("↺", "Rotate left (Shift+R)");
    let rot_r_btn = mk_btn("↻", "Rotate right (R)");
    let info_btn = mk_btn("Info", "Toggle image info (I)");

    for w in [
        &prev_btn,
        &next_btn,
        &zoom_out_btn,
        &zoom_lbl,
        &zoom_in_btn,
        &fit_btn,
        &rot_l_btn,
        &rot_r_btn,
        &info_btn,
    ] {
        hud.pack_start(w, false, false, 0);
    }
    overlay.add_overlay(&hud);
    glass.set_child(&overlay);

    let data_anim = data.clone();
    let weak_canvas = canvas.downgrade();
    let zoom_spring = SpringController::new(&canvas, Spring::control(1.0), move |v| {
        data_anim.visual_zoom.set(v);
        if let Some(c) = weak_canvas.upgrade() {
            c.queue_draw();
        }
    })
    .with_epsilon(0.0005);

    let state = AppState {
        window: win.clone(),
        canvas: canvas.clone(),
        data: data.clone(),
        zoom_spring,
        filename_lbl,
        dims_lbl,
        zoom_lbl: zoom_lbl.clone(),
        notice_box,
        notice_title,
        notice_body,
        info_card: info_card.clone(),
        info_text,
        prev_btn: prev_btn.clone(),
        next_btn: next_btn.clone(),
        nav_sensitive: vec![
            zoom_out_btn.clone(),
            zoom_lbl.clone(),
            zoom_in_btn.clone(),
            fit_btn.clone(),
            rot_l_btn.clone(),
            rot_r_btn.clone(),
        ],
    };
    state.update_nav_buttons();

    // Wire buttons
    let st = state.clone();
    open_btn.connect_clicked(move |_| st.open_dialog());
    let st = state.clone();
    notice_open.connect_clicked(move |_| st.open_dialog());
    let st = state.clone();
    prev_btn.connect_clicked(move |_| st.step_neighbor(-1));
    let st = state.clone();
    next_btn.connect_clicked(move |_| st.step_neighbor(1));
    let st = state.clone();
    zoom_out_btn.connect_clicked(move |_| st.set_zoom_manual(st.data.target_zoom.get() / 1.25));
    let st = state.clone();
    zoom_in_btn.connect_clicked(move |_| st.set_zoom_manual(st.data.target_zoom.get() * 1.25));
    let st = state.clone();
    zoom_lbl.connect_clicked(move |_| st.set_zoom_manual(1.0));
    let st = state.clone();
    fit_btn.connect_clicked(move |_| st.set_zoom_fit());
    let st = state.clone();
    rot_l_btn.connect_clicked(move |_| st.rotate(-1));
    let st = state.clone();
    rot_r_btn.connect_clicked(move |_| st.rotate(1));
    let ic = info_card.clone();
    let st = state.clone();
    info_btn.connect_clicked(move |_| {
        st.sync_info_card();
        ic.set_visible(!ic.is_visible());
    });

    // Mouse wheel zoom & drag-to-pan & double-click toggle
    let st = state.clone();
    canvas.connect_scroll_event(move |_, ev| {
        if st.data.pixbuf.borrow().is_none() {
            return glib::Propagation::Proceed;
        }
        let factor: f64 = match ev.direction() {
            gdk::ScrollDirection::Up => 1.15,
            gdk::ScrollDirection::Down => 1.0 / 1.15,
            gdk::ScrollDirection::Smooth => {
                let (_, dy) = ev.delta();
                if dy < 0.0 {
                    1.12
                } else if dy > 0.0 {
                    1.0 / 1.12
                } else {
                    1.0
                }
            }
            _ => 1.0,
        };
        if (factor - 1.0).abs() > 1e-4 {
            st.set_zoom_manual(st.data.target_zoom.get() * factor);
        }
        glib::Propagation::Stop
    });

    let st = state.clone();
    canvas.connect_button_press_event(move |_, ev| {
        if ev.button() == 1 {
            if ev.event_type() == gdk::EventType::DoubleButtonPress {
                if st.data.pixbuf.borrow().is_some() {
                    if st.data.auto_fit.get() {
                        st.set_zoom_manual(1.0);
                    } else {
                        st.set_zoom_fit();
                    }
                }
                return glib::Propagation::Stop;
            }
            st.data.dragging.set(true);
            st.data.drag_last.set(ev.position());
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });

    let st = state.clone();
    canvas.connect_motion_notify_event(move |_, ev| {
        if st.data.dragging.get() && st.data.pixbuf.borrow().is_some() {
            let (lx, ly) = st.data.drag_last.get();
            let (nx, ny) = ev.position();
            st.data.drag_last.set((nx, ny));
            st.data.pan_x.set(st.data.pan_x.get() + (nx - lx));
            st.data.pan_y.set(st.data.pan_y.get() + (ny - ly));
            st.clamp_current_pan(st.data.target_zoom.get());
            st.canvas.queue_draw();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });

    let st = state.clone();
    canvas.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            st.data.dragging.set(false);
        }
        glib::Propagation::Proceed
    });

    // Keyboard shortcuts
    let st = state.clone();
    win.connect_key_press_event(move |_, ev| {
        let ctrl = ev.state().contains(gdk::ModifierType::CONTROL_MASK);
        let shift = ev.state().contains(gdk::ModifierType::SHIFT_MASK);
        if ctrl && matches!(ev.keyval(), gdk::keys::constants::o | gdk::keys::constants::O) {
            st.open_dialog();
            return glib::Propagation::Stop;
        }
        match ev.keyval() {
            gdk::keys::constants::Left => {
                st.step_neighbor(-1);
                glib::Propagation::Stop
            }
            gdk::keys::constants::Right => {
                st.step_neighbor(1);
                glib::Propagation::Stop
            }
            gdk::keys::constants::plus | gdk::keys::constants::equal | gdk::keys::constants::KP_Add => {
                st.set_zoom_manual(st.data.target_zoom.get() * 1.25);
                glib::Propagation::Stop
            }
            gdk::keys::constants::minus | gdk::keys::constants::KP_Subtract => {
                st.set_zoom_manual(st.data.target_zoom.get() / 1.25);
                glib::Propagation::Stop
            }
            gdk::keys::constants::_0 | gdk::keys::constants::KP_0 => {
                st.set_zoom_manual(1.0);
                glib::Propagation::Stop
            }
            gdk::keys::constants::f | gdk::keys::constants::F => {
                st.set_zoom_fit();
                glib::Propagation::Stop
            }
            gdk::keys::constants::r | gdk::keys::constants::R => {
                st.rotate(if shift { -1 } else { 1 });
                glib::Propagation::Stop
            }
            gdk::keys::constants::i | gdk::keys::constants::I => {
                st.sync_info_card();
                st.info_card.set_visible(!st.info_card.is_visible());
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });

    preferences::repaint_on_change(&canvas);

    if let Some(path) = initial {
        state.load_path(path);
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
