//! Settings pages implementing 1:1 Figma About (`20:98`) and Sound (`71:87`)
//! plus live Appearance, Display, Wi-Fi, Bluetooth, Network, and General pages.

use crate::{icons, system_info};
use finn_system::{display, telemetry};
use finn_ui::{
    glass::{rounded_rect_path, GlassCard, GlassHeroCard, GlassRowGroup, GlassSlider, GlassSwitch},
    media, preferences,
};
use gtk::{glib, prelude::*, Align, Box, Button, DrawingArea, EventBox, Label, Orientation, PolicyType, ScrolledWindow};
use std::{
    cell::Cell,
    path::Path,
    process::{Command, Stdio},
    rc::Rc,
    sync::mpsc::{channel, RecvTimeoutError},
    time::Duration,
};

fn caption(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_xalign(0.0);
    finn_ui::style(&l, "caption");
    l
}

fn value_label(text: &str) -> Label {
    let l = Label::new(Some(text));
    l.set_xalign(0.0);
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    l.set_max_width_chars(38);
    l.set_selectable(true);
    l
}

fn key_value_row(key: &str, val: &str) -> Box {
    let row = Box::new(Orientation::Horizontal, 12);
    row.set_height_request(28);
    let k = Label::new(Some(key));
    k.set_xalign(0.0);
    let v = value_label(val);
    v.set_xalign(1.0);
    finn_ui::style(&v, "caption");
    row.pack_start(&k, false, false, 0);
    row.pack_end(&v, true, true, 0);
    row
}

fn scrolled(inner: &impl IsA<gtk::Widget>) -> ScrolledWindow {
    let sw = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    sw.set_policy(PolicyType::Never, PolicyType::Automatic);
    sw.set_shadow_type(gtk::ShadowType::None);
    sw.add(inner);
    sw
}

fn spec_card(title: &str, primary: Option<&str>, detail: Option<&str>) -> GlassCard {
    let card = GlassCard::with_radius(6.0);
    let inner = Box::new(Orientation::Vertical, 6);
    inner.set_margin_start(14);
    inner.set_margin_end(14);
    inner.set_margin_top(12);
    inner.set_margin_bottom(12);
    inner.set_size_request(-1, 46);

    let title_lbl = caption(title);
    inner.pack_start(&title_lbl, false, false, 0);

    let val_lbl = Label::new(None);
    val_lbl.set_xalign(0.0);
    val_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    match (primary, detail) {
        (Some(p), Some(d)) if !d.is_empty() => {
            let esc_p = glib::markup_escape_text(p);
            let esc_d = glib::markup_escape_text(d);
            val_lbl.set_markup(&format!(
                "<span size='medium'>{esc_p}</span>  <span alpha='55%'>{esc_d}</span>"
            ));
        }
        (Some(p), _) => val_lbl.set_text(p),
        _ => {
            val_lbl.set_text("Unavailable");
            finn_ui::style(&val_lbl, "caption");
        }
    }
    inner.pack_end(&val_lbl, false, false, 0);
    card.add(&inner);
    card
}

