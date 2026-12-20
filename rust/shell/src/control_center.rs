//! 1:1 Figma Control Center (`11:19`): `444x300` frosted glass card anchored above Hardware Options.
//!
//! Layout:
//! - Top section (`6px` outer margin, `10px` column gap):
//!   - Left column (`211px`): Wi-Fi tile (`211x42`, `#006FFF` badge when active) + Bluetooth tile (`211x42`)
//!   - Right column (`211px`): Now Playing card (`211x94`, album art placeholder, title/artist, progress, prev/play-pause/next)
//! - Brightness `GlassSlider::new_pill` (`432x36`) backed by `/sys/class/backlight`
//! - Volume `GlassSlider::new_pill` (`432x36`) backed by `wpctl`
//! - Bottom toolbar (`444x50`): translucent footer with Edit toggle & Settings launcher button

use crate::{assets, hardware};
use finn_ui::{
    glass::{rounded_rect_path, GlassSlider},
    preferences,
    spring::{Spring, SpringController},
};
use gtk::{gdk, glib, prelude::*, Align, Box, DrawingArea, EventBox, Label, Orientation, Widget};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone)]
pub struct ControlCenterSurface {
    pub card: EventBox,
    open: Rc<Cell<bool>>,
    spring: SpringController,
    refresh_cb: Rc<dyn Fn()>,
}

impl ControlCenterSurface {
    pub fn set_open(&self, show: bool) {
        self.open.set(show);
        if show {
            if let Some(ch) = self.card.child() {
                ch.show_all();
            }
            self.card.show();
            (self.refresh_cb)();
            self.spring.set_target(1.0);
        } else {
            self.spring.set_target(0.0);
            if preferences::reduced_motion() {
                self.card.set_visible(false);
            }
        }
    }

    pub fn blur_widget(&self) -> &Widget {
        self.card.upcast_ref()
    }
}

fn format_mm_ss(us: u64) -> String {
    let secs = us / 1_000_000;
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

fn tile_bg(width: i32, height: i32) -> (EventBox, Box) {
    let eb = EventBox::new();
    eb.set_visible_window(false);
    eb.set_size_request(width, height);
    let inner = Box::new(Orientation::Horizontal, 10);
    inner.set_size_request(width, height);
    inner.set_app_paintable(true);
    inner.connect_draw(|w, cr| {
        let cw = f64::from(w.allocated_width());
        let ch = f64::from(w.allocated_height());
        let dark = assets::is_dark();
        rounded_rect_path(cr, 0.25, 0.25, (cw - 0.5).max(0.0), (ch - 0.5).max(0.0), 6.0);
        if dark {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.12);
        } else {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.72);
        }
        let _ = cr.fill_preserve();
        cr.set_line_width(0.5);
        if dark {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.10);
        } else {
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.05);
        }
        let _ = cr.stroke();
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&inner);
    eb.add(&inner);
    (eb, inner)
}

