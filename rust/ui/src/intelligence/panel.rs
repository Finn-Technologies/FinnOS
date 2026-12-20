//! Cairo-painted Apple-Intelligence-style Writing Tools panel.

use super::{
    icons, Action, PANEL_HEIGHT, PANEL_WIDTH,
};
use crate::{
    glass::rounded_rect_path,
    media, preferences,
    gtk::{
        self, cairo, glib, prelude::*, Align, Box, DrawingArea, Entry, Label, Orientation,
        Overlay,
    },
};
use std::{
    cell::{Cell, RefCell},
    f64::consts::{FRAC_PI_2, PI},
    rc::Rc,
    time::Duration,
};

const PAD: f64 = 10.0;
const TAIL_D: f64 = 10.0;
const TAIL_HALF: f64 = 8.0;
const TAIL_Y: f64 = 166.0;
const TAIL_MARGIN: f64 = 22.0;
const RADIUS: f64 = 12.0;

const INSET: f64 = 12.0;
const FIELD_Y: f64 = 12.0;
const FIELD_H: f64 = 30.0;
const BTN_Y: f64 = 48.0;
const BTN_H: f64 = 46.0;
const BTN_GAP: f64 = 6.0;
const TONE_Y: f64 = 100.0;
const ROW_H: f64 = 24.0;
const RULE_Y: f64 = 178.0;
const RULE_H: f64 = 9.0;
const FMT_Y: f64 = 193.0;
const EXTRA_Y: f64 = 295.0;
const EXTRA_H: f64 = 26.0;
const EXTRA_W_SMALL: f64 = 84.0;
const TILE_RADIUS: f64 = 8.0;
const ROW_RADIUS: f64 = 6.0;

fn widget_w() -> f64 {
    f64::from(PANEL_WIDTH) + 2.0 * PAD + TAIL_D
}
fn widget_h() -> f64 {
    f64::from(PANEL_HEIGHT) + 2.0 * PAD
}
fn content_w() -> f64 {
    f64::from(PANEL_WIDTH) - 2.0 * INSET
}
fn field_w() -> f64 {
    content_w()
}
fn btn_w() -> f64 {
    (content_w() - BTN_GAP) * 0.5
}

fn hit_rects() -> [(f64, f64, f64, f64); 11] {
    let bw = btn_w();
    let bx2 = INSET + bw + BTN_GAP;
    let cw = content_w();
    [
        (INSET, BTN_Y, bw, BTN_H),
        (bx2, BTN_Y, bw, BTN_H),
        (INSET, TONE_Y, cw, ROW_H),
        (INSET, TONE_Y + ROW_H, cw, ROW_H),
        (INSET, TONE_Y + 2.0 * ROW_H, cw, ROW_H),
        (INSET, FMT_Y, cw, ROW_H),
        (INSET, FMT_Y + ROW_H, cw, ROW_H),
        (INSET, FMT_Y + 2.0 * ROW_H, cw, ROW_H),
        (INSET, FMT_Y + 3.0 * ROW_H, cw, ROW_H),
        (INSET, EXTRA_Y, EXTRA_W_SMALL, EXTRA_H),
        (
            INSET + EXTRA_W_SMALL + BTN_GAP,
            EXTRA_Y,
            cw - EXTRA_W_SMALL - BTN_GAP,
            EXTRA_H,
        ),
    ]
}

fn in_field(x: f64, y: f64) -> bool {
    x >= INSET && x <= INSET + field_w() && y >= FIELD_Y && y <= FIELD_Y + FIELD_H
}

fn hit_test(x: f64, y: f64) -> i32 {
    let (x, y) = (x - PAD, y - PAD);
    for (index, (rx, ry, rw, rh)) in hit_rects().iter().enumerate() {
        if x >= *rx && x <= rx + rw && y >= *ry && y <= ry + rh {
            return index as i32;
        }
    }
    -1
}

fn action_for(index: i32) -> Option<Action> {
    Some(match index {
        0 => Action::Proofread,
        1 => Action::Rewrite,
        2 => Action::Friendly,
        3 => Action::Professional,
        4 => Action::Concise,
        5 => Action::Summary,
        6 => Action::KeyPoints,
        7 => Action::Table,
        8 => Action::List,
        9 => Action::Translate,
        _ => return None,
    })
}