/// 1:1 Figma `20:98` About this device layout: hero gradient card + 2x2 hardware grid.
pub fn about_page() -> gtk::Widget {
    let facts = system_info::read_about_facts();
    let root = Box::new(Orientation::Vertical, 10);

    let grid = gtk::Grid::new();
    grid.set_column_spacing(10);
    grid.set_row_spacing(10);
    grid.set_column_homogeneous(true);

    // Hero card spans 2 rows on the left column matching Figma 25:145.
    let hero = GlassHeroCard::new();
    hero.widget().set_size_request(-1, 150);
    let hero_row = Box::new(Orientation::Horizontal, 10);
    hero_row.set_halign(Align::Center);
    hero_row.set_valign(Align::Center);
    hero_row.set_vexpand(true);

    let mark = DrawingArea::new();
    mark.set_size_request(24, 24);
    mark.set_valign(Align::Center);
    mark.connect_draw(|w, cr| {
        let scale = w.scale_factor().max(1);
        let tint = if preferences::is_dark() {
            (245, 247, 250, 255)
        } else {
            (0, 0, 0, 255)
        };
        if let Some(pb) =
            media::render_svg_bytes_tinted_cached("finnos-mark", icons::FINNOS_MARK, 24, 24, scale, tint)
        {
            cr.save().ok();
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&mark);

    let os_lbl = Label::new(None);
    let esc_title = glib::markup_escape_text(&facts.os_title);
    let esc_detail = glib::markup_escape_text(&facts.os_detail);
    if facts.os_detail.is_empty() {
        os_lbl.set_markup(&format!("<span size='large' weight='normal'>{esc_title}</span>"));
    } else {
        os_lbl.set_markup(&format!(
            "<span size='large' weight='normal'>{esc_title}</span> <span size='large' alpha='55%'>{esc_detail}</span>"
        ));
    }
    hero_row.pack_start(&mark, false, false, 0);
    hero_row.pack_start(&os_lbl, false, false, 0);
    hero.widget().pack_start(&hero_row, true, true, 0);

    let ram_card = spec_card("RAM", facts.ram_primary.as_deref(), facts.ram_detail.as_deref());
    let mem_card = spec_card(
        "Memory",
        facts.storage_primary.as_deref(),
        facts.storage_detail.as_deref(),
    );
    let cpu_card = spec_card("CPU", facts.cpu.as_deref(), None);
    let gpu_card = spec_card("GPU", facts.gpu.as_deref(), None);

    grid.attach(hero.widget(), 0, 0, 1, 2);
    grid.attach(ram_card.widget(), 1, 0, 1, 1);
    grid.attach(mem_card.widget(), 1, 1, 1, 1);
    grid.attach(cpu_card.widget(), 0, 2, 1, 1);
    grid.attach(gpu_card.widget(), 1, 2, 1, 1);

    root.pack_start(&grid, false, false, 0);

    // Subtle secondary system facts row below the Figma 2x2 grid.
    let meta = GlassRowGroup::new();
    let host = system_info::read_hostname().unwrap_or_else(|| "Unavailable".into());
    let kernel = system_info::read_kernel_release().unwrap_or_else(|| "Unavailable".into());
    let uptime = system_info::read_uptime_string().unwrap_or_else(|| "Unavailable".into());
    meta.add_row(&key_value_row("Device name", &host));
    meta.add_row(&key_value_row("Kernel", &kernel));
    meta.add_row(&key_value_row("Uptime", &uptime));
    root.pack_start(meta.widget(), false, false, 4);

    scrolled(&root).upcast()
}

enum AudioCmd {
    SetVolume(f64),
    ToggleMute,
}

fn tiny_icon(id: &'static str, svg: &'static [u8], size: i32) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_size_request(size, size);
    area.set_valign(Align::Center);
    area.connect_draw(move |w, cr| {
        let scale = w.scale_factor().max(1);
        let tint = if preferences::is_dark() {
            (255, 255, 255, 190)
        } else {
            (0, 0, 0, 140)
        };
        if let Some(pb) =
            media::render_svg_bytes_tinted_cached(id, svg, size as u32, size as u32, scale, tint)
        {
            cr.save().ok();
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&area);
    area
}

/// 1:1 Figma `71:87` Sound page with `GlassRowGroup`, `GlassSlider::new_volume`, and `GlassSwitch` rows.
pub fn sound_page() -> gtk::Widget {
    let root = Box::new(Orientation::Vertical, 12);
    let group = GlassRowGroup::new();

    // Row 1: Alert sound (honestly unavailable when no sound theme ships).
    let alert_row = Box::new(Orientation::Horizontal, 10);
    alert_row.set_height_request(24);
    let alert_lbl = Label::new(Some("Alert sound"));
    alert_lbl.set_xalign(0.0);
    alert_row.pack_start(&alert_lbl, true, true, 0);
    let alert_val = caption("Unavailable");
    alert_row.pack_start(&alert_val, false, false, 0);
    alert_row.pack_start(&tiny_icon("snd-chevrons", icons::CHEVRONS, 14), false, false, 0);
    alert_row.pack_start(&tiny_icon("snd-play", icons::PLAY, 14), false, false, 2);
    alert_row.set_sensitive(false);
    group.add_row(&alert_row);

    // Row 2: Alert / Output volume wired to wpctl.
    let vol_row = Box::new(Orientation::Horizontal, 10);
    vol_row.set_height_request(24);
    let vol_lbl = Label::new(Some("Output volume"));
    vol_lbl.set_xalign(0.0);
    let vol_slider = GlassSlider::new_volume(0.0, 100.0, 0.0);
    vol_slider.widget().set_sensitive(false);
    vol_row.pack_start(&vol_lbl, true, true, 0);
    vol_row.pack_end(vol_slider.widget(), false, false, 0);
    group.add_row(&vol_row);

    // Rows 3-5: Persisted preference switches in ~/.config/finn/settings.
    for (title, key) in [
        ("Play sound on startup", "startup_sound"),
        ("Play UI sound effects", "ui_sounds"),
        ("Play feedback when volume is changed", "volume_feedback"),
    ] {
        let row = Box::new(Orientation::Horizontal, 10);
        row.set_height_request(24);
        let lbl = Label::new(Some(title));
        lbl.set_xalign(0.0);
        let initial = system_info::read_bool_setting(key).unwrap_or(false);
        let sw = GlassSwitch::new(initial);
        sw.on_changed(move |enabled| {
            let _ = system_info::write_user_setting(key, if enabled { "1" } else { "0" });
        });
        row.pack_start(&lbl, true, true, 0);
        row.pack_end(sw.widget(), false, false, 0);
        group.add_row(&row);
    }

    root.pack_start(group.widget(), false, false, 0);

    // Output sink status & mute button card.
    let status_group = GlassRowGroup::new();
    let status_row = Box::new(Orientation::Horizontal, 12);
    status_row.set_height_request(28);
    let status_lbl = caption("Checking default audio output…");
    status_lbl.set_line_wrap(true);
    status_lbl.set_max_width_chars(46);
    status_lbl.set_lines(2);
    status_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let mute_btn = Button::with_label("Mute");
    mute_btn.set_sensitive(false);
    status_row.pack_start(&status_lbl, true, true, 0);
    status_row.pack_end(&mute_btn, false, false, 0);
    status_group.add_row(&status_row);
    root.pack_start(status_group.widget(), false, false, 0);

    let (cmd_tx, cmd_rx) = channel::<AudioCmd>();
    let (state_tx, state_rx) = channel::<Result<(f64, bool), String>>();
    std::thread::spawn(move || {
        let mut current = system_info::wpctl_get_volume();
        while state_tx.send(current).is_ok() {
            let result = match cmd_rx.recv_timeout(Duration::from_secs(2)) {
                Ok(AudioCmd::SetVolume(v)) => system_info::wpctl_set_volume(v),
                Ok(AudioCmd::ToggleMute) => system_info::wpctl_toggle_mute(),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => Ok(()),
            };
            current = result.and_then(|_| system_info::wpctl_get_volume());
        }
    });

    let pending_vol = Rc::new(Cell::new(None::<f64>));
    let pending_cb = pending_vol.clone();
    vol_slider.on_changed(move |val| {
        pending_cb.set(Some(val));
    });
    let mute_tx = cmd_tx.clone();
    mute_btn.connect_clicked(move |_| {
        let _ = mute_tx.send(AudioCmd::ToggleMute);
    });

    let weak_root = root.downgrade();
    let slider_poll = vol_slider.clone();
    glib::timeout_add_local(Duration::from_millis(120), move || {
        if weak_root.upgrade().is_none() {
            return glib::ControlFlow::Break;
        }
        let sent = pending_vol.take();
        if let Some(v) = sent {
            let _ = cmd_tx.send(AudioCmd::SetVolume(v));
        }
        if let Some(state) = state_rx.try_iter().last() {
            match state {
                Ok((pct, muted)) => {
                    slider_poll.widget().set_sensitive(true);
                    mute_btn.set_sensitive(true);
                    mute_btn.set_label(if muted { "Unmute" } else { "Mute" });
                    status_lbl.set_text(&if muted {
                        format!("Output muted ({pct:.0}%)")
                    } else {
                        format!("Output level: {pct:.0}%")
                    });
                    if sent.is_none() {
                        slider_poll.set_value(pct.clamp(0.0, 100.0));
                    }
                }
                Err(msg) => {
                    slider_poll.widget().set_sensitive(false);
                    mute_btn.set_sensitive(false);
                    status_lbl.set_text(&format!("Audio output unavailable — {msg}"));
                }
            }
        }
        glib::ControlFlow::Continue
    });

    scrolled(&root).upcast()
}

/// Live Appearance page: Dark/Light segmented pill, accent swatches, reduced motion, wallpaper.
pub fn appearance_page() -> gtk::Widget {
    let root = Box::new(Orientation::Vertical, 12);

    // Light / Dark segmented switcher card.
    let mode_card = GlassRowGroup::new();
    let mode_row = Box::new(Orientation::Horizontal, 12);
    mode_row.set_height_request(32);
    let mode_lbl = Label::new(Some("Appearance"));
    mode_lbl.set_xalign(0.0);
    mode_row.pack_start(&mode_lbl, true, true, 0);

    let seg = Box::new(Orientation::Horizontal, 4);
    seg.set_valign(Align::Center);
    let light_btn = Button::with_label("Light");
    let dark_btn = Button::with_label("Dark");
    finn_ui::style(&light_btn, "seg-btn");
    finn_ui::style(&dark_btn, "seg-btn");

    let sync_seg = {
        let l = light_btn.clone();
        let d = dark_btn.clone();
        move |is_dark: bool| {
            if is_dark {
                l.style_context().remove_class("suggested-action");
                d.style_context().add_class("suggested-action");
            } else {
                d.style_context().remove_class("suggested-action");
                l.style_context().add_class("suggested-action");
            }
        }
    };
    sync_seg(preferences::is_dark());

    let sync_l = sync_seg.clone();
    light_btn.connect_clicked(move |_| {
        let _ = preferences::change("dark", false);
        sync_l(false);
    });
    let sync_d = sync_seg.clone();
    dark_btn.connect_clicked(move |_| {
        let _ = preferences::change("dark", true);
        sync_d(true);
    });
    preferences::subscribe_widget(&seg, move |_, pref| {
        sync_seg(pref.dark);
    });

    seg.pack_start(&light_btn, false, false, 0);
    seg.pack_start(&dark_btn, false, false, 0);
    mode_row.pack_end(&seg, false, false, 0);
    mode_card.add_row(&mode_row);

    // Accent color swatches.
    let accent_row = Box::new(Orientation::Horizontal, 10);
    accent_row.set_height_request(32);
    let accent_lbl = Label::new(Some("Accent color"));
    accent_lbl.set_xalign(0.0);
    accent_row.pack_start(&accent_lbl, true, true, 0);

    let swatches = Box::new(Orientation::Horizontal, 8);
    swatches.set_valign(Align::Center);
    const PALETTE: &[(&str, &str)] = &[
        ("Finn Blue", "#0066DB"),
        ("Sky", "#007BFF"),
        ("Indigo", "#5856D6"),
        ("Rose", "#FF2D55"),
        ("Amber", "#FF9500"),
        ("Green", "#34C759"),
        ("Teal", "#00A6A6"),
    ];
    for &(name, hex) in PALETTE {
        let (r, g, b, _) = preferences::parse_hex_rgb(hex).unwrap_or((0.0, 0.4, 0.86, 1.0));
        let eb = EventBox::new();
        eb.set_visible_window(false);
        eb.set_tooltip_text(Some(name));
        let dot = DrawingArea::new();
        dot.set_size_request(20, 20);
        dot.connect_draw(move |_, cr| {
            let active = preferences::accent_hex().eq_ignore_ascii_case(hex);
            cr.arc(10.0, 10.0, 7.5, 0.0, std::f64::consts::TAU);
            cr.set_source_rgba(r, g, b, 1.0);
            let _ = cr.fill();
            if active {
                cr.arc(10.0, 10.0, 9.2, 0.0, std::f64::consts::TAU);
                cr.set_line_width(1.6);
                if preferences::is_dark() {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.9);
                } else {
                    cr.set_source_rgba(0.0, 0.0, 0.0, 0.65);
                }
                let _ = cr.stroke();
            }
            glib::Propagation::Proceed
        });
        preferences::repaint_on_change(&dot);
        eb.add(&dot);
        let dot_click = dot.clone();
        eb.connect_button_release_event(move |_, ev| {
            if ev.button() == 1 {
                let _ = system_info::write_user_setting("accent", hex);
                dot_click.queue_draw();
            }
            glib::Propagation::Stop
        });
        swatches.pack_start(&eb, false, false, 0);
    }
    accent_row.pack_end(&swatches, false, false, 0);
    mode_card.add_row(&accent_row);

    // Reduced motion switch.
    let motion_row = Box::new(Orientation::Horizontal, 10);
    motion_row.set_height_request(28);
    let motion_lbl = Label::new(Some("Reduce motion"));
    motion_lbl.set_xalign(0.0);
    let motion_sw = GlassSwitch::new(preferences::reduced_motion());
    motion_sw.on_changed(|enabled| {
        let _ = preferences::change("reduced_motion", enabled);
    });
    motion_row.pack_start(&motion_lbl, true, true, 0);
    motion_row.pack_end(motion_sw.widget(), false, false, 0);
    mode_card.add_row(&motion_row);

    root.pack_start(mode_card.widget(), false, false, 0);

    // Wallpaper picker.
    let wp_card = GlassCard::with_radius(6.0);
    let wp_inner = Box::new(Orientation::Vertical, 8);
    wp_inner.set_margin_start(12);
    wp_inner.set_margin_end(12);
    wp_inner.set_margin_top(10);
    wp_inner.set_margin_bottom(10);
    wp_inner.pack_start(&caption("Wallpaper"), false, false, 0);

    let wallpapers = system_info::list_wallpapers();
    if wallpapers.is_empty() {
        wp_inner.pack_start(
            &caption("No wallpaper files found in /usr/share/finn/wallpaper or ~/.local/share/backgrounds."),
            false,
            false,
            0,
        );
    } else {
        let selected_lbl = caption(
            &system_info::read_user_setting("wallpaper").unwrap_or_else(|| "System default".into()),
        );
        let strip = Box::new(Orientation::Horizontal, 10);
        for path in wallpapers.iter().take(6) {
            let p_str = path.to_string_lossy().into_owned();
            let btn = EventBox::new();
            btn.set_visible_window(false);
            btn.set_tooltip_text(path.file_name().and_then(|s| s.to_str()));
            let thumb = media::load_image_file_at_scale(path, 120, 72, false)
                .ok()
                .and_then(|pb| media::clip_rounded_pixbuf(&pb, 6.0));
            let area = DrawingArea::new();
            area.set_size_request(120, 72);
            let pb_draw = thumb;
            area.connect_draw(move |_, cr| {
                rounded_rect_path(cr, 0.5, 0.5, 119.0, 71.0, 6.0);
                if let Some(ref pb) = pb_draw {
                    cr.save().ok();
                    cr.clip();
                    cr.set_source_pixbuf(pb, 0.0, 0.0);
                    let _ = cr.paint();
                    cr.restore().ok();
                } else {
                    cr.set_source_rgba(0.5, 0.5, 0.5, 0.25);
                    let _ = cr.fill();
                }
                rounded_rect_path(cr, 0.5, 0.5, 119.0, 71.0, 6.0);
                cr.set_line_width(0.8);
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.12);
                let _ = cr.stroke();
                glib::Propagation::Proceed
            });
            btn.add(&area);
            let sel_lbl = selected_lbl.clone();
            btn.connect_button_release_event(move |_, ev| {
                if ev.button() == 1 {
                    match system_info::write_user_setting("wallpaper", &p_str) {
                        Ok(()) => sel_lbl.set_text(&p_str),
                        Err(e) => sel_lbl.set_text(&format!("Failed to save: {e}")),
                    }
                }
                glib::Propagation::Stop
            });
            strip.pack_start(&btn, false, false, 0);
        }
        wp_inner.pack_start(&strip, false, false, 0);
        wp_inner.pack_start(&selected_lbl, false, false, 0);
    }
    wp_card.add(&wp_inner);
    root.pack_start(wp_card.widget(), false, false, 0);

    scrolled(&root).upcast()
}

/// Live Display page using `finn_system::display::probe_display_modes` and `/sys/class/backlight`.
pub fn display_page() -> gtk::Widget {
    let root = Box::new(Orientation::Vertical, 12);
    let probe = display::probe_display_modes(Path::new(display::DRM_CLASS_PATH));

    let group = GlassRowGroup::new();
    if probe.hardware_detected {
        group.add_row(&key_value_row("Connector", &display::qt_connector_name(&probe.connector)));
        group.add_row(&key_value_row("Device", &probe.device));
        group.add_row(&key_value_row(
            "EDID",
            if probe.edid_present { "Detected" } else { "Not reported" },
        ));
        if let Some(primary) = probe.modes.iter().find(|m| m.native).or(probe.modes.first()) {
            group.add_row(&key_value_row("Preferred mode", &display::format_mode(*primary)));
        }
    } else {
        group.add_row(&key_value_row("Display hardware", "No connected DRM modes reported"));
    }
    root.pack_start(group.widget(), false, false, 0);

    // Backlight control.
    let backlights = telemetry::read_backlights();
    let bl_group = GlassRowGroup::new();
    if let Some(bl) = backlights.first().cloned() {
        let row = Box::new(Orientation::Horizontal, 12);
        row.set_height_request(28);
        let pct = bl.percent().unwrap_or(50.0) as f64;
        let lbl = Label::new(Some("Brightness"));
        lbl.set_xalign(0.0);
        let slider = GlassSlider::new_volume(1.0, 100.0, pct);
        let status = caption(&format!("{pct:.0}% ({})", bl.name));
        let status_cb = status.clone();
        slider.on_changed(move |val| {
            match system_info::write_backlight_percent(&bl.name, bl.max_brightness, val) {
                Ok(()) => status_cb.set_text(&format!("{val:.0}% ({})", bl.name)),
                Err(e) => status_cb.set_text(&format!("Read-only: {e}")),
            }
        });
        row.pack_start(&lbl, true, true, 0);
        row.pack_end(slider.widget(), false, false, 0);
        bl_group.add_row(&row);
        bl_group.add_row(&key_value_row("Backlight device", &status.text()));
    } else {
        bl_group.add_row(&key_value_row("Brightness", "No backlight control exposed"));
    }
    root.pack_start(bl_group.widget(), false, false, 0);

    if !probe.modes.is_empty() {
        let modes_card = GlassRowGroup::new();
        for mode in probe.modes.iter().take(8) {
            let tag = if mode.native { "Native" } else if mode.edid_reported { "EDID" } else { "DRM" };
            modes_card.add_row(&key_value_row(&display::format_mode(*mode), tag));
        }
        root.pack_start(modes_card.widget(), false, false, 0);
    }

    scrolled(&root).upcast()
}

/// Live Wi-Fi page backed by `nmcli`.
pub fn wifi_page() -> gtk::Widget {
    let root = Box::new(Orientation::Vertical, 12);
    let container = Box::new(Orientation::Vertical, 10);

    let rebuild = {
        let box_ref = container.clone();
        move || {
            for c in box_ref.children() {
                box_ref.remove(&c);
            }
            let (radio, nets) = system_info::read_wifi_state();
            let head = GlassRowGroup::new();
            match radio {
                Ok(enabled) => {
                    let row = Box::new(Orientation::Horizontal, 10);
                    row.set_height_request(28);
                    let lbl = Label::new(Some("Wi-Fi"));
                    lbl.set_xalign(0.0);
                    let sw = GlassSwitch::new(enabled);
                    sw.on_changed(|on| {
                        let _ = system_info::run_cmd("nmcli", &["radio", "wifi", if on { "on" } else { "off" }]);
                    });
                    row.pack_start(&lbl, true, true, 0);
                    row.pack_end(sw.widget(), false, false, 0);
                    head.add_row(&row);
                }
                Err(err) => {
                    head.add_row(&key_value_row("Wi-Fi", &format!("Unavailable — {err}")));
                }
            }
            box_ref.pack_start(head.widget(), false, false, 0);

            let list = GlassRowGroup::new();
            if nets.is_empty() {
                list.add_row(&key_value_row("Networks", "No Wi-Fi networks detected"));
            } else {
                for (in_use, ssid, sig) in nets.iter().take(12) {
                    let label = if *in_use {
                        format!("{ssid} (Connected)")
                    } else {
                        ssid.clone()
                    };
                    list.add_row(&key_value_row(&label, &format!("{sig}%")));
                }
            }
            box_ref.pack_start(list.widget(), false, false, 0);
            box_ref.show_all();
        }
    };

    let refresh = Button::with_label("Refresh");
    refresh.set_halign(Align::Start);
    let r_cb = rebuild.clone();
    refresh.connect_clicked(move |_| r_cb());
    rebuild();

    root.pack_start(&container, false, false, 0);
    root.pack_start(&refresh, false, false, 0);
    scrolled(&root).upcast()
}

/// Live Bluetooth page backed by `bluetoothctl`.
pub fn bluetooth_page() -> gtk::Widget {
    let root = Box::new(Orientation::Vertical, 12);
    let group = GlassRowGroup::new();
    match system_info::read_bluetooth_state() {
        Ok((powered, devices)) => {
            group.add_row(&key_value_row(
                "Bluetooth controller",
                if powered { "Powered on" } else { "Powered off" },
            ));
            if devices.is_empty() {
                group.add_row(&key_value_row("Devices", "No paired or discovered devices"));
            } else {
                for dev in devices.iter().take(10) {
                    group.add_row(&key_value_row(dev, ""));
                }
            }
        }
        Err(err) => {
            group.add_row(&key_value_row("Bluetooth", &format!("Unavailable — {err}")));
        }
    }
    root.pack_start(group.widget(), false, false, 0);
    scrolled(&root).upcast()
}

/// Live Network page reading `nmcli`, `/sys/class/net`, and `ip -br addr`.
pub fn network_page() -> gtk::Widget {
    let root = Box::new(Orientation::Vertical, 12);
    let devices = system_info::read_network_devices();
    let group = GlassRowGroup::new();
    if devices.is_empty() {
        group.add_row(&key_value_row("Interfaces", "No network interfaces reported"));
    } else {
        for (dev, kind, state, conn) in devices {
            let detail = if conn.is_empty() || conn == "--" {
                format!("{kind} · {state}")
            } else {
                format!("{kind} · {state} · {conn}")
            };
            group.add_row(&key_value_row(&dev, &detail));
        }
    }
    root.pack_start(group.widget(), false, false, 0);

    let addrs = system_info::read_ip_addresses();
    if !addrs.is_empty() {
        let ip_group = GlassRowGroup::new();
        for (iface, addr) in addrs {
            ip_group.add_row(&key_value_row(&iface, if addr.is_empty() { "No IP" } else { &addr }));
        }
        root.pack_start(ip_group.widget(), false, false, 0);
    }

    scrolled(&root).upcast()
}

fn handshake_socket_path() -> std::path::PathBuf {
    if let Ok(explicit) = std::env::var("FINNSHARE_SOCKET") {
        if !explicit.trim().is_empty() {
            return std::path::PathBuf::from(explicit);
        }
    }
    let runtime = std::env::var("XDG_RUNTIME_DIR")
        .unwrap_or_else(|_| format!("/run/user/{}", unsafe { libc::getuid() }));
    Path::new(&runtime).join("finnshare").join("finnshared.sock")
}

fn handshake_config_path() -> std::path::PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME").ok()
        .filter(|v| !v.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/home/finn".into());
            Path::new(&home).join(".config")
        });
    base.join("finnshare").join("config.toml")
}

