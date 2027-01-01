//! 1:1 Figma Search Spotlight (`4:226`).
//!
//! Layout:
//! - Centered `300x44` frosted glass search pill (`radius: 22px`, `y: 250`)
//! - Centered `350x228` Recommendations frosted glass card (`radius: 12px`, `y: 309`)
//! - 5 recommended installed app tiles + 2x2 "Recently asked" chips
//! - Live typing filters installed apps, quick Settings shortcuts, and inline arithmetic via `calc.rs`

use crate::{assets, calc};
use finn_session_client::App;
use finn_ui::{
    glass::rounded_rect_path,
    preferences,
    spring::{Spring, SpringController},
};
use gtk::{gdk, glib, prelude::*, Align, Box, DrawingArea, Entry, EventBox, Grid, Label, Orientation, Widget};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

type Destination = (String, Option<String>);

// Keep only successful destinations for this session. Never store typed text.
fn remember(recent: &mut Vec<Destination>, target: Destination) {
    recent.retain(|item| item != &target);
    recent.insert(0, target);
    recent.truncate(4);
}

#[test]
fn recent_destinations_are_unique_and_bounded() {
    let mut recent = Vec::new();
    for id in ["a", "b", "c", "d", "b", "e"] {
        remember(&mut recent, (id.to_owned(), None));
    }
    assert_eq!(recent.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["e", "b", "d", "c"]);
}

#[derive(Clone)]
pub struct SearchSurface {
    pub root: Box,
    pub pill: Widget,
    pub card: Widget,
    entry: Entry,
    open: Rc<Cell<bool>>,
    spring: SpringController,
    refresh_cb: Rc<dyn Fn()>,
}

impl SearchSurface {
    pub fn set_open(&self, show: bool) {
        self.open.set(show);
        if show {
            self.root.foreach(|c| c.show_all());
            self.root.show();
            self.entry.set_text("");
            self.entry.grab_focus();
            (self.refresh_cb)();
            self.spring.set_target(1.0);
        } else {
            self.spring.set_target(0.0);
            if preferences::reduced_motion() {
                self.root.set_visible(false);
            }
        }
    }

    pub fn blur_widgets(&self) -> [&Widget; 2] {
        [&self.pill, &self.card]
    }
}

fn app_chip(app: &App, on_launch: Rc<dyn Fn(String, Option<String>)>) -> EventBox {
    let eb = EventBox::new();
    eb.set_visible_window(false);
    eb.set_size_request(52, 56);
    eb.set_tooltip_text(Some(&app.name));
    eb.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);

    let col = Box::new(Orientation::Vertical, 5);
    col.set_halign(Align::Center);
    let pb = assets::tile_art(&app.icon, 32);
    let icon_area = DrawingArea::new();
    icon_area.set_size_request(32, 32);
    icon_area.set_halign(Align::Center);
    icon_area.connect_draw(move |w, cr| {
        if let Some(ref p) = pb(w.scale_factor()) {
            let iw = f64::from(p.width()).max(1.0);
            let ih = f64::from(p.height()).max(1.0);
            let fit = (32.0 / iw.max(ih)).min(1.0);
            cr.save().ok();
            cr.translate(16.0 - iw * fit * 0.5, 16.0 - ih * fit * 0.5);
            cr.scale(fit, fit);
            cr.set_source_pixbuf(p, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    let lbl = Label::new(Some(&app.name));
    // Constrain the natural width as well as the minimum. The longest
    // installed app would otherwise widen all five homogeneous columns.
    lbl.set_max_width_chars(1);
    lbl.set_width_request(62);
    lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    lbl.style_context().add_class("shell-search-app");
    if assets::is_dark() {
        lbl.style_context().add_class("shell-dark");
    } else {
        lbl.style_context().add_class("shell-light");
    }
    preferences::subscribe_widget(&lbl, |l, pref| {
        let ctx = l.style_context();
        if pref.dark {
            ctx.add_class("shell-dark");
            ctx.remove_class("shell-light");
        } else {
            ctx.add_class("shell-light");
            ctx.remove_class("shell-dark");
        }
    });
    col.pack_start(&icon_area, false, false, 0);
    col.pack_start(&lbl, false, false, 0);
    eb.add(&col);

    let id = app.id.clone();
    eb.connect_button_press_event(|_, _| glib::Propagation::Stop);
    eb.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            on_launch(id.clone(), None);
        }
        glib::Propagation::Stop
    });
    eb
}

