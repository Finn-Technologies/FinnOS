//! 1:1 Figma First Time Setup (`36:2`):
//! 1. `hi.` (`36:3`) — FinnOS mark + `"FinnOS"` + Bumbbled script `"hi."` + Next button
//! 2. Language (`36:53`) — progressive blur/fade mask top & bottom of scrolled list
//! 3. Country (`70:3`) — progressive blur/fade mask top & bottom of scrolled list
//! 4. Appearance (`39:7`) — interactive animated Cairo-drawn desk lamp switching Light/Dark preview

use crate::assets;
use finn_ui::{
    glass::rounded_rect_path,
    preferences,
    spring::{Spring, SpringController},
};
use gtk::{
    cairo, gdk, glib, prelude::*, Align, Box, DrawingArea, EventBox, Label, ListBox, Orientation,
    Overlay, ScrolledWindow, Stack,
};
use std::{cell::Cell, rc::Rc};

const LANGUAGES: [&str; 14] = [
    "English (UK)",
    "Spanish",
    "Italian",
    "French",
    "Català",
    "German",
    "Afrikaans",
    "Chinese (Simplified)",
    "Hindi",
    "Korean",
    "Japanese",
    "Arabic",
    "Chinese (Traditional)",
    "Portuguese",
];

const COUNTRIES: [&str; 14] = [
    "Italy",
    "United Kingdom",
    "France",
    "Switzerland",
    "Germany",
    "Spain",
    "Portugal",
    "United States",
    "India",
    "Korea",
    "Japan",
    "China",
    "Indonesia",
    "Philippines",
];

fn bg_rgb(dark_t: f64) -> (f64, f64, f64) {
    // Lerp #F5F5F5 (Light) -> #0F1218 (Dark)
    let k = dark_t.clamp(0.0, 1.0);
    (
        (0xF5 as f64 / 255.0) * (1.0 - k) + (0x0F as f64 / 255.0) * k,
        (0xF5 as f64 / 255.0) * (1.0 - k) + (0x12 as f64 / 255.0) * k,
        (0xF5 as f64 / 255.0) * (1.0 - k) + (0x18 as f64 / 255.0) * k,
    )
}

/// Renders a progressive top & bottom translucent fade veil over a scrolled list.
fn progressive_list(choices: &[&str], dark_state: Rc<Cell<f64>>) -> Overlay {
    let ov = Overlay::new();
    ov.set_halign(Align::Center);
    ov.set_valign(Align::Fill);
    ov.set_width_request(350);
    ov.set_margin_top(130);
    ov.set_margin_bottom(210);

    let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.style_context().add_class("shell-scroll");

    let list = ListBox::new();
    list.style_context().add_class("shell-oobe-list");
    list.set_margin_top(48);
    list.set_margin_bottom(48);
    for (idx, choice) in choices.iter().enumerate() {
        let lbl = Label::new(Some(choice));
        lbl.set_xalign(0.0);
        lbl.set_margin_start(12);
        lbl.set_margin_end(12);
        lbl.set_height_request(37);
        lbl.style_context().add_class("shell-oobe-choice");
        list.add(&lbl);
        if idx == 0 {
            list.select_row(list.row_at_index(0).as_ref());
        }
    }
    scroll.add(&list);
    ov.add(&scroll);

    // Progressive top/bottom fade veil (pass-through so scrolling & clicking work smoothly).
    let veil = DrawingArea::new();
    veil.set_halign(Align::Fill);
    veil.set_valign(Align::Fill);
    let ds = dark_state;
    veil.connect_draw(move |w, cr| {
        let cw = f64::from(w.allocated_width());
        let ch = f64::from(w.allocated_height());
        let (r, g, b) = bg_rgb(ds.get());
        let fade_h = 68.0_f64.min(ch * 0.25);

        let top = cairo::LinearGradient::new(0.0, 0.0, 0.0, fade_h);
        top.add_color_stop_rgba(0.0, r, g, b, 1.0);
        top.add_color_stop_rgba(0.45, r, g, b, 0.72);
        top.add_color_stop_rgba(1.0, r, g, b, 0.0);
        let _ = cr.set_source(&top);
        cr.rectangle(0.0, 0.0, cw, fade_h);
        let _ = cr.fill();

        let bot = cairo::LinearGradient::new(0.0, ch - fade_h, 0.0, ch);
        bot.add_color_stop_rgba(0.0, r, g, b, 0.0);
        bot.add_color_stop_rgba(0.55, r, g, b, 0.72);
        bot.add_color_stop_rgba(1.0, r, g, b, 1.0);
        let _ = cr.set_source(&bot);
        cr.rectangle(0.0, ch - fade_h, cw, fade_h);
        let _ = cr.fill();

        glib::Propagation::Proceed
    });
    ov.add_overlay(&veil);
    ov.set_overlay_pass_through(&veil, true);
    ov
}