fn read_handshake_facts() -> (String, String, bool, bool) {
    let host = system_info::read_hostname().unwrap_or_else(|| "This device".into());
    let mut alias = host.clone();
    let mut download = std::env::var("HOME")
        .map(|h| format!("{h}/Downloads/finnshare"))
        .unwrap_or_else(|_| "~/Downloads/finnshare".into());
    let mut enabled = true;
    if let Ok(text) = std::fs::read_to_string(handshake_config_path()) {
        let mut section = String::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_string();
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                let key = key.trim();
                let val = value.trim();
                if section.is_empty() {
                    if key == "alias" && !val.is_empty() {
                        alias = val.trim_matches('"').to_string();
                    } else if key == "download_dir" && !val.is_empty() {
                        download = val.trim_matches('"').replace("~", &std::env::var("HOME").unwrap_or_default());
                    } else if key == "enabled" {
                        enabled = val != "false";
                    }
                }
            }
        }
    }
    (alias, download, handshake_socket_path().exists(), enabled)
}

fn set_handshake_enabled(enabled: bool) {
    let _ = Command::new("finnshare")
        .args(["settings", "--enabled", if enabled { "on" } else { "off" }])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn launch_handshake(args: &'static [&'static str]) -> Result<(), String> {
    Command::new("finn-share-ui")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|_| "Handshake is not installed".to_string())
}