/// Official DeepSystem mark: teal rounded tile with five porcelain bars
/// (matches assets/icons/apps/deepsystem.svg), drawn at any widget size.
pub fn orb_widget(size: i32) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_size_request(size, size);
    area.set_halign(Align::Center);
    area.set_valign(Align::Center);
    area.connect_draw(move |w, cr| {
        let s = f64::from(w.allocated_width().min(w.allocated_height()));
        paint_mark(cr, s);
        glib::Propagation::Proceed
    });
    area
}

fn paint_mark(cr: &cairo::Context, s: f64) {
    if s <= 0.0 {
        return;
    }
    let u = s / 72.0;
    let pad = 4.0 * u;
    let tile = s - 2.0 * pad;
    crate::glass::rounded_rect_path(cr, pad, pad, tile, tile, tile * 0.22);
    let tile_grad = cairo::LinearGradient::new(0.0, pad, 0.0, pad + tile);
    tile_grad.add_color_stop_rgb(0.0, 0x56 as f64 / 255.0, 0xdf as f64 / 255.0, 0xce as f64 / 255.0);
    tile_grad.add_color_stop_rgb(0.48, 0x08 as f64 / 255.0, 0xac as f64 / 255.0, 0x9c as f64 / 255.0);
    tile_grad.add_color_stop_rgb(1.0, 0x00 as f64 / 255.0, 0x65 as f64 / 255.0, 0x6c as f64 / 255.0);
    let _ = cr.set_source(&tile_grad);
    let _ = cr.fill();

    for (x0, y0, y1) in [
        (17.0_f64, 32.0_f64, 40.0_f64),
        (26.5, 24.0, 48.0),
        (36.0, 15.0, 57.0),
        (45.5, 22.0, 50.0),
        (55.0, 30.0, 42.0),
    ] {
        let bx = (x0 - 3.0) * u;
        let by = y0 * u;
        let bw = 6.0 * u;
        let bh = (y1 - y0) * u;
        crate::glass::rounded_rect_path(cr, bx, by, bw, bh, 3.0 * u);
        let bar_grad = cairo::LinearGradient::new(0.0, by, 0.0, by + bh);
        bar_grad.add_color_stop_rgb(0.0, 1.0, 1.0, 1.0);
        bar_grad.add_color_stop_rgb(1.0, 0xe4 as f64 / 255.0, 0xed as f64 / 255.0, 0xfa as f64 / 255.0);
        let _ = cr.set_source(&bar_grad);
        let _ = cr.fill();
    }
}

struct Palette {
    ink: (f64, f64, f64, f64),
    dim: (f64, f64, f64, f64),
    glass: (f64, f64, f64, f64),
    recess: (f64, f64, f64, f64),
    hover: (f64, f64, f64, f64),
    tile_hover: (f64, f64, f64, f64),
    divider: (f64, f64, f64, f64),
    edge: (f64, f64, f64, f64),
    accent: (f64, f64, f64, f64),
    shadow: (f64, f64, f64, f64),
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            ink: (0.961, 0.969, 0.980, 1.0),
            dim: (0.706, 0.737, 0.796, 1.0),
            glass: (0.090, 0.106, 0.141, 0.96),
            recess: (1.0, 1.0, 1.0, 0.07),
            hover: (1.0, 1.0, 1.0, 0.12),
            tile_hover: (1.0, 1.0, 1.0, 0.16),
            divider: (1.0, 1.0, 1.0, 0.10),
            edge: (1.0, 1.0, 1.0, 0.12),
            accent: (0.0, 0.40, 0.86, 1.0),
            shadow: (0.0, 0.0, 0.0, 0.06),
        }
    } else {
        Palette {
            ink: (0.059, 0.078, 0.102, 1.0),
            dim: (0.294, 0.322, 0.376, 1.0),
            glass: (0.984, 0.984, 0.992, 0.97),
            recess: (0.059, 0.078, 0.102, 0.05),
            hover: (0.059, 0.078, 0.102, 0.08),
            tile_hover: (0.059, 0.078, 0.102, 0.12),
            divider: (0.0, 0.0, 0.0, 0.07),
            edge: (0.0, 0.0, 0.0, 0.10),
            accent: (0.0, 0.40, 0.86, 1.0),
            shadow: (0.0, 0.0, 0.0, 0.03),
        }
    }
}