fn query_chip(app: &App, arg: Option<String>, on_launch: Rc<dyn Fn(String, Option<String>)>) -> EventBox {
    let eb = EventBox::new();
    eb.set_visible_window(false);
    eb.set_size_request(152, 28);
    eb.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);

    let row = Box::new(Orientation::Horizontal, 10);
    let badge = DrawingArea::new();
    badge.set_size_request(28, 28);
    let label_text = match arg.as_deref() {
        Some("display") => "Display settings".to_owned(),
        _ => format!("Open {}", app.name),
    };
    let pb = assets::tile_art(&app.icon, 32);
    badge.connect_draw(move |w, cr| {
        rounded_rect_path(cr, 0.0, 0.0, 28.0, 28.0, 7.0);
        if assets::is_dark() {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
        } else {
            cr.set_source_rgba(0xAE as f64 / 255.0, 0xAE as f64 / 255.0, 0xAE as f64 / 255.0, 0.35);
        }
        let _ = cr.fill();
        if let Some(ref p) = pb(w.scale_factor()) {
            let iw = f64::from(p.width()).max(1.0);
            let ih = f64::from(p.height()).max(1.0);
            let fit = (22.0 / iw.max(ih)).min(1.0);
            cr.save().ok();
            cr.translate(14.0 - iw * fit * 0.5, 14.0 - ih * fit * 0.5);
            cr.scale(fit, fit);
            cr.set_source_pixbuf(p, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&badge);
    let lbl = Label::new(Some(&label_text));
    lbl.set_max_width_chars(1);
    lbl.set_xalign(0.0);
    lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    lbl.style_context().add_class("shell-search-chip");
    if assets::is_dark() {
        lbl.style_context().add_class("shell-dark");
    } else {
        lbl.style_context().add_class("shell-light");
    }
    preferences::subscribe_widget(&lbl, |l, pref| {
        let ctx = l.style_context();
        if pref.dark {
            ctx.add_class("shell-dark");
            ctx.remove_class("shell-light");
        } else {
            ctx.add_class("shell-light");
            ctx.remove_class("shell-dark");
        }
    });
    row.pack_start(&badge, false, false, 0);
    row.pack_start(&lbl, true, true, 0);
    eb.add(&row);

    let app_id = app.id.clone();
    eb.connect_button_press_event(|_, _| glib::Propagation::Stop);
    eb.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            on_launch(app_id.clone(), arg.clone());
        }
        glib::Propagation::Stop
    });
    eb
}

