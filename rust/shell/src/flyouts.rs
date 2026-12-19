//! Custom Cairo frosted glass Calendar and Window Switcher flyouts.
//! Both anchor cleanly above the dock, animate via `SpringController`, and export blur rects.

use crate::{assets, state};
use finn_ui::{
    glass::rounded_rect_path,
    preferences,
    spring::{Spring, SpringController},
};
use gtk::{gdk, glib, prelude::*, Align, Box, DrawingArea, EventBox, Label, Orientation, Widget};
use std::{cell::Cell, rc::Rc};

#[derive(Clone)]
pub struct FlyoutCard {
    pub card: EventBox,
    open: Rc<Cell<bool>>,
    spring: SpringController,
    on_open: Rc<dyn Fn()>,
}

impl FlyoutCard {
    pub fn set_open(&self, show: bool) {
        self.open.set(show);
        if show {
            if let Some(ch) = self.card.child() {
                ch.show_all();
            }
            self.card.show();
            (self.on_open)();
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

fn wrap_frosted_flyout(width: i32, height: i32, margin_start: i32) -> (EventBox, Box, Rc<Cell<bool>>, Rc<Cell<f64>>, SpringController) {
    let card = EventBox::new();
    card.set_no_show_all(true);
    card.set_visible(false);
    card.set_visible_window(false);
    card.set_size_request(width, height);
    card.set_halign(Align::Center);
    card.set_valign(Align::End);
    card.set_margin_bottom(74);
    if margin_start >= 0 {
        card.set_margin_start(margin_start);
    } else {
        card.set_margin_end(-margin_start);
    }
    card.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
    card.connect_button_press_event(|_, _| glib::Propagation::Stop);

    let open = Rc::new(Cell::new(false));
    let progress = Rc::new(Cell::new(0.0_f64));
    let inner = Box::new(Orientation::Vertical, 0);
    inner.set_size_request(width, height);
    inner.set_app_paintable(true);
    let p_draw = progress.clone();
    inner.connect_draw(move |w, cr| {
        let cw = f64::from(w.allocated_width());
        let ch = f64::from(w.allocated_height());
        assets::paint_glass_surface(cr, 0.0, 0.0, cw, ch, 12.0, assets::is_dark(), false, p_draw.get());
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&inner);

    // Keep padding on a child container so the glass surface spans the full flyout card.
    let content = Box::new(Orientation::Vertical, 10);
    content.set_margin_start(14);
    content.set_margin_end(14);
    content.set_margin_top(14);
    content.set_margin_bottom(14);
    inner.pack_start(&content, true, true, 0);
    card.add(&inner);

    let p_anim = progress.clone();
    let weak_card = card.downgrade();
    let weak_inner = inner.downgrade();
    let open_anim = open.clone();
    let spring = SpringController::new(&card, Spring::surface_open(0.0), move |v| {
        let c = v.clamp(0.0, 1.0);
        p_anim.set(c);
        if let Some(i) = weak_inner.upgrade() {
            i.set_opacity(c);
            i.queue_draw();
        }
        if let Some(w) = weak_card.upgrade() {
            let offset = (1.0 - c) * 14.0;
            w.set_margin_bottom((74.0 - offset).round() as i32);
            if !open_anim.get() && c <= 0.01 {
                w.set_visible(false);
            }
        }
    });

    (card, content, open, progress, spring)
}

/// Custom frosted glass Calendar card anchored above the Time dock pill.
pub fn build_calendar() -> FlyoutCard {
    let (card, inner, open, _progress, spring) = wrap_frosted_flyout(280, 260, 420);

    let heading = Label::new(None);
    heading.set_xalign(0.0);
    heading.style_context().add_class("shell-flyout-title");
    let sub = Label::new(None);
    sub.set_xalign(0.0);
    sub.style_context().add_class("shell-cc-sub");

    let apply_theme = {
        let h = heading.clone();
        let s = sub.clone();
        move |dark: bool| {
            let (hc, sc) = if dark {
                ("shell-dark", "shell-dark-mute")
            } else {
                ("shell-light", "shell-light-mute")
            };
            h.style_context().add_class(hc);
            h.style_context()
                .remove_class(if dark { "shell-light" } else { "shell-dark" });
            s.style_context().add_class(sc);
            s.style_context().remove_class(if dark {
                "shell-light-mute"
            } else {
                "shell-dark-mute"
            });
        }
    };
    apply_theme(assets::is_dark());
    preferences::subscribe_widget(&inner, move |_, p| apply_theme(p.dark));

    let cal = gtk::Calendar::new();
    cal.style_context().add_class("shell-calendar");
    inner.pack_start(&heading, false, false, 0);
    inner.pack_start(&sub, false, false, 0);
    inner.pack_start(&cal, true, true, 0);

    let on_open: Rc<dyn Fn()> = Rc::new(move || {
        if let Ok(now) = glib::DateTime::now_local() {
            if let Ok(d) = now.format("%A, %-d %B %Y") {
                heading.set_text(&d);
            }
            if let Ok(t) = now.format("%H:%M:%S %Z") {
                sub.set_text(&t);
            }
            cal.select_month((now.month() - 1) as u32, now.year() as u32);
            cal.select_day(now.day_of_month() as u32);
        }
    });

    FlyoutCard {
        card,
        open,
        spring,
        on_open,
    }
}

/// Custom frosted glass Window Switcher anchored above the Home Buttons pill.
pub fn build_window_switcher(
    on_close: impl Fn() + 'static,
    on_status: impl Fn(String) + 'static,
) -> FlyoutCard {
    let (card, inner, open, _progress, spring) = wrap_frosted_flyout(320, 260, -40);

    let title = Label::new(Some("Open windows"));
    title.set_xalign(0.0);
    title.style_context().add_class("shell-flyout-title");
    inner.pack_start(&title, false, false, 0);

    let list_box = Box::new(Orientation::Vertical, 6);
    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.style_context().add_class("shell-scroll");
    scroll.add(&list_box);
    inner.pack_start(&scroll, true, true, 0);

    let sync_title = {
        let t = title.clone();
        move |dark: bool| {
            t.style_context()
                .add_class(if dark { "shell-dark" } else { "shell-light" });
            t.style_context()
                .remove_class(if dark { "shell-light" } else { "shell-dark" });
        }
    };
    sync_title(assets::is_dark());
    preferences::subscribe_widget(&title, move |_, p| sync_title(p.dark));

    let close_cb = Rc::new(on_close);
    let status_cb = Rc::new(on_status);
    let on_open: Rc<dyn Fn()> = Rc::new(move || {
        for c in list_box.children() {
            list_box.remove(&c);
        }
        let dark = assets::is_dark();
        match state::read_windows() {
            Err(e) => {
                let err = Label::new(Some(&format!("Window list unavailable: {e}")));
                err.set_line_wrap(true);
                err.set_xalign(0.0);
                err.style_context().add_class(if dark {
                    "shell-dark-mute"
                } else {
                    "shell-light-mute"
                });
                list_box.add(&err);
            }
            Ok(wins) if wins.is_empty() => {
                let empty = Label::new(Some("No open windows"));
                empty.set_xalign(0.0);
                empty.style_context().add_class(if dark {
                    "shell-dark-mute"
                } else {
                    "shell-light-mute"
                });
                list_box.add(&empty);
            }
            Ok(wins) => {
                for w in wins {
                    let row_eb = EventBox::new();
                    row_eb.set_visible_window(false);
                    row_eb.add_events(
                        gdk::EventMask::ENTER_NOTIFY_MASK
                            | gdk::EventMask::LEAVE_NOTIFY_MASK
                            | gdk::EventMask::BUTTON_PRESS_MASK
                            | gdk::EventMask::BUTTON_RELEASE_MASK,
                    );
                    let row = Box::new(Orientation::Horizontal, 10);
                    row.set_height_request(38);
                    row.set_app_paintable(true);
                    let hovered = Rc::new(Cell::new(false));
                    let focused = w.focused;
                    let hv_d = hovered.clone();
                    row.connect_draw(move |widget, cr| {
                        let cw = f64::from(widget.allocated_width());
                        let ch = f64::from(widget.allocated_height());
                        if hv_d.get() || focused {
                            rounded_rect_path(cr, 0.0, 0.0, cw, ch, 8.0);
                            if assets::is_dark() {
                                cr.set_source_rgba(1.0, 1.0, 1.0, if hv_d.get() { 0.16 } else { 0.09 });
                            } else {
                                cr.set_source_rgba(0.0, 0.0, 0.0, if hv_d.get() { 0.08 } else { 0.04 });
                            }
                            let _ = cr.fill();
                        }
                        glib::Propagation::Proceed
                    });

                    let icon_file = format!("{}.svg", w.app_id.trim_start_matches("finn-").trim_end_matches("-rs"));
                    let pb = assets::app_icon_pixbuf(&icon_file, 24)
                        .or_else(|| assets::app_icon_pixbuf("settings-app.svg", 24));
                    let ico = DrawingArea::new();
                    ico.set_size_request(24, 24);
                    ico.set_margin_start(8);
                    ico.set_valign(Align::Center);
                    ico.connect_draw(move |_, cr| {
                        if let Some(ref p) = pb {
                            let iw = f64::from(p.width()).max(1.0);
                            let ih = f64::from(p.height()).max(1.0);
                            let fit = (24.0 / iw.max(ih)).min(1.0);
                            cr.save().ok();
                            cr.translate(12.0 - iw * fit * 0.5, 12.0 - ih * fit * 0.5);
                            cr.scale(fit, fit);
                            cr.set_source_pixbuf(p, 0.0, 0.0);
                            let _ = cr.paint();
                            cr.restore().ok();
                        }
                        glib::Propagation::Proceed
                    });
                    let lbl_text = if w.minimized {
                        format!("{} · Minimized", w.title)
                    } else {
                        w.title.clone()
                    };
                    let lbl = Label::new(Some(&lbl_text));
                    lbl.set_xalign(0.0);
                    lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    lbl.set_margin_end(8);
                    lbl.style_context().add_class("shell-search-chip");
                    lbl.style_context()
                        .add_class(if dark { "shell-dark" } else { "shell-light" });
                    row.pack_start(&ico, false, false, 0);
                    row.pack_start(&lbl, true, true, 0);
                    row_eb.add(&row);

                    let hv_e = hovered.clone();
                    let r_e = row.downgrade();
                    row_eb.connect_enter_notify_event(move |_, _| {
                        hv_e.set(true);
                        if let Some(r) = r_e.upgrade() {
                            r.queue_draw();
                        }
                        glib::Propagation::Proceed
                    });
                    let hv_l = hovered;
                    let r_l = row.downgrade();
                    row_eb.connect_leave_notify_event(move |_, _| {
                        hv_l.set(false);
                        if let Some(r) = r_l.upgrade() {
                            r.queue_draw();
                        }
                        glib::Propagation::Proceed
                    });
                    row_eb.connect_button_press_event(|_, _| glib::Propagation::Stop);
                    let id = w.id;
                    let cl = close_cb.clone();
                    let st = status_cb.clone();
                    row_eb.connect_button_release_event(move |_, ev| {
                        if ev.button() == 1 {
                            match state::send_window_cmd(&format!("focus {id}")) {
                                Ok(()) => cl(),
                                Err(e) => st(format!("Cannot focus window: {e}")),
                            }
                        }
                        glib::Propagation::Stop
                    });
                    list_box.pack_start(&row_eb, false, false, 0);
                }
            }
        }
        list_box.show_all();
    });

    FlyoutCard {
        card,
        open,
        spring,
        on_open,
    }
}
