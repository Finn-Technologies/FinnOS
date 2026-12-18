//! 1:1 Figma full-screen Apps Launcher (`144:169` Apps - New).
//!
//! Geometry:
//! - Blurred dark iridescent backdrop (`apps.png`) + `#00000066` scrim
//! - Top bar at `y=100`, `gap: 25px`:
//!   - User avatar pill (`92x44`, blue gradient circular avatar + live username)
//!   - Search pill (`300x44`, `"Search or ask anything"`)
//!   - Power pill (`118x44`, Sleep / Restart / Power via `finn_session_client::power`)
//! - 9-column centered grid (`width: 856px`, `y=202`), `64x64` rounded-`14px` icons
//!   with subtle drop shadow, `16px` Fixel Display labels, `22ms` staggered spring entrance.

use crate::assets;
use finn_session_client::App;
use finn_ui::{
    glass::rounded_rect_path,
    media, preferences,
    spring::{Spring, SpringController, GRID_DELAY_MS, GRID_STAGGER_MS},
};
use gtk::{
    gdk, gdk_pixbuf::Pixbuf, glib, prelude::*, Align, Box, DrawingArea, Entry, EventBox, Grid,
    Label, Orientation, Overlay, ScrolledWindow, Widget,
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
    pub user_pill: Widget,
    pub search_pill: Widget,
    pub power_pill: Widget,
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

    pub fn top_pills(&self) -> [&Widget; 3] {
        [&self.user_pill, &self.search_pill, &self.power_pill]
    }
}

fn launcher_icon(icon_file: &str) -> Option<Pixbuf> {
    let pb = assets::app_icon_pixbuf(icon_file, 64)?;
    media::clip_rounded_pixbuf(&pb, 14.0).or(Some(pb))
}