pub fn build(
    on_close: impl Fn() + 'static,
    on_status: impl Fn(String) + 'static,
) -> SearchSurface {
    let root = Box::new(Orientation::Vertical, 15);
    root.set_no_show_all(true);
    root.set_visible(false);
    root.set_halign(Align::Center);
    root.set_valign(Align::Start);
    root.set_margin_top(250);

    let open = Rc::new(Cell::new(false));
    let progress = Rc::new(Cell::new(0.0_f64));
    let close_cb = Rc::new(on_close);
    let status_cb = Rc::new(on_status);
    let installed_apps: Rc<RefCell<Vec<App>>> = Rc::new(RefCell::new(Vec::new()));
    let top_match: Rc<RefCell<Option<(String, Option<String>)>>> = Rc::new(RefCell::new(None));

    // Centered 300x44 pill (radius 22)
    let pill = EventBox::new();
    pill.set_visible_window(false);
    pill.set_halign(Align::Center);
    pill.set_size_request(300, 44);
    pill.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
    pill.connect_button_press_event(|_, _| glib::Propagation::Stop);

    let pill_box = Box::new(Orientation::Horizontal, 8);
    pill_box.set_size_request(300, 44);
    pill_box.set_app_paintable(true);
    let prog_pill = progress.clone();
    pill_box.connect_draw(move |w, cr| {
        let cw = f64::from(w.allocated_width());
        let ch = f64::from(w.allocated_height());
        let dark = assets::is_dark();
        let a = prog_pill.get().clamp(0.0, 1.0);
        assets::paint_glass_surface(cr, 0.0, 0.0, cw, ch, 22.0, dark, false, a);
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            "spot-search-ico",
            assets::SVG_SEARCH,
            8.0,
            (ch - 28.0) * 0.5,
            28,
            assets::icon_tint(dark, true),
        );
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&pill_box);

    let entry = Entry::new();
    entry.set_has_frame(false);
    entry.set_tooltip_text(Some("Search or ask anything"));
    entry.set_margin_start(46);
    entry.set_margin_end(14);
    entry.style_context().add_class("shell-entry");
    if assets::is_dark() {
        entry.style_context().add_class("shell-dark");
    } else {
        entry.style_context().add_class("shell-light");
    }
    preferences::subscribe_widget(&entry, |e, pref| {
        let ctx = e.style_context();
        if pref.dark {
            ctx.add_class("shell-dark");
            ctx.remove_class("shell-light");
        } else {
            ctx.add_class("shell-light");
            ctx.remove_class("shell-dark");
        }
    });
    pill_box.pack_start(&assets::search_field(&entry), true, true, 0);
    pill.add(&pill_box);
    root.pack_start(&pill, false, false, 0);

    // 350x228 Recommendations / live results card (radius 12)
    let card = EventBox::new();
    card.set_visible_window(false);
    card.set_size_request(350, 228);
    card.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
    card.connect_button_press_event(|_, _| glib::Propagation::Stop);

    let card_box = Box::new(Orientation::Vertical, 12);
    card_box.set_size_request(350, 228);
    card_box.set_app_paintable(true);
    let prog_card = progress.clone();
    card_box.connect_draw(move |w, cr| {
        let cw = f64::from(w.allocated_width());
        let ch = f64::from(w.allocated_height());
        let dark = assets::is_dark();
        let a = prog_card.get().clamp(0.0, 1.0);
        assets::paint_glass_surface(cr, 0.0, 0.0, cw, ch, 12.0, dark, false, a);
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&card_box);

    let body = Box::new(Orientation::Vertical, 10);
    body.set_margin_top(12);
    body.set_margin_bottom(14);
    card_box.pack_start(&body, true, true, 0);
    card.add(&card_box);
    root.pack_start(&card, false, false, 0);

    let history = Rc::new(RefCell::new(Vec::new()));
    let launch_and_close: Rc<dyn Fn(String, Option<String>)> = {
        let history = history.clone();
        let cl = close_cb.clone();
        let st = status_cb;
        Rc::new(move |id: String, arg: Option<String>| {
            let st2 = st.clone();
            let cl2 = cl.clone();
            let history = history.clone();
            glib::MainContext::default().spawn_local(async move {
                let target = (id.clone(), arg.clone());
                let res = gtk::gio::spawn_blocking(move || finn_session_client::launch(&id, arg.as_deref())).await;
                match res {
                    Ok(Ok(())) => {
                        remember(&mut history.borrow_mut(), target);
                        st2(String::new());
                        cl2();
                    }
                    Ok(Err(e)) => st2(e.to_string()),
                    Err(_) => st2("Session broker unavailable".into()),
                }
            });
        })
    };

    let render_body = {
        let body = body.clone();
        let apps = installed_apps.clone();
        let entry = entry.clone();
        let launch = launch_and_close.clone();
        let top_match = top_match.clone();
        Rc::new(move || {
            for child in body.children() {
                body.remove(&child);
            }
            let dark = assets::is_dark();
            let q = entry.text().trim().to_owned();
            let ql = q.to_lowercase();
            let all = apps.borrow();

            let make_heading = |text: &str| {
                let l = Label::new(Some(text));
                l.set_margin_start(15);
                l.set_height_request(19);
                l.set_xalign(0.0);
                l.style_context().add_class("shell-search-heading");
                l.style_context()
                    .add_class(if dark { "shell-dark-mute" } else { "shell-light-mute" });
                l
            };

            if q.is_empty() {
                *top_match.borrow_mut() = None;
                body.pack_start(&make_heading("Recommendations"), false, false, 0);
                let row = Box::new(Orientation::Horizontal, 10);
                row.set_homogeneous(true);
                for app in all.iter().take(5) {
                    row.pack_start(&app_chip(app, launch.clone()), true, true, 0);
                }
                if all.is_empty() {
                    let empty = Label::new(Some("Waiting for session app list…"));
                    empty.set_xalign(0.0);
                    empty.style_context()
                        .add_class(if dark { "shell-dark-mute" } else { "shell-light-mute" });
                    row.pack_start(&empty, true, true, 0);
                }
                body.pack_start(&row, false, false, 0);

                let recent = make_heading("Recently asked");
                recent.set_margin_top(5);
                body.pack_start(&recent, false, false, 0);
                let qgrid = Grid::new();
                qgrid.set_margin_start(15);
                qgrid.set_margin_end(15);
                qgrid.set_row_spacing(10);
                qgrid.set_column_spacing(10);
                qgrid.set_column_homogeneous(true);
                let recent = history.borrow();
                for (i, (app, arg)) in recent.iter().filter_map(|(id, arg)| {
                    all.iter().find(|app| &app.id == id).map(|app| (app, arg))
                }).enumerate() {
                    qgrid.attach(
                        &query_chip(app, arg.clone(), launch.clone()),
                        (i % 2) as i32,
                        (i / 2) as i32,
                        1,
                        1,
                    );
                }
                body.pack_start(&qgrid, false, false, 0);
            } else {
                let mut first = None;
                if let Some(val) = calc::eval_expr(&q) {
                    let formatted = calc::format_result(val);
                    body.pack_start(&make_heading("Calculator"), false, false, 0);
                    let row = EventBox::new();
                    row.set_visible_window(false);
                    let lbl = Label::new(Some(&format!("{q}  =  {formatted}")));
                    lbl.set_margin_start(15);
                    lbl.set_margin_end(15);
                    lbl.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                    lbl.set_max_width_chars(24);
                    lbl.set_xalign(0.0);
                    lbl.style_context().add_class("shell-search-calc");
                    lbl.style_context()
                        .add_class(if dark { "shell-dark" } else { "shell-light" });
                    row.add(&lbl);
                    let l2 = launch.clone();
                    row.connect_button_release_event(move |_, ev| {
                        if ev.button() == 1 {
                            l2("calculator".into(), None);
                        }
                        glib::Propagation::Stop
                    });
                    body.pack_start(&row, false, false, 0);
                    first = Some(("calculator".to_owned(), None));
                }

                body.pack_start(&make_heading("Results"), false, false, 0);
                if "display settings".starts_with(&ql) {
                    if let Some(app) = all.iter().find(|app| app.id == "settings") {
                        let arg = Some("display".to_owned());
                        let chip = query_chip(app, arg.clone(), launch.clone());
                        chip.set_margin_start(15);
                        body.pack_start(&chip, false, false, 0);
                        first = Some((app.id.clone(), arg));
                    }
                }
                let matches: Vec<&App> = all
                    .iter()
                    .filter(|a| a.name.to_lowercase().contains(&ql) || a.id.to_lowercase().contains(&ql))
                    .take(5)
                    .collect();
                if matches.is_empty() && first.is_none() {
                    let none = Label::new(Some("No matching apps"));
                    none.set_margin_start(15);
                    none.set_xalign(0.0);
                    none.style_context()
                        .add_class(if dark { "shell-dark-mute" } else { "shell-light-mute" });
                    body.pack_start(&none, false, false, 0);
                } else {
                    let row = Box::new(Orientation::Horizontal, 10);
                    row.set_homogeneous(true);
                    for app in &matches {
                        if first.is_none() {
                            first = Some((app.id.clone(), None));
                        }
                        row.pack_start(&app_chip(app, launch.clone()), true, true, 0);
                    }
                    body.pack_start(&row, false, false, 0);
                }
                *top_match.borrow_mut() = first;
            }
            body.show_all();
        })
    };

    entry.connect_changed({
        let rb = render_body.clone();
        move |_| rb()
    });
    entry.connect_activate({
        let tm = top_match;
        let launch = launch_and_close;
        move |_| {
            if let Some((id, arg)) = tm.borrow().clone() {
                launch(id, arg);
            }
        }
    });
    entry.connect_key_press_event(move |_, ev| {
        if ev.keyval() == gdk::keys::constants::Escape {
            close_cb();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });

    preferences::subscribe_widget(&body, {
        let rb = render_body.clone();
        move |_, _| rb()
    });

    let refresh_cb: Rc<dyn Fn()> = {
        let apps = installed_apps;
        let rb = render_body;
        Rc::new(move || {
            let apps_c = apps.clone();
            let rb_c = rb.clone();
            glib::MainContext::default().spawn_local(async move {
                if let Ok(Ok(mut list)) = gtk::gio::spawn_blocking(finn_session_client::list).await {
                    list.retain(|a| a.installed);
                    let pref_order = ["files", "terminal", "settings", "notes", "calculator"];
                    list.sort_by_key(|a| {
                        (
                            pref_order.iter().position(|&id| id == a.id).unwrap_or(pref_order.len()),
                            a.name.to_lowercase(),
                        )
                    });
                    *apps_c.borrow_mut() = list;
                } else {
                    apps_c.borrow_mut().clear();
                }
                rb_c();
            });
        })
    };

    let prog_anim = progress.clone();
    let weak_root = root.downgrade();
    let weak_pill = pill_box.downgrade();
    let weak_card = card_box.downgrade();
    let open_anim = open.clone();
    let spring = SpringController::new(&root, Spring::surface_open(0.0), move |v| {
        let c = v.clamp(0.0, 1.0);
        prog_anim.set(c);
        if let Some(p) = weak_pill.upgrade() {
            p.queue_draw();
        }
        if let Some(cb) = weak_card.upgrade() {
            cb.queue_draw();
        }
        if let Some(r) = weak_root.upgrade() {
            r.set_opacity(c);
            r.set_margin_top((250.0 + (1.0 - c) * 14.0).round() as i32);
            if !open_anim.get() && c <= 0.01 {
                r.set_visible(false);
            }
        }
    });

    SearchSurface {
        root,
        pill: pill.upcast(),
        card: card.upcast(),
        entry,
        open,
        spring,
        refresh_cb,
    }
}
