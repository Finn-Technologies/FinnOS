//! Tactile rounded-12px calculator keys with 60fps spring press animation.

use finn_ui::{
    glass::rounded_rect_path,
    gtk::{atk, gdk, glib, prelude::*, DrawingArea},
    preferences,
    spring::{Spring, SpringController},
};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    Digit,
    Function,
    Operator,
    Equals,
    Utility,
}

/// Custom Cairo-drawn rounded-12px button matching the FinnOS Calculator icon aesthetic.
pub fn make_key(
    label: &'static str,
    kind: KeyKind,
    tooltip: Option<&str>,
    on_click: impl Fn() + 'static,
) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.set_size_request(54, 48);
    area.set_can_focus(false);
    if let Some(tip) = tooltip {
        area.set_tooltip_text(Some(tip));
    }
    if let Some(acc) = area.accessible() {
        acc.set_role(atk::Role::PushButton);
        acc.set_name(label);
    }
    area.add_events(
        gdk::EventMask::ENTER_NOTIFY_MASK
            | gdk::EventMask::LEAVE_NOTIFY_MASK
            | gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK,
    );

    let press = Rc::new(Cell::new(0.0_f64));
    let hover = Rc::new(Cell::new(0.0_f64));
    let is_hovered = Rc::new(Cell::new(false));
    let text = label.to_owned();

    let press_draw = press.clone();
    let hover_draw = hover.clone();
    area.connect_draw(move |w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        if width <= 2.0 || height <= 2.0 {
            return glib::Propagation::Proceed;
        }
        let dark = preferences::is_dark();
        let p = press_draw.get().clamp(0.0, 1.3);
        let h = hover_draw.get().clamp(0.0, 1.0);
        let scale = 1.0 - 0.055 * p;

        let (mut bg, fg, border) = match kind {
            KeyKind::Equals => (
                (1.0, 0x7A as f64 / 255.0, 0.0, 1.0), // #FF7A00
                (1.0, 1.0, 1.0, 1.0),
                (1.0, 1.0, 1.0, 0.16),
            ),
            KeyKind::Operator => {
                if dark {
                    (
                        (1.0, 0x7A as f64 / 255.0, 0.0, 0.24),
                        (1.0, 0x9E as f64 / 255.0, 0x42 as f64 / 255.0, 1.0),
                        (1.0, 0x7A as f64 / 255.0, 0.0, 0.34),
                    )
                } else {
                    (
                        (1.0, 0x7A as f64 / 255.0, 0.0, 0.14),
                        (0xD9 as f64 / 255.0, 0x5E as f64 / 255.0, 0.0, 1.0),
                        (1.0, 0x7A as f64 / 255.0, 0.0, 0.24),
                    )
                }
            }
            KeyKind::Function => {
                if dark {
                    (
                        (1.0, 1.0, 1.0, 0.09),
                        (0.84, 0.88, 0.94, 1.0),
                        (1.0, 1.0, 1.0, 0.10),
                    )
                } else {
                    (
                        (0.92, 0.94, 0.97, 0.86),
                        (0.18, 0.22, 0.29, 1.0),
                        (0.0, 0.0, 0.0, 0.06),
                    )
                }
            }
            KeyKind::Utility => {
                if dark {
                    (
                        (1.0, 1.0, 1.0, 0.13),
                        (0.96, 0.97, 0.99, 1.0),
                        (1.0, 1.0, 1.0, 0.12),
                    )
                } else {
                    (
                        (0.90, 0.92, 0.95, 0.90),
                        (0.09, 0.11, 0.15, 1.0),
                        (0.0, 0.0, 0.0, 0.07),
                    )
                }
            }
            KeyKind::Digit => {
                if dark {
                    (
                        (0x21 as f64 / 255.0, 0x27 as f64 / 255.0, 0x35 as f64 / 255.0, 0.92),
                        (0.97, 0.98, 0.99, 1.0),
                        (1.0, 1.0, 1.0, 0.09),
                    )
                } else {
                    (
                        (1.0, 1.0, 1.0, 0.94),
                        (0.06, 0.08, 0.11, 1.0),
                        (0.0, 0.0, 0.0, 0.06),
                    )
                }
            }
        };

        if h > 0.01 {
            if kind == KeyKind::Equals {
                bg.1 = (bg.1 + 0.05 * h).min(1.0);
                bg.2 = (bg.2 + 0.04 * h).min(1.0);
            } else if dark {
                bg.3 = (bg.3 + 0.08 * h).min(1.0);
            } else if kind == KeyKind::Digit {
                bg.0 = (bg.0 - 0.03 * h).max(0.0);
                bg.1 = (bg.1 - 0.03 * h).max(0.0);
                bg.2 = (bg.2 - 0.025 * h).max(0.0);
            } else {
                bg.3 = (bg.3 + 0.08 * h).min(1.0);
            }
        }

        cr.save().ok();
        cr.translate(width * 0.5, height * 0.5);
        cr.scale(scale, scale);
        cr.translate(-width * 0.5, -height * 0.5);

        rounded_rect_path(cr, 0.5, 0.5, width - 1.0, height - 1.0, 12.0);
        cr.set_source_rgba(bg.0, bg.1, bg.2, bg.3);
        let _ = cr.fill_preserve();
        cr.set_line_width(0.8);
        cr.set_source_rgba(border.0, border.1, border.2, border.3);
        let _ = cr.stroke();

        // Crisp centered label using Fixel Display
        let font_size = match kind {
            KeyKind::Function => 13.5,
            KeyKind::Operator | KeyKind::Equals => 21.0,
            KeyKind::Utility => 15.0,
            KeyKind::Digit => 18.0,
        };
        cr.select_font_face(
            "Fixel Display",
            finn_ui::gtk::cairo::FontSlant::Normal,
            if matches!(kind, KeyKind::Equals | KeyKind::Operator) {
                finn_ui::gtk::cairo::FontWeight::Bold
            } else {
                finn_ui::gtk::cairo::FontWeight::Normal
            },
        );
        cr.set_font_size(font_size);
        let ext = cr.text_extents(&text).unwrap_or_else(|_| unsafe { std::mem::zeroed() });
        let tx = (width - ext.width()) * 0.5 - ext.x_bearing();
        let ty = (height - ext.height()) * 0.5 - ext.y_bearing();
        cr.set_source_rgba(fg.0, fg.1, fg.2, fg.3);
        cr.move_to(tx, ty);
        let _ = cr.show_text(&text);

        cr.restore().ok();
        glib::Propagation::Proceed
    });

    let p_anim = press.clone();
    let weak_a = area.downgrade();
    let press_spring = SpringController::new(&area, Spring::press(0.0), move |v| {
        p_anim.set(v);
        if let Some(a) = weak_a.upgrade() {
            a.queue_draw();
        }
    });

    let h_anim = hover.clone();
    let weak_b = area.downgrade();
    let hover_spring = SpringController::new(&area, Spring::hover(0.0), move |v| {
        h_anim.set(v);
        if let Some(a) = weak_b.upgrade() {
            a.queue_draw();
        }
    });

    let hs = hover_spring.clone();
    let ih = is_hovered.clone();
    area.connect_enter_notify_event(move |_, _| {
        ih.set(true);
        hs.set_target(1.0);
        glib::Propagation::Proceed
    });

    let hs = hover_spring.clone();
    let ps = press_spring.clone();
    let ih = is_hovered.clone();
    area.connect_leave_notify_event(move |_, _| {
        ih.set(false);
        hs.set_target(0.0);
        ps.set_target(0.0);
        glib::Propagation::Proceed
    });

    let ps = press_spring.clone();
    area.connect_button_press_event(move |_, ev| {
        if ev.button() == 1 {
            ps.set_target(1.0);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });

    let ps = press_spring.clone();
    area.connect_button_release_event(move |w, ev| {
        ps.set_target(0.0);
        if ev.button() == 1 {
            let (x, y) = ev.position();
            if x >= 0.0
                && y >= 0.0
                && x <= f64::from(w.allocated_width())
                && y <= f64::from(w.allocated_height())
            {
                on_click();
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });

    preferences::repaint_on_change(&area);
    area
}
