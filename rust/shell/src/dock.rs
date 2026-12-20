//! 1:1 Figma 4-pill frosted glass dock (`125:97` dark / `2:285` light).
//!
//! Layout from Figma:
//! - Apps pill: `254x44` (6 pinned app icons `32x32`, `gap: 10px`) + live running indicator dots
//! - Home Buttons pill: `130x44` (`Search`, `Home`, `Windows`)
//! - Hardware Options pill: `130x44` (`Volume`, `Wi-Fi`, `Battery`)
//! - Time pill: `154x44` (`%a %-d %b  %H:%M`)
//! - Inter-pill gap: `15px`, `radius: 12px`, `bottom: 15px`

use crate::{
    assets,
    hardware::Snapshot as HwSnapshot,
    state::{self, WindowEntry},
};
use finn_ui::{
    glass::rounded_rect_path,
    preferences,
    spring::{Spring, SpringController},
};
use gtk::{gdk, glib, prelude::*, Align, Box, DrawingArea, EventBox, Orientation, Widget};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub const DOCK_APPS: [(&str, &str, &str); 6] = [
    ("terminal", "Terminal", "terminal.svg"),
    ("files", "Files", "files.svg"),
    ("settings", "Settings", "settings-app.svg"),
    ("store", "Store", "store.svg"),
    ("notes", "Notes", "notes.svg"),
    ("calculator", "Calculator", "calculator.svg"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveSurface {
    None,
    Apps,
    Search,
    ControlCenter,
    Calendar,
    Windows,
    Share,
}

#[derive(Clone)]
pub struct DockWidgets {
    pub root: Box,
    pub apps_pill: Widget,
    pub home_pill: Widget,
    pub hw_pill: Widget,
    pub time_pill: Widget,
    active: Rc<Cell<ActiveSurface>>,
    running_ids: Rc<RefCell<Vec<String>>>,
    hw_state: Rc<RefCell<HwSnapshot>>,
    status_cb: Rc<dyn Fn(String)>,
}

impl DockWidgets {
    pub fn set_active(&self, surface: ActiveSurface) {
        self.active.set(surface);
        self.apps_pill.queue_draw();
        self.home_pill.queue_draw();
        self.hw_pill.queue_draw();
        self.time_pill.queue_draw();
    }

    pub fn set_windows(&self, windows: &[WindowEntry]) {
        let mut next: Vec<String> = windows.iter().map(|w| w.app_id.clone()).collect();
        next.sort();
        next.dedup();
        if *self.running_ids.borrow() != next {
            *self.running_ids.borrow_mut() = next;
            self.apps_pill.queue_draw();
        }
    }

    pub fn set_hardware(&self, hw: HwSnapshot) {
        *self.hw_state.borrow_mut() = hw;
        self.hw_pill.queue_draw();
    }

    pub fn pill_widgets(&self) -> [&Widget; 4] {
        [&self.apps_pill, &self.home_pill, &self.hw_pill, &self.time_pill]
    }

    #[allow(dead_code)]
    pub fn emit_status(&self, msg: String) {
        (self.status_cb)(msg);
    }
}

fn wrap_pill_bg(
    width: i32,
    height: i32,
    active: Rc<Cell<ActiveSurface>>,
    highlight_when: Option<ActiveSurface>,
) -> (EventBox, Box) {
    let outer = EventBox::new();
    outer.set_visible_window(false);
    outer.set_size_request(width, height);
    outer.set_valign(Align::End);

    let inner = Box::new(Orientation::Horizontal, 0);
    inner.set_size_request(width, height);
    inner.set_app_paintable(true);
    let act_draw = active.clone();
    inner.connect_draw(move |w, cr| {
        let width_f = f64::from(w.allocated_width());
        let height_f = f64::from(w.allocated_height());
        let surface = act_draw.get();
        let force_dark = surface == ActiveSurface::Apps;
        let dark = assets::is_dark() || force_dark;
        assets::paint_glass_surface(cr, 0.0, 0.0, width_f, height_f, 12.0, dark, force_dark, 1.0);

        if highlight_when == Some(surface) {
            // Figma 11:204 selected inner pill (124x38, radius 9, inset 3px).
            rounded_rect_path(cr, 3.0, 3.0, (width_f - 6.0).max(0.0), (height_f - 6.0).max(0.0), 9.0);
            if dark {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
            } else {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.72);
            }
            let _ = cr.fill();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&inner);
    outer.add(&inner);
    (outer, inner)
}

pub fn build(
    on_toggle: impl Fn(ActiveSurface) + 'static,
    on_status: impl Fn(String) + 'static,
) -> DockWidgets {
    let root = Box::new(Orientation::Horizontal, 15);
    root.set_halign(Align::Center);
    root.set_valign(Align::End);
    root.set_margin_bottom(15);

    let active = Rc::new(Cell::new(ActiveSurface::None));
    let running_ids = Rc::new(RefCell::new(Vec::<String>::new()));
    let hw_state = Rc::new(RefCell::new(HwSnapshot::default()));
    let toggle_cb = Rc::new(on_toggle);
    let status_cb = Rc::new(on_status);

    // 1. Apps pill (254x44)
    let (apps_outer, apps_inner) = wrap_pill_bg(254, 44, active.clone(), None);
    apps_inner.set_halign(Align::Center);
    apps_inner.set_homogeneous(true);
    apps_inner.set_margin_start(0);
    apps_inner.set_margin_end(0);
    let apps_box = Box::new(Orientation::Horizontal, 0);
    apps_box.set_homogeneous(true);
    apps_box.set_margin_start(6);
    apps_box.set_margin_end(6);

    for (app_id, name, icon_file) in DOCK_APPS {
        let icon_pb = assets::app_icon_pixbuf(icon_file, 32);
        let tile = DrawingArea::new();
        tile.set_size_request(38, 44);
        tile.set_tooltip_text(Some(name));
        tile.add_events(
            gdk::EventMask::ENTER_NOTIFY_MASK
                | gdk::EventMask::LEAVE_NOTIFY_MASK
                | gdk::EventMask::BUTTON_PRESS_MASK
                | gdk::EventMask::BUTTON_RELEASE_MASK,
        );

        let scale_val = Rc::new(Cell::new(1.0_f64));
        let hovered = Rc::new(Cell::new(false));
        let sv_draw = scale_val.clone();
        let run_draw = running_ids.clone();
        let act_draw = active.clone();
        tile.connect_draw(move |w, cr| {
            let cw = f64::from(w.allocated_width());
            let ch = f64::from(w.allocated_height());
            let s = sv_draw.get();
            if let Some(ref pb) = icon_pb {
                let iw = f64::from(pb.width()).max(1.0);
                let ih = f64::from(pb.height()).max(1.0);
                let fit = (32.0 / iw.max(ih)).min(1.0);
                cr.save().ok();
                cr.translate(cw * 0.5, ch * 0.5 - 1.0);
                cr.scale(s * fit, s * fit);
                cr.translate(-iw * 0.5, -ih * 0.5);
                cr.set_source_pixbuf(pb, 0.0, 0.0);
                let _ = cr.paint();
                cr.restore().ok();
            }

            // Live running indicator dot parsed from windows.tsv.
            let is_running = run_draw
                .borrow()
                .iter()
                .any(|rid| state::app_matches_dock(rid, app_id));
            if is_running {
                let dark = assets::is_dark() || act_draw.get() == ActiveSurface::Apps;
                cr.arc(cw * 0.5, ch - 3.0, 2.0, 0.0, std::f64::consts::TAU);
                if dark {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.92);
                } else {
                    cr.set_source_rgba(0.0, 0.0, 0.0, 0.72);
                }
                let _ = cr.fill();
            }
            glib::Propagation::Proceed
        });

        let sv_anim = scale_val.clone();
        let weak_t = tile.downgrade();
        let spring = SpringController::new(&tile, Spring::hover(1.0), move |v| {
            sv_anim.set(v);
            if let Some(t) = weak_t.upgrade() {
                t.queue_draw();
            }
        });

        let sp_e = spring.clone();
        let hv_e = hovered.clone();
        tile.connect_enter_notify_event(move |_, _| {
            hv_e.set(true);
            sp_e.set_target(1.12);
            glib::Propagation::Proceed
        });
        let sp_l = spring.clone();
        let hv_l = hovered.clone();
        tile.connect_leave_notify_event(move |_, _| {
            hv_l.set(false);
            sp_l.set_target(1.0);
            glib::Propagation::Proceed
        });
        let sp_p = spring.clone();
        tile.connect_button_press_event(move |_, ev| {
            if ev.button() == 1 {
                sp_p.set_target(0.92);
            }
            glib::Propagation::Stop
        });
        let sp_r = spring;
        let hv_r = hovered;
        let st_cb = status_cb.clone();
        let tg_cb = toggle_cb.clone();
        tile.connect_button_release_event(move |w, ev| {
            sp_r.set_target(if hv_r.get() { 1.12 } else { 1.0 });
            let (x, y) = ev.position();
            let inside = x >= 0.0
                && y >= 0.0
                && x <= f64::from(w.allocated_width())
                && y <= f64::from(w.allocated_height());
            if ev.button() == 1 && inside {
                tg_cb(ActiveSurface::None);
                let msg_cb = st_cb.clone();
                glib::MainContext::default().spawn_local(async move {
                    let res = gtk::gio::spawn_blocking(move || finn_session_client::launch(app_id, None))
                        .await;
                    match res {
                        Ok(Ok(())) => msg_cb(String::new()),
                        Ok(Err(e)) => msg_cb(format!("{name}: {e}")),
                        Err(_) => msg_cb("Session broker did not respond".into()),
                    }
                });
            }
            glib::Propagation::Stop
        });

        preferences::repaint_on_change(&tile);
        apps_box.pack_start(&tile, true, true, 0);
    }
    apps_inner.pack_start(&apps_box, true, true, 0);
    root.pack_start(&apps_outer, false, false, 0);

    // 2. Home Buttons pill (130x44): Search, Home, Windows (matching desktop-new.png & search.png)
    let (home_outer, home_inner) = wrap_pill_bg(130, 44, active.clone(), None);
    home_inner.set_homogeneous(true);
    for (target, tooltip, svg_id, svg_bytes) in [
        (ActiveSurface::Search, "Search", "dock-search", assets::SVG_SEARCH),
        (ActiveSurface::Apps, "Applications", "dock-home", assets::SVG_HOME),
        (ActiveSurface::Windows, "Open windows", "dock-windows", assets::SVG_WINDOWS),
    ] {
        let btn = DrawingArea::new();
        btn.set_size_request(42, 44);
        btn.set_tooltip_text(Some(tooltip));
        btn.add_events(
            gdk::EventMask::ENTER_NOTIFY_MASK
                | gdk::EventMask::LEAVE_NOTIFY_MASK
                | gdk::EventMask::BUTTON_PRESS_MASK
                | gdk::EventMask::BUTTON_RELEASE_MASK,
        );
        let hover = Rc::new(Cell::new(0.0_f64));
        let hovered = Rc::new(Cell::new(false));
        let h_draw = hover.clone();
        let act_draw = active.clone();
        btn.connect_draw(move |w, cr| {
            let cw = f64::from(w.allocated_width());
            let ch = f64::from(w.allocated_height());
            let is_active = act_draw.get() == target;
            let force_dark = act_draw.get() == ActiveSurface::Apps;
            let dark = assets::is_dark() || force_dark;
            let h = h_draw.get().clamp(0.0, 1.0);

            if is_active {
                rounded_rect_path(cr, 1.0, 0.0, (cw - 2.0).max(0.0), ch, 11.0);
                if dark {
                    cr.set_source_rgba(0.0, 0.0, 0.0, 0.30);
                } else {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.96);
                }
                let _ = cr.fill();
            } else if h > 0.01 {
                rounded_rect_path(cr, 3.0, 4.0, (cw - 6.0).max(0.0), (ch - 8.0).max(0.0), 8.0);
                if dark {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.14 * h);
                } else {
                    cr.set_source_rgba(0.0, 0.0, 0.0, 0.07 * h);
                }
                let _ = cr.fill();
            }

            let tint = assets::icon_tint(dark, is_active);
            let icon_px = 22u32;
            let s = 1.0 + 0.06 * h;
            cr.save().ok();
            cr.translate(cw * 0.5, ch * 0.5);
            cr.scale(s, s);
            assets::paint_svg_tinted(
                cr,
                w.upcast_ref(),
                svg_id,
                svg_bytes,
                -f64::from(icon_px) * 0.5,
                -f64::from(icon_px) * 0.5,
                icon_px,
                tint,
            );
            cr.restore().ok();
            glib::Propagation::Proceed
        });

        let h_anim = hover.clone();
        let weak_b = btn.downgrade();
        let spring = SpringController::new(&btn, Spring::hover(0.0), move |v| {
            h_anim.set(v);
            if let Some(b) = weak_b.upgrade() {
                b.queue_draw();
            }
        });
        let sp_e = spring.clone();
        let hv_e = hovered.clone();
        btn.connect_enter_notify_event(move |_, _| {
            hv_e.set(true);
            sp_e.set_target(1.0);
            glib::Propagation::Proceed
        });
        let sp_l = spring.clone();
        let hv_l = hovered.clone();
        btn.connect_leave_notify_event(move |_, _| {
            hv_l.set(false);
            sp_l.set_target(0.0);
            glib::Propagation::Proceed
        });
        let tg = toggle_cb.clone();
        btn.connect_button_release_event(move |w, ev| {
            let (x, y) = ev.position();
            if ev.button() == 1
                && x >= 0.0
                && y >= 0.0
                && x <= f64::from(w.allocated_width())
                && y <= f64::from(w.allocated_height())
            {
                tg(target);
            }
            glib::Propagation::Stop
        });
        btn.connect_button_press_event(|_, _| glib::Propagation::Stop);
        preferences::repaint_on_change(&btn);
        home_inner.pack_start(&btn, true, true, 0);
    }
    root.pack_start(&home_outer, false, false, 0);

    // 3. Hardware Options pill (130x44): Volume, Wi-Fi, Battery
    let (hw_outer, hw_inner) = wrap_pill_bg(130, 44, active.clone(), Some(ActiveSurface::ControlCenter));
    let hw_area = DrawingArea::new();
    hw_area.set_size_request(130, 44);
    hw_area.set_tooltip_text(Some("Control Center"));
    hw_area.add_events(
        gdk::EventMask::ENTER_NOTIFY_MASK
            | gdk::EventMask::LEAVE_NOTIFY_MASK
            | gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK,
    );
    let hw_hover = Rc::new(Cell::new(0.0_f64));
    let hh_draw = hw_hover.clone();
    let hs_draw = hw_state.clone();
    let ha_draw = active.clone();
    hw_area.connect_draw(move |w, cr| {
        let cw = f64::from(w.allocated_width());
        let ch = f64::from(w.allocated_height());
        let dark = assets::is_dark() || ha_draw.get() == ActiveSurface::Apps;
        let h = hh_draw.get().clamp(0.0, 1.0);
        if h > 0.01 && ha_draw.get() != ActiveSurface::ControlCenter {
            rounded_rect_path(cr, 3.0, 3.0, (cw - 6.0).max(0.0), (ch - 6.0).max(0.0), 9.0);
            if dark {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.12 * h);
            } else {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.06 * h);
            }
            let _ = cr.fill();
        }
        let hw = hs_draw.borrow();
        let vol_muted = hw.volume.as_ref().is_some_and(|v| v.muted || v.level < 0.01);
        let vol_avail = hw.volume.is_some();
        let wifi_on = hw.wifi.as_ref().is_some_and(|w| w.enabled);
        let wifi_avail = hw.wifi.is_some();
        let bat = hw.battery.as_ref();

        let slot_xs = [cw * 0.21, cw * 0.50, cw * 0.79];
        let y = (ch - 20.0) * 0.5;
        let tint_for = |avail: bool, on: bool| {
            let mut t = assets::icon_tint(dark, on);
            if !avail {
                t.3 = 105;
            }
            t
        };

        let (vid, vsvg) = if vol_muted {
            ("dock-vol-mute", assets::SVG_VOLUME_MUTE)
        } else {
            ("dock-vol", assets::SVG_VOLUME)
        };
        assets::paint_svg_tinted(cr, w.upcast_ref(), vid, vsvg, slot_xs[0] - 10.0, y, 20, tint_for(vol_avail, !vol_muted));

        let (wid, wsvg) = if wifi_avail && wifi_on {
            ("dock-wifi", assets::SVG_WIFI)
        } else {
            ("dock-wifi-off", assets::SVG_WIFI_OFF)
        };
        assets::paint_svg_tinted(cr, w.upcast_ref(), wid, wsvg, slot_xs[1] - 10.0, y, 20, tint_for(wifi_avail, wifi_on));

        // Draw crisp live battery fill matching Figma 125:102.
        let bx = slot_xs[2] - 11.0;
        let by = ch * 0.5 - 6.5;
        let bat_tint = if bat.is_some() {
            if dark { (1.0, 1.0, 1.0, 1.0) } else { (0.0, 0.0, 0.0, 1.0) }
        } else if dark {
            (1.0, 1.0, 1.0, 0.42)
        } else {
            (0.0, 0.0, 0.0, 0.35)
        };
        rounded_rect_path(cr, bx, by, 20.0, 13.0, 3.0);
        cr.set_line_width(1.3);
        cr.set_source_rgba(bat_tint.0, bat_tint.1, bat_tint.2, bat_tint.3 * 0.38);
        let _ = cr.stroke();
        rounded_rect_path(cr, bx + 21.0, by + 4.0, 2.0, 5.0, 1.0);
        cr.set_source_rgba(bat_tint.0, bat_tint.1, bat_tint.2, bat_tint.3 * 0.38);
        let _ = cr.fill();
        if let Some(b) = bat {
            let fill_w = (15.0 * (f64::from(b.capacity) / 100.0)).clamp(2.0, 15.0);
            rounded_rect_path(cr, bx + 2.5, by + 2.5, fill_w, 8.0, 1.5);
            if b.charging {
                cr.set_source_rgba(0.18, 0.78, 0.36, 1.0);
            } else if b.capacity <= 15 {
                cr.set_source_rgba(0.92, 0.25, 0.22, 1.0);
            } else {
                cr.set_source_rgba(bat_tint.0, bat_tint.1, bat_tint.2, bat_tint.3);
            }
            let _ = cr.fill();
        }
        glib::Propagation::Proceed
    });
    let hh_anim = hw_hover.clone();
    let weak_hw = hw_area.downgrade();
    let hw_spring = SpringController::new(&hw_area, Spring::hover(0.0), move |v| {
        hh_anim.set(v);
        if let Some(a) = weak_hw.upgrade() {
            a.queue_draw();
        }
    });
    let hs_e = hw_spring.clone();
    hw_area.connect_enter_notify_event(move |_, _| {
        hs_e.set_target(1.0);
        glib::Propagation::Proceed
    });
    let hs_l = hw_spring;
    hw_area.connect_leave_notify_event(move |_, _| {
        hs_l.set_target(0.0);
        glib::Propagation::Proceed
    });
    let tg_hw = toggle_cb.clone();
    hw_area.connect_button_release_event(move |w, ev| {
        let (x, y) = ev.position();
        if ev.button() == 1
            && x >= 0.0
            && y >= 0.0
            && x <= f64::from(w.allocated_width())
            && y <= f64::from(w.allocated_height())
        {
            tg_hw(ActiveSurface::ControlCenter);
        }
        glib::Propagation::Stop
    });
    hw_area.connect_button_press_event(|_, _| glib::Propagation::Stop);
    preferences::repaint_on_change(&hw_area);
    hw_inner.pack_start(&hw_area, true, true, 0);
    root.pack_start(&hw_outer, false, false, 0);

    // 4. Time pill (154x44)
    let (time_outer, time_inner) = wrap_pill_bg(154, 44, active.clone(), Some(ActiveSurface::Calendar));
    let time_eb = EventBox::new();
    time_eb.set_visible_window(false);
    time_eb.set_size_request(154, 44);
    time_eb.set_tooltip_text(Some("Calendar"));
    let clock_lbl = gtk::Label::new(None);
    clock_lbl.set_halign(Align::Center);
    clock_lbl.set_valign(Align::Center);
    clock_lbl.style_context().add_class("shell-dock-clock");
    time_eb.add(&clock_lbl);

    let sync_clock_style = {
        let act = active.clone();
        move |lbl: &gtk::Label| {
            let dark = assets::is_dark() || act.get() == ActiveSurface::Apps;
            let ctx = lbl.style_context();
            if dark {
                ctx.add_class("shell-dark");
                ctx.remove_class("shell-light");
            } else {
                ctx.add_class("shell-light");
                ctx.remove_class("shell-dark");
            }
        }
    };
    sync_clock_style(&clock_lbl);
    preferences::subscribe_widget(&clock_lbl, {
        let act = active.clone();
        move |lbl, pref| {
            let dark = pref.dark || act.get() == ActiveSurface::Apps;
            let ctx = lbl.style_context();
            if dark {
                ctx.add_class("shell-dark");
                ctx.remove_class("shell-light");
            } else {
                ctx.add_class("shell-light");
                ctx.remove_class("shell-dark");
            }
        }
    });

    let weak_clock = clock_lbl.downgrade();
    let act_clock = active.clone();
    let tick_clock = move || {
        let Some(lbl) = weak_clock.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if let Ok(now) = glib::DateTime::now_local().and_then(|d| d.format("%a %-d %b  %H:%M")) {
            lbl.set_text(&now);
        }
        let dark = assets::is_dark() || act_clock.get() == ActiveSurface::Apps;
        let ctx = lbl.style_context();
        if dark {
            ctx.add_class("shell-dark");
            ctx.remove_class("shell-light");
        } else {
            ctx.add_class("shell-light");
            ctx.remove_class("shell-dark");
        }
        glib::ControlFlow::Continue
    };
    let _ = tick_clock();
    glib::timeout_add_seconds_local(1, tick_clock);

    time_eb.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
    time_eb.connect_button_press_event(|_, _| glib::Propagation::Stop);
    time_eb.connect_button_release_event(move |w, ev| {
        let (x, y) = ev.position();
        if ev.button() == 1
            && x >= 0.0
            && y >= 0.0
            && x <= f64::from(w.allocated_width())
            && y <= f64::from(w.allocated_height())
        {
            toggle_cb(ActiveSurface::Calendar);
        }
        glib::Propagation::Stop
    });
    time_inner.pack_start(&time_eb, true, true, 0);
    root.pack_start(&time_outer, false, false, 0);

    DockWidgets {
        root,
        apps_pill: apps_outer.upcast(),
        home_pill: home_outer.upcast(),
        hw_pill: hw_outer.upcast(),
        time_pill: time_outer.upcast(),
        active,
        running_ids,
        hw_state,
        status_cb,
    }
}