/// Handshake integration page matching the Qt Settings page: device banner,
/// live service status and quick actions backed by the real app binary.
pub fn handshake_page() -> gtk::Widget {
    let root = Box::new(Orientation::Vertical, 12);
    let container = Box::new(Orientation::Vertical, 10);

    let rebuild = {
        let box_ref = container.clone();
        move || {
            for c in box_ref.children() {
                box_ref.remove(&c);
            }
            let (alias, download, running, enabled) = read_handshake_facts();

            let banner = GlassCard::new();
            banner.widget().set_margin_top(0);
            let row = Box::new(Orientation::Horizontal, 12);
            row.set_margin_start(14);
            row.set_margin_end(14);
            row.set_margin_top(12);
            row.set_margin_bottom(12);

            let text = Box::new(Orientation::Vertical, 3);
            text.set_valign(Align::Center);
            let name = Label::new(Some(&alias));
            name.set_xalign(0.0);
            let status = caption(if running {
                "Sharing is on · Visible to devices nearby"
            } else {
                "Service not running"
            });
            let note = caption("Quick Share, AirDrop, LocalSend and AirPlay");
            text.pack_start(&name, false, false, 0);
            text.pack_start(&status, false, false, 0);
            text.pack_start(&note, false, false, 0);

            let share = Button::with_label("Share files");
            share.set_valign(Align::Center);
            share.connect_clicked(|_| {
                let _ = launch_handshake(&["--share"]);
            });

            row.pack_start(&text, true, true, 0);
            row.pack_end(&share, false, false, 0);
            banner.add(&row);
            box_ref.pack_start(banner.widget(), false, false, 0);

            let facts = GlassRowGroup::new();
            let sharing_row = Box::new(Orientation::Horizontal, 10);
            sharing_row.set_height_request(24);
            let sharing_lbl = Label::new(Some("Nearby sharing"));
            sharing_lbl.set_xalign(0.0);
            let sharing_sw = GlassSwitch::new(enabled);
            sharing_sw.on_changed(move |on| set_handshake_enabled(on));
            sharing_row.pack_start(&sharing_lbl, true, true, 0);
            sharing_row.pack_end(sharing_sw.widget(), false, false, 0);
            facts.add_row(&sharing_row);
            facts.add_row(&key_value_row(
                "Service",
                if running { "Running" } else { "Not running" },
            ));
            facts.add_row(&key_value_row("Device name", &alias));
            facts.add_row(&key_value_row("Download folder", &download));
            box_ref.pack_start(facts.widget(), false, false, 0);

            let actions = GlassRowGroup::new();
            let pair_show = Button::with_label("Show pairing code");
            pair_show.connect_clicked(|_| {
                let _ = launch_handshake(&["--pair-show"]);
            });
            let pair_enter = Button::with_label("Enter pairing code");
            pair_enter.connect_clicked(|_| {
                let _ = launch_handshake(&["--pair-enter"]);
            });
            let airplay = Button::with_label("Open AirPlay");
            airplay.connect_clicked(|_| {
                let _ = launch_handshake(&["--airplay"]);
            });
            let action_row = Box::new(Orientation::Horizontal, 8);
            action_row.set_height_request(32);
            action_row.pack_start(&pair_show, false, false, 0);
            action_row.pack_start(&pair_enter, false, false, 0);
            action_row.pack_start(&airplay, false, false, 0);
            actions.add_row(&action_row);
            box_ref.pack_start(actions.widget(), false, false, 0);

            box_ref.show_all();
        }
    };

    let refresh = Button::with_label("Refresh");
    refresh.set_halign(Align::Start);
    let r_cb = rebuild.clone();
    refresh.connect_clicked(move |_| r_cb());
    rebuild();

    root.pack_start(&container, false, false, 0);
    root.pack_start(&refresh, false, false, 0);
    scrolled(&root).upcast()
}

