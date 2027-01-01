//! Full-screen Apps Launcher (Figma 183:169). The 64 px icons have
//! a 99 px horizontal pitch; wider hit areas leave space for labels.

use crate::assets;
use finn_session_client::App;
use finn_ui::{
    glass::rounded_rect_path,
    preferences,
    spring::{Spring, SpringController, GRID_DELAY_MS, GRID_STAGGER_MS},
};
use gtk::{
    gdk, glib, prelude::*, Align, Box, DrawingArea, Entry, EventBox, Grid,
    Label, Orientation, Overlay, ScrolledWindow,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

struct TileEntry {
    app: App,
    button: EventBox,
    entrance: SpringController,
    focused: Rc<Cell<bool>>,
    area: DrawingArea,
}

#[derive(Clone)]
pub struct LauncherSurface {
    pub root: Overlay,
    entry: Entry,
    on_refresh: Rc<dyn Fn()>,
    panel_spring: SpringController,
    open: Rc<Cell<bool>>,
}

impl LauncherSurface {
    pub fn set_open(&self, show: bool) {
        let was_open = self.open.replace(show);
        if show {
            self.root.foreach(|c| c.show_all());
            self.root.show();
            self.entry.set_text("");
            self.entry.grab_focus();
            if !was_open {
                (self.on_refresh)();
            }
            self.panel_spring.set_target(1.0);
        } else {
            self.panel_spring.set_target(0.0);
            if preferences::reduced_motion() {
                self.root.set_visible(false);
            }
        }
    }

}

fn make_tile(
    app: &App,
    on_launch: Rc<dyn Fn(String)>,
) -> TileEntry {
    let eb = EventBox::new();
    eb.set_visible_window(false);
    eb.set_size_request(96, 95);
    eb.set_tooltip_text(Some(&app.name));
    eb.add_events(
        gdk::EventMask::ENTER_NOTIFY_MASK
            | gdk::EventMask::LEAVE_NOTIFY_MASK
            | gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK,
    );

    let col = Box::new(Orientation::Vertical, 0);
    col.set_halign(Align::Center);
    col.set_valign(Align::Start);

    let pb = assets::tile_art(&app.icon, 64);
    let area = DrawingArea::new();
    area.set_size_request(76, 72);
    area.set_halign(Align::Center);

    let hover_scale = Rc::new(Cell::new(1.0_f64));
    let enter_prog = Rc::new(Cell::new(1.0_f64));
    let focused = Rc::new(Cell::new(false));
    let hovered = Rc::new(Cell::new(false));

    let hs_draw = hover_scale.clone();
    let ep_draw = enter_prog.clone();
    let foc_draw = focused.clone();
    area.connect_draw(move |w, cr| {
        let cw = f64::from(w.allocated_width()).max(76.0);
        let ch = f64::from(w.allocated_height()).max(72.0);
        let ep = ep_draw.get().clamp(0.0, 1.15);
        let alpha = ep.clamp(0.0, 1.0);
        let s = hs_draw.get() * (0.86 + 0.14 * ep);

        if foc_draw.get() {
            rounded_rect_path(cr, 2.0, 0.0, cw - 4.0, ch, 16.0);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.16 * alpha);
            let _ = cr.fill();
            cr.set_line_width(1.0);
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.45 * alpha);
            let _ = cr.stroke();
        }

        if let Some(ref pix) = pb(w.scale_factor()) {
            let iw = f64::from(pix.width()).max(1.0);
            let ih = f64::from(pix.height()).max(1.0);
            let fit = (64.0 / iw.max(ih)).min(1.0);

            cr.save().ok();
            cr.translate(cw * 0.5, ch * 0.5);
            cr.scale(s * fit, s * fit);

            cr.translate(-iw * 0.5, -ih * 0.5);
            cr.set_source_pixbuf(pix, 0.0, 0.0);
            let _ = cr.paint_with_alpha(alpha);
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });

    let label = Label::new(Some(&app.name));
    label.set_width_request(96);
    label.set_margin_top(2);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.style_context().add_class("shell-launcher-label");
    col.pack_start(&area, false, false, 0);
    col.pack_start(&label, false, false, 0);
    eb.add(&col);

    let hs_anim = hover_scale.clone();
    let weak_area = area.downgrade();
    let hover_spring = SpringController::new(&area, Spring::hover(1.0), move |v| {
        hs_anim.set(v);
        if let Some(a) = weak_area.upgrade() {
            a.queue_draw();
        }
    });

    let hs_e = hover_spring.clone();
    let hv_e = hovered.clone();
    // Hover animates the pointer target. Enter follows the keyboard highlight,
    // even if a filter moves a different app under the pointer.
    eb.connect_enter_notify_event(move |_, _| {
        hv_e.set(true);
        hs_e.set_spring_params(650.0, 42.0, 1.0);
        hs_e.set_target(1.08);
        glib::Propagation::Proceed
    });
    let hs_l = hover_spring.clone();
    let hv_l = hovered.clone();
    eb.connect_leave_notify_event(move |_, _| {
        hv_l.set(false);
        hs_l.set_spring_params(420.0, 34.0, 1.0);
        hs_l.set_target(1.0);
        glib::Propagation::Proceed
    });
    let hs_p = hover_spring.clone();
    eb.connect_button_press_event(move |_, ev| {
        if ev.button() == 1 {
            hs_p.set_spring_params(900.0, 48.0, 1.0);
            hs_p.set_target(0.93);
        }
        glib::Propagation::Stop
    });
    let hs_r = hover_spring;
    let hv_r = hovered;
    let id_launch = app.id.clone();
    eb.connect_button_release_event(move |w, ev| {
        hs_r.set_spring_params(520.0, 36.0, 1.0);
        hs_r.set_target(if hv_r.get() { 1.08 } else { 1.0 });
        let (x, y) = ev.position();
        if ev.button() == 1
            && x >= 0.0
            && y >= 0.0
            && x <= f64::from(w.allocated_width())
            && y <= f64::from(w.allocated_height())
        {
            on_launch(id_launch.clone());
        }
        glib::Propagation::Stop
    });

    let ep_anim = enter_prog.clone();
    let weak_a2 = area.downgrade();
    let weak_eb = eb.downgrade();
    let entrance = SpringController::new(&area, Spring::grid_tile(1.0), move |v| {
        ep_anim.set(v);
        if let Some(a) = weak_a2.upgrade() {
            a.queue_draw();
        }
        if let Some(b) = weak_eb.upgrade() {
            b.set_opacity(v.clamp(0.0, 1.0));
        }
    });

    TileEntry {
        app: app.clone(),
        button: eb,
        entrance,
        focused,
        area,
    }
}