fn make_tile(
    app: &App,
    index: usize,
    selected_idx: Rc<Cell<usize>>,
    on_launch: Rc<dyn Fn(String)>,
) -> TileEntry {
    let eb = EventBox::new();
    eb.set_visible_window(false);
    eb.set_size_request(86, 98);
    eb.set_tooltip_text(Some(&app.name));
    eb.add_events(
        gdk::EventMask::ENTER_NOTIFY_MASK
            | gdk::EventMask::LEAVE_NOTIFY_MASK
            | gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK,
    );

    let col = Box::new(Orientation::Vertical, 8);
    col.set_halign(Align::Center);
    col.set_valign(Align::Start);

    let pb = launcher_icon(&app.icon);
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

        if let Some(ref pix) = pb {
            let iw = f64::from(pix.width()).max(1.0);
            let ih = f64::from(pix.height()).max(1.0);
            let fit = (64.0 / iw.max(ih)).min(1.0);

            cr.save().ok();
            cr.translate(cw * 0.5, ch * 0.5);
            cr.scale(s * fit, s * fit);

            // Soft drop shadow beneath rounded 64x64 tile.
            rounded_rect_path(cr, -31.0, -29.0, 62.0, 62.0, 14.0);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.28 * alpha);
            let _ = cr.fill();

            cr.translate(-iw * 0.5, -ih * 0.5);
            cr.set_source_pixbuf(pix, 0.0, 0.0);
            let _ = cr.paint_with_alpha(alpha);
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });

    let label = Label::new(Some(&app.name));
    label.set_max_width_chars(10);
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
    let sel_e = selected_idx.clone();
    eb.connect_enter_notify_event(move |_, _| {
        hv_e.set(true);
        sel_e.set(index);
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

    // Full-screen blurred dark backdrop (`apps.png` + #00000066 scrim).
    let backdrop_pb = assets::load_embedded_png(assets::APPS_BACKDROP_PNG);
    let bg = DrawingArea::new();
    let prog_bg = progress.clone();
    bg.connect_draw(move |w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        let a = prog_bg.get().clamp(0.0, 1.0);
        if let Some(ref pb) = backdrop_pb {
            assets::paint_cover(cr, pb, width, height, a);
        }
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.40 * a);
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

    // Foreground container with top bar at y=100 and 9-column grid at y=202.
    let content = Box::new(Orientation::Vertical, 0);
    content.set_halign(Align::Fill);
    content.set_valign(Align::Fill);

    let top_bar = Box::new(Orientation::Horizontal, 25);
    top_bar.set_halign(Align::Center);
    top_bar.set_margin_top(100);

    // User avatar pill (92x44)
    let user_pill = EventBox::new();
    user_pill.set_visible_window(false);
    user_pill.set_size_request(92, 44);
    let user_row = Box::new(Orientation::Horizontal, 10);
    user_row.set_size_request(92, 44);
    user_row.set_app_paintable(true);
    let prog_u = progress.clone();
    user_row.connect_draw(move |w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        let a = prog_u.get().clamp(0.0, 1.0);
        assets::paint_glass_surface(cr, 0.0, 0.0, width, height, 22.0, true, true, a);
        assets::paint_avatar(cr, 22.0, height * 0.5, 30.0);
        glib::Propagation::Proceed
    });
    let username = glib::user_name();
    let user_lbl = Label::new(username.to_str());
    user_lbl.set_margin_start(44);
    user_lbl.set_margin_end(12);
    user_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    user_lbl.set_max_width_chars(10);
    user_lbl.style_context().add_class("shell-dark");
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
        assets::paint_glass_surface(cr, 0.0, 0.0, width, height, 22.0, true, true, a);
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            "launcher-search-ico",
            assets::SVG_SEARCH,
            12.0,
            (height - 20.0) * 0.5,
            20,
            (255, 255, 255, (235.0 * a) as u8),
        );
        glib::Propagation::Proceed
    });
    let entry = Entry::new();
    entry.set_has_frame(false);
    entry.set_placeholder_text(Some("Search or ask anything"));
    entry.set_margin_start(40);
    entry.set_margin_end(14);
    entry.style_context().add_class("shell-entry");
    entry.style_context().add_class("shell-dark");
    search_bg.pack_start(&entry, true, true, 0);
    search_pill.add(&search_bg);
    top_bar.pack_start(&search_pill, false, false, 0);

    // Power pill (118x44): Sleep / Restart / Shut down
    let power_pill = EventBox::new();
    power_pill.set_visible_window(false);
    power_pill.set_size_request(118, 44);
    let power_row = Box::new(Orientation::Horizontal, 0);
    power_row.set_size_request(118, 44);
    power_row.set_homogeneous(true);
    power_row.set_app_paintable(true);
    let prog_p = progress.clone();
    power_row.connect_draw(move |w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        let a = prog_p.get().clamp(0.0, 1.0);
        assets::paint_glass_surface(cr, 0.0, 0.0, width, height, 22.0, true, true, a);
        glib::Propagation::Proceed
    });

    let status_lbl = Label::new(None);
    status_lbl.set_halign(Align::Center);
    status_lbl.set_height_request(58);
    status_lbl.style_context().add_class("shell-launcher-status");

    for (name, verb, svg_id, svg_bytes) in [
        ("Sleep", "suspend", "pwr-moon", assets::SVG_MOON),
        ("Restart", "reboot", "pwr-restart", assets::SVG_RESTART),
        ("Shut down", "poweroff", "pwr-power", assets::SVG_POWER),
    ] {
        let btn = DrawingArea::new();
        btn.set_size_request(36, 44);
        btn.set_tooltip_text(Some(name));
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
                cw * 0.5 - 10.0,
                ch * 0.5 - 10.0,
                20,
                (255, 255, 255, 240),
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
                dialog.add_button(name, gtk::ResponseType::Accept);
                dialog.set_default_response(gtk::ResponseType::Cancel);
                let accepted = dialog.run() == gtk::ResponseType::Accept;
                dialog.close();
                if accepted {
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

    // 9-column grid anchored at y=202 (100 top + 44 bar + 58 status = 202px!)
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
    grid.set_width_request(856);
    grid.set_column_spacing(10);
    grid.set_row_spacing(16);
    grid.set_column_homogeneous(true);
    scroll.add(&grid);
    content.pack_start(&scroll, true, true, 0);

    root.add_overlay(&content);

    let tiles: Rc<RefCell<Vec<TileEntry>>> = Rc::new(RefCell::new(Vec::new()));
    let selected_idx = Rc::new(Cell::new(0usize));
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
                    let is_sel = idx as usize == sel.get();
                    item.focused.set(is_sel);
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
                spacer.set_width_request(86);
                grid.attach(&spacer, pad, 0, 1, 1);
            }
            if !matched.is_empty() && sel.get() >= matched.len() {
                sel.set(0);
            }
            for (pos, item) in list.iter().filter(|t| matched.contains(&t.app.id)).enumerate() {
                item.focused.set(!q.is_empty() && pos == sel.get());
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
            let next = ((rect.width() - 40) / 96).clamp(3, 9);
            if cols.replace(next) != next {
                pop(false);
            }
        }
    });

    entry.connect_changed({
        let pop = populate.clone();
        let sel = selected_idx.clone();
        move |_| {
            sel.set(0);
            pop(false);
        }
    });

    entry.connect_activate({
        let filt = filtered_ids.clone();
        let sel = selected_idx.clone();
        let launch = launch_app.clone();
        move |_| {
            let list = filt.borrow();
            if let Some(id) = list.get(sel.get()).or_else(|| list.first()) {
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
            match ev.keyval() {
                gdk::keys::constants::Escape => {
                    close_k();
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::Right if len > 0 => {
                    sel.set((sel.get() + 1).min(len - 1));
                    pop(false);
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::Left if len > 0 => {
                    sel.set(sel.get().saturating_sub(1));
                    pop(false);
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::Down if len > 0 => {
                    sel.set((sel.get() + c).min(len - 1));
                    pop(false);
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::Up if len > 0 => {
                    sel.set(sel.get().saturating_sub(c));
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
            let sel_c = sel.clone();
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
                            "flourish",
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
                            .enumerate()
                            .map(|(i, app)| make_tile(&app, i, sel_c.clone(), launch_c.clone()))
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
        user_pill: user_pill.upcast(),
        search_pill: search_pill.upcast(),
        power_pill: power_pill.upcast(),
        entry,
        on_refresh,
        panel_spring,
        open,
    }
}