/// Live General page: hostname, OS, kernel, load, uptime, and batteries.
pub fn general_page() -> gtk::Widget {
    let root = Box::new(Orientation::Vertical, 12);
    let group = GlassRowGroup::new();

    group.add_row(&key_value_row(
        "Hostname",
        &system_info::read_hostname().unwrap_or_else(|| "Unavailable".into()),
    ));
    if let Some(os) = telemetry::read_os_release() {
        let label = if !os.pretty_name.is_empty() {
            os.pretty_name
        } else {
            os.name
        };
        group.add_row(&key_value_row("Operating system", &label));
    }
    group.add_row(&key_value_row(
        "Kernel",
        &system_info::read_kernel_release().unwrap_or_else(|| "Unavailable".into()),
    ));
    if let Some(load) = telemetry::read_loadavg() {
        group.add_row(&key_value_row(
            "Load average",
            &format!("{:.2}, {:.2}, {:.2}", load.one, load.five, load.fifteen),
        ));
    }
    group.add_row(&key_value_row(
        "Uptime",
        &system_info::read_uptime_string().unwrap_or_else(|| "Unavailable".into()),
    ));
    root.pack_start(group.widget(), false, false, 0);

    let bats = telemetry::read_batteries();
    let bat_group = GlassRowGroup::new();
    if bats.is_empty() {
        bat_group.add_row(&key_value_row("Battery", "No battery detected"));
    } else {
        for bat in bats {
            let pct = bat
                .capacity_percent
                .map(|p| format!("{p}%"))
                .unwrap_or_else(|| "Unknown".into());
            let status = if bat.status.is_empty() {
                pct
            } else {
                format!("{pct} · {}", bat.status)
            };
            bat_group.add_row(&key_value_row(&bat.name, &status));
        }
    }
    root.pack_start(bat_group.widget(), false, false, 0);

    scrolled(&root).upcast()
}