pub fn build(
    on_close: impl Fn() + 'static,
    on_status: impl Fn(String) + 'static,
) -> LauncherSurface {
    let root = Overlay::new();
    root.set_no_show_all(true);
    root.set_visible(false);
    root.set_halign(Align::Fill);
    root.set_valign(Align::Fill);

    let progress = Rc::new(Cell::new(0.0_f64));
    let open = Rc::new(Cell::new(false));
    let close_cb = Rc::new(on_close);
    let status_cb = Rc::new(on_status);

    // Let the compositor blur the current desktop, including custom wallpaper.
    let bg = DrawingArea::new();
    let prog_bg = progress.clone();
    bg.connect_draw(move |w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        let a = prog_bg.get().clamp(0.0, 1.0);
        if assets::is_dark() {
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.40 * a);
        } else {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.05 * a);
        }
        cr.rectangle(0.0, 0.0, width, height);
        let _ = cr.fill();
        glib::Propagation::Stop
    });
    bg.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
    let close_bg = close_cb.clone();
    bg.connect_button_press_event(move |_, ev| {
        if ev.button() == 1 {
            close_bg();
        }
        glib::Propagation::Stop
    });
    root.add(&bg);

    preferences::repaint_on_change(&bg);
    let content = Box::new(Orientation::Vertical, 0);
    content.set_halign(Align::Fill);
    content.set_valign(Align::Fill);

    let top_bar = Box::new(Orientation::Horizontal, 15);
    top_bar.set_halign(Align::Center);
    top_bar.set_margin_top(128);
    top_bar.set_margin_end(13);

    // User avatar pill (100x44)
    let user_pill = EventBox::new();
    user_pill.set_visible_window(false);
    user_pill.set_size_request(100, 44);
    let user_row = Box::new(Orientation::Horizontal, 10);
    user_row.set_size_request(100, 44);
    user_row.set_app_paintable(true);
    let prog_u = progress.clone();
    user_row.connect_draw(move |w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        let a = prog_u.get().clamp(0.0, 1.0);
        assets::paint_glass_surface(cr, 0.0, 0.0, width, height, 22.0, assets::is_dark(), false, a);
        assets::paint_avatar(cr, 23.0, height * 0.5, 30.0);
        glib::Propagation::Proceed
    });
    let username = glib::user_name();
    let user_lbl = Label::new(username.to_str());
    user_lbl.set_xalign(0.);
    user_lbl.set_margin_start(53);
    user_lbl.set_margin_end(7);
    user_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    user_lbl.set_max_width_chars(4);
    user_lbl.style_context().add_class("shell-pill-text");
    user_row.pack_start(&user_lbl, true, true, 0);
    user_pill.add(&user_row);
    user_pill.set_tooltip_text(username.to_str());
    top_bar.pack_start(&user_pill, false, false, 0);

    // Search pill (300x44)
    let search_pill = EventBox::new();
    search_pill.set_visible_window(false);
    search_pill.set_size_request(300, 44);
    let search_bg = Box::new(Orientation::Horizontal, 10);
    search_bg.set_size_request(300, 44);
    search_bg.set_app_paintable(true);
    let prog_s = progress.clone();
    search_bg.connect_draw(move |w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        let a = prog_s.get().clamp(0.0, 1.0);
        assets::paint_glass_surface(cr, 0.0, 0.0, width, height, 22.0, assets::is_dark(), false, a);
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            "launcher-search-ico",
            assets::SVG_SEARCH,
            8.0,
            (height - 28.0) * 0.5,
            28,
            assets::icon_tint(assets::is_dark(), true),
        );
        glib::Propagation::Proceed
    });
    let entry = Entry::new();
    entry.set_has_frame(false);
    entry.set_tooltip_text(Some("Search or ask anything"));
    entry.set_margin_start(46);
    entry.set_margin_end(14);
    entry.style_context().add_class("shell-entry");
    search_bg.pack_start(&assets::search_field(&entry), true, true, 0);
    search_pill.add(&search_bg);
    top_bar.pack_start(&search_pill, false, false, 0);

    // Sleep is an alternative in the power dialog.
    let power_pill = EventBox::new();
    power_pill.set_visible_window(false);
    power_pill.set_size_request(87, 44);
    let power_row = Box::new(Orientation::Horizontal, 0);
    power_row.set_size_request(87, 44);
    power_row.set_homogeneous(true);
    power_row.set_app_paintable(true);
    let prog_p = progress.clone();
    power_row.connect_draw(move |w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        let a = prog_p.get().clamp(0.0, 1.0);
        assets::paint_glass_surface(cr, 0.0, 0.0, width, height, 22.0, assets::is_dark(), false, a);
        glib::Propagation::Proceed
    });

    let status_lbl = Label::new(None);
    status_lbl.set_halign(Align::Center);
    status_lbl.set_height_request(26);
    status_lbl.style_context().add_class("shell-launcher-status");

    for (name, verb, svg_id, svg_bytes) in [
        ("Restart", "reboot", "pwr-restart", assets::SVG_RESTART),
        ("Shut down", "poweroff", "pwr-power", assets::SVG_POWER),
    ] {
        let btn = DrawingArea::new();
        btn.set_size_request(43, 44);
        btn.set_tooltip_text(Some(if verb == "poweroff" { "Sleep or shut down" } else { name }));
        btn.add_events(
            gdk::EventMask::ENTER_NOTIFY_MASK
                | gdk::EventMask::LEAVE_NOTIFY_MASK
                | gdk::EventMask::BUTTON_PRESS_MASK
                | gdk::EventMask::BUTTON_RELEASE_MASK,
        );
        let hv = Rc::new(Cell::new(false));
        let hv_d = hv.clone();
        btn.connect_draw(move |w, cr| {
            let cw = f64::from(w.allocated_width());
            let ch = f64::from(w.allocated_height());
            if hv_d.get() {
                cr.arc(cw * 0.5, ch * 0.5, 16.0, 0.0, std::f64::consts::TAU);
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
                let _ = cr.fill();
            }
            assets::paint_svg_tinted(
                cr,
                w.upcast_ref(),
                svg_id,
                svg_bytes,
                (cw * 0.5).floor() - 14.0,
                ch * 0.5 - 14.0,
                28,
                assets::icon_tint(assets::is_dark(), true),
            );
            glib::Propagation::Proceed
        });
        let hv_e = hv.clone();
        btn.connect_enter_notify_event(move |w, _| {
            hv_e.set(true);
            w.queue_draw();
            glib::Propagation::Proceed
        });
        let hv_l = hv;
        btn.connect_leave_notify_event(move |w, _| {
            hv_l.set(false);
            w.queue_draw();
            glib::Propagation::Proceed
        });
        btn.connect_button_press_event(|_, _| glib::Propagation::Stop);
        let st_l = status_lbl.clone();
        let st_cb = status_cb.clone();
        btn.connect_button_release_event(move |w, ev| {
            let (x, y) = ev.position();
            if ev.button() == 1
                && x >= 0.0
                && y >= 0.0
                && x <= f64::from(w.allocated_width())
                && y <= f64::from(w.allocated_height())
            {
                let parent = w.toplevel().and_downcast::<gtk::Window>();
                let dialog = gtk::MessageDialog::new(
                    parent.as_ref(),
                    gtk::DialogFlags::MODAL,
                    gtk::MessageType::Question,
                    gtk::ButtonsType::Cancel,
                    &format!("{name} this computer?"),
                );
                if verb == "poweroff" {
                    dialog.add_button("Sleep", gtk::ResponseType::Other(1));
                }
                dialog.add_button(name, gtk::ResponseType::Accept);
                dialog.set_default_response(gtk::ResponseType::Cancel);
                let choice = match dialog.run() {
                    gtk::ResponseType::Accept => Some(verb),
                    gtk::ResponseType::Other(1) if verb == "poweroff" => Some("suspend"),
                    _ => None,
                };
                dialog.close();
                if let Some(verb) = choice {
                    let st_l2 = st_l.clone();
                    let st_cb2 = st_cb.clone();
                    glib::MainContext::default().spawn_local(async move {
                        let res = gtk::gio::spawn_blocking(move || finn_session_client::power(verb)).await;
                        if let Ok(Err(e)) = res {
                            st_l2.set_text(&e.to_string());
                            st_cb2(e.to_string());
                        }
                    });
                }
            }
            glib::Propagation::Stop
        });
        power_row.pack_start(&btn, true, true, 0);
    }
    power_pill.add(&power_row);
    top_bar.pack_start(&power_pill, false, false, 0);

    content.pack_start(&top_bar, false, false, 0);
    content.pack_start(&status_lbl, false, false, 0);

    // The icon has 4 px of breathing room inside its animation area.
    let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_margin_bottom(84);
    scroll.style_context().add_class("shell-scroll");
    scroll.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
    let close_sc = close_cb.clone();
    scroll.connect_button_press_event(move |_, ev| {
        if ev.button() == 1 {
            close_sc();
        }
        glib::Propagation::Proceed
    });

    let grid = Grid::new();
    grid.set_halign(Align::Center);
    grid.set_valign(Align::Start);
    grid.set_column_spacing(3);
    grid.set_row_spacing(5);
    grid.set_column_homogeneous(true);
    scroll.add(&grid);
    content.pack_start(&scroll, true, true, 0);

    root.add_overlay(&content);
    let apply_theme = |widget: &Box, dark: bool| {
        let ctx = widget.style_context();
        ctx.remove_class(if dark { "launcher-light" } else { "launcher-dark" });
        ctx.add_class(if dark { "launcher-dark" } else { "launcher-light" });
        widget.queue_draw();
    };
    apply_theme(&content, assets::is_dark());
    preferences::subscribe_widget(&content, move |w, p| apply_theme(w, p.dark));

    let tiles: Rc<RefCell<Vec<TileEntry>>> = Rc::new(RefCell::new(Vec::new()));
    let selected_idx = Rc::new(Cell::new(None::<usize>));
    let filtered_ids: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let cols = Rc::new(Cell::new(9i32));

    let launch_app = {
        let close_l = close_cb.clone();
        let st_cb = status_cb.clone();
        let st_lbl = status_lbl.clone();
        Rc::new(move |id: String| {
            let st_l = st_lbl.clone();
            let st_c = st_cb.clone();
            let cl = close_l.clone();
            glib::MainContext::default().spawn_local(async move {
                let res = gtk::gio::spawn_blocking(move || finn_session_client::launch(&id, None)).await;
                match res {
                    Ok(Ok(())) => {
                        st_l.set_text("");
                        st_c(String::new());
                        cl();
                    }
                    Ok(Err(e)) => {
                        st_l.set_text(&e.to_string());
                        st_c(e.to_string());
                    }
                    Err(_) => {
                        st_l.set_text("Session broker did not respond");
                        st_c("Session broker did not respond".into());
                    }
                }
            });
        })
    };

    let populate = {
        let grid = grid.clone();
        let status_lbl = status_lbl.clone();
        let tiles = tiles.clone();
        let entry = entry.clone();
        let cols = cols.clone();
        let sel = selected_idx.clone();
        let filt = filtered_ids.clone();
        Rc::new(move |animate: bool| {
            for child in grid.children() {
                grid.remove(&child);
            }
            let q = entry.text().trim().to_lowercase();
            let list = tiles.borrow();
            let c = cols.get().max(1);
            let mut matched = Vec::new();
            let mut idx = 0i32;
            for item in list.iter() {
                if q.is_empty()
                    || item.app.name.to_lowercase().contains(&q)
                    || item.app.id.to_lowercase().contains(&q)
                {
                    grid.attach(&item.button, idx % c, idx / c, 1, 1);
                    if animate && !preferences::reduced_motion() {
                        let delay = GRID_DELAY_MS + (idx.min(18) as u64) * GRID_STAGGER_MS;
                        item.entrance.snap_to(0.0);
                        item.entrance.set_target_after(1.0, delay);
                    } else {
                        item.entrance.snap_to(1.0);
                    }
                    matched.push(item.app.id.clone());
                    idx += 1;
                }
            }
            for pad in idx..c {
                let spacer = Label::new(None);
                spacer.set_width_request(96);
                grid.attach(&spacer, pad, 0, 1, 1);
            }
            if sel.get().is_some_and(|pos| pos >= matched.len()) {
                sel.set(None);
            }
            let highlight = sel.get().or_else(|| (!q.is_empty()).then_some(0));
            for (pos, item) in list.iter().filter(|t| matched.contains(&t.app.id)).enumerate() {
                item.focused.set(highlight == Some(pos));
                item.area.queue_draw();
            }
            *filt.borrow_mut() = matched;
            status_lbl.set_text(if idx == 0 { "No matching installed apps" } else { "" });
            grid.show_all();
        })
    };

    scroll.connect_size_allocate({
        let pop = populate.clone();
        let cols = cols.clone();
        move |_, rect| {
            let next = ((rect.width() - 40) / 99).clamp(3, 9);
            if cols.replace(next) != next {
                pop(false);
            }
        }
    });

    entry.connect_changed({
        let pop = populate.clone();
        let sel = selected_idx.clone();
        move |_| {
            sel.set(None);
            pop(false);
        }
    });

    entry.connect_activate({
        let filt = filtered_ids.clone();
        let sel = selected_idx.clone();
        let launch = launch_app.clone();
        move |_| {
            let list = filt.borrow();
            if let Some(id) = list.get(sel.get().unwrap_or(0)) {
                launch(id.clone());
            }
        }
    });

    entry.connect_key_press_event({
        let filt = filtered_ids.clone();
        let sel = selected_idx.clone();
        let cols = cols.clone();
        let pop = populate.clone();
        let close_k = close_cb.clone();
        move |_, ev| {
            let len = filt.borrow().len();
            let c = cols.get().max(1) as usize;
            let current = sel.get().unwrap_or(0);
            match ev.keyval() {
                gdk::keys::constants::Escape => {
                    close_k();
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::Right if len > 0 => {
                    sel.set(Some((current + 1).min(len - 1)));
                    pop(false);
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::Left if len > 0 => {
                    sel.set(Some(current.saturating_sub(1)));
                    pop(false);
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::Down if len > 0 => {
                    sel.set(Some((current + c).min(len - 1)));
                    pop(false);
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::Up if len > 0 => {
                    sel.set(Some(current.saturating_sub(c)));
                    pop(false);
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
            glib::Propagation::Proceed
        }
    });

    let on_refresh: Rc<dyn Fn()> = {
        let tiles = tiles.clone();
        let status_lbl = status_lbl.clone();
        let pop = populate.clone();
        let sel = selected_idx.clone();
        let launch = launch_app.clone();
        Rc::new(move || {
            if tiles.borrow().is_empty() {
                status_lbl.set_text("Loading apps…");
            }
            let tiles_c = tiles.clone();
            let st_c = status_lbl.clone();
            let pop_c = pop.clone();
            if sel.replace(None).is_some() {
                pop(false);
            }
            let launch_c = launch.clone();
            glib::MainContext::default().spawn_local(async move {
                let result = gtk::gio::spawn_blocking(finn_session_client::list).await;
                match result {
                    Ok(Ok(mut list)) => {
                        list.retain(|a| a.installed);
                        let order = [
                            "viewer",
                            "notes",
                            "calculator",
                            "settings",
                            "store",
                            "files",
                            "terminal",
                            "deepsystem",
                            "monitor",
                            "archive",
                            "capture",
                            "elaris",
                        ];
                        list.sort_by_key(|a| {
                            (
                                order.iter().position(|&id| id == a.id).unwrap_or(order.len()),
                                a.name.to_lowercase(),
                            )
                        });
                        if !list.is_empty()
                            && tiles_c.borrow().iter().map(|t| &t.app).eq(list.iter())
                        {
                            for (i, t) in tiles_c.borrow().iter().enumerate() {
                                if !preferences::reduced_motion() {
                                    t.entrance.snap_to(0.0);
                                    t.entrance
                                        .set_target_after(1.0, GRID_DELAY_MS + (i.min(18) as u64) * GRID_STAGGER_MS);
                                } else {
                                    t.entrance.snap_to(1.0);
                                }
                            }
                            return;
                        }
                        *tiles_c.borrow_mut() = list
                            .into_iter()
                            .map(|app| make_tile(&app, launch_c.clone()))
                            .collect();
                        pop_c(true);
                    }
                    Ok(Err(e)) => {
                        tiles_c.borrow_mut().clear();
                        pop_c(false);
                        st_c.set_text(&format!("Cannot load apps — {e}"));
                    }
                    Err(_) => {
                        st_c.set_text("Cannot load apps — session broker unavailable");
                    }
                }
            });
        })
    };

    let prog_anim = progress.clone();
    let weak_root = root.downgrade();
    let weak_bg = bg.downgrade();
    let weak_content = content.downgrade();
    let open_anim = open.clone();
    let panel_spring = SpringController::new(&root, Spring::surface_open(0.0), move |v| {
        let clamped = v.clamp(0.0, 1.0);
        prog_anim.set(clamped);
        if let Some(b) = weak_bg.upgrade() {
            b.queue_draw();
        }
        if let Some(c) = weak_content.upgrade() {
            c.set_opacity(clamped);
        }
        if let Some(r) = weak_root.upgrade() {
            if !open_anim.get() && clamped <= 0.01 {
                r.set_visible(false);
            }
        }
    });

    LauncherSurface {
        root,
        entry,
        on_refresh,
        panel_spring,
        open,
    }
}