fn choice_page(
    title_text: &str,
    svg_id: &'static str,
    svg: &'static [u8],
    choices: &[&str],
    dark_state: Rc<Cell<f64>>,
) -> Box {
    let row = Box::new(Orientation::Horizontal, 0);
    row.set_homogeneous(true);
    row.set_valign(Align::Fill);

    let left = Box::new(Orientation::Vertical, 36);
    left.set_valign(Align::Center);
    left.set_halign(Align::Center);

    let icon = DrawingArea::new();
    icon.set_size_request(46, 46);
    icon.set_halign(Align::Center);
    let ds_i = dark_state.clone();
    icon.connect_draw(move |w, cr| {
        let dark = ds_i.get() > 0.5;
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            svg_id,
            svg,
            0.0,
            0.0,
            46,
            assets::icon_tint(dark, true),
        );
        glib::Propagation::Proceed
    });

    let title = Label::new(Some(title_text));
    title.set_justify(gtk::Justification::Center);
    title.style_context().add_class("shell-oobe-title");
    title.style_context().add_class("shell-light");
    left.pack_start(&icon, false, false, 0);
    left.pack_start(&title, false, false, 0);

    row.add(&left);
    row.add(&progressive_list(choices, dark_state));
    row
}

fn appearance_page(
    dark_state: Rc<Cell<f64>>,
    on_toggle_dark: Rc<dyn Fn(bool)>,
) -> Box {
    let row = Box::new(Orientation::Horizontal, 0);
    row.set_homogeneous(true);
    row.set_valign(Align::Fill);

    let left = Box::new(Orientation::Vertical, 26);
    left.set_valign(Align::Center);
    left.set_halign(Align::Center);

    let icon = DrawingArea::new();
    icon.set_size_request(46, 46);
    icon.set_halign(Align::Center);
    let ds_ico = dark_state.clone();
    icon.connect_draw(move |w, cr| {
        let dark = ds_ico.get() > 0.5;
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            "oobe-appear-ico",
            assets::SVG_LANGUAGE,
            0.0,
            0.0,
            46,
            assets::icon_tint(dark, true),
        );
        glib::Propagation::Proceed
    });

    let title = Label::new(Some("Dark or light? Your choice."));
    title.set_justify(gtk::Justification::Center);
    title.style_context().add_class("shell-oobe-title");

    let hint = Label::new(Some("Pull the lamp cord or choose below."));
    hint.style_context().add_class("shell-oobe-hint");

    let pills = Box::new(Orientation::Horizontal, 10);
    pills.set_halign(Align::Center);

    let make_pill = |text: &'static str, target_dark: bool, ds: Rc<Cell<f64>>| {
        let eb = EventBox::new();
        eb.set_visible_window(false);
        eb.set_size_request(96, 36);
        eb.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
        let box_w = Box::new(Orientation::Horizontal, 0);
        box_w.set_app_paintable(true);
        let ds_d = ds.clone();
        box_w.connect_draw(move |w, cr| {
            let cw = f64::from(w.allocated_width());
            let ch = f64::from(w.allocated_height());
            let cur_dark = ds_d.get() > 0.5;
            let selected = cur_dark == target_dark;
            rounded_rect_path(cr, 0.5, 0.5, cw - 1.0, ch - 1.0, 18.0);
            if selected {
                let accent = preferences::accent_rgba();
                cr.set_source_rgba(accent.0, accent.1, accent.2, 1.0);
            } else if cur_dark {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.12);
            } else {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.08);
            }
            let _ = cr.fill();
            glib::Propagation::Proceed
        });
        let lbl = Label::new(Some(text));
        lbl.set_halign(Align::Center);
        lbl.set_valign(Align::Center);
        lbl.style_context().add_class("shell-oobe-pill-label");
        box_w.pack_start(&lbl, true, true, 0);
        eb.add(&box_w);
        (eb, box_w, lbl)
    };

    let (l_eb, l_box, l_lbl) = make_pill("Light", false, dark_state.clone());
    let (d_eb, d_box, d_lbl) = make_pill("Dark", true, dark_state.clone());
    pills.add(&l_eb);
    pills.add(&d_eb);

    left.pack_start(&icon, false, false, 0);
    left.pack_start(&title, false, false, 0);
    left.pack_start(&pills, false, false, 0);
    left.pack_start(&hint, false, false, 0);
    row.add(&left);

    // Interactive animated Cairo-drawn desk lamp + live desktop preview!
    let lamp_area = DrawingArea::new();
    lamp_area.set_size_request(420, 440);
    lamp_area.set_halign(Align::Center);
    lamp_area.set_valign(Align::Center);
    lamp_area.set_tooltip_text(Some("Click to toggle lamp & appearance"));
    lamp_area.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);

    let cord_pull = Rc::new(Cell::new(0.0_f64));
    let ds_lamp = dark_state.clone();
    let cp_draw = cord_pull.clone();
    lamp_area.connect_draw(move |_, cr| {
        let dark_t = ds_lamp.get().clamp(0.0, 1.0);
        let light_on = 1.0 - dark_t;
        let pull = cp_draw.get();
        let cx = 210.0;

        // Ambient glow behind lamp shade when switched on.
        if light_on > 0.02 {
            let glow = cairo::RadialGradient::new(cx, 165.0, 12.0, cx, 230.0, 195.0);
            glow.add_color_stop_rgba(0.0, 1.0, 0.90, 0.62, 0.50 * light_on);
            glow.add_color_stop_rgba(0.45, 1.0, 0.86, 0.52, 0.18 * light_on);
            glow.add_color_stop_rgba(1.0, 1.0, 0.86, 0.52, 0.0);
            let _ = cr.set_source(&glow);
            cr.rectangle(0.0, 0.0, 420.0, 440.0);
            let _ = cr.fill();
        } else {
            let moon = cairo::RadialGradient::new(cx, 155.0, 12.0, cx, 190.0, 150.0);
            moon.add_color_stop_rgba(0.0, 0.32, 0.56, 1.0, 0.22 * dark_t);
            moon.add_color_stop_rgba(1.0, 0.18, 0.34, 0.72, 0.0);
            let _ = cr.set_source(&moon);
            cr.rectangle(0.0, 0.0, 420.0, 440.0);
            let _ = cr.fill();
        }

        // Desk surface shadow + miniature live FinnOS preview card.
        rounded_rect_path(cr, 95.0, 290.0, 230.0, 118.0, 14.0);
        if dark_t > 0.5 {
            cr.set_source_rgba(0.07, 0.09, 0.13, 0.92);
        } else {
            cr.set_source_rgba(0.98, 0.98, 0.99, 0.96);
        }
        let _ = cr.fill_preserve();
        cr.set_line_width(1.0);
        if dark_t > 0.5 {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.18);
        } else {
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.09);
        }
        let _ = cr.stroke();

        // Mini iridescent wave inside preview card.
        cr.save().ok();
        rounded_rect_path(cr, 99.0, 294.0, 222.0, 110.0, 10.0);
        cr.clip();
        let wg = cairo::LinearGradient::new(99.0, 294.0, 321.0, 404.0);
        if dark_t > 0.5 {
            wg.add_color_stop_rgb(0.0, 0.03, 0.04, 0.08);
            wg.add_color_stop_rgb(0.55, 0.08, 0.16, 0.32);
            wg.add_color_stop_rgb(1.0, 0.02, 0.03, 0.06);
        } else {
            wg.add_color_stop_rgb(0.0, 0.96, 0.96, 0.93);
            wg.add_color_stop_rgb(0.55, 0.82, 0.94, 0.96);
            wg.add_color_stop_rgb(1.0, 0.95, 0.94, 0.98);
        }
        let _ = cr.set_source(&wg);
        cr.rectangle(99.0, 294.0, 222.0, 110.0);
        let _ = cr.fill();

        // Mini 4-pill dock preview.
        let pill_specs = [(118.0, 72.0), (195.0, 34.0), (234.0, 34.0), (273.0, 34.0)];
        for (px, pw) in pill_specs {
            rounded_rect_path(cr, px, 384.0, pw, 13.0, 4.0);
            if dark_t > 0.5 {
                cr.set_source_rgba(0.41, 0.41, 0.41, 0.58);
            } else {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.82);
            }
            let _ = cr.fill();
        }
        cr.restore().ok();

        // Light cone cast onto the desk preview when ON.
        if light_on > 0.02 {
            let cone = cairo::LinearGradient::new(cx, 152.0, cx, 305.0);
            cone.add_color_stop_rgba(0.0, 1.0, 0.94, 0.72, 0.44 * light_on);
            cone.add_color_stop_rgba(1.0, 1.0, 0.92, 0.65, 0.0);
            let _ = cr.set_source(&cone);
            cr.move_to(cx - 56.0, 152.0);
            cr.line_to(cx + 56.0, 152.0);
            cr.line_to(cx + 125.0, 305.0);
            cr.line_to(cx - 125.0, 305.0);
            cr.close_path();
            let _ = cr.fill();
        }

        // Desk lamp neck & base.
        let metal = if dark_t > 0.5 {
            (0.66, 0.70, 0.78)
        } else {
            (0.18, 0.20, 0.24)
        };
        cr.set_line_width(6.0);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_source_rgb(metal.0, metal.1, metal.2);
        cr.move_to(cx, 255.0);
        cr.line_to(cx, 118.0);
        let _ = cr.stroke();

        // Lamp base ellipse.
        rounded_rect_path(cr, cx - 34.0, 248.0, 68.0, 14.0, 7.0);
        cr.set_source_rgb(metal.0 * 0.85, metal.1 * 0.85, metal.2 * 0.85);
        let _ = cr.fill();

        // Pull cord anchored under shade right side (animated vertical stretch + subtle sway).
        let cord_x = cx + 32.0 + pull * 3.0;
        let cord_end_y = 204.0 + pull * 26.0;
        cr.set_line_width(1.6);
        cr.set_source_rgba(metal.0, metal.1, metal.2, 0.85);
        cr.move_to(cx + 32.0, 152.0);
        cr.line_to(cord_x, cord_end_y);
        let _ = cr.stroke();
        cr.arc(cord_x, cord_end_y + 4.0, 5.0, 0.0, std::f64::consts::TAU);
        cr.set_source_rgb(0.95, 0.72, 0.24);
        let _ = cr.fill();

        // Bulb glowing underneath the shade rim.
        cr.arc(cx, 152.0, 15.0, 0.0, std::f64::consts::PI);
        if light_on > 0.1 {
            cr.set_source_rgba(1.0, 0.96, 0.82, 0.5 + 0.5 * light_on);
        } else {
            cr.set_source_rgba(0.45, 0.48, 0.55, 0.8);
        }
        let _ = cr.fill();

        // Lamp shade trapezoid with soft bevel.
        let shade_grad = cairo::LinearGradient::new(cx - 60.0, 72.0, cx + 60.0, 154.0);
        if dark_t > 0.5 {
            shade_grad.add_color_stop_rgb(0.0, 0.22, 0.26, 0.34);
            shade_grad.add_color_stop_rgb(0.5, 0.32, 0.36, 0.46);
            shade_grad.add_color_stop_rgb(1.0, 0.18, 0.21, 0.28);
        } else {
            shade_grad.add_color_stop_rgb(0.0, 0.14, 0.16, 0.20);
            shade_grad.add_color_stop_rgb(0.5, 0.32, 0.35, 0.40);
            shade_grad.add_color_stop_rgb(1.0, 0.12, 0.14, 0.18);
        }
        cr.move_to(cx - 32.0, 74.0);
        cr.line_to(cx + 32.0, 74.0);
        cr.line_to(cx + 62.0, 154.0);
        cr.line_to(cx - 62.0, 154.0);
        cr.close_path();
        let _ = cr.set_source(&shade_grad);
        let _ = cr.fill();

        // Warm rim glow along bottom lip of shade when lit.
        if light_on > 0.05 {
            cr.set_line_width(2.5);
            cr.set_source_rgba(1.0, 0.90, 0.55, 0.78 * light_on);
            cr.move_to(cx - 60.0, 154.0);
            cr.line_to(cx + 60.0, 154.0);
            let _ = cr.stroke();
        }
        glib::Propagation::Proceed
    });

    let cp_anim = cord_pull.clone();
    let weak_lamp = lamp_area.downgrade();
    let cord_spring = SpringController::new(&lamp_area, Spring::new(420.0, 18.0, 1.0, 0.0), move |v| {
        cp_anim.set(v);
        if let Some(a) = weak_lamp.upgrade() {
            a.queue_draw();
        }
    });

    let trigger_toggle = {
        let on_t = on_toggle_dark.clone();
        let ds_t = dark_state.clone();
        let cs = cord_spring;
        move |target_dark: bool| {
            cs.snap_to(1.0);
            cs.set_target(0.0);
            ds_t.set(if target_dark { 1.0 } else { 0.0 });
            on_t(target_dark);
        }
    };

    let tt_lamp = trigger_toggle.clone();
    let ds_click = dark_state.clone();
    lamp_area.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            tt_lamp(ds_click.get() <= 0.5);
        }
        glib::Propagation::Stop
    });
    let tt_light = trigger_toggle.clone();
    l_eb.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            tt_light(false);
        }
        glib::Propagation::Stop
    });
    let tt_dark = trigger_toggle;
    d_eb.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            tt_dark(true);
        }
        glib::Propagation::Stop
    });

    let sync_appearance_labels = {
        let t = title.clone();
        let h = hint.clone();
        let l_b = l_box;
        let d_b = d_box;
        let l_l = l_lbl;
        let d_l = d_lbl;
        let ic = icon;
        let la = lamp_area.clone();
        move |dark: bool| {
            t.style_context().add_class(if dark { "shell-dark" } else { "shell-light" });
            t.style_context().remove_class(if dark { "shell-light" } else { "shell-dark" });
            h.style_context().add_class(if dark { "shell-dark-mute" } else { "shell-light-mute" });
            h.style_context().remove_class(if dark { "shell-light-mute" } else { "shell-dark-mute" });
            l_l.style_context().add_class("shell-dark");
            l_l.style_context().remove_class("shell-light");
            if dark {
                d_l.style_context().add_class("shell-dark");
                d_l.style_context().remove_class("shell-light");
            } else {
                d_l.style_context().add_class("shell-light");
                d_l.style_context().remove_class("shell-dark");
            }
            l_b.queue_draw();
            d_b.queue_draw();
            ic.queue_draw();
            la.queue_draw();
        }
    };
    sync_appearance_labels(dark_state.get() > 0.5);
    preferences::subscribe_widget(&row, move |_, p| sync_appearance_labels(p.dark));

    row.add(&lamp_area);
    row
}

