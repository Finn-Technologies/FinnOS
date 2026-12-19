//! Compact floating glass HUD UI for Finn Capture.

use crate::{
    backend::{self, CaptureMode, CapturedFrame},
    icons,
};
use finn_ui::{
    components,
    glass::{rounded_rect_path, GlassCard, GlassWindow, WindowControlsPill},
    gtk, media, preferences, style,
};
use gtk::{gdk, gdk_pixbuf::Pixbuf, gio, prelude::*, Align, Box, Button, DrawingArea, Orientation::*};
use std::{cell::RefCell, rc::Rc, sync::mpsc, time::Duration};

#[derive(Clone)]
struct CaptureState {
    mode: CaptureMode,
    capturing: bool,
    frame: Option<CapturedFrame>,
    pixbuf: Option<Pixbuf>,
}

pub fn build_window() -> GlassWindow {
    let gw = GlassWindow::new("Capture", 620, 152, 14.0);
    let state = Rc::new(RefCell::new(CaptureState {
        mode: CaptureMode::FullScreen,
        capturing: false,
        frame: None,
        pixbuf: None,
    }));

    let root = Box::new(Vertical, 10);
    root.set_margin_start(14);
    root.set_margin_end(14);
    root.set_margin_top(10);
    root.set_margin_bottom(12);

    // Compact draggable header bar.
    let header = Box::new(Horizontal, 8);
    if let Some(img) = finn_ui::tile_icon("capture.svg", 24) {
        header.add(&img);
    } else {
        header.add(&icons::theme_icon("cap-hdr", icons::CAMERA_SVG, 18));
    }
    let title = finn_ui::label("Capture");
    style(&title, "heading");
    let status_lbl = finn_ui::label("Ready · uses compositor capture IPC");
    style(&status_lbl, "caption");
    status_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let controls = WindowControlsPill::new(gw.window());

    header.pack_start(&title, false, false, 0);
    header.pack_start(&status_lbl, true, true, 6);
    header.pack_end(controls.widget(), false, false, 0);
    GlassWindow::attach_drag_handle(gw.window(), &header);

    // Mode selector pills + primary Capture button.
    let toolbar = Box::new(Horizontal, 8);
    let mode_card = GlassCard::with_radius(10.0);
    let mode_row = Box::new(Horizontal, 4);
    mode_row.set_margin_start(4);
    mode_row.set_margin_end(4);
    mode_row.set_margin_top(4);
    mode_row.set_margin_bottom(4);

    let mode_buttons: Rc<RefCell<Vec<(CaptureMode, Button)>>> = Rc::new(RefCell::new(Vec::new()));
    for mode in CaptureMode::ALL {
        let btn = Button::with_label(mode.label());
        btn.set_relief(gtk::ReliefStyle::None);
        btn.set_valign(Align::Center);
        style(&btn, "nav");
        if mode == CaptureMode::FullScreen {
            style(&btn, "active");
        }
        mode_row.add(&btn);
        mode_buttons.borrow_mut().push((mode, btn));
    }
    mode_card.add(&mode_row);

    let capture_btn = components::button("Capture", components::Emphasis::Primary);
    capture_btn.set_valign(Align::Center);

    toolbar.pack_start(mode_card.widget(), true, true, 0);
    toolbar.pack_end(&capture_btn, false, false, 0);

    // Message / error slot.
    let notice_card = GlassCard::with_radius(8.0);
    let notice_lbl = finn_ui::label("");
    notice_lbl.set_margin_start(12);
    notice_lbl.set_margin_end(12);
    notice_lbl.set_margin_top(8);
    notice_lbl.set_margin_bottom(8);
    notice_lbl.set_line_wrap(true);
    notice_lbl.set_selectable(true);
    style(&notice_lbl, "caption");
    notice_card.add(&notice_lbl);
    notice_card.widget().set_no_show_all(true);

    // Preview stage (expanded to 620×480 when a frame is captured).
    let preview_wrap = Box::new(Vertical, 10);
    preview_wrap.set_no_show_all(true);

    let stage_card = GlassCard::with_radius(10.0);
    let preview_area = DrawingArea::new();
    preview_area.set_size_request(560, 260);
    preview_area.set_hexpand(true);
    preview_area.set_vexpand(true);
    {
        let st_draw = state.clone();
        preview_area.connect_draw(move |w, cr| {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            if width <= 0.0 || height <= 0.0 {
                return gtk::glib::Propagation::Proceed;
            }
            let dark = preferences::is_dark();
            rounded_rect_path(cr, 8.0, 8.0, (width - 16.0).max(0.0), (height - 16.0).max(0.0), 8.0);
            if dark {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.25);
            } else {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.04);
            }
            let _ = cr.fill();

            if let Some(ref pb) = st_draw.borrow().pixbuf {
                let pw = f64::from(pb.width());
                let ph = f64::from(pb.height());
                let avail_w = (width - 24.0).max(1.0);
                let avail_h = (height - 24.0).max(1.0);
                let s = (avail_w / pw).min(avail_h / ph).min(1.0);
                let dw = pw * s;
                let dh = ph * s;
                let ox = (width - dw) * 0.5;
                let oy = (height - dh) * 0.5;
                cr.save().ok();
                rounded_rect_path(cr, ox, oy, dw, dh, 6.0);
                cr.clip();
                cr.translate(ox, oy);
                cr.scale(s, s);
                cr.set_source_pixbuf(pb, 0.0, 0.0);
                let _ = cr.paint();
                cr.restore().ok();
            }
            gtk::glib::Propagation::Proceed
        });
        preferences::repaint_on_change(&preview_area);
    }
    stage_card.add(&preview_area);

    let action_bar = Box::new(Horizontal, 8);
    let save_btn = icon_action_button("Save PNG", "cap-save", icons::SAVE_SVG, true);
    let copy_btn = icon_action_button("Copy", "cap-copy", icons::COPY_SVG, false);
    let open_btn = icon_action_button("Open in Viewer", "cap-open", icons::VIEWER_SVG, false);
    let discard_btn = icon_action_button("Discard", "cap-discard", icons::TRASH_SVG, false);
    let meta_lbl = finn_ui::label("");
    style(&meta_lbl, "caption");
    meta_lbl.set_valign(Align::Center);

    action_bar.pack_start(&save_btn, false, false, 0);
    action_bar.pack_start(&copy_btn, false, false, 0);
    action_bar.pack_start(&open_btn, false, false, 0);
    action_bar.pack_start(&meta_lbl, true, true, 6);
    action_bar.pack_end(&discard_btn, false, false, 0);

    preview_wrap.pack_start(stage_card.widget(), true, true, 0);
    preview_wrap.pack_start(&action_bar, false, false, 0);

    root.pack_start(&header, false, false, 0);
    root.pack_start(&toolbar, false, false, 0);
    root.pack_start(notice_card.widget(), false, false, 0);
    root.pack_start(&preview_wrap, true, true, 0);
    gw.set_child(&root);

    // Wire mode selection pills.
    for (mode, btn) in mode_buttons.borrow().iter() {
        let mode = *mode;
        let st = state.clone();
        let btns = mode_buttons.clone();
        btn.connect_clicked(move |_| {
            st.borrow_mut().mode = mode;
            for (m, b) in btns.borrow().iter() {
                if *m == mode {
                    b.style_context().add_class("active");
                } else {
                    b.style_context().remove_class("active");
                }
            }
        });
    }

    // Save PNG handler.
    {
        let st = state.clone();
        let win = gw.window().clone();
        let notice_lbl = notice_lbl.clone();
        let notice_card = notice_card.widget().clone();
        save_btn.connect_clicked(move |_| {
            let png = st.borrow().frame.as_ref().map(|f| f.png.clone());
            let Some(png) = png else { return };
            let dlg = gtk::FileChooserDialog::new(
                Some("Save Screenshot"),
                Some(&win),
                gtk::FileChooserAction::Save,
            );
            dlg.add_buttons(&[
                ("Cancel", gtk::ResponseType::Cancel),
                ("Save", gtk::ResponseType::Accept),
            ]);
            dlg.set_do_overwrite_confirmation(true);
            let default_dir = backend::default_screenshots_dir();
            let _ = std::fs::create_dir_all(&default_dir);
            dlg.set_current_folder(&default_dir);
            dlg.set_current_name(&backend::default_filename());
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("PNG images"));
            filter.add_mime_type("image/png");
            filter.add_pattern("*.png");
            dlg.add_filter(filter);

            if dlg.run() == gtk::ResponseType::Accept {
                if let Some(path) = dlg.filename() {
                    match backend::save_png(&path, &png, true) {
                        Ok(()) => {
                            if let Some(ref mut f) = st.borrow_mut().frame {
                                f.saved_path = Some(path.clone());
                            }
                            notice_lbl.set_text(&format!("Saved {}", path.display()));
                            notice_card.show_all();
                        }
                        Err(e) => {
                            notice_lbl.set_text(&format!("Save failed: {e}"));
                            notice_card.show_all();
                        }
                    }
                }
            }
            dlg.close();
        });
    }

    // Copy to clipboard handler.
    {
        let st = state.clone();
        let notice_lbl = notice_lbl.clone();
        let notice_card = notice_card.widget().clone();
        copy_btn.connect_clicked(move |btn| {
            if let Some(ref pb) = st.borrow().pixbuf {
                btn.clipboard(&gdk::SELECTION_CLIPBOARD).set_image(pb);
                notice_lbl.set_text("Screenshot copied to clipboard.");
                notice_card.show_all();
            }
        });
    }

    // Open in Viewer handler.
    {
        let st = state.clone();
        let notice_lbl = notice_lbl.clone();
        let notice_card = notice_card.widget().clone();
        open_btn.connect_clicked(move |_| {
            let saved_or_png = st
                .borrow()
                .frame
                .as_ref()
                .map(|f| (f.saved_path.clone(), f.png.clone()));
            let Some((existing, png)) = saved_or_png else {
                return;
            };
            let path = match existing {
                Some(p) if p.exists() => p,
                _ => {
                    let dir = backend::default_screenshots_dir();
                    let p = dir.join(backend::default_filename());
                    if let Err(e) = backend::save_png(&p, &png, false) {
                        notice_lbl.set_text(&format!("Cannot write screenshot for Viewer: {e}"));
                        notice_card.show_all();
                        return;
                    }
                    if let Some(ref mut f) = st.borrow_mut().frame {
                        f.saved_path = Some(p.clone());
                    }
                    p
                }
            };
            let arg = path.to_string_lossy().into_owned();
            match finn_session_client::launch("viewer", Some(&arg)) {
                Ok(()) => {
                    notice_lbl.set_text(&format!("Opened {} in Viewer.", path.display()));
                    notice_card.show_all();
                }
                Err(_) => {
                    let uri = gio::File::for_path(&path).uri();
                    if let Err(e) = gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE) {
                        notice_lbl.set_text(&format!("Saved {}, but could not open Viewer: {e}", path.display()));
                    } else {
                        notice_lbl.set_text(&format!("Opened {} with default viewer.", path.display()));
                    }
                    notice_card.show_all();
                }
            }
        });
    }

    // Discard handler.
    {
        let st = state.clone();
        let win = gw.window().clone();
        let preview_wrap = preview_wrap.clone();
        let notice_card = notice_card.widget().clone();
        let status_lbl = status_lbl.clone();
        let preview_area = preview_area.clone();
        discard_btn.connect_clicked(move |_| {
            let mut s = st.borrow_mut();
            s.frame = None;
            s.pixbuf = None;
            drop(s);
            preview_wrap.hide();
            notice_card.hide();
            status_lbl.set_text("Ready · uses compositor capture IPC");
            preview_area.queue_draw();
            win.resize(620, 152);
        });
    }

    // Primary Capture button handler.
    {
        let st = state.clone();
        let gw_cap = gw.clone();
        let status_lbl = status_lbl.clone();
        let notice_lbl = notice_lbl.clone();
        let notice_card = notice_card.widget().clone();
        let preview_wrap = preview_wrap.clone();
        let preview_area = preview_area.clone();
        let meta_lbl = meta_lbl.clone();
        let toolbar = toolbar.clone();
        capture_btn.connect_clicked(move |_| {
            if st.borrow().capturing {
                return;
            }
            let delay = st.borrow().mode.delay_secs();
            st.borrow_mut().capturing = true;
            toolbar.set_sensitive(false);
            notice_card.hide();

            let st = st.clone();
            let gw_cap = gw_cap.clone();
            let status_lbl = status_lbl.clone();
            let notice_lbl = notice_lbl.clone();
            let notice_card = notice_card.clone();
            let preview_wrap = preview_wrap.clone();
            let preview_area = preview_area.clone();
            let meta_lbl = meta_lbl.clone();
            let toolbar = toolbar.clone();

            gtk::glib::MainContext::default().spawn_local(async move {
                if delay > 0 {
                    for remaining in (1..=delay).rev() {
                        status_lbl.set_text(&format!("Capturing in {remaining}s…"));
                        gtk::glib::timeout_future(Duration::from_secs(1)).await;
                    }
                }
                status_lbl.set_text("Capturing screen…");
                gw_cap.window().hide();
                gtk::glib::timeout_future(Duration::from_millis(260)).await;

                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(backend::capture_screen());
                });
                let result = loop {
                    match rx.try_recv() {
                        Ok(r) => break r,
                        Err(mpsc::TryRecvError::Empty) => {
                            gtk::glib::timeout_future(Duration::from_millis(30)).await;
                        }
                        Err(_) => break Err("Capture task interrupted".to_owned()),
                    }
                };

                gw_cap.window().present();
                toolbar.set_sensitive(true);
                st.borrow_mut().capturing = false;

                match result {
                    Ok(frame) => match media::load_image_bytes(&frame.png) {
                        Ok(pb) => {
                            let kb = (frame.png.len() as f64) / 1024.0;
                            meta_lbl.set_text(&format!(
                                "{}×{} · {:.0} KB",
                                frame.width, frame.height, kb
                            ));
                            status_lbl.set_text(&format!("Captured via {}", frame.backend));
                            let mut s = st.borrow_mut();
                            s.frame = Some(frame);
                            s.pixbuf = Some(pb);
                            drop(s);
                            preview_wrap.show_all();
                            gw_cap.window().resize(620, 480);
                            preview_area.queue_draw();
                        }
                        Err(e) => {
                            status_lbl.set_text("Decode failed");
                            notice_lbl.set_text(&format!("Captured PNG could not be decoded: {e}"));
                            notice_card.show_all();
                        }
                    },
                    Err(err) => {
                        status_lbl.set_text("Capture unavailable");
                        notice_lbl.set_text(&err);
                        notice_card.show_all();
                    }
                }
            });
        });
    }

    gw
}

fn icon_action_button(
    text: &str,
    icon_id: &'static str,
    svg: &'static [u8],
    primary: bool,
) -> Button {
    let btn = Button::new();
    let row = Box::new(Horizontal, 6);
    row.add(&icons::theme_icon(icon_id, svg, 14));
    row.add(&finn_ui::label(text));
    btn.add(&row);
    if primary {
        style(&btn, "suggested-action");
    }
    btn
}