pub fn build(
    on_close: impl Fn() + 'static,
    on_hw_update: impl Fn(hardware::Snapshot) + 'static,
    on_status: impl Fn(String) + 'static,
    on_share: impl Fn() + 'static,
) -> ControlCenterSurface {
    let card = EventBox::new();
    card.set_no_show_all(true);
    card.set_visible(false);
    card.set_visible_window(false);
    card.set_size_request(444, 300);
    card.set_halign(Align::Center);
    card.set_valign(Align::End);
    card.set_margin_bottom(74); // 15px bottom + 44px dock + 15px gap
    card.set_margin_start(140); // Align right over Hardware Options pill
    card.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
    card.connect_button_press_event(|_, _| glib::Propagation::Stop);

    let open = Rc::new(Cell::new(false));
    let progress = Rc::new(Cell::new(0.0_f64));
    let edit_mode = Rc::new(Cell::new(false));
    let hw_state = Rc::new(RefCell::new(hardware::Snapshot::default()));
    let close_cb = Rc::new(on_close);
    let hw_cb = Rc::new(on_hw_update);
    let status_cb = Rc::new(on_status);

    let root = Box::new(Orientation::Vertical, 0);
    root.set_size_request(444, 300);
    root.set_app_paintable(true);
    let prog_draw = progress.clone();
    root.connect_draw(move |w, cr| {
        let cw = f64::from(w.allocated_width());
        let ch = f64::from(w.allocated_height());
        let dark = assets::is_dark();
        let a = prog_draw.get().clamp(0.0, 1.0);
        assets::paint_glass_surface(cr, 0.0, 0.0, cw, ch, 12.0, dark, false, a);
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&root);

    let body = Box::new(Orientation::Vertical, 12);
    body.set_margin_start(6);
    body.set_margin_end(6);
    body.set_margin_top(6);
    body.set_margin_bottom(12);

    // Top 2-column grid (211 + 10 + 211 = 432px)
    let top_row = Box::new(Orientation::Horizontal, 10);
    let left_col = Box::new(Orientation::Vertical, 10);
    left_col.set_size_request(211, 94);

    // Wi-Fi tile (211x42)
    let (wifi_eb, wifi_box) = tile_bg(211, 42);
    wifi_box.set_margin_start(5);
    wifi_box.set_margin_end(8);
    let wifi_badge = DrawingArea::new();
    wifi_badge.set_size_request(32, 32);
    wifi_badge.set_valign(Align::Center);
    let wifi_hw = hw_state.clone();
    wifi_badge.connect_draw(move |w, cr| {
        let on = wifi_hw.borrow().wifi.as_ref().is_some_and(|s| s.enabled);
        let avail = wifi_hw.borrow().wifi.is_some();
        cr.arc(16.0, 16.0, 16.0, 0.0, std::f64::consts::TAU);
        if on {
            cr.set_source_rgba(0.0, 0x6F as f64 / 255.0, 1.0, 1.0);
        } else if avail {
            cr.set_source_rgba(0xAB as f64 / 255.0, 0xAB as f64 / 255.0, 0xAB as f64 / 255.0, 1.0);
        } else {
            cr.set_source_rgba(0.55, 0.55, 0.55, 0.55);
        }
        let _ = cr.fill();
        let (id, svg) = if on {
            ("cc-wifi-on", assets::SVG_WIFI)
        } else {
            ("cc-wifi-off", assets::SVG_WIFI_OFF)
        };
        assets::paint_svg_tinted(cr, w.upcast_ref(), id, svg, 7.0, 7.0, 18, (255, 255, 255, 255));
        glib::Propagation::Proceed
    });
    let wifi_text = Box::new(Orientation::Vertical, 1);
    wifi_text.set_valign(Align::Center);
    let wifi_title = Label::new(Some("Wi-Fi"));
    wifi_title.set_xalign(0.0);
    wifi_title.style_context().add_class("shell-cc-title");
    let wifi_sub = Label::new(Some("Checking…"));
    wifi_sub.set_xalign(0.0);
    wifi_sub.set_ellipsize(gtk::pango::EllipsizeMode::End);
    wifi_sub.style_context().add_class("shell-cc-sub");
    wifi_text.add(&wifi_title);
    wifi_text.add(&wifi_sub);
    wifi_box.pack_start(&wifi_badge, false, false, 0);
    wifi_box.pack_start(&wifi_text, true, true, 0);
    left_col.pack_start(&wifi_eb, false, false, 0);

    // Bluetooth tile (211x42)
    let (bt_eb, bt_box) = tile_bg(211, 42);
    bt_box.set_margin_start(5);
    bt_box.set_margin_end(8);
    let bt_badge = DrawingArea::new();
    bt_badge.set_size_request(32, 32);
    bt_badge.set_valign(Align::Center);
    let bt_hw = hw_state.clone();
    bt_badge.connect_draw(move |w, cr| {
        let on = bt_hw.borrow().bluetooth.as_ref().is_some_and(|s| s.enabled);
        let avail = bt_hw.borrow().bluetooth.is_some();
        cr.arc(16.0, 16.0, 16.0, 0.0, std::f64::consts::TAU);
        if on {
            cr.set_source_rgba(0.0, 0x6F as f64 / 255.0, 1.0, 1.0);
        } else if avail {
            cr.set_source_rgba(0xAB as f64 / 255.0, 0xAB as f64 / 255.0, 0xAB as f64 / 255.0, 1.0);
        } else {
            cr.set_source_rgba(0.55, 0.55, 0.55, 0.55);
        }
        let _ = cr.fill();
        let (id, svg) = if on {
            ("cc-bt-on", assets::SVG_BLUETOOTH)
        } else {
            ("cc-bt-off", assets::SVG_BLUETOOTH_OFF)
        };
        assets::paint_svg_tinted(cr, w.upcast_ref(), id, svg, 7.0, 7.0, 18, (255, 255, 255, 255));
        glib::Propagation::Proceed
    });
    let bt_text = Box::new(Orientation::Vertical, 1);
    bt_text.set_valign(Align::Center);
    let bt_title = Label::new(Some("Bluetooth"));
    bt_title.set_xalign(0.0);
    bt_title.style_context().add_class("shell-cc-title");
    let bt_sub = Label::new(Some("Checking…"));
    bt_sub.set_xalign(0.0);
    bt_sub.set_ellipsize(gtk::pango::EllipsizeMode::End);
    bt_sub.style_context().add_class("shell-cc-sub");
    bt_text.add(&bt_title);
    bt_text.add(&bt_sub);
    bt_box.pack_start(&bt_badge, false, false, 0);
    bt_box.pack_start(&bt_text, true, true, 0);
    left_col.pack_start(&bt_eb, false, false, 0);

    top_row.pack_start(&left_col, false, false, 0);

    // Now Playing card (211x94)
    let (media_eb, media_box) = tile_bg(211, 94);
    media_box.set_margin_start(6);
    media_box.set_margin_end(8);
    media_box.set_margin_top(6);
    media_box.set_margin_bottom(6);

    let art = DrawingArea::new();
    art.set_size_request(82, 82);
    art.set_valign(Align::Center);
    let media_hw_art = hw_state.clone();
    art.connect_draw(move |w, cr| {
        let dark = assets::is_dark();
        rounded_rect_path(cr, 0.0, 0.0, 82.0, 82.0, 4.0);
        if dark {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.14);
        } else {
            cr.set_source_rgba(0xCC as f64 / 255.0, 0xCC as f64 / 255.0, 0xCC as f64 / 255.0, 1.0);
        }
        let _ = cr.fill();
        let active = media_hw_art.borrow().media.is_some();
        let tint = if dark {
            (255, 255, 255, if active { 230 } else { 110 })
        } else {
            (0, 0, 0, if active { 180 } else { 90 })
        };
        assets::paint_svg_tinted(cr, w.upcast_ref(), "cc-art-note", assets::SVG_PLAY, 29.0, 29.0, 24, tint);
        glib::Propagation::Proceed
    });
    media_box.pack_start(&art, false, false, 0);

    let media_col = Box::new(Orientation::Vertical, 4);
    media_col.set_valign(Align::Center);
    let song_lbl = Label::new(Some("Nothing playing"));
    song_lbl.set_xalign(0.0);
    song_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    song_lbl.style_context().add_class("shell-cc-media-title");
    let artist_lbl = Label::new(Some("No media player"));
    artist_lbl.set_xalign(0.0);
    artist_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    artist_lbl.style_context().add_class("shell-cc-media-sub");
    media_col.pack_start(&song_lbl, false, false, 0);
    media_col.pack_start(&artist_lbl, false, false, 0);

    let prog_bar = DrawingArea::new();
    prog_bar.set_size_request(103, 14);
    let media_hw_bar = hw_state.clone();
    prog_bar.connect_draw(move |_, cr| {
        let dark = assets::is_dark();
        let frac = media_hw_bar
            .borrow()
            .media
            .as_ref()
            .filter(|m| m.length_us > 0)
            .map(|m| (m.position_us as f64 / m.length_us as f64).clamp(0.0, 1.0))
            .unwrap_or(0.0);
        rounded_rect_path(cr, 0.0, 2.0, 103.0, 4.0, 2.0);
        if dark {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.20);
        } else {
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.20);
        }
        let _ = cr.fill();
        if frac > 0.005 {
            rounded_rect_path(cr, 0.0, 2.0, (103.0 * frac).max(4.0), 4.0, 2.0);
            if dark {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.95);
            } else {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.90);
            }
            let _ = cr.fill();
        }
        glib::Propagation::Proceed
    });
    media_col.pack_start(&prog_bar, false, false, 0);

    let time_lbl = Label::new(Some("00:00"));
    time_lbl.set_xalign(0.0);
    time_lbl.style_context().add_class("shell-cc-media-time");
    media_col.pack_start(&time_lbl, false, false, 0);

    let transport = Box::new(Orientation::Horizontal, 8);
    transport.set_halign(Align::Center);
    let media_hw_play = hw_state.clone();
    for (verb, tooltip) in [
        ("previous", "Previous"),
        ("play-pause", "Play / Pause"),
        ("next", "Next"),
    ] {
        let btn = DrawingArea::new();
        btn.set_size_request(24, 22);
        btn.set_tooltip_text(Some(tooltip));
        btn.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
        let mh = media_hw_play.clone();
        btn.connect_draw(move |w, cr| {
            let st = mh.borrow();
            let active = st.media.is_some();
            let is_playing = st.media.as_ref().is_some_and(|m| m.playing);
            let dark = assets::is_dark();
            let tint = if dark {
                (255, 255, 255, if active { 240 } else { 90 })
            } else {
                (0, 0, 0, if active { 235 } else { 90 })
            };
            let (id, svg) = match verb {
                "previous" => ("cc-prev", assets::SVG_BACKWARD),
                "next" => ("cc-next", assets::SVG_FORWARD),
                _ if is_playing => ("cc-pause", assets::SVG_PAUSE),
                _ => ("cc-play", assets::SVG_PLAY),
            };
            assets::paint_svg_tinted(cr, w.upcast_ref(), id, svg, 3.0, 2.0, 18, tint);
            glib::Propagation::Proceed
        });
        btn.connect_button_press_event(|_, _| glib::Propagation::Stop);
        let mh_c = hw_state.clone();
        let st_cb = status_cb.clone();
        btn.connect_button_release_event(move |_, ev| {
            if ev.button() == 1 && mh_c.borrow().media.is_some() {
                let st_cb2 = st_cb.clone();
                glib::MainContext::default().spawn_local(async move {
                    if let Ok(Err(e)) = gtk::gio::spawn_blocking(move || hardware::media_action(verb)).await {
                        st_cb2(e);
                    }
                });
            }
            glib::Propagation::Stop
        });
        transport.pack_start(&btn, false, false, 0);
    }
    media_col.pack_start(&transport, false, false, 0);
    media_box.pack_start(&media_col, true, true, 0);
    top_row.pack_start(&media_eb, false, false, 0);
    body.pack_start(&top_row, false, false, 0);

    // Brightness pill slider (432x36) via finn_ui::glass::GlassSlider::new_pill
    let bright_slider = GlassSlider::new_pill(assets::SVG_SUN_DIM, 0.0, 1.0, 0.0);
    bright_slider.widget().set_size_request(432, 36);
    bright_slider.widget().set_sensitive(false);
    bright_slider.widget().set_opacity(0.45);
    bright_slider
        .widget()
        .set_tooltip_text(Some("Display brightness unavailable"));
    body.pack_start(bright_slider.widget(), false, false, 0);

    // Volume pill slider (432x36) via finn_ui::glass::GlassSlider::new_pill
    let vol_slider = GlassSlider::new_pill(assets::SVG_VOLUME, 0.0, 1.0, 0.0);
    vol_slider.widget().set_size_request(432, 36);
    vol_slider.widget().set_sensitive(false);
    vol_slider.widget().set_opacity(0.45);
    vol_slider.widget().set_tooltip_text(Some("Audio unavailable"));
    body.pack_start(vol_slider.widget(), false, false, 0);

    let updating_sliders = Rc::new(Cell::new(false));
    let bl_hw = hw_state.clone();
    let bl_upd = updating_sliders.clone();
    let bl_err_cb = status_cb.clone();
    bright_slider.on_changed(move |val| {
        if bl_upd.get() {
            return;
        }
        let dev = bl_hw.borrow().backlight.clone();
        if let Some(dev) = dev {
            let err_cb = bl_err_cb.clone();
            glib::MainContext::default().spawn_local(async move {
                if let Ok(Err(e)) = gtk::gio::spawn_blocking(move || hardware::set_backlight(&dev, val)).await {
                    err_cb(e);
                }
            });
        }
    });

    let vol_upd = updating_sliders.clone();
    let vol_err_cb = status_cb.clone();
    vol_slider.on_changed(move |val| {
        if vol_upd.get() {
            return;
        }
        let err_cb = vol_err_cb.clone();
        glib::MainContext::default().spawn_local(async move {
            if let Ok(Err(e)) = gtk::gio::spawn_blocking(move || hardware::set_volume(val)).await {
                err_cb(e);
            }
        });
    });

    root.pack_start(&body, true, true, 0);

    // Bottom 50px toolbar matching Figma 17:42 (#ffffff66 light)
    let toolbar = Box::new(Orientation::Horizontal, 14);
    toolbar.set_size_request(444, 50);
    toolbar.set_app_paintable(true);
    toolbar.connect_draw(|w, cr| {
        let cw = f64::from(w.allocated_width());
        let ch = f64::from(w.allocated_height());
        let dark = assets::is_dark();
        cr.save().ok();
        rounded_rect_path(cr, 0.0, -12.0, cw, ch + 12.0, 12.0);
        cr.clip();
        if dark {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.08);
        } else {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.40);
        }
        let _ = cr.paint();
        cr.restore().ok();
        cr.set_line_width(0.5);
        if dark {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.10);
        } else {
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.06);
        }
        cr.move_to(0.0, 0.25);
        cr.line_to(cw, 0.25);
        let _ = cr.stroke();
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&toolbar);

    let edit_hint = Label::new(None);
    edit_hint.set_margin_start(16);
    edit_hint.set_xalign(0.0);
    edit_hint.style_context().add_class("shell-cc-sub");
    toolbar.pack_start(&edit_hint, true, true, 0);

    let edit_btn = DrawingArea::new();
    edit_btn.set_size_request(32, 32);
    edit_btn.set_valign(Align::Center);
    edit_btn.set_tooltip_text(Some("Edit controls"));
    edit_btn.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
    let em_draw = edit_mode.clone();
    edit_btn.connect_draw(move |w, cr| {
        let dark = assets::is_dark();
        if em_draw.get() {
            cr.arc(16.0, 16.0, 15.0, 0.0, std::f64::consts::TAU);
            let accent = preferences::accent_rgba();
            cr.set_source_rgba(accent.0, accent.1, accent.2, 0.24);
            let _ = cr.fill();
        }
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            "cc-edit",
            assets::SVG_EDIT,
            5.0,
            5.0,
            22,
            assets::icon_tint(dark, true),
        );
        glib::Propagation::Proceed
    });
    edit_btn.connect_button_press_event(|_, _| glib::Propagation::Stop);
    let em_click = edit_mode;
    let eh_lbl = edit_hint;
    edit_btn.connect_button_release_event(move |w, ev| {
        if ev.button() == 1 {
            let next = !em_click.get();
            em_click.set(next);
            eh_lbl.set_text(if next { "Editing not yet customizable" } else { "" });
            w.queue_draw();
        }
        glib::Propagation::Stop
    });

    let share_btn = DrawingArea::new();
    share_btn.set_size_request(32, 32);
    share_btn.set_valign(Align::Center);
    share_btn.set_tooltip_text(Some("Handshake"));
    share_btn.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
    share_btn.connect_draw(|w, cr| {
        let dark = assets::is_dark();
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            "cc-share",
            assets::SVG_HANDSHAKE,
            5.0,
            5.0,
            22,
            assets::icon_tint(dark, true),
        );
        glib::Propagation::Proceed
    });
    share_btn.connect_button_press_event(|_, _| glib::Propagation::Stop);
    let share_cb = move || on_share();
    share_btn.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            share_cb();
        }
        glib::Propagation::Stop
    });

    let settings_btn = DrawingArea::new();
    settings_btn.set_size_request(32, 32);
    settings_btn.set_valign(Align::Center);
    settings_btn.set_margin_end(12);
    settings_btn.set_tooltip_text(Some("Open Settings"));
    settings_btn.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
    settings_btn.connect_draw(|w, cr| {
        let dark = assets::is_dark();
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            "cc-settings",
            assets::SVG_SETTINGS,
            5.0,
            5.0,
            22,
            assets::icon_tint(dark, true),
        );
        glib::Propagation::Proceed
    });
    settings_btn.connect_button_press_event(|_, _| glib::Propagation::Stop);
    let cl_set = close_cb;
    let st_set = status_cb.clone();
    settings_btn.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            cl_set();
            let st_err = st_set.clone();
            glib::MainContext::default().spawn_local(async move {
                if let Ok(Err(e)) = gtk::gio::spawn_blocking(|| finn_session_client::launch("settings", None)).await {
                    st_err(format!("Settings: {e}"));
                }
            });
        }
        glib::Propagation::Stop
    });
    preferences::repaint_on_change(&edit_btn);
    preferences::repaint_on_change(&share_btn);
    preferences::repaint_on_change(&settings_btn);
    toolbar.pack_end(&settings_btn, false, false, 0);
    toolbar.pack_end(&share_btn, false, false, 0);
    toolbar.pack_end(&edit_btn, false, false, 0);
    root.pack_end(&toolbar, false, false, 0);

    // Sync label theme classes live.
    let themed_labels = [
        (wifi_title.clone(), "shell-dark", "shell-light"),
        (bt_title.clone(), "shell-dark", "shell-light"),
        (song_lbl.clone(), "shell-dark", "shell-light"),
        (wifi_sub.clone(), "shell-dark-mute", "shell-light-mute"),
        (bt_sub.clone(), "shell-dark-mute", "shell-light-mute"),
        (artist_lbl.clone(), "shell-dark-mute", "shell-light-mute"),
        (time_lbl.clone(), "shell-dark-mute", "shell-light-mute"),
    ];
    let apply_classes = move |dark: bool| {
        for (lbl, d, l) in &themed_labels {
            let ctx = lbl.style_context();
            if dark {
                ctx.add_class(d);
                ctx.remove_class(l);
            } else {
                ctx.add_class(l);
                ctx.remove_class(d);
            }
        }
    };
    apply_classes(assets::is_dark());
    preferences::subscribe_widget(&root, move |_, pref| apply_classes(pref.dark));

    // Refresh hardware probe helper.
    let busy = Rc::new(Cell::new(false));
    let refresh_cb: Rc<dyn Fn()> = {
        let hw_state = hw_state.clone();
        let wifi_sub = wifi_sub.clone();
        let bt_sub = bt_sub.clone();
        let wifi_badge = wifi_badge.clone();
        let bt_badge = bt_badge.clone();
        let song_lbl = song_lbl.clone();
        let artist_lbl = artist_lbl.clone();
        let time_lbl = time_lbl.clone();
        let prog_bar = prog_bar.clone();
        let art = art.clone();
        let bright_slider = bright_slider.clone();
        let vol_slider = vol_slider.clone();
        let upd = updating_sliders;
        let hw_cb = hw_cb.clone();
        let busy = busy.clone();
        Rc::new(move || {
            if busy.replace(true) {
                return;
            }
            let hw_state = hw_state.clone();
            let wifi_sub = wifi_sub.clone();
            let bt_sub = bt_sub.clone();
            let wifi_badge = wifi_badge.clone();
            let bt_badge = bt_badge.clone();
            let song_lbl = song_lbl.clone();
            let artist_lbl = artist_lbl.clone();
            let time_lbl = time_lbl.clone();
            let prog_bar = prog_bar.clone();
            let art = art.clone();
            let bright_slider = bright_slider.clone();
            let vol_slider = vol_slider.clone();
            let upd = upd.clone();
            let hw_cb = hw_cb.clone();
            let busy = busy.clone();
            glib::MainContext::default().spawn_local(async move {
                let snap = gtk::gio::spawn_blocking(hardware::probe_all)
                    .await
                    .unwrap_or_default();
                match &snap.wifi {
                    Some(w) if w.enabled => {
                        wifi_sub.set_text(w.ssid.as_deref().unwrap_or("On · Not connected"));
                    }
                    Some(_) => wifi_sub.set_text("Off"),
                    None => wifi_sub.set_text("Unavailable"),
                }
                match &snap.bluetooth {
                    Some(b) if b.enabled => bt_sub.set_text("On"),
                    Some(_) => bt_sub.set_text("Off"),
                    None => bt_sub.set_text("Unavailable"),
                }
                match &snap.media {
                    Some(m) => {
                        song_lbl.set_text(&m.title);
                        artist_lbl.set_text(if m.artist.is_empty() { "Unknown artist" } else { &m.artist });
                        time_lbl.set_text(&format_mm_ss(m.position_us));
                    }
                    None => {
                        song_lbl.set_text("Nothing playing");
                        artist_lbl.set_text("No media player");
                        time_lbl.set_text("00:00");
                    }
                }
                upd.set(true);
                match &snap.backlight {
                    Some(bl) => {
                        bright_slider.widget().set_sensitive(true);
                        bright_slider.widget().set_opacity(1.0);
                        bright_slider
                            .widget()
                            .set_tooltip_text(Some(&format!("Brightness {:.0}%", bl.fraction * 100.0)));
                        bright_slider.set_value(bl.fraction);
                    }
                    None => {
                        bright_slider.widget().set_sensitive(false);
                        bright_slider.widget().set_opacity(0.45);
                        bright_slider
                            .widget()
                            .set_tooltip_text(Some("No display backlight detected"));
                        bright_slider.set_value(0.0);
                    }
                }
                match &snap.volume {
                    Some(vol) => {
                        vol_slider.widget().set_sensitive(true);
                        vol_slider.widget().set_opacity(1.0);
                        let lbl = if vol.muted {
                            format!("Volume {:.0}% (Muted)", vol.level * 100.0)
                        } else {
                            format!("Volume {:.0}%", vol.level * 100.0)
                        };
                        vol_slider.widget().set_tooltip_text(Some(&lbl));
                        vol_slider.set_value(if vol.muted { 0.0 } else { vol.level });
                    }
                    None => {
                        vol_slider.widget().set_sensitive(false);
                        vol_slider.widget().set_opacity(0.45);
                        vol_slider.widget().set_tooltip_text(Some("Audio unavailable"));
                        vol_slider.set_value(0.0);
                    }
                }
                upd.set(false);
                hw_cb(snap.clone());
                *hw_state.borrow_mut() = snap;
                wifi_badge.queue_draw();
                bt_badge.queue_draw();
                prog_bar.queue_draw();
                art.queue_draw();
                busy.set(false);
            });
        })
    };

    // Wi-Fi click toggle
    wifi_eb.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
    wifi_eb.connect_button_press_event(|_, _| glib::Propagation::Stop);
    let hw_w_tog = hw_state.clone();
    let ref_w = refresh_cb.clone();
    let st_w = status_cb.clone();
    wifi_eb.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            if let Some(cur) = hw_w_tog.borrow().wifi.as_ref() {
                let target = !cur.enabled;
                let ref_w2 = ref_w.clone();
                let st_w2 = st_w.clone();
                glib::MainContext::default().spawn_local(async move {
                    match gtk::gio::spawn_blocking(move || hardware::set_wifi_enabled(target)).await {
                        Ok(Ok(())) => ref_w2(),
                        Ok(Err(e)) => st_w2(e),
                        Err(_) => st_w2("Wi-Fi command interrupted".into()),
                    }
                });
            }
        }
        glib::Propagation::Stop
    });

    // Bluetooth click toggle
    bt_eb.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
    bt_eb.connect_button_press_event(|_, _| glib::Propagation::Stop);
    let hw_b_tog = hw_state;
    let ref_b = refresh_cb.clone();
    let st_b = status_cb;
    bt_eb.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            if let Some(cur) = hw_b_tog.borrow().bluetooth.as_ref() {
                let target = !cur.enabled;
                let ref_b2 = ref_b.clone();
                let st_b2 = st_b.clone();
                glib::MainContext::default().spawn_local(async move {
                    match gtk::gio::spawn_blocking(move || hardware::set_bluetooth_enabled(target)).await {
                        Ok(Ok(())) => ref_b2(),
                        Ok(Err(e)) => st_b2(e),
                        Err(_) => st_b2("Bluetooth command interrupted".into()),
                    }
                });
            }
        }
        glib::Propagation::Stop
    });

    card.add(&root);

    let prog_anim = progress.clone();
    let weak_card = card.downgrade();
    let weak_root = root.downgrade();
    let open_anim = open.clone();
    let spring = SpringController::new(&card, Spring::surface_open(0.0), move |v| {
        let c = v.clamp(0.0, 1.0);
        prog_anim.set(c);
        if let Some(r) = weak_root.upgrade() {
            r.set_opacity(c);
            r.queue_draw();
        }
        if let Some(w) = weak_card.upgrade() {
            let offset = (1.0 - c) * 18.0;
            w.set_margin_bottom((74.0 - offset).round() as i32);
            if !open_anim.get() && c <= 0.01 {
                w.set_visible(false);
            }
        }
    });

    ControlCenterSurface {
        card,
        open,
        spring,
        refresh_cb,
    }
}