pub fn build(stage: &Overlay) {
    let dark_state = Rc::new(Cell::new(if assets::is_dark() { 1.0_f64 } else { 0.0_f64 }));

    let bg = DrawingArea::new();
    let ds_bg = dark_state.clone();
    bg.connect_draw(move |_, cr| {
        let (r, g, b) = bg_rgb(ds_bg.get());
        cr.set_source_rgb(r, g, b);
        let _ = cr.paint();
        glib::Propagation::Stop
    });
    stage.add(&bg);

    let stack = Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::SlideLeftRight);
    stack.set_transition_duration(260);

    let weak_bg = bg.downgrade();
    let weak_stage = stage.downgrade();
    let ds_spring = dark_state.clone();
    let theme_spring = SpringController::new(&bg, Spring::surface_open(dark_state.get()), move |v| {
        ds_spring.set(v.clamp(0.0, 1.0));
        if let Some(b) = weak_bg.upgrade() {
            b.queue_draw();
        }
        if let Some(s) = weak_stage.upgrade() {
            s.queue_draw();
        }
    });

    // Screen 1: hi. (`36:3`)
    let welcome = Overlay::new();
    let brand_row = Box::new(Orientation::Horizontal, 15);
    brand_row.set_halign(Align::Center);
    brand_row.set_valign(Align::Start);
    brand_row.set_margin_top(180);

    let mark = DrawingArea::new();
    mark.set_size_request(20, 20);
    mark.set_valign(Align::Center);
    let ds_m = dark_state.clone();
    mark.connect_draw(move |w, cr| {
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            "oobe-brand-mark",
            assets::SVG_FINN_MARK_DARK,
            0.0,
            0.0,
            20,
            assets::icon_tint(ds_m.get() > 0.5, true),
        );
        glib::Propagation::Proceed
    });
    let finn_lbl = Label::new(Some("FinnOS"));
    finn_lbl.style_context().add_class("shell-oobe-brand");
    finn_lbl
        .style_context()
        .add_class(if assets::is_dark() { "shell-dark" } else { "shell-light" });
    brand_row.add(&mark);
    brand_row.add(&finn_lbl);

    let hi = DrawingArea::new();
    hi.set_size_request(120, 92);
    hi.set_halign(Align::Center);
    hi.set_valign(Align::Center);
    let ds_hi = dark_state.clone();
    hi.connect_draw(move |w, cr| {
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            "oobe-hi-script",
            assets::SVG_OOBE_HI,
            18.0,
            15.0,
            82,
            assets::icon_tint(ds_hi.get() > 0.5, true),
        );
        glib::Propagation::Proceed
    });
    welcome.add(&hi);
    welcome.add_overlay(&brand_row);
    stack.add_named(&welcome, "welcome");

    // Screen 2: Language (`36:53`)
    stack.add_named(
        &choice_page(
            "How do we talk?",
            "oobe-lang-ico",
            assets::SVG_LANGUAGE,
            &LANGUAGES,
            dark_state.clone(),
        ),
        "language",
    );

    // Screen 3: Country (`70:3`)
    stack.add_named(
        &choice_page(
            "A big world. But one country.\nWhere?",
            "oobe-globe-ico",
            assets::SVG_GLOBE,
            &COUNTRIES,
            dark_state.clone(),
        ),
        "country",
    );

    // Screen 4: Appearance (`39:7`) with interactive animated Cairo desk lamp
    let toggle_dark: Rc<dyn Fn(bool)> = {
        let ts = theme_spring;
        let weak_st = stage.downgrade();
        Rc::new(move |want_dark: bool| {
            ts.set_target(if want_dark { 1.0 } else { 0.0 });
            if let Err(e) = preferences::change("dark", want_dark) {
                eprintln!("Setup appearance preview only (could not save dark={want_dark}): {e}");
            }
            if let Some(s) = weak_st.upgrade() {
                s.queue_draw();
            }
        })
    };
    stack.add_named(&appearance_page(dark_state.clone(), toggle_dark), "appearance");

    stage.add_overlay(&stack);

    // Back / Next circular white buttons (56x56, radius 28) matching Figma 36:48 / 36:70.
    let controls = Box::new(Orientation::Horizontal, 20);
    controls.set_halign(Align::Center);
    controls.set_valign(Align::End);
    controls.set_margin_bottom(128);

    let names = ["welcome", "language", "country", "appearance"];
    for backwards in [true, false] {
        let eb = EventBox::new();
        eb.set_visible_window(false);
        eb.set_size_request(56, 56);
        eb.set_no_show_all(true);
        eb.set_visible(!backwards);
        eb.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);

        let circle = DrawingArea::new();
        circle.set_size_request(56, 56);
        let ds_c = dark_state.clone();
        circle.connect_draw(move |w, cr| {
            let dark = ds_c.get() > 0.5;
            cr.arc(28.0, 28.0, 28.0, 0.0, std::f64::consts::TAU);
            if dark {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
            } else {
                cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
            }
            let _ = cr.fill_preserve();
            cr.set_line_width(0.5);
            cr.set_source_rgba(0.0, 0.0, 0.0, if dark { 0.0 } else { 0.06 });
            let _ = cr.stroke();

            cr.save().ok();
            cr.translate(28.0, 28.0);
            if backwards {
                cr.scale(-1.0, 1.0);
            }
            assets::paint_svg_tinted(
                cr,
                w.upcast_ref(),
                "oobe-chevron",
                assets::SVG_CHEVRON_RIGHT,
                -14.0,
                -14.0,
                28,
                assets::icon_tint(dark, true),
            );
            cr.restore().ok();
            glib::Propagation::Proceed
        });
        circle.show();
        eb.add(&circle);

        let weak_btn = eb.downgrade();
        stack.connect_visible_child_name_notify(move |s| {
            if let Some(b) = weak_btn.upgrade() {
                let hide = s.visible_child_name().as_deref()
                    == Some(if backwards { "welcome" } else { "appearance" });
                b.set_visible(!hide);
            }
        });
        let st_click = stack.clone();
        eb.connect_button_release_event(move |_, ev| {
            if ev.button() == 1 {
                if let Some(idx) = names
                    .iter()
                    .position(|n| Some(*n) == st_click.visible_child_name().as_deref())
                {
                    let target = if backwards {
                        idx.saturating_sub(1)
                    } else {
                        (idx + 1).min(names.len() - 1)
                    };
                    st_click.set_visible_child_name(names[target]);
                }
            }
            glib::Propagation::Stop
        });
        controls.add(&eb);
    }
    stage.add_overlay(&controls);
}