fn panel_path(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64, tail_y: f64) {
    let tail_y = tail_y.clamp(TAIL_MARGIN, h - TAIL_MARGIN);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.line_to(x + w, y + tail_y - TAIL_HALF);
    cr.line_to(x + w + TAIL_D, y + tail_y);
    cr.line_to(x + w, y + tail_y + TAIL_HALF);
    cr.line_to(x + w, y + h - r);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * FRAC_PI_2);
    cr.close_path();
}

fn draw_icon(
    cr: &cairo::Context,
    scale: i32,
    cache_id: &str,
    svg: &'static [u8],
    x: f64,
    y: f64,
    size: f64,
    tint: (u8, u8, u8, u8),
) {
    let size_px = size.round() as u32;
    if let Some(pb) =
        media::render_svg_bytes_tinted_cached(cache_id, svg, size_px, size_px, scale, tint)
    {
        let s = f64::from(scale.max(1));
        cr.save().ok();
        cr.translate(x, y);
        cr.scale(1.0 / s, 1.0 / s);
        cr.set_source_pixbuf(&pb, 0.0, 0.0);
        let _ = cr.paint();
        cr.restore().ok();
    }
}

fn tint(ink: (f64, f64, f64, f64)) -> (u8, u8, u8, u8) {
    (
        (ink.0 * 255.0).round().clamp(0.0, 255.0) as u8,
        (ink.1 * 255.0).round().clamp(0.0, 255.0) as u8,
        (ink.2 * 255.0).round().clamp(0.0, 255.0) as u8,
        (ink.3 * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

fn icon_widget(cache_id: &'static str, svg: &'static [u8], size: i32) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_size_request(size, size);
    area.set_valign(Align::Center);
    area.connect_draw(move |w, cr| {
        let pal = palette(preferences::is_dark());
        let scale = w.scale_factor().max(1);
        draw_icon(cr, scale, cache_id, svg, 0.0, 0.0, f64::from(size), tint(pal.dim));
        glib::Propagation::Proceed
    });
    area
}

fn paint_rows(
    cr: &cairo::Context,
    pal: &Palette,
    anim: &[f64; 11],
    pressed: i32,
    rows: &[(&'static [u8], &'static str)],
    top: f64,
    base_idx: usize,
    scale: i32,
    icon_tint: (u8, u8, u8, u8),
) {
    let x = PAD;
    for (i, (svg, cache_id)) in rows.iter().enumerate() {
        let ry = top + i as f64 * ROW_H;
        let idx = (base_idx + i) as i32;
        let hov = anim[idx as usize];
        if hov > 0.01 {
            rounded_rect_path(cr, x + INSET, ry, content_w(), ROW_H, ROW_RADIUS);
            cr.set_source_rgba(
                pal.hover.0,
                pal.hover.1,
                pal.hover.2,
                pal.hover.3 * (0.35 + 0.65 * hov),
            );
            let _ = cr.fill();
        }
        if pressed == idx {
            rounded_rect_path(cr, x + INSET, ry, content_w(), ROW_H, ROW_RADIUS);
            cr.set_source_rgba(pal.accent.0, pal.accent.1, pal.accent.2, 0.16);
            let _ = cr.fill();
        }
        draw_icon(
            cr,
            scale,
            cache_id,
            svg,
            x + INSET + 6.0,
            ry + (ROW_H - 13.0) * 0.5,
            13.0,
            icon_tint,
        );
    }
}

fn paint_panel(
    area: &DrawingArea,
    cr: &cairo::Context,
    anim: &[f64; 11],
    pressed: i32,
    entry_focused: bool,
    tail_y: f64,
) {
    let dark = preferences::is_dark();
    let pal = palette(dark);
    let w = f64::from(PANEL_WIDTH);
    let h = f64::from(PANEL_HEIGHT);
    let (x, y) = (PAD, PAD);
    let scale = area.scale_factor().max(1);
    let ink = tint(pal.ink);
    let dim = tint(pal.dim);

    // Soft drop shadow.
    for ring in (0..5).rev() {
        let spread = 1.5 + ring as f64 * 1.6;
        let a = pal.shadow.3 * (1.0 - ring as f64 / 6.0);
        rounded_rect_path(
            cr,
            x - spread,
            y - spread + 3.0,
            w + 2.0 * spread,
            h + 2.0 * spread,
            RADIUS + spread,
        );
        cr.set_source_rgba(pal.shadow.0, pal.shadow.1, pal.shadow.2, a);
        let _ = cr.fill();
    }

    // Glass surface clipped to the card + tail silhouette.
    cr.save().ok();
    panel_path(cr, x, y, w, h, RADIUS, tail_y);
    cr.clip();
    cr.set_source_rgba(pal.glass.0, pal.glass.1, pal.glass.2, pal.glass.3);
    cr.rectangle(x - 1.0, y - 1.0, w + 2.0 + TAIL_D, h + 2.0);
    let _ = cr.fill();
    cr.restore().ok();

    // Hairline edge incl. the tail.
    panel_path(cr, x, y, w, h, RADIUS, tail_y);
    cr.set_line_width(0.75);
    cr.set_line_join(cairo::LineJoin::Round);
    cr.set_source_rgba(pal.edge.0, pal.edge.1, pal.edge.2, pal.edge.3);
    let _ = cr.stroke();

    // "Describe your change" field.
    rounded_rect_path(cr, x + INSET, y + FIELD_Y, field_w(), FIELD_H, TILE_RADIUS);
    cr.set_source_rgba(pal.recess.0, pal.recess.1, pal.recess.2, pal.recess.3);
    let _ = cr.fill_preserve();
    if entry_focused {
        cr.set_source_rgba(pal.accent.0, pal.accent.1, pal.accent.2, 0.62);
        cr.set_line_width(1.25);
        let _ = cr.stroke();
    } else {
        // Keep the path consumed without drawing a border.
        cr.new_path();
    }

    // Proofread / Rewrite tiles.
    let bw = btn_w();
    let buttons = [
        (INSET, icons::PROOFREAD, "intel-proofread"),
        (INSET + bw + BTN_GAP, icons::REWRITE, "intel-rewrite"),
    ];
    for (i, (bx, svg, cache_id)) in buttons.iter().enumerate() {
        let (rx, ry) = (x + *bx, y + BTN_Y);
        let hov = anim[i];
        rounded_rect_path(cr, rx, ry, bw, BTN_H, TILE_RADIUS);
        let alpha = pal.recess.3 + (pal.tile_hover.3 - pal.recess.3) * hov;
        cr.set_source_rgba(pal.recess.0, pal.recess.1, pal.recess.2, alpha);
        let _ = cr.fill();
        if pressed == i as i32 {
            rounded_rect_path(cr, rx, ry, bw, BTN_H, TILE_RADIUS);
            cr.set_source_rgba(pal.accent.0, pal.accent.1, pal.accent.2, 0.16);
            let _ = cr.fill();
        }
        draw_icon(
            cr,
            scale,
            cache_id,
            svg,
            rx + (bw - 18.0) * 0.5,
            ry + 6.0,
            18.0,
            ink,
        );
    }

    // Tone rows.
    let tone_icons = [
        (icons::FRIENDLY, "intel-friendly"),
        (icons::PROFESSIONAL, "intel-professional"),
        (icons::CONCISE, "intel-concise"),
    ];
    paint_rows(cr, &pal, anim, pressed, &tone_icons, y + TONE_Y, 2, scale, dim);

    // Divider.
    cr.set_source_rgba(pal.divider.0, pal.divider.1, pal.divider.2, pal.divider.3);
    cr.set_line_width(1.0);
    cr.move_to(x + INSET + 6.0, y + RULE_Y + RULE_H * 0.5);
    cr.line_to(x + w - INSET - 6.0, y + RULE_Y + RULE_H * 0.5);
    let _ = cr.stroke();

    // Summary / Key Points / Table / List rows.
    let fmt_icons = [
        (icons::SUMMARY, "intel-summary"),
        (icons::KEY_POINTS, "intel-key-points"),
        (icons::TABLE, "intel-table"),
        (icons::LIST, "intel-list"),
    ];
    paint_rows(cr, &pal, anim, pressed, &fmt_icons, y + FMT_Y, 5, scale, dim);

    // Translate / Ask FinnIntelligence tiles (icons drawn by overlay widgets).
    let extra_w = [
        EXTRA_W_SMALL,
        content_w() - EXTRA_W_SMALL - BTN_GAP,
    ];
    let extra_x = [INSET, INSET + EXTRA_W_SMALL + BTN_GAP];
    for i in 0..2 {
        let (rx, ry) = (x + extra_x[i], y + EXTRA_Y);
        let tw = extra_w[i];
        let hov = anim[i + 9];
        rounded_rect_path(cr, rx, ry, tw, EXTRA_H, ROW_RADIUS + 1.0);
        let alpha = pal.recess.3 + (pal.tile_hover.3 - pal.recess.3) * hov;
        cr.set_source_rgba(pal.recess.0, pal.recess.1, pal.recess.2, alpha);
        let _ = cr.fill();
        if pressed == (i + 9) as i32 {
            rounded_rect_path(cr, rx, ry, tw, EXTRA_H, ROW_RADIUS + 1.0);
            cr.set_source_rgba(pal.accent.0, pal.accent.1, pal.accent.2, 0.16);
            let _ = cr.fill();
        }
    }
}

/// Interactive Writing Tools panel. Add [`WritingPanel::widget`] to a GTK
/// popover and connect [`WritingPanel::connect_action`].
pub struct WritingPanel {
    overlay: Overlay,
    entry: Entry,
    placeholder: Box,
    placeholder_label: Label,
    ask_mode: Rc<Cell<bool>>,
    hover: Rc<Cell<i32>>,
    pressed: Rc<Cell<i32>>,
    anim: Rc<RefCell<[f64; 11]>>,
    ticker: Rc<Cell<bool>>,
    tail_y: Rc<Cell<f64>>,
    on_action: Rc<RefCell<Option<Rc<dyn Fn(Action)>>>>,
}

impl WritingPanel {
    pub fn new() -> Self {
        let overlay = Overlay::new();
        let area = DrawingArea::new();
        area.set_size_request(widget_w() as i32, widget_h() as i32);
        area.add_events(
            gtk::gdk::EventMask::BUTTON_PRESS_MASK
                | gtk::gdk::EventMask::BUTTON_RELEASE_MASK
                | gtk::gdk::EventMask::POINTER_MOTION_MASK
                | gtk::gdk::EventMask::LEAVE_NOTIFY_MASK,
        );
        area.set_can_focus(true);

        let entry = Entry::new();
        entry.set_has_frame(false);
        entry.set_alignment(0.0);
        entry.set_size_request((field_w() - 60.0) as i32, 22);
        crate::style(&entry, "writing-entry");
        entry.set_halign(Align::Start);
        entry.set_valign(Align::Start);
        entry.set_margin_start((PAD + INSET + 9.0 + 14.0 + 7.0) as i32);
        entry.set_margin_top((PAD + FIELD_Y + 4.0) as i32);

        let placeholder = Box::new(Orientation::Horizontal, 7);
        placeholder.add(&orb_widget(14));
        let ph_label = Label::new(Some("Describe your change"));
        crate::style(&ph_label, "writing-placeholder");
        placeholder.add(&ph_label);
        let placeholder_label = ph_label.clone();
        let ask_mode = Rc::new(Cell::new(false));
        placeholder.set_halign(Align::Start);
        placeholder.set_valign(Align::Start);
        placeholder.set_margin_start((PAD + INSET + 9.0) as i32);
        placeholder.set_margin_top((PAD + FIELD_Y + 6.0) as i32);

        let hover = Rc::new(Cell::new(-1));
        let pressed = Rc::new(Cell::new(-1));
        let anim = Rc::new(RefCell::new([0.0_f64; 11]));
        let ticker = Rc::new(Cell::new(false));
        let tail_y = Rc::new(Cell::new(TAIL_Y));
        let on_action: Rc<RefCell<Option<Rc<dyn Fn(Action)>>>> = Rc::new(RefCell::new(None));

        {
            let pressed_draw = pressed.clone();
            let anim_draw = anim.clone();
            let entry_draw = entry.clone();
            let tail_draw = tail_y.clone();
            area.connect_draw(move |area, cr| {
                paint_panel(
                    area,
                    cr,
                    &anim_draw.borrow(),
                    pressed_draw.get(),
                    entry_draw.has_focus(),
                    tail_draw.get(),
                );
                glib::Propagation::Proceed
            });
        }

        // Hover animation + hit tracking.
        {
            let hover_for_motion = hover.clone();
            let anim_for_motion = anim.clone();
            let ticker_for_motion = ticker.clone();
            let area_for_motion = area.downgrade();
            area.connect_motion_notify_event(move |_, ev| {
                let (x, y) = ev.position();
                let idx = hit_test(x, y);
                if hover_for_motion.get() != idx {
                    hover_for_motion.set(idx);
                    if preferences::reduced_motion() {
                        let mut arr = anim_for_motion.borrow_mut();
                        for (i, value) in arr.iter_mut().enumerate() {
                            *value = if i as i32 == idx { 1.0 } else { 0.0 };
                        }
                        if let Some(area) = area_for_motion.upgrade() {
                            area.queue_draw();
                        }
                    } else if !ticker_for_motion.get() {
                        ticker_for_motion.set(true);
                        let hover_t = hover_for_motion.clone();
                        let anim_t = anim_for_motion.clone();
                        let ticker_t = ticker_for_motion.clone();
                        let area_t = area_for_motion.clone();
                        glib::timeout_add_local(Duration::from_millis(16), move || {
                            let Some(area) = area_t.upgrade() else {
                                ticker_t.set(false);
                                return glib::ControlFlow::Break;
                            };
                            let target = hover_t.get();
                            let mut arr = anim_t.borrow_mut();
                            let mut active = false;
                            for (i, value) in arr.iter_mut().enumerate() {
                                let goal = if i as i32 == target { 1.0 } else { 0.0 };
                                if (goal - *value).abs() < 0.01 {
                                    *value = goal;
                                } else {
                                    *value += (goal - *value) * 0.28;
                                    active = true;
                                }
                            }
                            area.queue_draw();
                            if active {
                                glib::ControlFlow::Continue
                            } else {
                                ticker_t.set(false);
                                glib::ControlFlow::Break
                            }
                        });
                    }
                }
                glib::Propagation::Proceed
            });
        }
        {
            let hover_leave = hover.clone();
            let anim_leave = anim.clone();
            let area_leave = area.downgrade();
            area.connect_leave_notify_event(move |_, _| {
                hover_leave.set(-1);
                if let Some(area) = area_leave.upgrade() {
                    if preferences::reduced_motion() {
                        *anim_leave.borrow_mut() = [0.0; 11];
                    }
                    area.queue_draw();
                }
                glib::Propagation::Proceed
            });
        }
        {
            let pressed_press = pressed.clone();
            let entry_press = entry.clone();
            let area_press = area.downgrade();
            area.connect_button_press_event(move |_, ev| {
                if ev.button() != 1 {
                    return glib::Propagation::Proceed;
                }
                let (x, y) = ev.position();
                let idx = hit_test(x, y);
                pressed_press.set(idx);
                if idx < 0 && in_field(x - PAD, y - PAD) {
                    entry_press.grab_focus();
                }
                if let Some(area) = area_press.upgrade() {
                    area.grab_focus();
                    area.queue_draw();
                }
                glib::Propagation::Stop
            });
        }
        {
            let pressed_release = pressed.clone();
            let hover_release = hover.clone();
            let on_action_release = on_action.clone();
            let entry_release = entry.clone();
            let ask_mode_release = ask_mode.clone();
            let label_release = placeholder_label.clone();
            let placeholder_release = placeholder.clone();
            let area_release = area.downgrade();
            area.connect_button_release_event(move |_, ev| {
                if ev.button() != 1 {
                    return glib::Propagation::Proceed;
                }
                let (x, y) = ev.position();
                let up = hit_test(x, y);
                let down = pressed_release.get();
                pressed_release.set(-1);
                if let Some(area) = area_release.upgrade() {
                    area.queue_draw();
                }
                if down >= 0 && down == up {
                    if down == 10 {
                        // "Ask FinnIntelligence": switch the field to a question and focus it.
                        ask_mode_release.set(true);
                        label_release.set_text("Ask about this text…");
                        entry_release.set_text("");
                        entry_release.grab_focus();
                        placeholder_release.set_visible(false);
                    } else if let Some(action) = action_for(down) {
                        ask_mode_release.set(false);
                        label_release.set_text("Describe your change");
                        if let Some(cb) = on_action_release.borrow().as_ref().cloned() {
                            cb(action);
                        }
                    }
                } else if down < 0 && up < 0 && in_field(x - PAD, y - PAD) {
                    entry_release.grab_focus();
                }
                let _ = hover_release.get();
                glib::Propagation::Stop
            });
        }

        // Placeholder visibility + custom change on Enter.
        {
            let placeholder_changed = placeholder.clone();
            entry.connect_changed(move |entry| {
                placeholder_changed.set_visible(entry.text().is_empty() && !entry.has_focus());
            });
        }
        {
            let placeholder_focus = placeholder.clone();
            entry.connect_focus_in_event(move |_, _| {
                placeholder_focus.set_visible(false);
                glib::Propagation::Proceed
            });
        }
        {
            let placeholder_blur = placeholder.clone();
            let entry_blur = entry.clone();
            entry.connect_focus_out_event(move |_, _| {
                placeholder_blur.set_visible(entry_blur.text().is_empty());
                glib::Propagation::Proceed
            });
        }
        {
            let on_action_enter = on_action.clone();
            let ask_mode_enter = ask_mode.clone();
            let label_enter = placeholder_label.clone();
            entry.connect_activate(move |entry| {
                let instruction = entry.text().trim().to_owned();
                if instruction.is_empty() {
                    return;
                }
                let ask = ask_mode_enter.get();
                entry.set_text("");
                ask_mode_enter.set(false);
                label_enter.set_text("Describe your change");
                if let Some(cb) = on_action_enter.borrow().as_ref().cloned() {
                    cb(if ask {
                        Action::Ask(instruction)
                    } else {
                        Action::Describe(instruction)
                    });
                }
            });
        }

        overlay.add(&area);

        // Labels overlay (CSS classes follow the live theme).
        let bw = btn_w();
        for (bx, text) in [(INSET, "Proofread"), (INSET + bw + BTN_GAP, "Rewrite")] {
            let label = Label::new(Some(text));
            crate::style(&label, "writing-big-label");
            label.set_xalign(0.5);
            label.set_halign(Align::Start);
            label.set_valign(Align::Start);
            label.set_size_request(bw as i32, 16);
            label.set_margin_start((PAD + bx) as i32);
            label.set_margin_top((PAD + BTN_Y + 26.0) as i32);
            overlay.add_overlay(&label);
            overlay.set_overlay_pass_through(&label, true);
        }
        let row_label_x = (PAD + INSET + 6.0 + 13.0 + 7.0) as i32;
        let tone_labels = ["Friendly", "Professional", "Concise"];
        for (i, text) in tone_labels.iter().enumerate() {
            let label = Label::new(Some(text));
            crate::style(&label, "writing-label");
            label.set_xalign(0.0);
            label.set_halign(Align::Start);
            label.set_valign(Align::Start);
            label.set_size_request(200, 18);
            label.set_margin_start(row_label_x);
            label.set_margin_top((PAD + TONE_Y + i as f64 * ROW_H + 3.0) as i32);
            overlay.add_overlay(&label);
            overlay.set_overlay_pass_through(&label, true);
        }
        let fmt_labels = ["Summary", "Key Points", "Table", "List"];
        for (i, text) in fmt_labels.iter().enumerate() {
            let label = Label::new(Some(text));
            crate::style(&label, "writing-label");
            label.set_xalign(0.0);
            label.set_halign(Align::Start);
            label.set_valign(Align::Start);
            label.set_size_request(200, 18);
            label.set_margin_start(row_label_x);
            label.set_margin_top((PAD + FMT_Y + i as f64 * ROW_H + 3.0) as i32);
            overlay.add_overlay(&label);
            overlay.set_overlay_pass_through(&label, true);
        }
        let extra = [
            ("Translate", icons::TRANSLATE, "intel-tile-translate"),
            ("Ask FinnIntelligence", icons::ASK, "intel-tile-ask"),
        ];
        let extra_w = [EXTRA_W_SMALL, content_w() - EXTRA_W_SMALL - BTN_GAP];
        let extra_x = [INSET, INSET + EXTRA_W_SMALL + BTN_GAP];
        for (i, (text, svg, cache_id)) in extra.iter().enumerate() {
            let tile = Box::new(Orientation::Horizontal, 0);
            tile.set_size_request(extra_w[i] as i32, EXTRA_H as i32);
            tile.set_halign(Align::Start);
            tile.set_valign(Align::Start);
            tile.set_margin_start((PAD + extra_x[i]) as i32);
            tile.set_margin_top((PAD + EXTRA_Y) as i32);
            let inner = Box::new(Orientation::Horizontal, 5);
            let icon = icon_widget(cache_id, svg, 13);
            inner.add(&icon);
            let label = Label::new(Some(text));
            crate::style(&label, "writing-extra-label");
            inner.add(&label);
            tile.set_center_widget(Some(&inner));
            overlay.add_overlay(&tile);
            overlay.set_overlay_pass_through(&tile, true);
            preferences::repaint_on_change(&icon);
        }

        overlay.add_overlay(&placeholder);
        overlay.set_overlay_pass_through(&placeholder, true);
        overlay.add_overlay(&entry);
        overlay.set_overlay_pass_through(&entry, false);

        preferences::repaint_on_change(&area);
        preferences::repaint_on_change(&placeholder);

        Self {
            overlay,
            entry,
            placeholder,
            placeholder_label,
            ask_mode,
            hover,
            pressed,
            anim,
            ticker,
            tail_y,
            on_action,
        }
    }

    /// The overlay widget to place inside the popover.
    pub fn widget(&self) -> &Overlay {
        &self.overlay
    }

    /// Register the callback fired when an action is chosen.
    pub fn connect_action<F: Fn(Action) + 'static>(&self, cb: F) {
        *self.on_action.borrow_mut() = Some(Rc::new(cb));
    }

    /// Clears the describe field and hover state before showing again.
    pub fn reset(&self) {
        self.entry.set_text("");
        self.placeholder.set_visible(true);
        self.ask_mode.set(false);
        self.placeholder_label.set_text("Describe your change");
        self.hover.set(-1);
        self.pressed.set(-1);
        if preferences::reduced_motion() {
            *self.anim.borrow_mut() = [0.0; 11];
        }
        self.overlay.queue_draw();
    }

    /// Focuses the "Describe your change" input (used by keyboard shortcuts).
    pub fn focus_entry(&self) {
        self.entry.grab_focus();
    }

    /// Moves the right-side tail so it points at the anchor point.
    pub fn set_tail_y(&self, local_y: f64) {
        let clamped = local_y.clamp(TAIL_MARGIN, f64::from(PANEL_HEIGHT) - TAIL_MARGIN);
        if (self.tail_y.get() - clamped).abs() > 0.5 {
            self.tail_y.set(clamped);
            self.overlay.queue_draw();
        }
    }

    #[allow(dead_code)]
    fn _ticker(&self) -> &Rc<Cell<bool>> {
        &self.ticker
    }
}

impl Default for WritingPanel {
    fn default() -> Self {
        Self::new()
    }
}
