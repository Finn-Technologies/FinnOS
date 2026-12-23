//! v6 UI shell: custom Cairo chrome, overlays, panels and terminal wiring.

use std::{cell::{Cell, RefCell}, rc::Rc, time::Instant};

use finn_ui::glass::{rounded_rect_path, GlassWindow};
use gtk::{cairo, gdk, glib, prelude::*, Align, Box, DrawingArea, Orientation};

use crate::{
    config,
    fetch,
    render::{self, text_mono, text_ui, text_mono_vcenter, text_ui_vcenter, fill_round, stroke_round, draw_icon, draw_tab_icon, brand_mark, ui_width, mono_width, truncate_ui, truncate_mono},
    state::{AppState, MenuEntry, OverlayState, TabDrag},
    system,
    terminal,
    theme::{self, Rgb},
};

fn cfg_rgb(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, color: Rgb, a: f64) {
    fill_round(cr, x, y, w, h, 0.0, color, a);
}

fn top_round_path(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.move_to(x + r, y);
    cr.line_to(x + w - r, y);
    cr.arc(x + w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.line_to(x + w, y + h);
    cr.line_to(x, y + h);
    cr.line_to(x, y + r);
    cr.arc(x + r, y + r, r, std::f64::consts::PI, std::f64::consts::PI * 1.5);
    cr.close_path();
}

fn bottom_round_path(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w * 0.5).min(h * 0.5);
    cr.move_to(x, y);
    cr.line_to(x + w, y);
    cr.line_to(x + w, y + h - r);
    cr.arc(x + w - r, y + h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
    cr.line_to(x + r, y + h);
    cr.arc(x + r, y + h - r, r, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
    cr.close_path();
}

pub fn build_app(glass: &GlassWindow, start_dir: std::path::PathBuf) -> Rc<RefCell<AppState>> {
    let root_overlay = gtk::Overlay::new();
    let root_box = Box::new(Orientation::Vertical, 0);

    let header = DrawingArea::new();
    header.set_size_request(-1, 48);
    header.set_hexpand(true);
    header.set_can_focus(true);
    header.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK
        | gdk::EventMask::POINTER_MOTION_MASK | gdk::EventMask::KEY_PRESS_MASK
        | gdk::EventMask::BUTTON1_MOTION_MASK);

    let status = DrawingArea::new();
    status.set_size_request(-1, 28);
    status.set_hexpand(true);

    let content_holder = Box::new(Orientation::Horizontal, 0);
    content_holder.set_hexpand(true);
    content_holder.set_vexpand(true);

    let rail = DrawingArea::new();
    rail.set_size_request(236, -1);
    rail.set_halign(Align::Start);
    rail.set_valign(Align::Fill);
    rail.set_margin_bottom(28);
    rail.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK
        | gdk::EventMask::POINTER_MOTION_MASK | gdk::EventMask::BUTTON1_MOTION_MASK);

    let overlay_canvas = DrawingArea::new();
    overlay_canvas.set_hexpand(true);
    overlay_canvas.set_vexpand(true);
    overlay_canvas.set_halign(Align::Fill);
    overlay_canvas.set_valign(Align::Fill);
    overlay_canvas.set_can_focus(true);
    overlay_canvas.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK
        | gdk::EventMask::POINTER_MOTION_MASK | gdk::EventMask::KEY_PRESS_MASK | gdk::EventMask::SCROLL_MASK);

    let controls = DrawingArea::new();
    controls.set_size_request(116, 42);
    controls.set_halign(Align::End);
    controls.set_valign(Align::Start);
    controls.set_margin_top(6);
    controls.set_margin_end(4);
    controls.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::POINTER_MOTION_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
    controls.set_no_show_all(true);
    overlay_canvas.set_no_show_all(true);

    let cfg = config::Config::load();
    let schemes = theme::load_schemes_for(&cfg);
    let font_family = if config::valid_font_family(&cfg.font_family) {
        cfg.font_family.trim().to_owned()
    } else { config::preferred_mono_font() };
    let font_size = cfg.font_size as f64;
    let mut cfg = cfg;
    cfg.font_family = font_family.clone();
    let fetch_info = fetch::collect(&schemes.get(cfg.color_scheme.max(0) as usize).unwrap_or(&schemes[0]));
    let initial_split_ratio = cfg.split_ratio;
    let window = glass.window().clone();
    let state = AppState {
        config: cfg,
        schemes,
        font_family: font_family.clone(),
        font_size,
        tabs: Vec::new(),
        tab_icons: std::collections::HashMap::new(),
        active_id: 0,
        next_id: 1,
        split_left: None,
        split_right: None,
        broadcast: false,
        window,
        root_overlay,
        root_box,
        header,
        rail,
        status,
        content_holder,
        overlay_canvas,
        overlay: OverlayState::None,
        menu_hover: None,
        font_menu_open: false,
        scheme_page: 0,
        prev_font: if font_family == config::hacker_mono_font() { config::preferred_mono_font() } else { font_family.clone() },
        toasts: Vec::new(),
        fetch_info,
        status_data: RefCell::new(crate::state::StatusData::default()),
        cpu: system::CpuSampler::new(),
        editing_tab: None,
        edit_text: String::new(),
        pending_paste: None,
        allow_close: false,
        start_dir,
        rain_tick: 0,
        split_ratio: initial_split_ratio,
        drag_tab: None,
        anim_running: Cell::new(false),
        rail_hover: None,
        tab_slide: std::collections::HashMap::new(),
        overlay_toggles: std::collections::HashMap::new(),
        controls: controls.clone(),
        last_shortcut: None,
        settings_window: None,
        reopen_settings: false,
        search_focus_tick: 0,
        last_bell: false,
        started: Instant::now(),
        vertical_box: None,
        right_col: None,
    };
    let app = Rc::new(RefCell::new(state));

    {
        let s = app.borrow();
        let root = s.root_box.clone();
        let header = s.header.clone();
        let content_holder = s.content_holder.clone();
        let status = s.status.clone();
        let content_row = Box::new(Orientation::Horizontal, 0);
        content_row.set_vexpand(true);
        content_row.set_hexpand(true);
        content_row.pack_start(&content_holder, true, true, 0);
        root.pack_start(&header, false, false, 0);
        root.pack_start(&content_row, true, true, 0);
        root.pack_start(&status, false, false, 0);
    }

    finn_ui::theme();
    // theme() is idempotent; do not re-run per build.

    setup_header(&app);
    setup_rail(&app);
    setup_status(&app);
    setup_controls(&app);
    setup_overlay(&app);

    {
        let root_overlay = app.borrow().root_overlay.clone();
        let root_box = app.borrow().root_box.clone();
        let rail = app.borrow().rail.clone();
        let controls = app.borrow().controls.clone();
        let overlay_canvas = app.borrow().overlay_canvas.clone();
        root_overlay.add(&root_box);
        root_overlay.add_overlay(&rail);
        root_overlay.add_overlay(&controls);
        root_overlay.add_overlay(&overlay_canvas);
        root_overlay.set_overlay_pass_through(&rail, false);
        root_overlay.set_overlay_pass_through(&controls, false);
        root_overlay.set_overlay_pass_through(&overlay_canvas, true);
    }

    connect_window_events(&app);
    apply_layout(&app, false);
    app
}

pub(crate) fn apply_layout(app: &Rc<RefCell<AppState>>, resize: bool) {
    let (vertical, show_status) = {
        let s = app.borrow();
        (s.config.tab_position == "vertical", s.config.show_status_bar)
    };
    {
        let s = app.borrow();
        s.header.set_visible(!vertical);
        s.controls.set_visible(vertical);
        s.rail.set_visible(vertical);
        s.rail.set_margin_bottom(if show_status { 28 } else { 0 });
        s.status.set_visible(show_status);
        s.content_holder.set_margin_start(if vertical { 236 } else { 0 });
    }
    app.borrow().header.queue_draw();
    app.borrow().rail.queue_draw();
    app.borrow().controls.queue_draw();
    app.borrow().status.queue_draw();
    if resize { terminal::resize_all(app); }
    app.borrow().queue_draw_all();
}

fn sync_overlay(app: &Rc<RefCell<AppState>>) {
    if !matches!(app.borrow().overlay, OverlayState::Appearance) {
        app.borrow_mut().font_menu_open = false;
    }
    let (visible, pass, focus) = {
        let s = app.borrow();
        let active = !matches!(s.overlay, OverlayState::None);
        let broadcast = s.is_split() && s.broadcast;
        (active || !s.toasts.is_empty() || broadcast, !active, active)
    };
    if !matches!(app.borrow().overlay, OverlayState::None) {
        let (hovered, rail) = {
            let mut s = app.borrow_mut();
            let hovered = s.rail_hover.is_some();
            s.rail_hover = None;
            (hovered, s.rail.clone())
        };
        if hovered { rail.queue_draw(); }
    }
    let (canvas, root) = { let s = app.borrow(); (s.overlay_canvas.clone(), s.root_overlay.clone()) };
    canvas.set_visible(visible);
    root.set_overlay_pass_through(&canvas, pass);
    if focus { canvas.grab_focus(); }
    canvas.queue_draw();
}

pub(crate) fn kick_anim(app: &Rc<RefCell<AppState>>) {
    if app.borrow().anim_running.replace(true) { return; }
    let a = app.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
        let (panes, drag_pending, toasts_active, toast_changed) = {
            let mut s = a.borrow_mut();
            let mut activated = false;
            if let Some(d) = &mut s.drag_tab {
                if !d.active && d.started.elapsed().as_secs_f64() >= 0.28 {
                    d.active = true; activated = true;
                }
            }
            let now = Instant::now();
            let before = s.toasts.len();
            s.toasts.retain(|t| t.expires > now);
            let removed = before != s.toasts.len();
            let toasts = s.toasts.iter().any(|t| t.started.elapsed().as_secs_f64() < 0.25 || t.expires.saturating_duration_since(now).as_secs_f64() < 0.28);
            let drag_pending = s.drag_tab.as_ref().map(|d| !d.active).unwrap_or(false) || activated;
            (s.tabs.clone(), drag_pending, toasts, removed)
        };
        let mut scrolled = false;
        for pane in &panes { if terminal::tick_scroll(pane) { scrolled = true; } }
        if drag_pending {
            let s = a.borrow();
            s.header.queue_draw();
            s.rail.queue_draw();
        }
        if toasts_active || toast_changed {
            let (canvas, visible) = { let s = a.borrow(); (s.overlay_canvas.clone(), s.overlay_canvas.is_visible()) };
            if !visible { sync_overlay(&a); } else { canvas.queue_draw(); }
        }
        let busy = {
            let mut s = a.borrow_mut();
            s.tab_slide.retain(|_, (_, t)| t.elapsed().as_secs_f64() < 0.17);
            s.overlay_toggles.retain(|_, (_, _, t)| t.elapsed().as_secs_f64() < 0.18);
            let slides = !s.tab_slide.is_empty();
            let toggling = !s.overlay_toggles.is_empty();
            if slides { s.header.queue_draw(); s.rail.queue_draw(); }
            if toggling { let c = s.overlay_canvas.clone(); c.queue_draw(); }
            let scroll_busy = s.tabs.iter().any(|p| p.borrow().scroll_anim);
            let pending = s.drag_tab.as_ref().map(|d| !d.active).unwrap_or(false);
            let toasts = s.toasts.iter().any(|t| t.started.elapsed().as_secs_f64() < 0.25 || t.expires.saturating_duration_since(Instant::now()).as_secs_f64() < 0.28);
            scroll_busy || pending || toasts || scrolled || slides || toggling
        };
        if busy { glib::ControlFlow::Continue } else {
            a.borrow().anim_running.set(false);
            let wake = { let s = a.borrow(); s.toasts.iter().map(|t| (t.expires.saturating_duration_since(Instant::now()).as_secs_f64() - 0.28).max(0.0)).fold(f64::INFINITY, f64::min) };
            if wake.is_finite() {
                let delay = (wake.max(0.01) * 1000.0) as u64;
                let a2 = a.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(delay.max(10)), move || { kick_anim(&a2); });
            }
            glib::ControlFlow::Break
        }
    });
}

pub fn start(app: &Rc<RefCell<AppState>>) {
    {
        let mut s = app.borrow_mut();
        s.config.save();
        s.config.save_runtime_theme();
    }
    apply_layout(app, false);
    add_tab(app);
    focus_active(app);
    update_status(app);
    sync_overlay(app);
    if app.borrow().config.fetch_extended {
        open_fetch_extended(app);
    }
    {
        let a = app.clone();
        let path = config::terminal_conf_path();
        let last: Rc<std::cell::Cell<Option<std::time::SystemTime>>> = Rc::new(std::cell::Cell::new(
            std::fs::metadata(&path).ok().and_then(|m| m.modified().ok())
        ));
        glib::timeout_add_local(std::time::Duration::from_millis(700), move || {
            let mt = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok());
            if mt != last.get() {
                last.set(mt);
                if mt.is_some() {
                    reload_config_from_disk(&a, false);
                }
            }
            glib::ControlFlow::Continue
        });
    }

    {
        let a = app.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(125), move || {
            let animate = {
                let s = a.borrow();
                let hacker = s.current_scheme().is_hacker();
                hacker || s.config.rain_all_themes
                    || (s.config.effects_all_themes && (s.config.hacker_wanderband || s.config.hacker_glitch))
            };
            if animate {
                {
                    let mut s = a.borrow_mut();
                    s.rain_tick = s.rain_tick.wrapping_add(1);
                }
                let panes: Vec<_> = a.borrow().tabs.clone();
                for pane in panes {
                    let mut p = pane.borrow_mut();
                    p.rain_tick = p.rain_tick.wrapping_add(1);
                    p.area.queue_draw();
                }
                let ov = a.borrow().overlay_canvas.clone();
                if ov.is_visible() { ov.queue_draw(); }
            }
            glib::ControlFlow::Continue
        });
    }
    {
        let a = app.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(530), move || {
            let (blink, hacker) = { let s = a.borrow(); (s.config.cursor_blink, s.current_scheme().is_hacker()) };
            let panes: Vec<_> = a.borrow().tabs.clone();
            for pane in panes {
                let mut p = pane.borrow_mut();
                if blink {
                    if p.has_focus {
                        p.cursor_on = !p.cursor_on;
                        if hacker {
                            p.area.queue_draw();
                        } else {
                            let (cx, cy, cw, ch) = {
                                let g = p.grid.borrow();
                                (p.pad_x + g.cursor_x as f64 * p.metrics.cw, p.pad_y + g.cursor_y as f64 * p.metrics.ch, p.metrics.cw, p.metrics.ch)
                            };
                            p.area.queue_draw_area((cx - 4.0) as i32, (cy - 2.0) as i32, (cw + 10.0).ceil() as i32, (ch + 10.0).ceil() as i32);
                        }
                    }
                } else if !p.cursor_on { p.cursor_on = true; p.area.queue_draw(); }
            }
            glib::ControlFlow::Continue
        });
    }
    {
        let a = app.clone();
        glib::timeout_add_seconds_local(1, move || {
            update_status(&a);
            let now = Instant::now();
            let has_toasts = { let mut s = a.borrow_mut(); let before = s.toasts.len(); s.toasts.retain(|t| t.expires > now); before != s.toasts.len() };
            if has_toasts { sync_overlay(&a); }
            glib::ControlFlow::Continue
        });
    }
}

pub fn update_status(app: &Rc<RefCell<AppState>>) {
    let cpu = app.borrow_mut().cpu.sample();
    let (mu, mt, mp) = system::mem_info();
    let (_du, _dt, dp) = system::disk_info();
    let (l1, _l2, _l3) = system::load_avg();
    let gpu = system::gpu_usage();
    let time = system::local_time();
    let elapsed = app.borrow().started.elapsed().as_secs_f32();
    let exit = app.borrow().active_pane().and_then(|p| *p.borrow().exit_code.borrow());
    let sd = crate::state::StatusData {
        cpu, mem_used: mu, mem_total: mt, mem_pct: mp, disk_pct: dp, gpu,
        load: l1, time,
        exit,
        cmd_text: format!("{:.1} s · exit {}", elapsed, exit.unwrap_or(0)),
        cmd_ok: exit.unwrap_or(0) == 0,
    };
    *app.borrow().status_data.borrow_mut() = sd;
    app.borrow().status.queue_draw();
}

pub(crate) fn open_config_in_tab(app: &Rc<RefCell<AppState>>, path: &std::path::Path) {
    {
        let mut s = app.borrow_mut();
        s.split_left = None;
        s.split_right = None;
        s.broadcast = false;
    }
    add_tab(app);
    let raw = path.to_string_lossy();
    let quoted = format!("'{}'", raw.replace('\'', "'\\''"));
    let cmd = format!("nano -- {quoted}\n");
    let pane = app.borrow().active_pane();
    if let Some(p) = pane {
        terminal::write_input(app, &p, cmd.as_bytes());
    }
}

pub fn add_tab(app: &Rc<RefCell<AppState>>) {
    let id = { let mut s = app.borrow_mut(); let id = s.next_id; s.next_id += 1; id };
    let cwd = app.borrow().active_pane().and_then(|p| {
        let b = p.borrow();
        let osc = b.grid.borrow().pwd().to_owned();
        if let Some(path) = osc.strip_prefix("file://").and_then(|s| s.strip_prefix("localhost")).or_else(|| osc.strip_prefix("file://")) {
            let decoded = path.replace("%20", " ");
            let p = std::path::PathBuf::from(decoded);
            if p.is_dir() { return Some(p); }
        }
        b.pty.as_ref().and_then(|pty| pty.cwd())
    });
    let pane = terminal::new_pane_at(app, id, cwd);
    { let mut s = app.borrow_mut(); s.tabs.push(pane); s.active_id = id; let icon = s.config.tab_icon.clone(); s.tab_icons.insert(id, icon); }
    show_active(app);
    refresh_tabs(app);
    focus_active(app);
}

pub fn refresh_tabs(app: &Rc<RefCell<AppState>>) {
    let (window, title) = {
        let s = app.borrow();
        let title = s.active_pane().map(|p| p.borrow().title.clone()).unwrap_or_else(|| "Terminal".into());
        (s.window.clone(), title)
    };
    if !title.is_empty() {
        window.set_title(&format!("{title} — Terminal"));
    }
    let s = app.borrow();
    s.header.queue_draw();
    s.rail.queue_draw();
    s.status.queue_draw();
}

fn select_tab(app: &Rc<RefCell<AppState>>, id: u64) {
    let changed = { let mut s = app.borrow_mut(); if s.active_id == id { false } else { s.active_id = id; true } };
    if changed {
        if let Some(area) = app.borrow().tab_by_id(id).map(|p| p.borrow().area.clone()) {
            if app.borrow().drag_tab.is_none() { area.grab_focus(); }
        }
        refresh_tabs(app);
        show_active(app);
        app.borrow().queue_draw_all();
        let search_open = matches!(app.borrow().overlay, OverlayState::Search { .. });
        if search_open { update_search(app); }
    }
}

fn show_active(app: &Rc<RefCell<AppState>>) {
    let (content, tabs, sl, sr, active_id, split_ratio) = {
        let s = app.borrow();
        (s.content_holder.clone(), s.tabs.clone(), s.split_left, s.split_right, s.active_id, s.config.split_ratio.clamp(0.15, 0.85))
    };
    for tab in &tabs {
        let area = tab.borrow().area.clone();
        if let Some(parent) = area.parent() {
            if let Some(c) = parent.downcast_ref::<gtk::Container>() { c.remove(&area); }
        }
    }
    let kids: Vec<gtk::Widget> = content.children();
    for k in kids { content.remove(&k); }
    let left = sl.and_then(|id| tabs.iter().find(|t| t.borrow().id == id).cloned());
    let right = sr.and_then(|id| tabs.iter().find(|t| t.borrow().id == id).cloned());
    if let (Some(left), Some(right)) = (left, right) {
        if left.borrow().id != right.borrow().id {
            let paned = gtk::Paned::new(Orientation::Horizontal);
            paned.set_hexpand(true);
            paned.set_vexpand(true);
            paned.set_wide_handle(false);
            paned.style_context().add_class("term-split");
            let css = gtk::CssProvider::new();
            if css.load_from_data(b"paned.term-split { background-color: transparent; } paned.term-split > separator { min-width: 2px; background-color: rgba(255,255,255,0.13); background-image: none; border: none; }").is_ok() {
                paned.style_context().add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
            }
            let la = left.borrow().area.clone();
            let ra = right.borrow().area.clone();
            paned.pack1(&la, true, true);
            paned.pack2(&ra, true, true);
            let inited = Rc::new(Cell::new(false));
            paned.connect_size_allocate(move |p, alloc| {
                if !inited.replace(true) { p.set_position((alloc.width() as f64 * split_ratio) as i32); }
            });
            paned.set_position(520);
            content.pack_start(&paned, true, true, 0);
            paned.show_all();
            la.show(); ra.show();
            return;
        }
    }
    if let Some(tab) = tabs.iter().find(|t| t.borrow().id == active_id).cloned() {
        let area = tab.borrow().area.clone();
        content.pack_start(&area, true, true, 0);
        area.show();
    }
}

pub fn focus_active(app: &Rc<RefCell<AppState>>) {
    if !matches!(app.borrow().overlay, OverlayState::None) { return; }
    if let Some(area) = app.borrow().active_pane().map(|p| p.borrow().area.clone()) { area.grab_focus(); }
}

fn request_close_tab(app: &Rc<RefCell<AppState>>, id: u64) {
    let (count, confirm) = { let s = app.borrow(); (s.tabs.len(), s.config.close_confirm) };
    if count <= 1 {
        if confirm { show_close_last_tab_alert(app); }
        else { app.borrow_mut().allow_close = true; let w = app.borrow().window.clone(); w.close(); }
        return;
    }
    let search_open = matches!(app.borrow().overlay, OverlayState::Search { .. });
    {
        let mut s = app.borrow_mut();
        let Some(pos) = s.tabs.iter().position(|t| t.borrow().id == id) else { return };
        let removed = s.tabs.remove(pos);
        if let Some(src) = removed.borrow().fd_source.borrow_mut().take() { src.remove(); }
        if s.active_id == id {
            let next = s.tabs.get(pos.min(s.tabs.len().saturating_sub(1))).map(|t| t.borrow().id).unwrap_or(0);
            s.active_id = next;
        }
        if s.split_left == Some(id) || s.split_right == Some(id) {
            s.split_left = None; s.split_right = None; s.broadcast = false;
        }
    }
    if search_open { update_search(app); }
    refresh_tabs(app);
    show_active(app);
    focus_active(app);
    terminal::resize_all(app);
    sync_overlay(app);
}

fn close_other_tabs(app: &Rc<RefCell<AppState>>, keep_id: u64) {
    let removed = {
        let mut s = app.borrow_mut();
        let Some(keep) = s.tabs.iter().find(|t| t.borrow().id == keep_id).cloned() else { return };
        let mut removed = Vec::new();
        for t in s.tabs.drain(..) { if t.borrow().id != keep_id { removed.push(t); } }
        s.tabs = vec![keep];
        s.active_id = keep_id;
        s.split_left = None; s.split_right = None; s.broadcast = false;
        removed
    };
    for t in removed { if let Some(src) = t.borrow().fd_source.borrow_mut().take() { src.remove(); } }
    refresh_tabs(app);
    show_active(app);
    focus_active(app);
    terminal::resize_all(app);
    sync_overlay(app);
}

pub fn toggle_split(app: &Rc<RefCell<AppState>>) {
    if app.borrow().is_split() {
        {
            let mut s = app.borrow_mut();
            s.split_left = None; s.split_right = None; s.broadcast = false; s.config.broadcast = false; s.config.save();
        }
        show_active(app);
        terminal::resize_all(app);
        refresh_tabs(app);
        focus_active(app);
        sync_overlay(app);
        return;
    }
    if app.borrow().tabs.len() < 2 { add_tab(app); }
    let (active, ids) = { let s = app.borrow(); (s.active_id, s.tabs.iter().map(|t| t.borrow().id).collect::<Vec<_>>()) };
    let right = ids.iter().copied().find(|id| *id != active).unwrap_or(active);
    {
        let mut s = app.borrow_mut();
        s.split_left = Some(active); s.split_right = Some(right);
        s.config.broadcast = s.broadcast;
    }
    show_active(app);
    terminal::resize_all(app);
    refresh_tabs(app);
    focus_active(app);
    sync_overlay(app);
}

pub fn toggle_broadcast(app: &Rc<RefCell<AppState>>) {
    let (on, has_split) = {
        let mut s = app.borrow_mut();
        let has = s.is_split();
        if has { s.broadcast = !s.broadcast; }
        let on = s.broadcast; s.config.broadcast = on; s.config.save();
        (on, has)
    };
    if has_split { notify(app, if on { "Broadcast on" } else { "Broadcast off" }, if on { "Input goes to both panes" } else { "Input stays in one pane" }, "broadcast"); }
    else { sync_overlay(app); }
    refresh_tabs(app);
}

fn switch_tab(app: &Rc<RefCell<AppState>>, delta: isize) {
    let (ids, active) = { let s = app.borrow(); if s.tabs.len() <= 1 { return; } (s.tabs.iter().map(|t| t.borrow().id).collect::<Vec<_>>(), s.active_id) };
    let Some(pos) = ids.iter().position(|id| *id == active) else { return };
    let len = ids.len() as isize;
    select_tab(app, ids[((pos as isize + delta).rem_euclid(len)) as usize]);
}

pub fn zoom_font(app: &Rc<RefCell<AppState>>, delta: i32) {
    { let mut s = app.borrow_mut(); let next = (s.config.font_size + delta).clamp(10, 28); if next == s.config.font_size { return; } s.config.font_size = next; s.font_size = next as f64; s.config.save(); }
    terminal::resize_all(app);
    app.borrow().queue_draw_all();
    redraw_settings(app);
}

pub(crate) fn set_scheme(app: &Rc<RefCell<AppState>>, idx: i32) {
    let mut font_changed = false;
    {
        let mut s = app.borrow_mut();
        if s.config.color_scheme == idx { return; }
        let was_hacker = s.current_scheme().is_hacker();
        s.config.color_scheme = idx;
        let sch = s.current_scheme();
        let hacker = sch.is_hacker();
        if hacker && !was_hacker {
            if s.font_family != config::hacker_mono_font() {
                s.prev_font = s.font_family.clone();
                s.font_family = config::hacker_mono_font();
                s.config.font_family = s.font_family.clone();
                font_changed = true;
            }
        } else if !hacker && was_hacker && s.font_family == config::hacker_mono_font() {
            let restore = if s.prev_font.is_empty() { config::preferred_mono_font() } else { s.prev_font.clone() };
            s.font_family = restore.clone();
            s.config.font_family = restore;
            font_changed = true;
        }
        s.fetch_info = fetch::collect(&sch);
        s.config.save();
        s.config.save_runtime_theme();
    }
    let _ = font_changed;
    terminal::resize_all(app);
    app.borrow().queue_draw_all();
    redraw_settings(app);
    let scheme_name = app.borrow().current_scheme().name;
    notify(app, "Theme changed", &scheme_name, "theme");
}

pub(crate) fn set_font_family(app: &Rc<RefCell<AppState>>, family: &str) {
    {
        let mut s = app.borrow_mut();
        if s.font_family == family { return; }
        if !s.current_scheme().is_hacker() { s.prev_font = family.to_owned(); }
        s.font_family = family.to_owned();
        s.config.font_family = family.to_owned();
        s.config.save();
    }
    terminal::resize_all(app);
    app.borrow().queue_draw_all();
    redraw_settings(app);
}

pub(crate) fn reload_config_from_disk(app: &Rc<RefCell<AppState>>, notify_user: bool) {
    let fresh = config::Config::load();
    let mut layout_changed = false;
    let mut scheme_changed = false;
    let mut changed = false;
    {
        let mut s = app.borrow_mut();
        let old = s.config.clone();
        let family = if config::valid_font_family(&fresh.font_family) {
            fresh.font_family.trim().to_owned()
        } else { config::preferred_mono_font() };
        let mut next = fresh;
        next.font_family = family.clone();
        if next != old || s.font_family != family || (s.font_size - next.font_size as f64).abs() > 0.01 {
            layout_changed = old.tab_position != next.tab_position || old.show_status_bar != next.show_status_bar;
            scheme_changed = old.color_scheme != next.color_scheme;
            s.font_family = family;
            s.font_size = next.font_size as f64;
            s.config = next;
            s.schemes = crate::theme::load_schemes_for(&s.config);
            s.broadcast = s.config.broadcast;
            changed = true;
        }
    }
    if !changed { return; }
    if layout_changed {
        apply_layout(app, true);
    } else {
        terminal::resize_all(app);
    }
    if scheme_changed {
        app.borrow().config.save_runtime_theme();
    }
    refresh_fetch(app);
    app.borrow().queue_draw_all();
    redraw_settings(app);
    let appearance_open = matches!(app.borrow().overlay, OverlayState::Appearance);
    if appearance_open {
        app.borrow().overlay_canvas.queue_draw();
    }
    if notify_user {
        notify(app, "Config reloaded", "finn-terminal.conf", "refresh-cw");
    }
}

pub(crate) fn refresh_fetch(app: &Rc<RefCell<AppState>>) {
    {
        let mut s = app.borrow_mut();
        let sch = s.current_scheme();
        s.fetch_info = fetch::collect(&sch);
    }
    let panes: Vec<_> = app.borrow().tabs.clone();
    for pane in panes { terminal::refresh_fetch_pane(app, &pane); }
    app.borrow().queue_draw_all();
}

pub(crate) fn open_fetch_extended(app: &Rc<RefCell<AppState>>) {
    app.borrow_mut().overlay = OverlayState::FetchExtended;
    sync_overlay(app);
}

pub fn notify(app: &Rc<RefCell<AppState>>, title: &str, detail: &str, kind: &str) {
    app.borrow_mut().notify(title, detail, kind);
    sync_overlay(app);
    kick_anim(app);
}

pub fn show_paste_dialog(app: &Rc<RefCell<AppState>>, lines: usize) {
    app.borrow_mut().overlay = OverlayState::PasteGuard { lines };
    sync_overlay(app);
}

fn show_close_last_tab_alert(app: &Rc<RefCell<AppState>>) {
    let a = app.clone();
    app.borrow_mut().overlay = OverlayState::Alert {
        title: "Close the last tab?".into(),
        body: "This is the last tab. Closing it will close FinnOS Terminal and end the running command.".into(),
        confirm: "Close Window".into(),
        danger: true,
        on_confirm: Rc::new(move || {
            a.borrow_mut().allow_close = true;
            let w = a.borrow().window.clone();
            w.close();
        }),
    };
    sync_overlay(app);
}

fn show_close_window_alert(app: &Rc<RefCell<AppState>>, tabs: usize, split: bool) {
    let a = app.clone();
    let body = if split {
        format!("{tabs} tabs and a split screen are open. Running shells will be closed.")
    } else {
        format!("{tabs} tabs are open. Running shells will be closed.")
    };
    app.borrow_mut().overlay = OverlayState::Alert {
        title: "Close terminal window?".into(), body, confirm: "Close window".into(), danger: true,
        on_confirm: Rc::new(move || { a.borrow_mut().allow_close = true; let w = a.borrow().window.clone(); w.close(); }),
    };
    sync_overlay(app);
}

pub(crate) fn close_overlay(app: &Rc<RefCell<AppState>>) {
    app.borrow_mut().overlay = OverlayState::None;
    app.borrow_mut().font_menu_open = false;
    sync_overlay(app);
    focus_active(app);
    if app.borrow().reopen_settings {
        app.borrow_mut().reopen_settings = false;
        if let Some(w) = app.borrow().settings_window.clone() { w.window.show_all(); w.window.deiconify(); w.window.present(); }
    }
}

fn redraw_settings(app: &Rc<RefCell<AppState>>) {
    if let Some(w) = app.borrow().settings_window.clone() { w.queue_draw(); }
}

struct TabRect {
    id: u64,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    close: Option<(f64, f64, f64, f64)>,
}

struct HeaderLayout {
    brand: (f64, f64, f64, f64),
    tabs: Vec<TabRect>,
    add: Option<(f64, f64, f64, f64)>,
    refresh: (f64, f64, f64, f64),
    split: (f64, f64, f64, f64),
    clear: (f64, f64, f64, f64),
    overflow: (f64, f64, f64, f64),
    controls: (f64, f64, f64, f64),
}

fn header_layout(cr: &cairo::Context, app: &AppState, width: f64) -> HeaderLayout {
    let vertical = app.config.tab_position == "vertical";
    let mut tabs = Vec::new();
    if !vertical {
        let mut x = 49.0;
        let n = app.tabs.len();
        let avail = (width - 294.0 - 49.0).max(120.0);
        let ideals: Vec<f64> = app.tabs.iter().map(|pane| {
            let p = pane.borrow();
            let active = p.id == app.active_id;
            let title = if p.title.is_empty() { "Shell".to_owned() } else { p.title.clone() };
            let tw = mono_width(cr, &app.font_family, &title, 12.5, if active { 600 } else { 400 });
            let pad = if active { 12.0 } else { 10.0 };
            let icon_w = if app.config.tab_show_icons && app.tab_icon(p.id) != "none" { 20.0 } else { 0.0 };
            pad + icon_w + tw + if active { 10.0 + 12.0 } else { 0.0 } + pad
        }).collect();
        let total: f64 = ideals.iter().sum::<f64>() + if n > 1 { 4.0 * (n as f64 - 1.0) } else { 0.0 };
        let cap = if total > avail && n > 0 { ((avail - if n > 1 { 4.0 * (n as f64 - 1.0) } else { 0.0 }) / n as f64).max(72.0) } else { f64::INFINITY };
        for (pane, ideal) in app.tabs.iter().zip(ideals.iter()) {
            let p = pane.borrow();
            let active = p.id == app.active_id;
            let pad = if active { 12.0 } else { 10.0 };
            let w = ideal.min(cap);
            let close = if active { Some((x + w - pad - 12.0, 18.0, 12.0, 12.0)) } else { None };
            tabs.push(TabRect { id: p.id, x, y: 7.0, w, h: 34.0, close });
            x += w + 4.0;
        }
    }
    let add_x = tabs.last().map(|t| t.x + t.w + 4.0).unwrap_or(49.0);
    HeaderLayout {
        brand: (17.0, 14.0, 20.0, 20.0),
        tabs,
        add: if vertical { None } else { Some((add_x, 10.0, 28.0, 28.0)) },
        refresh: (width - 282.0, 9.0, 30.0, 30.0),
        split: (width - 248.0, 9.0, 30.0, 30.0),
        overflow: (width - 214.0, 9.0, 30.0, 30.0),
        clear: (width - 180.0, 9.0, 54.0, 30.0),
        controls: (width - 116.0, 8.0, 100.0, 32.0),
    }
}

fn hit(r: (f64, f64, f64, f64), x: f64, y: f64) -> bool {
    x >= r.0 && y >= r.1 && x <= r.0 + r.2 && y <= r.1 + r.3
}

fn temp_cr() -> Option<(cairo::ImageSurface, cairo::Context)> {
    let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, 8, 8).ok()?;
    let cr = cairo::Context::new(&surf).ok()?;
    (surf, cr).into()
}

fn draw_header(cr: &cairo::Context, app: &AppState, width: f64, height: f64) {
    let sch = app.current_scheme();
    let ch = &sch.chrome;
    let layout = header_layout(cr, app, width);

    let (fill, fa) = ch.title_fill;
    top_round_path(cr, 0.0, 0.0, width, height, 18.0);
    let (r, g, b) = fill.f();
    let grad = cairo::LinearGradient::new(0.0, 0.0, 0.0, height);
    grad.add_color_stop_rgba(0.0, r, g, b, fa);
    grad.add_color_stop_rgba(1.0, r * 0.94, g * 0.94, b * 0.94, fa);
    let _ = cr.set_source(&grad);
    let _ = cr.fill(); cr.new_path();
    let (sr, sg, sb) = ch.title_stroke.0.f();
    cr.set_source_rgba(sr, sg, sb, ch.title_stroke.1);
    cr.set_line_width(1.0);
    top_round_path(cr, 0.5, 0.5, width - 1.0, height - 1.0, 17.5);
    let _ = cr.stroke(); cr.new_path();
    { let (c, a) = ch.hairline; cfg_rgb(cr, 0.0, 47.0, width, 1.0, c, a); }

    let vertical = app.config.tab_position == "vertical";
    if !vertical {
        brand_mark(cr, layout.brand.0, layout.brand.1, layout.brand.2, ch, 1.0);
        for tab in layout.tabs.iter() {
            let pane = match app.tab_by_id(tab.id) { Some(p) => p, None => continue };
            let p = pane.borrow();
            let active = tab.id == app.active_id;
            let dragging = app.drag_tab.as_ref().map(|d| d.active && d.id == tab.id).unwrap_or(false);
            let dx = tab_slide_offset(app, tab.id);
            cr.save().ok();
            cr.translate(dx, if dragging { -1.0 } else { 0.0 });
            if active {
                if dragging {
                    for i in 0..3 {
                        let s = 1.0 + i as f64 * 1.5;
                        fill_round(cr, tab.x - s * 0.4, tab.y + 2.0 + i as f64 * 1.2, tab.w + s * 0.8, tab.h, 10.0 + s * 0.4, Rgb::hex(0x000000), 0.055 - i as f64 * 0.012);
                    }
                }
                let (f, a) = (ch.tab_active_fill, if ch.light { 0.98 } else { 1.0 });
                fill_round(cr, tab.x, tab.y, tab.w, tab.h, 10.0, f, a);
                stroke_round(cr, tab.x + 0.5, tab.y + 0.5, tab.w - 1.0, tab.h - 1.0, 10.0, ch.tab_active_stroke.0, ch.tab_active_stroke.1, 1.0);
            }
            let pad = if active { 12.0 } else { 10.0 };
            let text_color = if active { ch.tab_active_text } else { ch.tab_inactive_text };
            let mut tx = tab.x + pad;
            if app.config.tab_show_icons {
                let icon = app.tab_icon(p.id);
                if icon != "none" {
                    draw_tab_icon(cr, &icon, tab.x + pad, tab.y + 10.0, 14.0, if active { sch.accent } else { ch.tab_inactive_text }, if active { 0.95 } else { 0.85 });
                    tx += 20.0;
                }
            }
            let right_reserve = pad + if active { 22.0 } else { 0.0 };
            let max_tw = (tab.x + tab.w - right_reserve - tx).max(12.0);
            let title = if p.title.is_empty() { "Shell".to_owned() } else { p.title.clone() };
            if app.editing_tab == Some(tab.id) {
                fill_round(cr, tab.x + 2.0, tab.y + 2.0, tab.w - 4.0, tab.h - 4.0, 8.0, if ch.light { Rgb::hex(0xFFFFFF) } else { sch.panel }, 1.0);
                stroke_round(cr, tab.x + 2.5, tab.y + 2.5, tab.w - 5.0, tab.h - 5.0, 8.0, sch.accent, 0.9, 1.0);
                let edit = truncate_mono(cr, &app.font_family, &format!("{}▏", app.edit_text), 12.5, 500, (tab.w - 16.0).max(20.0));
                text_mono_vcenter(cr, &app.font_family, tab.x + 10.0, tab.y + tab.h * 0.5, &edit, 12.5, 500, ch.ink, 1.0, "left");
            } else {
                let label = truncate_mono(cr, &app.font_family, &title, 12.5, if active { 600 } else { 400 }, max_tw);
                text_mono_vcenter(cr, &app.font_family, tx, tab.y + tab.h * 0.5, &label, 12.5, if active { 600 } else { 400 }, text_color, 1.0, "left");
            }
            if let Some(cl) = tab.close {
                draw_icon(cr, "x", cl.0, cl.1, cl.2, if ch.light { Rgb::hex(0x525A67) } else { ch.dim }, 0.9);
            }
            if let Some((state, pct)) = &p.progress {
                use crate::vt::ProgressState;
                let track_x = tab.x + pad;
                let track_w = (tab.w - pad * 2.0).max(8.0);
                let track_y = tab.y + tab.h - 4.0;
                match state {
                    ProgressState::Indeterminate => {
                        let phase = (app.started.elapsed().as_secs_f64() * 0.6).fract();
                        let chunk = (track_w * 0.3).max(6.0);
                        let x = track_x + (track_w - chunk) * phase;
                        fill_round(cr, track_x, track_y, track_w, 2.0, 1.0, ch.status_track, 0.55);
                        fill_round(cr, x, track_y, chunk, 2.0, 1.0, sch.accent, 0.95);
                    }
                    ProgressState::Pause => {
                        fill_round(cr, track_x, track_y, track_w, 2.0, 1.0, ch.status_track, 0.35);
                    }
                    ProgressState::Error => {
                        fill_round(cr, track_x, track_y, track_w, 2.0, 1.0, ch.status_bad, 0.95);
                    }
                    ProgressState::Set | ProgressState::Remove => {
                        let frac = (pct.unwrap_or(0) as f64 / 100.0).clamp(0.0, 1.0);
                        fill_round(cr, track_x, track_y, track_w, 2.0, 1.0, ch.status_track, 0.35);
                        if frac > 0.0 {
                            fill_round(cr, track_x, track_y, (track_w * frac).max(2.0), 2.0, 1.0, sch.accent, 0.95);
                        }
                    }
                }
            }
            cr.restore().ok();
        }
        if let Some(a) = layout.add {
            draw_icon(cr, "plus", a.0 + 6.5, a.1 + 6.5, 15.0, ch.icon, 0.95);
        }
    }

    let icon = ch.icon;
    draw_icon(cr, "refresh-cw", layout.refresh.0 + 7.0, layout.refresh.1 + 7.0, 16.0, icon, 0.95);
    if app.is_split() {
        fill_round(cr, layout.split.0, layout.split.1, layout.split.2, layout.split.3, 9.0, if ch.light { Rgb::hex(0xFFFFFF) } else { Rgb::hex(0xFFFFFF) }, if ch.light { 0.62 } else { 0.10 });
    }
    draw_icon(cr, "columns-2", layout.split.0 + 7.0, layout.split.1 + 7.0, 16.0, if app.is_split() { sch.accent } else { icon }, 0.95);
    text_ui_vcenter(cr, layout.clear.0 + 27.0, layout.clear.1 + 15.0, "Clear", 12.5, 500, icon, 1.0, "center");
    draw_icon(cr, "more-horizontal", layout.overflow.0 + 7.0, layout.overflow.1 + 7.0, 16.0, icon, 0.95);

    let c = layout.controls;
    draw_window_controls(cr, c.0, c.1, c.2, c.3, ch);
    let _ = &sch;
}

fn draw_window_controls(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, ch: &crate::theme::Chrome) {
    fill_round(cr, x, y, w, h, 11.0, ch.control_fill.0, ch.control_fill.1);
    stroke_round(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 11.0, ch.control_stroke.0, ch.control_stroke.1, 1.0);
    draw_icon(cr, "minus", x + 12.5, y + 8.5, 15.0, ch.control_icon, 0.95);
    draw_icon(cr, "maximize-2", x + 40.5, y + 8.5, 15.0, ch.control_icon, 0.95);
    draw_icon(cr, "x", x + 68.5, y + 8.5, 15.0, ch.control_icon, 0.95);
}

fn setup_controls(app: &Rc<RefCell<AppState>>) {
    {
        let a = app.clone();
        app.borrow().controls.connect_draw(move |w, cr| {
            let s = a.borrow();
            let sch = s.current_scheme();
            draw_window_controls(cr, 4.0, 2.0, 100.0, 32.0, &sch.chrome);
            let _ = w;
            glib::Propagation::Proceed
        });
    }
    {
        let a = app.clone();
        app.borrow().controls.connect_button_press_event(move |_, ev| {
            let (x, y) = ev.position();
            if ev.button() == 1 && x >= 4.0 && x <= 104.0 && y >= 2.0 && y <= 34.0 {
                let third = (x - 4.0) / (100.0 / 3.0);
                let win = a.borrow().window.clone();
                if third < 1.0 { win.iconify(); }
                else if third < 2.0 { if win.is_maximized() { win.unmaximize(); } else { win.maximize(); } }
                else { win.close(); }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    {
        let a = app.clone();
        app.borrow().controls.connect_button_release_event(move |_, _| {
            let win = a.borrow().window.clone();
            let _ = win;
            glib::Propagation::Proceed
        });
    }
}


fn setup_header(app: &Rc<RefCell<AppState>>) {
    {
        let a = app.clone();
        app.borrow().header.connect_draw(move |_w, cr| {
            let (w, h) = { let s = a.borrow(); (f64::from(s.header.allocated_width()), f64::from(s.header.allocated_height())) };
            let s = a.borrow();
            draw_header(cr, &s, w, h);
            glib::Propagation::Proceed
        });
    }
    {
        let a = app.clone();
        app.borrow().header.connect_button_press_event(move |w, ev| {
            let width = f64::from(w.allocated_width());
            let (x, y) = ev.position();
            let button = ev.button();
            let surface_cr = temp_cr();
            let Some((_surf, cr)) = surface_cr else { return glib::Propagation::Proceed };
            let layout = { let s = a.borrow(); header_layout(&cr, &s, width) };
            if button == 1 && ev.event_type() == gdk::EventType::DoubleButtonPress {
                for tab in &layout.tabs {
                    if hit((tab.x, tab.y, tab.w, tab.h), x, y) {
                        let title = a.borrow().tab_by_id(tab.id).map(|p| p.borrow().title.clone()).unwrap_or_default();
                        let mut s = a.borrow_mut();
                        s.editing_tab = Some(tab.id); s.edit_text = title; s.drag_tab = None;
                        drop(s);
                        w.grab_focus(); w.queue_draw();
                        return glib::Propagation::Stop;
                    }
                }
            }
            if button == 3 {
                for tab in &layout.tabs {
                    if hit((tab.x, tab.y, tab.w, tab.h), x, y) {
                        show_tab_menu(&a, tab.id, tab.x, 52.0);
                        return glib::Propagation::Stop;
                    }
                }
            }
            if button == 2 {
                for tab in &layout.tabs {
                    if hit((tab.x, tab.y, tab.w, tab.h), x, y) {
                        request_close_tab(&a, tab.id);
                        return glib::Propagation::Stop;
                    }
                }
            }
            if button == 1 {
                for tab in &layout.tabs {
                    if let Some(cl) = tab.close {
                        if hit(cl, x, y) { request_close_tab(&a, tab.id); return glib::Propagation::Stop; }
                    }
                    if hit((tab.x, tab.y, tab.w, tab.h), x, y) {
                        start_tab_drag(&a, tab.id, false, x, y);
                        select_tab(&a, tab.id);
                        return glib::Propagation::Stop;
                    }
                }
                if hit(layout.brand, x, y) { show_main_menu(&a, 12.0, 52.0); return glib::Propagation::Stop; }
                if let Some(add) = layout.add { if hit(add, x, y) { add_tab(&a); return glib::Propagation::Stop; } }
                if hit(layout.refresh, x, y) { refresh_fetch(&a); return glib::Propagation::Stop; }
                if hit(layout.split, x, y) { toggle_split(&a); return glib::Propagation::Stop; }
                if hit(layout.clear, x, y) {
                    let active = a.borrow().active_pane();
                    if let Some(p) = active { terminal::clear_screen(&a, &p); }
                    return glib::Propagation::Stop;
                }
                if hit(layout.overflow, x, y) {
                    show_overflow_menu(&a, layout.overflow.0 + 30.0 - 4.0, 52.0);
                    return glib::Propagation::Stop;
                }
                let c = layout.controls;
                if hit(c, x, y) {
                    let third = (x - c.0) / (c.2 / 3.0);
                    let win = a.borrow().window.clone();
                    if third < 1.0 { win.iconify(); }
                    else if third < 2.0 { if win.is_maximized() { win.unmaximize(); } else { win.maximize(); } }
                    else { win.close(); }
                    return glib::Propagation::Stop;
                }
                if a.borrow().editing_tab.is_some() {
                    commit_rename(&a);
                    return glib::Propagation::Stop;
                }
                let win = a.borrow().window.clone();
                let (rx, ry) = ev.root();
                win.begin_move_drag(1, rx as i32, ry as i32, ev.time());
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    {
        let a = app.clone();
        app.borrow().header.connect_key_press_event(move |_, ev| {
            if a.borrow().editing_tab.is_none() { return glib::Propagation::Proceed; }
            if handle_rename_key(&a, ev) { glib::Propagation::Stop } else { glib::Propagation::Proceed }
        });
    }
    {
        let a = app.clone();
        app.borrow().header.connect_motion_notify_event(move |_, ev| {
            let (x, y) = ev.position();
            update_tab_drag(&a, x, y);
            glib::Propagation::Proceed
        });
    }
    {
        let a = app.clone();
        app.borrow().header.connect_button_release_event(move |_, _| {
            end_tab_drag(&a);
            glib::Propagation::Stop
        });
    }
}

fn tab_slide_offset(app: &AppState, id: u64) -> f64 {
    app.tab_slide.get(&id).map(|(delta, started)| {
        let e = (started.elapsed().as_secs_f64() / 0.16).clamp(0.0, 1.0);
        *delta * (1.0 - (1.0 - e) * (1.0 - e))
    }).unwrap_or(0.0)
}

fn start_tab_drag(app: &Rc<RefCell<AppState>>, id: u64, vertical: bool, x: f64, y: f64) {
    app.borrow_mut().drag_tab = Some(TabDrag {
        id, vertical, start_x: x, start_y: y, x, y, started: Instant::now(), active: false,
    });
    kick_anim(app);
}

fn update_tab_drag(app: &Rc<RefCell<AppState>>, x: f64, y: f64) {
    let Some((id, vertical, sx, sy, started, was_active)) = ({
        let s = app.borrow();
        s.drag_tab.as_ref().map(|d| (d.id, d.vertical, d.start_x, d.start_y, d.started, d.active))
    }) else { return };
    let dist = ((x - sx).powi(2) + (y - sy).powi(2)).sqrt();
    let mut active = was_active;
    if !active {
        if dist > 6.0 || (started.elapsed().as_secs_f64() >= 0.28 && dist < 16.0) {
            active = true;
        }
    }
    if active {
        let target = if vertical {
            let s = app.borrow();
            let layout = rail_layout(&s, f64::from(s.rail.allocated_height()));
            let len = s.tabs.len();
            let t = layout.tabs.iter().position(|tab| y < tab.y + tab.h * 0.5).unwrap_or(layout.tabs.len().saturating_sub(1));
            t.min(len.saturating_sub(1))
        } else {
            let Some((_surf, cr)) = temp_cr() else { return };
            let s = app.borrow();
            let layout = header_layout(&cr, &s, f64::from(s.header.allocated_width()));
            let len = s.tabs.len();
            let t = layout.tabs.iter().position(|tab| x < tab.x + tab.w * 0.5).unwrap_or(layout.tabs.len().saturating_sub(1));
            t.min(len.saturating_sub(1))
        };
        let mut changed = false;
        let now = Instant::now();
        let old_pos: std::collections::HashMap<u64, f64> = if vertical {
            let s = app.borrow();
            let layout = rail_layout(&s, f64::from(s.rail.allocated_height()));
            layout.tabs.iter().map(|tab| (tab.id, tab.y)).collect()
        } else {
            let Some((_surf, cr)) = temp_cr() else { return };
            let s = app.borrow();
            let layout = header_layout(&cr, &s, f64::from(s.header.allocated_width()));
            layout.tabs.iter().map(|tab| (tab.id, tab.x)).collect()
        };
        {
            let mut s = app.borrow_mut();
            if let Some(cur) = s.tabs.iter().position(|t| t.borrow().id == id) {
                let tgt = target.min(s.tabs.len().saturating_sub(1));
                if cur != tgt {
                    let item = s.tabs.remove(cur);
                    s.tabs.insert(tgt, item);
                    changed = true;
                }
            }
            if changed {
                let new_pos: std::collections::HashMap<u64, f64> = if vertical {
                    rail_layout(&s, f64::from(s.rail.allocated_height())).tabs.iter().map(|tab| (tab.id, tab.y)).collect()
                } else if let Some((_surf, cr)) = temp_cr() {
                    header_layout(&cr, &s, f64::from(s.header.allocated_width())).tabs.iter().map(|tab| (tab.id, tab.x)).collect()
                } else { std::collections::HashMap::new() };
                s.tab_slide.clear();
                for (tid, old) in old_pos {
                    if let Some(new) = new_pos.get(&tid) {
                        if (old - new).abs() > 0.5 { s.tab_slide.insert(tid, (old - new, now)); }
                    }
                }
            }
            if let Some(d) = &mut s.drag_tab { d.active = true; d.x = x; d.y = y; }
        }
        if changed { refresh_tabs(app); kick_anim(app); }
        else { app.borrow().header.queue_draw(); app.borrow().rail.queue_draw(); }
    } else {
        if let Some(d) = &mut app.borrow_mut().drag_tab { d.x = x; d.y = y; }
    }
}

fn end_tab_drag(app: &Rc<RefCell<AppState>>) {
    let Some((was_active, was_drag)) = app.borrow_mut().drag_tab.take().map(|d| (d.active, true)) else { return };
    let _ = was_drag;
    if was_active {
        refresh_tabs(app);
    }
    app.borrow().header.queue_draw();
    app.borrow().rail.queue_draw();
    focus_active(app);
}

fn handle_rename_key(app: &Rc<RefCell<AppState>>, ev: &gdk::EventKey) -> bool {
    use gdk::keys::constants as k;
    let key = ev.keyval();
    match key {
        k::Return | k::KP_Enter => { commit_rename(app); true }
        k::Escape => { app.borrow_mut().editing_tab = None; app.borrow().header.queue_draw(); app.borrow().rail.queue_draw(); focus_active(app); true }
        k::BackSpace => { app.borrow_mut().edit_text.pop(); app.borrow().header.queue_draw(); app.borrow().rail.queue_draw(); true }
        _ => {
            if let Some(ch) = key.to_unicode() {
                if !ch.is_control() {
                    app.borrow_mut().edit_text.push(ch);
                    app.borrow().header.queue_draw(); app.borrow().rail.queue_draw();
                    return true;
                }
            }
            false
        }
    }
}

fn commit_rename(app: &Rc<RefCell<AppState>>) {
    let editing = app.borrow_mut().editing_tab.take();
    let Some(id) = editing else { return };
    let text = app.borrow().edit_text.trim().to_owned();
    if let Some(pane) = app.borrow().tab_by_id(id) {
        if !text.is_empty() { let mut p = pane.borrow_mut(); p.title = text; p.renamed = true; }
    }
    app.borrow().header.queue_draw();
    app.borrow().rail.queue_draw();
    focus_active(app);
}

struct RailTab {
    id: u64,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    close: Option<(f64, f64, f64, f64)>,
}

struct RailLayout {
    tabs: Vec<RailTab>,
    new_tab: (f64, f64, f64, f64),
    buttons: [(f64, f64, f64, f64); 5],
}

fn rail_layout(app: &AppState, height: f64) -> RailLayout {
    let footer_h = 28.0;
    let row_y = height - footer_h - 12.0 - 34.0;
    let buttons = [
        (18.0, row_y, 36.0, 34.0),
        (59.0, row_y, 36.0, 34.0),
        (100.0, row_y, 36.0, 34.0),
        (141.0, row_y, 36.0, 34.0),
        (182.0, row_y, 36.0, 34.0),
    ];
    let new_tab = (12.0, row_y - 46.0, 212.0, 38.0);
    let tabs_start = 64.0;
    let tabs_limit = (new_tab.1 - 10.0).max(tabs_start + 42.0);
    let max_tabs = (((tabs_limit - tabs_start) / 42.0).floor() as usize).max(1);
    let mut tabs = Vec::new();
    let mut y = tabs_start;
    for (i, pane) in app.tabs.iter().enumerate() {
        if i >= max_tabs { break; }
        let p = pane.borrow();
        let active = p.id == app.active_id;
        let close = if active { Some((12.0 + 212.0 - 10.0 - 12.0, y + 14.0, 12.0, 12.0)) } else { None };
        tabs.push(RailTab { id: p.id, x: 12.0, y, w: 212.0, h: 40.0, close });
        y += 42.0;
    }
    RailLayout { tabs, new_tab, buttons }
}

fn top_left_round_path(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w).min(h);
    cr.move_to(x + r, y);
    cr.line_to(x + w, y);
    cr.line_to(x + w, y + h);
    cr.line_to(x, y + h);
    cr.line_to(x, y + r);
    cr.arc(x + r, y + r, r, std::f64::consts::PI, std::f64::consts::PI * 1.5);
    cr.close_path();
}

fn draw_rail(cr: &cairo::Context, app: &AppState, width: f64, height: f64) {
    let sch = app.current_scheme();
    let ch = &sch.chrome;
    cr.save().ok();
    top_left_round_path(cr, 0.0, 0.0, width, height, 18.0);
    cr.clip();
    let (fill, fa) = ch.title_fill;
    let (r, g, b) = fill.f();
    let grad = cairo::LinearGradient::new(0.0, 0.0, 0.0, height);
    grad.add_color_stop_rgba(0.0, r, g, b, fa);
    grad.add_color_stop_rgba(1.0, r * 0.94, g * 0.94, b * 0.94, fa);
    let _ = cr.set_source(&grad);
    cr.rectangle(0.0, 0.0, width, height);
    let _ = cr.fill(); cr.new_path();
    { let (c, a) = ch.hairline; cfg_rgb(cr, width - 1.0, 0.0, 1.0, height, c, a); }
    brand_mark(cr, 18.0, 16.0, 22.0, ch, 1.0);
    text_ui_vcenter(cr, 50.0, 27.0, "Tabs", 15.0, 600, ch.ink, 1.0, "left");
    let count = app.tabs.len();
    fill_round(cr, 196.0, 18.0, 24.0, 20.0, 6.0, Rgb::hex(0xFFFFFF), if ch.light { 0.55 } else { 0.10 });
    text_mono_vcenter(cr, &app.font_family, 208.0, 28.0, &count.to_string(), 11.0, 500, ch.dim, 1.0, "center");
    let layout = rail_layout(app, height);
    for tab in &layout.tabs {
        let Some(pane) = app.tab_by_id(tab.id) else { continue };
        let p = pane.borrow();
        let active = tab.id == app.active_id;
        let dragging = app.drag_tab.as_ref().map(|d| d.active && d.id == tab.id).unwrap_or(false);
        let dy = tab_slide_offset(app, tab.id);
        cr.save().ok();
        cr.translate(0.0, dy + if dragging { -1.0 } else { 0.0 });
        if active {
            if dragging {
                for i in 0..3 {
                    let s = 1.0 + i as f64 * 1.5;
                    fill_round(cr, tab.x - s * 0.3, tab.y + 2.0 + i as f64 * 1.2, tab.w + s * 0.6, tab.h, 10.0 + s * 0.3, Rgb::hex(0x000000), 0.05 - i as f64 * 0.011);
                }
            }
            fill_round(cr, tab.x, tab.y, tab.w, tab.h, 10.0, ch.tab_active_fill, if ch.light { 0.98 } else { 1.0 });
            stroke_round(cr, tab.x + 0.5, tab.y + 0.5, tab.w - 1.0, tab.h - 1.0, 10.0, ch.tab_active_stroke.0, ch.tab_active_stroke.1, 1.0);
        }
        let text_color = if active { ch.tab_active_text } else { ch.tab_inactive_text };
        let icon = app.tab_icon(tab.id);
        let show_icon = app.config.tab_show_icons && icon != "none";
        if show_icon {
            draw_tab_icon(cr, &icon, tab.x + 10.0, tab.y + 12.5, 15.0, if active { sch.accent } else { text_color }, if active { 0.95 } else { 0.85 });
        }
        let tx = tab.x + if show_icon { 34.0 } else { 12.0 };
        let max_tw = (tab.x + tab.w - if active { 34.0 } else { 12.0 } - tx).max(16.0);
        let title = if app.editing_tab == Some(tab.id) { format!("{}▏", app.edit_text) } else { p.title.clone() };
        let title = truncate_mono(cr, &app.font_family, &title, 12.5, if active { 600 } else { 400 }, max_tw);
        text_mono_vcenter(cr, &app.font_family, tx, tab.y + tab.h * 0.5, &title, 12.5, if active { 600 } else { 400 }, text_color, 1.0, "left");
        if let Some(cl) = tab.close {
            draw_icon(cr, "x", cl.0, cl.1, cl.2, if ch.light { Rgb::hex(0x525A67) } else { ch.dim }, 0.9);
        }
        cr.restore().ok();
    }
    // Thick New tab button
    let nt = layout.new_tab;
    fill_round(cr, nt.0, nt.1, nt.2, nt.3, 11.0, ch.control_fill.0, ch.control_fill.1);
    stroke_round(cr, nt.0 + 0.5, nt.1 + 0.5, nt.2 - 1.0, nt.3 - 1.0, 11.0, if ch.light { Rgb::hex(0xFFFFFF) } else { ch.control_stroke.0 }, if ch.light { 0.95 } else { ch.control_stroke.1 }, 1.0);
    draw_icon(cr, "plus", nt.0 + 14.0, nt.1 + 11.0, 16.0, sch.accent, 0.95);
    text_ui_vcenter(cr, nt.0 + 38.0, nt.1 + nt.3 * 0.5, "New tab", 13.0, 600, ch.ink, 1.0, "left");
    // Icon-only controls: Split, Refresh, Clear, More, Settings
    let icons = ["columns-2", "refresh-cw", "trash", "more-horizontal", "sliders-horizontal"];
    let names = ["Split screen", "Refresh fetch", "Clear terminal", "More actions", "Settings"];
    for (i, rect) in layout.buttons.iter().enumerate() {
        let (bx, by, bw, bh) = *rect;
        let hovered = app.rail_hover == Some(i);
        let is_active = i == 0 && app.is_split();
        if hovered || is_active {
            fill_round(cr, bx, by, bw, bh, 9.0, if is_active { sch.accent } else { ch.control_fill.0 }, if is_active { 0.14 } else { 0.16 });
            stroke_round(cr, bx + 0.5, by + 0.5, bw - 1.0, bh - 1.0, 9.0, if is_active { sch.accent } else { ch.control_stroke.0 }, if is_active { 0.38 } else { 0.24 }, 1.0);
        }
        let col = if is_active { sch.accent } else { ch.icon };
        draw_icon(cr, icons[i], bx + (bw - 16.0) * 0.5, by + (bh - 16.0) * 0.5, 16.0, col, if hovered || is_active { 1.0 } else { 0.82 });
    }
    // Hover tooltip
    if let Some(i) = app.rail_hover {
        if let Some(rect) = layout.buttons.get(i) {
            let label = names[i];
            let tw = ui_width(cr, label, 11.0, 500) + 18.0;
            let tx = (rect.0 + rect.2 * 0.5 - tw * 0.5).clamp(8.0, width - tw - 8.0);
            let ty = rect.1 - 30.0;
            fill_round(cr, tx + 1.0, ty + 2.0, tw, 24.0, 8.0, Rgb::hex(0x000000), 0.25);
            fill_round(cr, tx, ty, tw, 24.0, 8.0, if sch.is_hacker() { Rgb::hex(0x08140C) } else { Rgb::hex(0x101827) }, 0.98);
            stroke_round(cr, tx + 0.5, ty + 0.5, tw - 1.0, 23.0, 8.0, Rgb::hex(0xFFFFFF), 0.18, 1.0);
            text_ui_vcenter(cr, tx + tw * 0.5, ty + 12.0, label, 11.0, 500, Rgb::hex(0xF2F4F8), 1.0, "center");
        }
    }
    text_mono_vcenter(cr, &app.font_family, 18.0, height - 13.0, "FinnOS Terminal 1.1.0", 10.5, 400, ch.dim, 0.75, "left");
    cr.restore().ok();
}

fn setup_rail(app: &Rc<RefCell<AppState>>) {
    app.borrow().rail.set_can_focus(true);
    {
        let a = app.clone();
        app.borrow().rail.connect_draw(move |w, cr| {
            let (w, h) = { let s = a.borrow(); (f64::from(w.allocated_width()), f64::from(s.rail.allocated_height())) };
            let s = a.borrow();
            draw_rail(cr, &s, w, h);
            glib::Propagation::Proceed
        });
    }
    {
        let a = app.clone();
        app.borrow().rail.connect_button_press_event(move |w, ev| {
            let height = f64::from(w.allocated_height());
            let (x, y) = ev.position();
            if a.borrow().rail_hover.is_some() {
                a.borrow_mut().rail_hover = None;
                w.queue_draw();
            }
            let button = ev.button();
            let layout = { let s = a.borrow(); rail_layout(&s, height) };
            if button == 1 && ev.event_type() == gdk::EventType::DoubleButtonPress {
                for tab in &layout.tabs {
                    if hit((tab.x, tab.y, tab.w, tab.h), x, y) {
                        let title = a.borrow().tab_by_id(tab.id).map(|p| p.borrow().title.clone()).unwrap_or_default();
                        { let mut s = a.borrow_mut(); s.editing_tab = Some(tab.id); s.edit_text = title; s.drag_tab = None; }
                        w.grab_focus(); w.queue_draw();
                        return glib::Propagation::Stop;
                    }
                }
            }
            if button == 3 {
                for tab in &layout.tabs {
                    if hit((tab.x, tab.y, tab.w, tab.h), x, y) { show_tab_menu(&a, tab.id, tab.x, tab.y + tab.h + 4.0); return glib::Propagation::Stop; }
                }
            }
            if button == 2 {
                for tab in &layout.tabs {
                    if hit((tab.x, tab.y, tab.w, tab.h), x, y) { request_close_tab(&a, tab.id); return glib::Propagation::Stop; }
                }
            }
            if button == 1 {
                for tab in &layout.tabs {
                    if let Some(cl) = tab.close { if hit(cl, x, y) { request_close_tab(&a, tab.id); return glib::Propagation::Stop; } }
                    if hit((tab.x, tab.y, tab.w, tab.h), x, y) {
                        start_tab_drag(&a, tab.id, true, x, y);
                        select_tab(&a, tab.id);
                        return glib::Propagation::Stop;
                    }
                }
                if hit(layout.new_tab, x, y) { add_tab(&a); return glib::Propagation::Stop; }
                for (i, rect) in layout.buttons.iter().enumerate() {
                    if hit(*rect, x, y) {
                        match i {
                            0 => toggle_split(&a),
                            1 => refresh_fetch(&a),
                            2 => { let active = a.borrow().active_pane(); if let Some(p) = active { terminal::clear_screen(&a, &p); } }
                            3 => {
                                let width = { let s = a.borrow(); f64::from(s.window.allocated_width()).max(1120.0) };
                                show_overflow_menu(&a, 520.0f64.min(width - 16.0), (height - 330.0).max(52.0));
                            }
                            _ => open_settings(&a),
                        }
                        return glib::Propagation::Stop;
                    }
                }
                if x < 48.0 && y < 48.0 { show_main_menu(&a, 12.0, 52.0); return glib::Propagation::Stop; }
                if a.borrow().editing_tab.is_some() { commit_rename(&a); return glib::Propagation::Stop; }
                if y < 48.0 {
                    let win = a.borrow().window.clone();
                    let (rx, ry) = ev.root();
                    win.begin_move_drag(1, rx as i32, ry as i32, ev.time());
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    {
        let a = app.clone();
        app.borrow().rail.connect_motion_notify_event(move |w, ev| {
            let height = f64::from(w.allocated_height());
            let (x, y) = ev.position();
            let layout = { let s = a.borrow(); rail_layout(&s, height) };
            let hover = layout.buttons.iter().position(|r| hit(*r, x, y));
            let changed = { let mut s = a.borrow_mut(); let c = s.rail_hover != hover; s.rail_hover = hover; c };
            if changed { a.borrow().rail.queue_draw(); }
            update_tab_drag(&a, x, y);
            glib::Propagation::Proceed
        });
    }
    {
        let a = app.clone();
        app.borrow().rail.connect_leave_notify_event(move |_, _| {
            let changed = { let mut s = a.borrow_mut(); let c = s.rail_hover.is_some(); s.rail_hover = None; c };
            if changed { a.borrow().rail.queue_draw(); }
            glib::Propagation::Proceed
        });
    }
    {
        let a = app.clone();
        app.borrow().rail.connect_button_release_event(move |_, _| {
            end_tab_drag(&a);
            glib::Propagation::Stop
        });
    }
    {
        let a = app.clone();
        app.borrow().rail.connect_key_press_event(move |_, ev| {
            if a.borrow().editing_tab.is_none() { return glib::Propagation::Proceed; }
            if handle_rename_key(&a, ev) { glib::Propagation::Stop } else { glib::Propagation::Proceed }
        });
    }
}

fn draw_status(cr: &cairo::Context, app: &AppState, width: f64, height: f64) {
    let sch = app.current_scheme();
    let ch = &sch.chrome;
    let sd = app.status_data.borrow();
    bottom_round_path(cr, 0.0, 0.0, width, height, 18.0);
    let (r, g, b) = ch.status_bg.f();
    cr.set_source_rgba(r, g, b, 1.0);
    let _ = cr.fill(); cr.new_path();
    { let (c, a) = ch.status_hairline; cfg_rgb(cr, 0.0, 0.0, width, 1.0, c, a); }
    let cy = height * 0.5;
    let mut x = 14.0;
    let label_size = 10.5;
    let gap = 14.0;
    let draw_pair = |cr: &cairo::Context, x: &mut f64, label: &str, value: &str, vcolor: Rgb| {
        text_mono_vcenter(cr, &app.font_family, *x, cy, label, label_size, 400, ch.status_label, 1.0, "left");
        *x += mono_width(cr, &app.font_family, label, label_size, 400) + 5.0;
        text_mono_vcenter(cr, &app.font_family, *x, cy, value, label_size, 500, vcolor, 1.0, "left");
        *x += mono_width(cr, &app.font_family, value, label_size, 500) + gap;
    };
    if app.config.status_cpu {
        text_mono_vcenter(cr, &app.font_family, x, cy, "CPU", label_size, 400, ch.status_label, 1.0, "left");
        x += mono_width(cr, &app.font_family, "CPU", label_size, 400) + 5.0;
        let cv = format!("{:.0}%", sd.cpu);
        text_mono_vcenter(cr, &app.font_family, x, cy, &cv, label_size, 500, ch.status_value, 1.0, "left");
        x += mono_width(cr, &app.font_family, &cv, label_size, 500) + 5.0;
        fill_round(cr, x, cy - 2.0, 38.0, 4.0, 2.0, ch.status_track, 1.0);
        let fw = (38.0 * (sd.cpu.clamp(0.0, 100.0) / 100.0)).max(1.0);
        fill_round(cr, x, cy - 2.0, fw, 4.0, 2.0, ch.status_accent, 1.0);
        x += 38.0 + gap;
    }
    if app.config.status_ram {
        let v = format!("{:.1}/{:.0}", sd.mem_used, sd.mem_total);
        draw_pair(cr, &mut x, "RAM", &v, ch.status_value);
    }
    if app.config.status_disk {
        let v = format!("{:.0}%", sd.disk_pct);
        let color = if sd.disk_pct >= 85.0 { ch.status_bad } else { ch.status_value };
        draw_pair(cr, &mut x, "DISK", &v, color);
    }
    if app.config.status_gpu {
        let v = sd.gpu.map(|v| format!("{:.0}%", v)).unwrap_or_else(|| "n/a".into());
        draw_pair(cr, &mut x, "GPU", &v, ch.status_value);
    }
    // Right cluster
    let mut items: Vec<(String, Rgb, u16, f64)> = Vec::new();
    if app.config.status_cmd {
        items.push(("✓".into(), if sd.cmd_ok { ch.status_good } else { ch.status_bad }, 600, 5.0));
        items.push((sd.cmd_text.clone(), if sd.cmd_ok { ch.status_good } else { ch.status_bad }, 400, gap));
    }
    if app.config.status_load {
        items.push((format!("{:.2}", sd.load), ch.status_label, 400, gap));
    }
    if app.config.status_clock {
        items.push((sd.time.clone(), ch.status_value, 600, 0.0));
    }
    let mut total = 0.0;
    for (txt, _, w, g) in &items { total += mono_width(cr, &app.font_family, txt, label_size, *w) + g; }
    let mut rx = (width - 14.0 - total).max(x);
    for (txt, col, weight, g) in items {
        text_mono_vcenter(cr, &app.font_family, rx, cy, &txt, label_size, weight, col, 1.0, "left");
        rx += mono_width(cr, &app.font_family, &txt, label_size, weight) + g;
    }
}

fn setup_status(app: &Rc<RefCell<AppState>>) {
    {
        let a = app.clone();
        app.borrow().status.connect_draw(move |w, cr| {
            let s = a.borrow();
            draw_status(cr, &s, f64::from(w.allocated_width()), f64::from(w.allocated_height()));
            glib::Propagation::Proceed
        });
    }
}

const PANEL_DARK: u32 = 0x101827;

fn draw_toggle(cr: &cairo::Context, x: f64, y: f64, progress: f64, hacker: bool, light_theme: bool) {
    let t = progress.clamp(0.0, 1.0);
    let on_col = if hacker { Rgb::hex(0x39FF88) } else { Rgb::hex(0x007BFF) };
    let off_col = if light_theme { Rgb::hex(0xD5DAE3) } else { Rgb::hex(0xFFFFFF).mix(Rgb::hex(0x101827), 0.82) };
    let track = off_col.mix(on_col, t);
    fill_round(cr, x, y, 38.0, 22.0, 11.0, track, if light_theme { 1.0 } else { 0.45 + 0.55 * t });
    let knob_off = if light_theme { Rgb::hex(0xFFFFFF) } else { Rgb::hex(0x9FB0C9) };
    let knob_on = if hacker { Rgb::hex(0x051008) } else if light_theme { Rgb::hex(0xFFFFFF) } else { Rgb::hex(0xEDE9E1) };
    let knob = knob_off.mix(knob_on, t);
    let kx = x + 3.0 + 14.0 * t;
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.12);
    cr.arc(kx + 9.0, y + 11.6, 9.0, 0.0, std::f64::consts::TAU);
    let _ = cr.fill(); cr.new_path();
    let (r, g, b) = knob.f();
    cr.set_source_rgba(r, g, b, 1.0);
    cr.arc(kx + 9.0, y + 11.0, 9.0, 0.0, std::f64::consts::TAU);
    let _ = cr.fill(); cr.new_path();
}


fn draw_slider(cr: &cairo::Context, x: f64, y: f64, w: f64, frac: f64, color: Rgb, track: Rgb, track_a: f64) {
    fill_round(cr, x, y, w, 8.0, 4.0, track, track_a);
    let fw = (w * frac.clamp(0.0, 1.0)).max(0.0);
    if fw > 0.0 { fill_round(cr, x, y, fw, 8.0, 4.0, color, 1.0); }
    let tx = x + fw - 9.0;
    cr.set_source_rgb(1.0, 1.0, 1.0);
    cr.arc(tx + 9.0, y + 4.0, 9.0, 0.0, std::f64::consts::TAU);
    let _ = cr.fill(); cr.new_path();
}

fn wrap_lines(cr: &cairo::Context, text: &str, size: f64, weight: u16, max_w: f64) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let candidate = if cur.is_empty() { word.to_owned() } else { format!("{cur} {word}") };
        if ui_width(cr, &candidate, size, weight) > max_w && !cur.is_empty() {
            lines.push(cur);
            cur = word.to_owned();
        } else { cur = candidate; }
    }
    if !cur.is_empty() { lines.push(cur); }
    lines
}

fn overlay_toggle_progress(app: &AppState, id: &'static str, on: bool) -> f64 {
    if let Some((from, to, started)) = app.overlay_toggles.get(id).copied() {
        let t = (started.elapsed().as_secs_f64() / 0.16).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - t) * (1.0 - t);
        from + (to - from) * e
    } else if on { 1.0 } else { 0.0 }
}

fn start_overlay_toggle(app: &Rc<RefCell<AppState>>, id: &'static str, from: bool, to: bool) {
    app.borrow_mut().overlay_toggles.insert(id, (if from { 1.0 } else { 0.0 }, if to { 1.0 } else { 0.0 }, Instant::now()));
    kick_anim(app);
}

fn appearance_fonts() -> Vec<(String, String)> { config::font_options() }

fn draw_panel_segmented(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, labels: &[&str], selected: usize, light: bool, hacker: bool, ink: Rgb, dim: Rgb, accent: Rgb, border: Rgb) {
    fill_round(cr, x, y, w, h, 9.0, if light { Rgb::hex(0x0F141A) } else { Rgb::hex(0xFFFFFF) }, if light { 0.045 } else { 0.06 });
    stroke_round(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 9.0, border, if light { 0.10 } else { 0.13 }, 1.0);
    let n = labels.len().max(1) as f64;
    let inner_w = (w - 6.0) / n;
    for (i, label) in labels.iter().enumerate() {
        let sx = x + 3.0 + i as f64 * inner_w;
        let sel = i == selected;
        if sel {
            fill_round(cr, sx, y + 3.0, inner_w, h - 6.0, 7.0, accent, if hacker { 0.16 } else { 0.15 });
            stroke_round(cr, sx + 0.5, y + 3.5, inner_w - 1.0, h - 7.0, 7.0, accent, 0.55, 1.0);
        }
        text_ui_vcenter(cr, sx + inner_w * 0.5, y + h * 0.5, label, 11.5, 500, if sel { ink } else { dim }, if sel { 1.0 } else { 0.92 }, "center");
    }
}

fn draw_appearance_font_menu(cr: &cairo::Context, app: &AppState, px: f64, menu_y: f64, light: bool, hacker: bool, ink: Rgb, dim: Rgb, accent: Rgb, border: Rgb) {
    let opts = appearance_fonts();
    let x = px + 16.0;
    let w = 328.0;
    let row_h = 34.0;
    let h = opts.len() as f64 * row_h + 12.0;
    for i in 0..4 {
        let spread = 2.0 + i as f64 * 2.0;
        fill_round(cr, x - spread, menu_y - spread * 0.25 + 3.0, w + spread * 2.0, h + spread, 13.0, Rgb::hex(0x000000), 0.028 - i as f64 * 0.0045);
    }
    let fill = if light { Rgb::hex(0xFFFFFF) } else if hacker { Rgb::hex(0x061009) } else { Rgb::hex(0x101827) };
    fill_round(cr, x, menu_y, w, h, 11.0, fill, 0.985);
    stroke_round(cr, x + 0.5, menu_y + 0.5, w - 1.0, h - 1.0, 11.0, border, if light { 0.12 } else { 0.18 }, 1.0);
    for (i, (name, license)) in opts.iter().enumerate() {
        let ry = menu_y + 4.0 + i as f64 * row_h;
        let selected = name == &app.font_family;
        if selected {
            fill_round(cr, x + 5.0, ry, w - 10.0, row_h - 2.0, 8.0, accent, if light { 0.12 } else { 0.15 });
        }
        text_mono_vcenter(cr, name, x + 16.0, ry + row_h * 0.5 - 1.0, name, 13.0, if selected { 600 } else { 500 }, ink, 1.0, "left");
        text_ui_vcenter(cr, x + w - 12.0, ry + row_h * 0.5 - 1.0, license, 10.5, 400, dim, 0.85, "right");
    }
}

fn draw_appearance(cr: &cairo::Context, app: &AppState, width: f64, height: f64) {
    let _ = height;
    let sch = app.current_scheme();
    let hacker = sch.is_hacker();
    let light = sch.chrome.light;
    let px = width - 376.0;
    let py = 54.0;
    let pw = 360.0;
    let ph = if hacker { 536.0 } else { 486.0 };
    let ink = if light { Rgb::hex(0x0F141A) } else if hacker { Rgb::hex(0xCFFFE2) } else { sch.ink };
    let dim = if light { Rgb::hex(0x525866) } else if hacker { Rgb::hex(0x57B985) } else { sch.dim };
    let section = if light { Rgb::hex(0x6B7280) } else { dim };
    let accent = if hacker { Rgb::hex(0x39FF88) } else { sch.accent };
    let panel_bg = if light { Rgb::hex(0xFBF7EC) } else if hacker { Rgb::hex(0x08140C) } else { sch.panel.mix(sch.bg, 0.42) };
    let panel_alpha = if light { 0.965 } else { 0.945 };
    let border = if light { Rgb::hex(0x0F141A) } else if hacker { Rgb::hex(0x39FF88) } else { Rgb::hex(0xFFFFFF) };
    let border_a = if light { 0.12 } else if hacker { 0.22 } else { 0.16 };
    for i in 0..6 {
        let spread = 4.0 + i as f64 * 3.0;
        fill_round(cr, px - spread, py - spread * 0.30 + 5.0, pw + spread * 2.0, ph + spread, 20.0 + spread * 0.35, Rgb::hex(0x000000), 0.032 - i as f64 * 0.0045);
    }
    fill_round(cr, px, py, pw, ph, 20.0, panel_bg, panel_alpha);
    stroke_round(cr, px + 0.5, py + 0.5, pw - 1.0, ph - 1.0, 20.0, border, border_a, 1.0);
    let (hr, hg, hb) = (if light { 0.0 } else { 1.0 }, if light { 0.0 } else { 1.0 }, if light { 0.0 } else { 1.0 });
    let hl = cairo::LinearGradient::new(px, py, px, py + 28.0);
    hl.add_color_stop_rgba(0.0, hr, hg, hb, if light { 0.04 } else { 0.07 });
    hl.add_color_stop_rgba(1.0, hr, hg, hb, 0.0);
    let _ = cr.set_source(&hl);
    cr.new_path();
    cr.move_to(px + 20.0, py + 1.0); cr.line_to(px + pw - 20.0, py + 1.0);
    cr.set_line_width(1.0); let _ = cr.stroke(); cr.new_path();
    text_ui_vcenter(cr, px + 20.0, py + 25.0, "Appearance", 17.0, 600, ink, 1.0, "left");
    draw_icon(cr, "x", px + 324.0, py + 17.0, 16.0, dim, 0.95);

    // Colour scheme grid
    let scheme_label_y = py + if hacker { 55.0 } else { 57.0 };
    let grid_y = py + if hacker { 70.0 } else { 75.0 };
    let item_h = if hacker { 28.0 } else { 30.0 };
    let row_step = if hacker { 31.0 } else { 35.0 };
    text_ui_vcenter(cr, px + 20.0, scheme_label_y, "Colour scheme", 11.5, 600, section, 0.95, "left");
    let page_count = ((app.schemes.len() + 7) / 8).max(1);
    let page = app.scheme_page.min(page_count - 1);
    if page_count > 1 {
        let prev_x = px + 286.0; let next_x = px + 314.0;
        text_ui_vcenter(cr, prev_x + 10.0, scheme_label_y, "‹", 18.0, 600, if page > 0 { ink } else { dim }, if page > 0 { 0.9 } else { 0.35 }, "center");
        text_ui_vcenter(cr, next_x + 10.0, scheme_label_y, "›", 18.0, 600, if page + 1 < page_count { ink } else { dim }, if page + 1 < page_count { 0.9 } else { 0.35 }, "center");
        text_ui_vcenter(cr, px + 303.0, scheme_label_y, &format!("{} / {}", page + 1, page_count), 9.5, 500, dim, 0.75, "center");
    }
    let schemes: Vec<_> = app.schemes.iter().skip(page * 8).take(8).collect();
    for (i, s) in schemes.iter().enumerate() {
        let col = i % 2;
        let row = i / 2;
        let x = px + if col == 0 { 16.0 } else { 184.0 };
        let y = grid_y + row as f64 * row_step;
        let selected = (page * 8 + i) as i32 == app.config.color_scheme;
        if selected {
            fill_round(cr, x, y, 160.0, item_h, 9.0, accent, if hacker { 0.13 } else { 0.14 });
            stroke_round(cr, x + 0.5, y + 0.5, 159.0, item_h - 1.0, 9.0, accent, 0.55, 1.2);
        }
        for (j, dot) in s.swatch.iter().enumerate() {
            let (r, g, b) = dot.f();
            cr.set_source_rgba(r, g, b, 1.0);
            cr.arc(x + 12.0 + j as f64 * 8.5, y + item_h * 0.5, 2.8, 0.0, std::f64::consts::TAU);
            let _ = cr.fill(); cr.new_path();
        }
        let tc = if selected { ink } else { dim };
        text_ui_vcenter(cr, x + 54.0, y + item_h * 0.5, &s.name, 11.5, if selected { 600 } else { 400 }, tc, if selected { 1.0 } else { 0.92 }, "left");
    }

    // Font selector (both normal and hacker)
    let font_label_y = py + if hacker { 207.0 } else { 228.0 };
    let font_field_y = py + if hacker { 221.0 } else { 244.0 };
    let font_field_h = if hacker { 36.0 } else { 38.0 };
    text_ui_vcenter(cr, px + 20.0, font_label_y, "Font", 11.5, 600, section, 0.95, "left");
    fill_round(cr, px + 16.0, font_field_y, 328.0, font_field_h, 10.0, if light { Rgb::hex(0x0F141A) } else { Rgb::hex(0xFFFFFF) }, if light { 0.045 } else { 0.065 });
    stroke_round(cr, px + 16.5, font_field_y + 0.5, 327.0, font_field_h - 1.0, 10.0, border, if light { 0.10 } else { 0.13 }, 1.0);
    text_mono_vcenter(cr, &app.font_family, px + 28.0, font_field_y + font_field_h * 0.5, &app.font_family, 13.0, 500, ink, 1.0, "left");
    let family_w = mono_width(cr, &app.font_family, &app.font_family, 13.0, 500);
    text_mono_vcenter(cr, &app.font_family, px + 28.0 + family_w + 8.0, font_field_y + font_field_h * 0.5, "· AaBb 0123", 11.5, 400, dim, 0.9, "left");
    draw_icon(cr, "chevron-down", px + 318.0, font_field_y + font_field_h * 0.5 - 7.0, 14.0, dim, 0.9);

    if !hacker {
        text_ui_vcenter(cr, px + 20.0, py + 308.0, "Window", 11.5, 600, section, 0.95, "left");
        text_ui_vcenter(cr, px + 20.0, py + 336.0, "Background", 12.5, 400, ink, 0.92, "left");
        text_mono_vcenter(cr, &app.font_family, px + 340.0, py + 336.0, &format!("{:.0}%", app.config.transparency), 11.5, 400, dim, 1.0, "right");
        draw_slider(cr, px + 20.0, py + 352.0, 320.0, app.config.transparency / 100.0, accent, if light { Rgb::hex(0x0F141A) } else { Rgb::hex(0xFFFFFF) }, if light { 0.12 } else { 0.15 });
        text_ui_vcenter(cr, px + 20.0, py + 392.0, "Cursor blink", 12.5, 400, ink, 0.92, "left");
        draw_toggle(cr, px + 302.0, py + 381.0, overlay_toggle_progress(app, "ov_cursor", app.config.cursor_blink), false, light);
        text_ui_vcenter(cr, px + 20.0, py + 428.0, "Copy on select", 12.5, 400, ink, 0.92, "left");
        draw_toggle(cr, px + 302.0, py + 417.0, overlay_toggle_progress(app, "ov_copy", app.config.copy_on_select), false, light);
    } else {
        text_ui_vcenter(cr, px + 20.0, py + 275.0, "Window", 11.5, 600, section, 0.95, "left");
        text_ui_vcenter(cr, px + 20.0, py + 299.0, "Background", 12.5, 400, ink, 0.92, "left");
        text_mono_vcenter(cr, &app.font_family, px + 340.0, py + 299.0, &format!("{:.0}%", app.config.transparency), 11.5, 400, dim, 1.0, "right");
        draw_slider(cr, px + 20.0, py + 315.0, 320.0, app.config.transparency / 100.0, accent, Rgb::hex(0xFFFFFF), 0.15);
        text_ui_vcenter(cr, px + 20.0, py + 349.0, "Cursor blink", 12.5, 400, ink, 0.92, "left");
        draw_toggle(cr, px + 302.0, py + 339.0, overlay_toggle_progress(app, "ov_cursor", app.config.cursor_blink), true, false);
        text_ui_vcenter(cr, px + 20.0, py + 383.0, "Copy on select", 12.5, 400, ink, 0.92, "left");
        draw_toggle(cr, px + 302.0, py + 373.0, overlay_toggle_progress(app, "ov_copy", app.config.copy_on_select), true, false);

        text_ui_vcenter(cr, px + 20.0, py + 411.0, "Effects", 11.5, 600, section, 0.95, "left");
        let effects: [(&str, bool, &'static str); 6] = [
            ("Rain", app.config.hacker_rain, "ov_h_rain"),
            ("Scanlines", app.config.hacker_scanlines, "ov_h_scan"),
            ("Vignette", app.config.hacker_vignette, "ov_h_vig"),
            ("Wanderband", app.config.hacker_wanderband, "ov_h_wander"),
            ("Glitch", app.config.hacker_glitch, "ov_h_glitch"),
            ("Cursor glow", app.config.hacker_cursor_glow, "ov_h_glow"),
        ];
        for (i, (label, on, id)) in effects.iter().enumerate() {
            let col = i % 2;
            let row = i / 2;
            let lx = px + if col == 0 { 20.0 } else { 184.0 };
            let tx = px + if col == 0 { 132.0 } else { 302.0 };
            let cy = py + 429.0 + row as f64 * 24.0;
            text_ui_vcenter(cr, lx, cy, label, 12.0, 400, if *on { ink } else { dim }, if *on { 1.0 } else { 0.78 }, "left");
            draw_toggle(cr, tx, cy - 11.0, overlay_toggle_progress(app, id, *on), true, false);
        }
        text_ui_vcenter(cr, px + 20.0, py + 505.0, "Fetch rain", 12.5, 400, ink, 0.92, "left");
        draw_panel_segmented(cr, px + 194.0, py + 491.0, 150.0, 28.0, &["Off", "Subtle", "Strong"], app.config.fetch_rain.clamp(0, 2) as usize, light, true, ink, dim, accent, border);
    }

    if app.font_menu_open {
        let menu_y = py + if hacker { 263.0 } else { 284.0 };
        draw_appearance_font_menu(cr, app, px, menu_y, light, hacker, ink, dim, accent, border);
    }
}

struct SearchRects {
    bar: (f64, f64, f64, f64),
    input: (f64, f64, f64, f64),
    case: (f64, f64, f64, f64),
    prev: (f64, f64, f64, f64),
    next: (f64, f64, f64, f64),
    close: (f64, f64, f64, f64),
    count_x: f64,
}

fn search_rects(width: f64) -> SearchRects {
    let bx = width - 446.0;
    let by = 58.0;
    let bar = (bx, by, 428.0, 42.0);
    let input = (bx + 6.0, by + 6.0, 244.0, 30.0);
    let count_x = bx + 6.0 + 244.0 + 3.0 + 22.0;
    let cx0 = bx + 6.0 + 244.0 + 3.0 + 44.0 + 3.0;
    let case = (cx0, by + 7.0, 28.0, 28.0);
    let prev = (cx0 + 31.0, by + 7.0, 28.0, 28.0);
    let next = (cx0 + 62.0, by + 7.0, 28.0, 28.0);
    let close = (cx0 + 98.0, by + 7.0, 28.0, 28.0);
    SearchRects { bar, input, case, prev, next, close, count_x }
}

fn draw_search(cr: &cairo::Context, app: &AppState, width: f64, query: &str, case_sensitive: bool) {
    let sch = app.current_scheme();
    let ch = &sch.chrome;
    let r = search_rects(width);
    fill_round(cr, r.bar.0, r.bar.1 + 2.0, r.bar.2, r.bar.3, 14.0, Rgb::hex(0x000000), 0.25);
    if ch.light {
        fill_round(cr, r.bar.0, r.bar.1, r.bar.2, r.bar.3, 14.0, Rgb::hex(0xFFFFFF), 0.90);
        stroke_round(cr, r.bar.0 + 0.5, r.bar.1 + 0.5, r.bar.2 - 1.0, r.bar.3 - 1.0, 14.0, Rgb::hex(0xFFFFFF), 0.78, 1.0);
    } else {
        fill_round(cr, r.bar.0, r.bar.1, r.bar.2, r.bar.3, 14.0, sch.panel, 0.95);
        stroke_round(cr, r.bar.0 + 0.5, r.bar.1 + 0.5, r.bar.2 - 1.0, r.bar.3 - 1.0, 14.0, Rgb::hex(0xFFFFFF), 0.2, 1.0);
    }
    let input_bg = if ch.light { Rgb::hex(0xFFFFFF) } else { sch.bg };
    fill_round(cr, r.input.0, r.input.1, r.input.2, r.input.3, 9.0, input_bg, 1.0);
    stroke_round(cr, r.input.0 + 0.5, r.input.1 + 0.5, r.input.2 - 1.0, r.input.3 - 1.0, 9.0, Rgb::hex(0x007BFF), 0.95, 1.5);
    let ink = if ch.light { Rgb::hex(0x0F141A) } else { sch.ink };
    let dim = if ch.light { Rgb::hex(0x525866) } else { sch.dim };
    draw_icon(cr, "search", r.input.0 + 9.0, r.input.1 + 8.0, 14.0, dim, 0.9);
    let shown = if query.is_empty() { "Search scrollback…".to_owned() } else { query.to_owned() };
    let tcolor = if query.is_empty() { Rgb::hex(0x868E9B) } else { ink };
    text_mono_vcenter(cr, &app.font_family, r.input.0 + 30.0, r.input.1 + r.input.3 * 0.5, &shown, 12.5, 400, tcolor, 1.0, "left");
    if !query.is_empty() {
        let tw = mono_width(cr, &app.font_family, query, 12.5, 400);
        cfg_rgb(cr, r.input.0 + 30.0 + tw + 1.0, r.input.1 + 8.0, 1.5, 16.0, Rgb::hex(0x007BFF), 0.95);
    }
    let (count, idx) = app.active_pane().map(|p| { let p = p.borrow(); (p.search.matches.len(), p.search.idx) }).unwrap_or((0, None));
    let label = if count == 0 { "0 of 0".to_owned() } else { format!("{} of {}", idx.map(|i| i + 1).unwrap_or(1), count) };
    text_mono_vcenter(cr, &app.font_family, r.count_x, r.bar.1 + r.bar.3 * 0.5, &label, 11.5, 400, dim, 1.0, "center");
    if case_sensitive {
        fill_round(cr, r.case.0, r.case.1, r.case.2, r.case.3, 7.0, Rgb::hex(0xDCEBFF), 0.95);
        text_ui_vcenter(cr, r.case.0 + 14.0, r.case.1 + 14.0, "Aa", 12.0, 600, Rgb::hex(0x007BFF), 1.0, "center");
    } else {
        text_ui_vcenter(cr, r.case.0 + 14.0, r.case.1 + 14.0, "Aa", 12.0, 600, dim, 1.0, "center");
    }
    draw_icon(cr, "chevron-up", r.prev.0 + 7.0, r.prev.1 + 7.0, 14.0, dim, 0.85);
    draw_icon(cr, "chevron-down", r.next.0 + 7.0, r.next.1 + 7.0, 14.0, dim, 0.85);
    draw_icon(cr, "x", r.close.0 + 8.0, r.close.1 + 8.0, 12.0, dim, 0.85);
}

fn menu_height(entries: &[MenuEntry]) -> f64 {
    let mut h = 12.0;
    for e in entries { h += if e.separator { 9.0 } else { 32.0 }; }
    h
}

fn draw_menu(cr: &cairo::Context, app: &AppState, x: f64, y: f64, w: f64, entries: &[MenuEntry]) {
    let sch = app.current_scheme();
    let ch = &sch.chrome;
    let light = ch.light;
    let h = menu_height(entries);
    for i in 0..5 {
        let spread = 2.0 + i as f64 * 2.5;
        fill_round(cr, x - spread, y - spread * 0.3 + 4.0, w + spread * 2.0, h + spread, 15.0 + spread * 0.3, Rgb::hex(0x000000), 0.030 - i as f64 * 0.005);
    }
    let fill = if light { Rgb::hex(0xF8FAFD) } else { sch.panel.mix(sch.bg, 0.25) };
    let border = if light { Rgb::hex(0x0F141A) } else { Rgb::hex(0xFFFFFF) };
    fill_round(cr, x, y, w, h, 14.0, fill, 0.975);
    stroke_round(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 14.0, border, if light { 0.10 } else { 0.14 }, 1.0);
    let mut cy = y + 6.0;
    for (i, e) in entries.iter().enumerate() {
        if e.separator {
            cfg_rgb(cr, x + 10.0, cy + 4.0, w - 20.0, 1.0, border, if light { 0.08 } else { 0.10 });
            cy += 9.0;
            continue;
        }
        let hovered = app.menu_hover == Some(i);
        if hovered && e.enabled {
            fill_round(cr, x + 6.0, cy, w - 12.0, 32.0, 9.0, sch.accent, if light { 0.14 } else { 0.18 });
        }
        let fg = if hovered && e.enabled { if light { sch.accent } else { ch.ink } } else { ch.ink };
        let fg_a = if e.enabled { 1.0 } else { 0.38 };
        let mut lx = x + 12.0;
        if !e.icon.is_empty() {
            draw_icon(cr, &e.icon, x + 10.0, cy + 8.0, 16.0, fg, fg_a * 0.9);
            lx = x + 34.0;
        }
        text_ui_vcenter(cr, lx, cy + 16.0, &e.label, 13.0, 500, fg, fg_a, "left");
        if !e.shortcut.is_empty() {
            let sc_col = if hovered && e.enabled { if light { sch.accent } else { ch.dim } } else { ch.dim };
            text_mono_vcenter(cr, &app.font_family, x + w - 12.0, cy + 16.0, &e.shortcut, 10.5, 400, sc_col, if hovered && e.enabled { 0.90 } else { fg_a * 0.85 }, "right");
        }
        cy += 32.0;
    }
}

fn alert_metrics(width: f64, height: f64) -> (f64, f64, f64, f64) {
    let pw = 520.0; let ph = 260.0;
    ((width - pw) * 0.5, (height - ph) * 0.5, pw, ph)
}

fn alert_buttons(width: f64, height: f64) -> ((f64, f64, f64, f64), (f64, f64, f64, f64)) {
    let (x, y, pw, ph) = alert_metrics(width, height);
    let bw_cancel = 96.0; let bw_confirm = 152.0; let gap = 10.0; let h = 36.0;
    let by = y + ph - 24.0 - h;
    let bx = x + pw - 28.0 - bw_confirm - gap - bw_cancel;
    ((bx, by, bw_cancel, h), (bx + bw_cancel + gap, by, bw_confirm, h))
}

fn draw_alert(cr: &cairo::Context, app: &AppState, width: f64, height: f64, title: &str, body: &str, confirm: &str, danger: bool, icon: &str, icon_color: Rgb, icon_bg: Rgb) {
    let (x, y, pw, ph) = alert_metrics(width, height);
    let sch = app.current_scheme();
    let ch = &sch.chrome;
    let light = ch.light;
    let hacker = sch.is_hacker();
    cfg_rgb(cr, 0.0, 0.0, width, height, Rgb::hex(0x050A12), if light { 0.40 } else { 0.60 });
    for i in 0..7 {
        let spread = 4.0 + i as f64 * 3.5;
        fill_round(cr, x - spread, y - spread * 0.28 + 8.0, pw + spread * 2.0, ph + spread, 24.0 + spread * 0.35, Rgb::hex(0x000000), 0.036 - i as f64 * 0.0045);
    }
    let fill = if light { Rgb::hex(0xFBF7EC) } else if hacker { Rgb::hex(0x08140C) } else { sch.panel.mix(sch.bg, 0.35) };
    let ink = if light { Rgb::hex(0x0F141A) } else if hacker { Rgb::hex(0xCFFFE2) } else { ch.ink };
    let dim = if light { Rgb::hex(0x525866) } else if hacker { Rgb::hex(0x57B985) } else { ch.dim };
    let border = if light { Rgb::hex(0x0F141A) } else if hacker { Rgb::hex(0x39FF88) } else { Rgb::hex(0xFFFFFF) };
    let border_a = if light { 0.11 } else if hacker { 0.22 } else { 0.16 };
    let accent = if danger { Rgb::hex(0xD6534E) } else if hacker { Rgb::hex(0x39FF88) } else { sch.accent };
    fill_round(cr, x, y, pw, ph, 20.0, fill, 0.985);
    stroke_round(cr, x + 0.5, y + 0.5, pw - 1.0, ph - 1.0, 20.0, border, border_a, 1.0);
    // icon well
    fill_round(cr, x + 28.0, y + 28.0, 46.0, 46.0, 14.0, icon_bg, if light { 0.14 } else { 0.18 });
    stroke_round(cr, x + 28.5, y + 28.5, 45.0, 45.0, 14.0, icon_bg, 0.35, 1.0);
    draw_icon(cr, icon, x + 43.0, y + 43.0, 16.0, icon_color, 0.98);
    text_ui_vcenter(cr, x + 88.0, y + 47.0, title, 18.0, 600, ink, 1.0, "left");
    // close X button
    fill_round(cr, x + pw - 46.0, y + 14.0, 32.0, 32.0, 10.0, if light { Rgb::hex(0x0F141A) } else { Rgb::hex(0xFFFFFF) }, if light { 0.045 } else { 0.06 });
    draw_icon(cr, "x", x + pw - 38.0, y + 22.0, 16.0, dim, 0.9);
    let lines = wrap_lines(cr, body, 13.0, 400, pw - 56.0);
    for (i, line) in lines.iter().enumerate() {
        text_ui(cr, x + 28.0, y + 102.0 + i as f64 * 20.0, line, 13.0, 400, dim, 0.97, "left");
    }
    // footer separator
    fill_round(cr, x + 28.0, y + ph - 84.0, pw - 56.0, 1.0, 0.0, border, if light { 0.08 } else { 0.10 });
    let ((bx, by, bw1, bh), (cx, cy, bw2, _)) = alert_buttons(width, height);
    fill_round(cr, bx, by, bw1, bh, 10.0, if light { Rgb::hex(0x0F141A) } else { Rgb::hex(0xFFFFFF) }, if light { 0.06 } else { 0.08 });
    stroke_round(cr, bx + 0.5, by + 0.5, bw1 - 1.0, bh - 1.0, 10.0, border, if light { 0.10 } else { 0.14 }, 1.0);
    text_ui_vcenter(cr, bx + bw1 * 0.5, by + bh * 0.5, "Cancel", 13.0, 500, ink, 0.95, "center");
    fill_round(cr, cx, cy, bw2, bh, 10.0, accent, 1.0);
    text_ui_vcenter(cr, cx + bw2 * 0.5, cy + bh * 0.5, confirm, 13.0, 600, Rgb::hex(0xFFFFFF), 1.0, "center");
}

fn draw_extended(cr: &cairo::Context, app: &AppState, width: f64, height: f64) {
    let sch = app.current_scheme();
    let (r, g, b) = sch.bg.f();
    let top = if app.config.tab_position == "vertical" { 0.0 } else { 48.0 };
    let bottom = if app.config.show_status_bar { height - 28.0 } else { height };
    cr.set_source_rgba(r, g, b, 0.985);
    cr.rectangle(0.0, top, width, (bottom - top).max(0.0));
    let _ = cr.fill(); cr.new_path();
    let key_count = std::fs::read_to_string(config::agents_env_path())
        .map(|t| t.lines().filter(|l| !l.trim().is_empty() && l.contains('=')).count())
        .unwrap_or(0);
    render::draw_fetch_extended(cr, 30.0, 98.0, width - 80.0, &sch, &app.fetch_info, &app.font_family, app.tabs.len(), key_count);
}

fn ease_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn draw_broadcast_banner(cr: &cairo::Context, app: &AppState, width: f64, height: f64) {
    let sch = app.current_scheme();
    let ch = &sch.chrome;
    let w = 400.0;
    let h = 34.0;
    let x = (width - w) * 0.5;
    let y = height - 28.0 - h - 14.0;
    fill_round(cr, x + 2.0, y + 3.0, w, h, 11.0, Rgb::hex(0x000000), 0.22);
    fill_round(cr, x, y, w, h, 11.0, if sch.is_hacker() { Rgb::hex(0x08140C) } else { Rgb::hex(0x16233A) }, 0.94);
    stroke_round(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 11.0, if sch.is_hacker() { Rgb::hex(0x39FF88) } else { Rgb::hex(0x7FA8D4) }, 0.45, 1.0);
    let dot = if sch.is_hacker() { Rgb::hex(0x39FF88) } else { Rgb::hex(0x7FA8D4) };
    let (r, g, b) = dot.f();
    cr.set_source_rgba(r, g, b, 0.95);
    cr.arc(x + 18.0, y + h * 0.5, 3.2, 0.0, std::f64::consts::TAU);
    let _ = cr.fill(); cr.new_path();
    text_ui_vcenter(cr, x + 30.0, y + h * 0.5, "Broadcast on", 12.5, 600, Rgb::hex(0xF2F4F8), 1.0, "left");
    text_ui_vcenter(cr, x + 130.0, y + h * 0.5, "typed input goes to both panes", 11.0, 400, Rgb::hex(0x9FB0C9), 0.95, "left");
    text_mono_vcenter(cr, &app.font_family, x + w - 14.0, y + h * 0.5, "Ctrl+Shift+B", 10.0, 400, ch.dim, 0.85, "right");
}

fn draw_toasts(cr: &cairo::Context, app: &AppState, width: f64, height: f64) {
    let _ = height;
    let sch = app.current_scheme();
    let ch = &sch.chrome;
    let hacker = sch.is_hacker();
    let now = Instant::now();
    let w = 328.0;
    let h = 52.0;
    let gap = 8.0;
    let vertical = app.config.tab_position == "vertical";
    let base_x = if vertical { 252.0 } else { 16.0 };
    let base_y = 62.0;
    for (idx, toast) in app.toasts.iter().take(2).enumerate() {
        let elapsed = now.saturating_duration_since(toast.started).as_secs_f64();
        let remaining = toast.expires.saturating_duration_since(now).as_secs_f64();
        let enter = ease_out_cubic(elapsed / 0.22);
        let exit = (remaining / 0.24).clamp(0.0, 1.0);
        let alpha = enter.min(exit);
        if alpha <= 0.01 { continue; }
        let slide = (1.0 - enter) * 18.0;
        let x = base_x - slide;
        let ty = base_y + idx as f64 * (h + gap) - (1.0 - exit) * 4.0;
        let scale = 0.97 + 0.03 * enter;
        cr.save().ok();
        cr.translate(x + w * 0.5, ty + h * 0.5);
        cr.scale(scale, scale);
        cr.translate(-(x + w * 0.5), -(ty + h * 0.5));
        fill_round(cr, x + 2.0, ty + 3.0, w, h, 13.0, Rgb::hex(0x000000), 0.24 * alpha);
        let panel = if hacker { Rgb::hex(0x08140C) } else { Rgb::hex(0x111A28) };
        fill_round(cr, x, ty, w, h, 13.0, panel, 0.97 * alpha);
        stroke_round(cr, x + 0.5, ty + 0.5, w - 1.0, h - 1.0, 13.0, if hacker { Rgb::hex(0x39FF88) } else { Rgb::hex(0xFFFFFF) }, if hacker { 0.20 } else { 0.15 } * alpha, 1.0);
        let (icon, color, well) = match toast.kind.as_str() {
            "broadcast" => ("columns-2", Rgb::hex(0x7FA8D4), Rgb::hex(0x4DA3FF)),
            "theme" => ("palette", Rgb::hex(0xC7B0F0), Rgb::hex(0xA39BC6)),
            "fetch" => ("refresh-cw", Rgb::hex(0x7FA8D4), Rgb::hex(0x4DA3FF)),
            "error" => ("triangle-alert", Rgb::hex(0xDD8C8C), Rgb::hex(0xB8524C)),
            "type" => ("terminal", Rgb::hex(0x7FA8D4), Rgb::hex(0x4DA3FF)),
            "refresh-cw" | "refresh" => ("refresh-cw", Rgb::hex(0x7FA8D4), Rgb::hex(0x4DA3FF)),
            _ => ("check", Rgb::hex(0x72BDA0), Rgb::hex(0x34D399)),
        };
        fill_round(cr, x + 12.0, ty + 13.0, 26.0, 26.0, 8.0, well, 0.16 * alpha);
        stroke_round(cr, x + 12.5, ty + 13.5, 25.0, 25.0, 8.0, well, 0.28 * alpha, 1.0);
        draw_icon(cr, icon, x + 18.0, ty + 19.0, 14.0, color, 0.95 * alpha);
        let title = truncate_ui(cr, &toast.title, 12.0, 600, w - 62.0);
        let detail = truncate_mono(cr, &app.font_family, &toast.detail, 10.5, 400, w - 62.0);
        text_ui_vcenter(cr, x + 46.0, ty + 18.0, &title, 12.0, 600, Rgb::hex(0xF2F4F8), alpha, "left");
        text_mono_vcenter(cr, &app.font_family, x + 46.0, ty + 35.0, &detail, 10.5, 400, Rgb::hex(0xB6C4D9), 0.92 * alpha, "left");
        cr.restore().ok();
    }
    let _ = ch;
}

fn draw_icon_picker(cr: &cairo::Context, app: &AppState, width: f64, height: f64, tab_id: u64, selected: &str) {
    let sch = app.current_scheme();
    let light = sch.chrome.light;
    let hacker = sch.is_hacker();
    let (x, y, pw, ph, gx, gy) = icon_picker_rects(width, height);
    let ink = if light { Rgb::hex(0x0F141A) } else if hacker { Rgb::hex(0xCFFFE2) } else { sch.ink };
    let dim = if light { Rgb::hex(0x525866) } else if hacker { Rgb::hex(0x57B985) } else { sch.dim };
    let accent = if hacker { Rgb::hex(0x39FF88) } else { sch.accent };
    let border = if light { Rgb::hex(0x0F141A) } else if hacker { Rgb::hex(0x39FF88) } else { Rgb::hex(0xFFFFFF) };
    let panel = if light { Rgb::hex(0xFBF7EC) } else if hacker { Rgb::hex(0x08140C) } else { sch.panel.mix(sch.bg, 0.25) };
    fill_round(cr, 0.0, 0.0, width, height, 0.0, Rgb::hex(0x050A12), 0.42);
    for i in 0..6 {
        let spread = 4.0 + i as f64 * 3.0;
        fill_round(cr, x - spread, y - spread * 0.28 + 6.0, pw + spread * 2.0, ph + spread, 24.0 + spread * 0.35, Rgb::hex(0x000000), 0.034 - i as f64 * 0.0047);
    }
    fill_round(cr, x, y, pw, ph, 22.0, panel, 0.985);
    stroke_round(cr, x + 0.5, y + 0.5, pw - 1.0, ph - 1.0, 22.0, border, if light { 0.11 } else if hacker { 0.22 } else { 0.16 }, 1.0);
    text_ui_vcenter(cr, x + 28.0, y + 34.0, "Choose tab icon", 20.0, 600, ink, 1.0, "left");
    let title = app.tab_by_id(tab_id).map(|p| p.borrow().title.clone()).unwrap_or_default();
    let tab_label = format!("Tab · {}", truncate_ui(cr, &title, 11.0, 400, 190.0));
    text_ui_vcenter(cr, x + pw - 28.0, y + 35.0, &tab_label, 11.0, 400, dim, 0.9, "right");
    draw_icon(cr, "x", x + pw - 48.0, y + 24.0, 15.0, dim, 0.85);

    let current = if selected == "none" { "none".to_owned() } else { render::normalize_tab_icon(selected) };
    let (tile, gap) = (76.0, 14.0);
    let hover = app.menu_hover;
    for (i, (id, _label)) in render::TAB_ICON_CHOICES.iter().enumerate() {
        let col = i % 6; let row = i / 6;
        let tx = gx + col as f64 * (tile + gap);
        let ty = gy + row as f64 * (tile + gap);
        let sel = *id == current;
        let hovered = hover == Some(i);
        let tile_bg = if sel { accent } else if hovered { if light { Rgb::hex(0x0F141A) } else { Rgb::hex(0xFFFFFF) } } else { if light { Rgb::hex(0x0F141A) } else { Rgb::hex(0xFFFFFF) } };
        let tile_a = if sel { if hacker { 0.15 } else { 0.14 } } else if hovered { if light { 0.07 } else { 0.12 } } else { if light { 0.045 } else { 0.055 } };
        fill_round(cr, tx, ty, tile, tile, 16.0, tile_bg, tile_a);
        if sel {
            stroke_round(cr, tx + 0.75, ty + 0.75, tile - 1.5, tile - 1.5, 16.0, accent, 0.9, 1.8);
        } else if hovered {
            stroke_round(cr, tx + 0.5, ty + 0.5, tile - 1.0, tile - 1.0, 16.0, border, if light { 0.16 } else { 0.20 }, 1.0);
        }
        draw_icon(cr, id, tx + (tile - 28.0) * 0.5, ty + (tile - 28.0) * 0.5, 28.0, if sel { accent } else { ink }, if sel { 1.0 } else { 0.9 });
    }
    let by = y + ph - 56.0;
    let none_sel = current == "none";
    fill_round(cr, x + 28.0, by, 112.0, 36.0, 10.0, if none_sel { accent } else { if light { Rgb::hex(0x0F141A) } else { Rgb::hex(0xFFFFFF) } }, if none_sel { 0.14 } else { if light { 0.05 } else { 0.065 } });
    if none_sel { stroke_round(cr, x + 28.5, by + 0.5, 111.0, 35.0, 10.0, accent, 0.75, 1.2); }
    else { stroke_round(cr, x + 28.5, by + 0.5, 111.0, 35.0, 10.0, border, if light { 0.10 } else { 0.14 }, 1.0); }
    text_ui_vcenter(cr, x + 84.0, by + 18.0, "No icon", 12.5, 500, if none_sel { accent } else { ink }, 0.95, "center");
    let sel_name = if current == "none" { "No icon" } else { render::TAB_ICON_CHOICES.iter().find(|(id, _)| *id == current).map(|(_, l)| *l).unwrap_or("Custom") };
    text_ui_vcenter(cr, x + 158.0, by + 18.0, &format!("Selected: {sel_name}"), 11.0, 400, dim, 0.88, "left");
    let cancel_x = x + pw - 28.0 - 112.0 - 10.0 - 96.0;
    fill_round(cr, cancel_x, by, 96.0, 36.0, 10.0, if light { Rgb::hex(0x0F141A) } else { Rgb::hex(0xFFFFFF) }, if light { 0.05 } else { 0.07 });
    stroke_round(cr, cancel_x + 0.5, by + 0.5, 95.0, 35.0, 10.0, border, if light { 0.10 } else { 0.14 }, 1.0);
    text_ui_vcenter(cr, cancel_x + 48.0, by + 18.0, "Cancel", 12.5, 500, ink, 0.95, "center");
    let apply_x = x + pw - 28.0 - 112.0;
    fill_round(cr, apply_x, by, 112.0, 36.0, 10.0, accent, 1.0);
    text_ui_vcenter(cr, apply_x + 56.0, by + 18.0, "Apply", 12.5, 600, if light { Rgb::hex(0xFFFFFF) } else if hacker { Rgb::hex(0x051008) } else { Rgb::hex(0xFFFFFF) }, 1.0, "center");
}

fn draw_overlay_canvas(cr: &cairo::Context, app: &AppState, width: f64, height: f64) {
    cr.save().ok();
    let r = if app.window.is_maximized() { 0.0 } else { 18.0 };
    rounded_rect_path(cr, 0.0, 0.0, width, height, r);
    cr.clip();
    match &app.overlay {
        OverlayState::None => {}
        OverlayState::Appearance => draw_appearance(cr, app, width, height),
        OverlayState::Search { query, case_sensitive } => draw_search(cr, app, width, query.as_str(), *case_sensitive),
        OverlayState::Menu { x, y, w, entries, .. } => draw_menu(cr, app, *x, *y, *w, entries),
        OverlayState::FetchExtended => draw_extended(cr, app, width, height),
        OverlayState::Alert { title, body, confirm, danger, .. } => {
            draw_alert(cr, app, width, height, title, body, confirm, *danger, "triangle-alert", Rgb::hex(0xD6B274), Rgb::hex(0xFBBF24));
        }
        OverlayState::PasteGuard { lines } => {
            draw_alert(cr, app, width, height, "Paste multiple lines?", &format!("{lines} lines will be pasted into the terminal. Confirm before anything reaches the shell."), "Paste", false, "file-text", Rgb::hex(0x7FA8D4), Rgb::hex(0x4DA3FF));
        }
        OverlayState::IconPicker { tab_id, selected } => draw_icon_picker(cr, app, width, height, *tab_id, selected),
        OverlayState::ApiKeyPrompt { .. } => {}
    }
    if app.is_split() && app.broadcast && matches!(app.overlay, OverlayState::None) {
        draw_broadcast_banner(cr, app, width, height);
    }
    draw_toasts(cr, app, width, height);
    cr.restore().ok();
}

fn update_search(app: &Rc<RefCell<AppState>>) {
    let (query, case_sensitive) = match &app.borrow().overlay {
        OverlayState::Search { query, case_sensitive } => (query.clone(), *case_sensitive),
        _ => return,
    };
    if let Some(pane) = app.borrow().active_pane() {
        terminal::set_search_query(&pane, &query, case_sensitive);
    }
    app.borrow().overlay_canvas.queue_draw();
}

fn open_search(app: &Rc<RefCell<AppState>>) {
    let case = app.borrow().config.search_case_sensitive;
    app.borrow_mut().overlay = OverlayState::Search { query: String::new(), case_sensitive: case };
    sync_overlay(app);
    update_search(app);
}

fn close_search(app: &Rc<RefCell<AppState>>) {
    if let Some(pane) = app.borrow().active_pane() { terminal::end_search(&pane); }
    close_overlay(app);
}

fn open_settings(app: &Rc<RefCell<AppState>>) {
    crate::settings::open_settings(app);
}

fn show_menu(app: &Rc<RefCell<AppState>>, x: f64, y: f64, w: f64, entries: Vec<MenuEntry>, title: &str) {
    let (width, height, status_h) = {
        let s = app.borrow();
        (f64::from(s.window.allocated_width()).max(1120.0), f64::from(s.window.allocated_height()).max(720.0), if s.config.show_status_bar { 32.0 } else { 8.0 })
    };
    let mh = menu_height(&entries);
    let mx = x.min(width - w - 12.0).max(8.0);
    let max_bottom = height - status_h - 6.0;
    let my = y.min(max_bottom - mh).max(8.0);
    app.borrow_mut().menu_hover = None;
    app.borrow_mut().overlay = OverlayState::Menu { x: mx, y: my, w, entries, title: title.into() };
    sync_overlay(app);
}

pub(crate) fn open_icon_picker(app: &Rc<RefCell<AppState>>, id: Option<u64>) {
    let tab_id = id.unwrap_or_else(|| app.borrow().active_id);
    let selected = render::normalize_tab_icon(&app.borrow().tab_icon(tab_id));
    { let mut s = app.borrow_mut(); s.menu_hover = None; s.overlay = OverlayState::IconPicker { tab_id, selected }; }
    sync_overlay(app);
}

fn icon_picker_rects(width: f64, height: f64) -> (f64, f64, f64, f64, f64, f64) {
    let pw = 760.0; let ph = 520.0;
    let x = (width - pw) * 0.5; let y = (height - ph) * 0.5;
    let cols = 6.0; let tile = 76.0; let gap = 14.0;
    let gx = x + (pw - (cols * tile + (cols - 1.0) * gap)) * 0.5;
    let gy = y + 100.0;
    (x, y, pw, ph, gx, gy)
}

fn apply_tab_icon(app: &Rc<RefCell<AppState>>, tab_id: u64, icon: &str) {
    let id = render::normalize_tab_icon(icon);
    {
        let mut s = app.borrow_mut();
        s.tab_icons.insert(tab_id, id.clone());
    }
    refresh_tabs(app);
    redraw_settings(app);
    app.borrow().queue_draw_all();
}

pub(crate) fn cycle_tab_icon(app: &Rc<RefCell<AppState>>, id: Option<u64>) {
    let tab_id = id.unwrap_or_else(|| app.borrow().active_id);
    let cur = render::normalize_tab_icon(&app.borrow().tab_icon(tab_id));
    let idx = render::TAB_ICON_CHOICES.iter().position(|(k, _)| *k == cur).unwrap_or(0);
    let next = render::TAB_ICON_CHOICES[(idx + 1) % render::TAB_ICON_CHOICES.len()].0;
    apply_tab_icon(app, tab_id, next);
}

fn show_main_menu(app: &Rc<RefCell<AppState>>, x: f64, y: f64) {
    let a = app.clone();
    let mut items = vec![
        MenuEntry::action("New tab", "Ctrl+Shift+T", "plus", true, move || add_tab(&a)),
    ];
    { let a = app.clone(); items.push(MenuEntry::action("Open split screen", "Ctrl+Shift+D", "columns-2", true, move || toggle_split(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Broadcast input", "Ctrl+Shift+B", "activity", app.borrow().is_split(), move || toggle_broadcast(&a))); }
    items.push(MenuEntry::sep());
    { let a = app.clone(); items.push(MenuEntry::action("Search", "Ctrl+Shift+F", "search", true, move || open_search(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Appearance", "Ctrl+Shift+A", "palette", true, move || { open_appearance(&a); })); }
    { let a = app.clone(); items.push(MenuEntry::action("Hacker scheme", "Ctrl+Shift+H", "activity", true, move || toggle_hacker_scheme(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Settings", "Ctrl+,", "sliders-horizontal", true, move || open_settings(&a))); }
    items.push(MenuEntry::sep());
    { let a = app.clone(); items.push(MenuEntry::action("Refresh fetch", "Ctrl+Shift+R", "refresh-cw", true, move || refresh_fetch(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Fetch extended", "F5", "file-text", true, move || open_fetch_extended(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Clear terminal", "Ctrl+Shift+K", "trash", true, move || { let p = a.borrow().active_pane(); if let Some(p) = p { terminal::clear_screen(&a, &p); } })); }
    show_menu(app, x, y, 300.0, items, "menu");
}

fn show_overflow_menu(app: &Rc<RefCell<AppState>>, right_x: f64, y: f64) {
    let a = app.clone();
    let has_sel = !app.borrow().active_pane().map(|p| p.borrow().selection.is_empty()).unwrap_or(true);
    let mut items = vec![
        MenuEntry::action("Copy all output", "", "copy", true, move || { let p = a.borrow().active_pane(); if let Some(p) = p { terminal::copy_all(&p); notify(&a, "Copied all output", "All output copied", "clipboard"); } }),
    ];
    { let p = app.clone(); items.push(MenuEntry::action("Select all", "", "file-text", true, move || { if let Some(pane) = p.borrow().active_pane() { terminal::select_all(&pane); } })); }
    { let a = app.clone(); items.push(MenuEntry::action("Paste", "Ctrl+Shift+V", "copy", true, move || { let id = a.borrow().active_id; terminal::paste_clipboard(&a, id, false); })); }
    items.push(MenuEntry::sep());
    { let a = app.clone(); items.push(MenuEntry::action("Search", "Ctrl+Shift+F", "search", true, move || open_search(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Refresh fetch", "Ctrl+Shift+R", "refresh-cw", true, move || refresh_fetch(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Fetch extended", "F5", "file-text", true, move || open_fetch_extended(&a))); }
    items.push(MenuEntry::sep());
    { let a = app.clone(); items.push(MenuEntry::action("Appearance", "Ctrl+Shift+A", "palette", true, move || { open_appearance(&a); })); }
    { let a = app.clone(); items.push(MenuEntry::action("Settings", "Ctrl+,", "sliders-horizontal", true, move || open_settings(&a))); }
    items.push(MenuEntry::sep());
    { let a = app.clone(); items.push(MenuEntry::action("New tab", "Ctrl+Shift+T", "plus", true, move || add_tab(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Open split screen", "Ctrl+Shift+D", "columns-2", true, move || toggle_split(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Clear terminal", "Ctrl+Shift+K", "trash", true, move || { let p = a.borrow().active_pane(); if let Some(p) = p { terminal::clear_screen(&a, &p); } })); }
    let _ = has_sel;
    show_menu(app, right_x - 336.0, y, 336.0, items, "overflow");
}

fn show_tab_menu(app: &Rc<RefCell<AppState>>, id: u64, x: f64, y: f64) {
    let count = app.borrow().tabs.len();
    let mut items = Vec::new();
    {
        let a = app.clone();
        items.push(MenuEntry::action("Rename", "F2", "file-text", true, move || {
            select_tab(&a, id);
            let title = a.borrow().tab_by_id(id).map(|p| p.borrow().title.clone()).unwrap_or_default();
            { let mut s = a.borrow_mut(); s.editing_tab = Some(id); s.edit_text = title; }
            close_overlay(&a);
            { let w = { let s = a.borrow(); if s.config.tab_position == "vertical" { s.rail.clone() } else { s.header.clone() } }; w.grab_focus(); }
        }));
    }
    {
        let a = app.clone();
        items.push(MenuEntry::action("Choose icon…", "Ctrl+Shift+E", "palette", true, move || open_icon_picker(&a, Some(id))));
    }
    items.push(MenuEntry::sep());
    {
        let a = app.clone();
        items.push(MenuEntry::action("Open split screen", "Ctrl+Shift+D", "columns-2", true, move || { select_tab(&a, id); toggle_split(&a); }));
    }
    items.push(MenuEntry::sep());
    {
        let a = app.clone();
        items.push(MenuEntry::action("Close Tab", "Ctrl+Shift+W", "x", count > 1, move || request_close_tab(&a, id)));
    }
    {
        let a = app.clone();
        items.push(MenuEntry::action("Close other tabs", "", "x", count > 1, move || close_other_tabs(&a, id)));
    }
    show_menu(app, x, y, 280.0, items, "tab");
}

pub fn show_terminal_menu(app: &Rc<RefCell<AppState>>, pane_id: u64, anchor: &impl IsA<gtk::Widget>, x: f64, y: f64) {
    let Some(pane) = app.borrow().tab_by_id(pane_id) else { return };
    let url = terminal::url_at_point(&pane, x, y);
    let has_sel = !pane.borrow().selection.is_empty();
    let (wx, wy) = {
        let win = app.borrow().window.clone();
        anchor.translate_coordinates(&win, x as i32, y as i32).unwrap_or((100, 100))
    };
    let mut items = Vec::new();
    {
        let a = app.clone(); let p = pane.clone();
        items.push(MenuEntry::action("Copy", "Ctrl+Shift+C", "copy", has_sel, move || {
            if terminal::copy_selection_or_screen(&p) { notify(&a, "Copied to clipboard", "Selection copied", "clipboard"); }
        }));
    }
    {
        let a = app.clone();
        items.push(MenuEntry::action("Paste", "Ctrl+Shift+V", "copy", true, move || terminal::paste_clipboard(&a, pane_id, false)));
    }
    {
        let p = pane.clone();
        items.push(MenuEntry::action("Select all", "", "file-text", true, move || terminal::select_all(&p)));
    }
    {
        let a = app.clone(); let p = pane.clone();
        items.push(MenuEntry::action("Copy all output", "", "copy", true, move || {
            terminal::copy_all(&p); notify(&a, "Copied all output", "All output copied", "clipboard");
        }));
    }
    items.push(MenuEntry::sep());
    { let a = app.clone(); items.push(MenuEntry::action("Search", "Ctrl+Shift+F", "search", true, move || open_search(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Refresh fetch", "Ctrl+Shift+R", "refresh-cw", true, move || refresh_fetch(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Fetch extended", "F5", "file-text", true, move || open_fetch_extended(&a))); }
    items.push(MenuEntry::sep());
    { let a = app.clone(); items.push(MenuEntry::action("Appearance", "Ctrl+Shift+A", "palette", true, move || { open_appearance(&a); })); }
    { let a = app.clone(); items.push(MenuEntry::action("Settings", "Ctrl+,", "sliders-horizontal", true, move || open_settings(&a))); }
    items.push(MenuEntry::sep());
    {
        let url_c = url.clone();
        items.push(MenuEntry::action("Open URL", "", "arrow-right", !url.is_empty(), move || terminal::open_url(&url_c)));
    }
    items.push(MenuEntry::sep());
    { let a = app.clone(); items.push(MenuEntry::action("New tab", "Ctrl+Shift+T", "plus", true, move || add_tab(&a))); }
    { let a = app.clone(); items.push(MenuEntry::action("Open split screen", "Ctrl+Shift+D", "columns-2", true, move || toggle_split(&a))); }
    items.push(MenuEntry::sep());
    { let a = app.clone(); let p = pane.clone(); items.push(MenuEntry::action("Clear terminal", "Ctrl+Shift+K", "trash", true, move || terminal::clear_screen(&a, &p))); }
    show_menu(app, wx as f64, wy as f64, 336.0, items, "context");
}

fn toggle_hacker_scheme(app: &Rc<RefCell<AppState>>) {
    let idx = app.borrow().schemes.iter().position(|s| s.is_hacker()).unwrap_or(6) as i32;
    let cur = app.borrow().config.color_scheme;
    set_scheme(app, if cur == idx { 0 } else { idx });
}

fn setup_overlay(app: &Rc<RefCell<AppState>>) {
    {
        let a = app.clone();
        app.borrow().overlay_canvas.connect_draw(move |w, cr| {
            let (ww, hh) = (f64::from(w.allocated_width()), f64::from(w.allocated_height()));
            let s = a.borrow();
            draw_overlay_canvas(cr, &s, ww, hh);
            glib::Propagation::Proceed
        });
    }
    let dragging = Rc::new(Cell::new(false));
    {
        let a = app.clone();
        let drag = dragging.clone();
        app.borrow().overlay_canvas.connect_button_press_event(move |w, ev| {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            let (x, y) = ev.position();
            let button = ev.button();
            let state = { let s = a.borrow(); std::mem::discriminant(&s.overlay) };
            let _ = state;
            let kind = {
                let s = a.borrow();
                match &s.overlay {
                    OverlayState::None => 0, OverlayState::Appearance => 1, OverlayState::Search { .. } => 2,
                    OverlayState::Menu { .. } => 3, OverlayState::FetchExtended => 4,
                    OverlayState::Alert { .. } => 5, OverlayState::PasteGuard { .. } => 6,
                    OverlayState::IconPicker { .. } => 8, OverlayState::ApiKeyPrompt { .. } => 7,
                }
            };
            match kind {
                1 => {
                    let sch = a.borrow().current_scheme();
                    let hacker = sch.is_hacker();
                    let px = width - 376.0;
                    let py = 54.0;
                    let pw = 360.0;
                    let ph = if hacker { 536.0 } else { 486.0 };
                    if hit((px + 306.0, py + 6.0, 44.0, 40.0), x, y) { close_overlay(&a); return glib::Propagation::Stop; }
                    if !hit((px, py, pw, ph), x, y) { close_overlay(&a); return glib::Propagation::Stop; }
                    let font_field_y = py + if hacker { 221.0 } else { 244.0 };
                    let font_field_h = if hacker { 36.0 } else { 38.0 };
                    let menu_y = py + if hacker { 263.0 } else { 284.0 };
                    if a.borrow().font_menu_open {
                        let opts = appearance_fonts();
                        let mh = opts.len() as f64 * 34.0 + 12.0;
                        if hit((px + 16.0, menu_y, 328.0, mh), x, y) {
                            let idx = (((y - (menu_y + 4.0)) / 34.0).floor() as isize).clamp(0, opts.len() as isize - 1) as usize;
                            let name = opts[idx].0.clone();
                            a.borrow_mut().font_menu_open = false;
                            set_font_family(&a, &name);
                            a.borrow().overlay_canvas.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        a.borrow_mut().font_menu_open = false;
                        a.borrow().overlay_canvas.queue_draw();
                        return glib::Propagation::Stop;
                    }
                    let total_schemes = a.borrow().schemes.len();
                    let page_count = ((total_schemes + 7) / 8).max(1);
                    let page = a.borrow().scheme_page.min(page_count - 1);
                    let scheme_label_y = py + if hacker { 55.0 } else { 57.0 };
                    if page_count > 1 {
                        if hit((px + 280.0, scheme_label_y - 12.0, 28.0, 24.0), x, y) {
                            a.borrow_mut().scheme_page = page.saturating_sub(1);
                            a.borrow().overlay_canvas.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        if hit((px + 310.0, scheme_label_y - 12.0, 28.0, 24.0), x, y) {
                            a.borrow_mut().scheme_page = (page + 1).min(page_count - 1);
                            a.borrow().overlay_canvas.queue_draw();
                            return glib::Propagation::Stop;
                        }
                    }
                    let grid_y = py + if hacker { 70.0 } else { 75.0 };
                    let item_h = if hacker { 28.0 } else { 30.0 };
                    let row_step = if hacker { 31.0 } else { 35.0 };
                    let n_schemes = total_schemes.saturating_sub(page * 8).min(8);
                    for i in 0..n_schemes {
                        let cx = px + if i % 2 == 0 { 16.0 } else { 184.0 };
                        let cy = grid_y + (i / 2) as f64 * row_step;
                        if hit((cx, cy, 160.0, item_h), x, y) { set_scheme(&a, (page * 8 + i) as i32); return glib::Propagation::Stop; }
                    }
                    if hit((px + 16.0, font_field_y, 328.0, font_field_h), x, y) {
                        let mut s = a.borrow_mut();
                        s.font_menu_open = !s.font_menu_open;
                        let c = s.overlay_canvas.clone();
                        drop(s);
                        c.queue_draw();
                        return glib::Propagation::Stop;
                    }
                    let slider_hit = if hacker { (px + 20.0, py + 282.0, 320.0, 48.0) } else { (px + 20.0, py + 320.0, 320.0, 48.0) };
                    if hit(slider_hit, x, y) {
                        drag.set(true);
                        let frac = ((x - (px + 20.0)) / 320.0).clamp(0.0, 1.0);
                        { let mut s = a.borrow_mut(); s.config.background = "blurred".into(); s.config.blur_background = true; s.config.transparency = (frac * 100.0).round(); s.config.save(); }
                        a.borrow().queue_draw_all(); a.borrow().overlay_canvas.queue_draw();
                        redraw_settings(&a);
                        return glib::Propagation::Stop;
                    }
                    if !hacker {
                        if hit((px + 302.0, py + 378.0, 42.0, 28.0), x, y) {
                            let before = a.borrow().config.cursor_blink;
                            { let mut s = a.borrow_mut(); s.config.cursor_blink = !before; s.config.save(); }
                            start_overlay_toggle(&a, "ov_cursor", before, !before);
                            a.borrow().queue_draw_all(); a.borrow().overlay_canvas.queue_draw();
                            redraw_settings(&a);
                            return glib::Propagation::Stop;
                        }
                        if hit((px + 302.0, py + 414.0, 42.0, 28.0), x, y) {
                            let before = a.borrow().config.copy_on_select;
                            { let mut s = a.borrow_mut(); s.config.copy_on_select = !before; s.config.save(); }
                            start_overlay_toggle(&a, "ov_copy", before, !before);
                            a.borrow().overlay_canvas.queue_draw();
                            redraw_settings(&a);
                            return glib::Propagation::Stop;
                        }
                    } else {
                        if hit((px + 302.0, py + 335.0, 42.0, 28.0), x, y) {
                            let before = a.borrow().config.cursor_blink;
                            { let mut s = a.borrow_mut(); s.config.cursor_blink = !before; s.config.save(); }
                            start_overlay_toggle(&a, "ov_cursor", before, !before);
                            a.borrow().queue_draw_all(); a.borrow().overlay_canvas.queue_draw();
                            redraw_settings(&a);
                            return glib::Propagation::Stop;
                        }
                        if hit((px + 302.0, py + 369.0, 42.0, 28.0), x, y) {
                            let before = a.borrow().config.copy_on_select;
                            { let mut s = a.borrow_mut(); s.config.copy_on_select = !before; s.config.save(); }
                            start_overlay_toggle(&a, "ov_copy", before, !before);
                            a.borrow().overlay_canvas.queue_draw();
                            redraw_settings(&a);
                            return glib::Propagation::Stop;
                        }
                        let ids: [&'static str; 6] = ["ov_h_rain", "ov_h_scan", "ov_h_vig", "ov_h_wander", "ov_h_glitch", "ov_h_glow"];
                        for i in 0..6 {
                            let col = i % 2;
                            let row = i / 2;
                            let cell_x = px + if col == 0 { 16.0 } else { 180.0 };
                            let cy = py + 429.0 + row as f64 * 24.0;
                            if hit((cell_x, cy - 12.0, 164.0, 24.0), x, y) {
                                let before = {
                                    let s = a.borrow();
                                    match i {
                                        0 => s.config.hacker_rain, 1 => s.config.hacker_scanlines, 2 => s.config.hacker_vignette,
                                        3 => s.config.hacker_wanderband, 4 => s.config.hacker_glitch, _ => s.config.hacker_cursor_glow,
                                    }
                                };
                                {
                                    let mut s = a.borrow_mut();
                                    match i {
                                        0 => s.config.hacker_rain = !before,
                                        1 => s.config.hacker_scanlines = !before,
                                        2 => s.config.hacker_vignette = !before,
                                        3 => s.config.hacker_wanderband = !before,
                                        4 => s.config.hacker_glitch = !before,
                                        _ => s.config.hacker_cursor_glow = !before,
                                    }
                                    s.config.save();
                                }
                                start_overlay_toggle(&a, ids[i], before, !before);
                                a.borrow().queue_draw_all();
                                a.borrow().overlay_canvas.queue_draw();
                                redraw_settings(&a);
                                return glib::Propagation::Stop;
                            }
                        }
                        if hit((px + 194.0, py + 489.0, 150.0, 34.0), x, y) {
                            let idx = ((x - (px + 194.0)) / 50.0).floor().clamp(0.0, 2.0) as i32;
                            { let mut s = a.borrow_mut(); s.config.fetch_rain = idx; s.config.save(); }
                            a.borrow().queue_draw_all();
                            a.borrow().overlay_canvas.queue_draw();
                            redraw_settings(&a);
                            return glib::Propagation::Stop;
                        }
                    }
                    glib::Propagation::Stop
                }
                2 => {
                    let r = search_rects(width);
                    if button == 1 {
                        if hit(r.close, x, y) { close_search(&a); return glib::Propagation::Stop; }
                        if hit(r.case, x, y) {
                            if let OverlayState::Search { case_sensitive, .. } = &mut a.borrow_mut().overlay { *case_sensitive = !*case_sensitive; }
                            update_search(&a); return glib::Propagation::Stop;
                        }
                        if hit(r.prev, x, y) {
                            if let Some(p) = a.borrow().active_pane() { terminal::search_step(&p, true); }
                            a.borrow().overlay_canvas.queue_draw(); return glib::Propagation::Stop;
                        }
                        if hit(r.next, x, y) {
                            if let Some(p) = a.borrow().active_pane() { terminal::search_step(&p, false); }
                            a.borrow().overlay_canvas.queue_draw(); return glib::Propagation::Stop;
                        }
                        if !hit(r.bar, x, y) { close_search(&a); return glib::Propagation::Stop; }
                    }
                    glib::Propagation::Stop
                }
                3 => {
                    let menu = { let s = a.borrow(); if let OverlayState::Menu { x, y, w, entries, .. } = &s.overlay { Some((*x, *y, *w, entries.to_vec())) } else { None } };
                    let Some((mx, my, mw, entries)) = menu else { return glib::Propagation::Stop; };
                    let mh = menu_height(&entries);
                    if !hit((mx, my, mw, mh), x, y) { close_overlay(&a); return glib::Propagation::Stop; }
                    let mut cy = my + 6.0;
                    for e in entries {
                        if e.separator { cy += 9.0; continue; }
                        if y >= cy && y < cy + 32.0 {
                            if e.enabled {
                                let action = e.action.clone();
                                close_overlay(&a);
                                if let Some(f) = action {
                                    glib::idle_add_local_once(move || f());
                                }
                            }
                            return glib::Propagation::Stop;
                        }
                        cy += 32.0;
                    }
                    glib::Propagation::Stop
                }
                4 => { close_overlay(&a); glib::Propagation::Stop }
                5 => {
                    if button == 1 {
                        let (cancel, confirm) = alert_buttons(width, height);
                        let (ax, ay, aw, ah) = alert_metrics(width, height);
                        if hit(cancel, x, y) || hit((ax + aw - 48.0, ay + 12.0, 36.0, 36.0), x, y) { close_overlay(&a); return glib::Propagation::Stop; }
                        if hit(confirm, x, y) {
                            let cb = { let s = a.borrow(); match &s.overlay { OverlayState::Alert { on_confirm, .. } => on_confirm.clone(), _ => return glib::Propagation::Stop } };
                            close_overlay(&a);
                            cb();
                            return glib::Propagation::Stop;
                        }
                        if !hit((ax, ay, aw, ah), x, y) { close_overlay(&a); }
                    }
                    glib::Propagation::Stop
                }
                6 => {
                    if button == 1 {
                        let (cancel, confirm) = alert_buttons(width, height);
                        let (ax, ay, aw, ah) = alert_metrics(width, height);
                        if hit(cancel, x, y) || hit((ax + aw - 48.0, ay + 12.0, 36.0, 36.0), x, y) { close_overlay(&a); terminal::cancel_paste(&a); return glib::Propagation::Stop; }
                        if hit(confirm, x, y) { close_overlay(&a); terminal::confirm_paste(&a); return glib::Propagation::Stop; }
                    }
                    glib::Propagation::Stop
                }
                8 => {
                    if button == 1 {
                        let tab_id = { let s = a.borrow(); match &s.overlay { OverlayState::IconPicker { tab_id, .. } => *tab_id, _ => return glib::Propagation::Stop } };
                        let (px, py, pw, ph, gx, gy) = icon_picker_rects(width, height);
                        if hit((px, py, pw, ph), x, y) {
                            if hit((px + pw - 56.0, py + 14.0, 40.0, 36.0), x, y) { close_overlay(&a); return glib::Propagation::Stop; }
                            let (tile, gap) = (76.0, 14.0);
                            for (i, (id, _)) in render::TAB_ICON_CHOICES.iter().enumerate() {
                                let col = i % 6; let row = i / 6;
                                let tx = gx + col as f64 * (tile + gap);
                                let ty = gy + row as f64 * (tile + gap);
                                if hit((tx, ty, tile, tile), x, y) {
                                    if let OverlayState::IconPicker { selected, .. } = &mut a.borrow_mut().overlay { *selected = (*id).to_owned(); }
                                    a.borrow().overlay_canvas.queue_draw();
                                    return glib::Propagation::Stop;
                                }
                            }
                            let by = py + ph - 56.0;
                            if hit((px + 28.0, by, 112.0, 36.0), x, y) {
                                if let OverlayState::IconPicker { selected, .. } = &mut a.borrow_mut().overlay { *selected = "none".into(); }
                                a.borrow().overlay_canvas.queue_draw();
                                return glib::Propagation::Stop;
                            }
                            if hit((px + pw - 28.0 - 112.0, by, 112.0, 36.0), x, y) {
                                let selected = { let s = a.borrow(); match &s.overlay { OverlayState::IconPicker { selected, .. } => selected.clone(), _ => String::new() } };
                                apply_tab_icon(&a, tab_id, &selected);
                                close_overlay(&a);
                                return glib::Propagation::Stop;
                            }
                            if hit((px + pw - 28.0 - 112.0 - 10.0 - 96.0, by, 96.0, 36.0), x, y) {
                                close_overlay(&a);
                                return glib::Propagation::Stop;
                            }
                        } else {
                            close_overlay(&a);
                        }
                    }
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
    }
    {
        let a = app.clone();
        let drag = dragging.clone();
        app.borrow().overlay_canvas.connect_motion_notify_event(move |w, ev| {
            let (x, y) = ev.position();
            if drag.get() {
                let width = f64::from(w.allocated_width());
                let px = width - 376.0;
                let frac = ((x - (px + 20.0)) / 320.0).clamp(0.0, 1.0);
                { let mut s = a.borrow_mut(); s.config.background = "blurred".into(); s.config.blur_background = true; s.config.transparency = (frac * 100.0).round(); s.config.save(); }
                a.borrow().queue_draw_all();
                a.borrow().overlay_canvas.queue_draw();
                redraw_settings(&a);
                return glib::Propagation::Stop;
            }
            let menu = { let s = a.borrow(); if let OverlayState::Menu { x: mx, y: my, w: mw, entries, .. } = &s.overlay { Some((*mx, *my, *mw, entries.to_vec())) } else { None } };
            if let Some((mx, my, mw, entries)) = menu {
                let mut cy = my + 6.0;
                let mut hover = None;
                for (i, e) in entries.iter().enumerate() {
                    if e.separator { cy += 9.0; continue; }
                    if hit((mx, cy, mw, 32.0), x, y) { hover = Some(i); }
                    cy += 32.0;
                }
                let changed = { let mut s = a.borrow_mut(); let c = s.menu_hover != hover; s.menu_hover = hover; c };
                if changed { a.borrow().overlay_canvas.queue_draw(); }
            } else if matches!(a.borrow().overlay, OverlayState::IconPicker { .. }) {
                let width = f64::from(w.allocated_width());
                let height = f64::from(w.allocated_height());
                let (px, py, pw, ph, gx, gy) = icon_picker_rects(width, height);
                let mut hover = None;
                if hit((px, py, pw, ph), x, y) {
                    let (tile, gap) = (76.0, 14.0);
                    for (i, _) in render::TAB_ICON_CHOICES.iter().enumerate() {
                        let col = i % 6; let row = i / 6;
                        let tx = gx + col as f64 * (tile + gap);
                        let ty = gy + row as f64 * (tile + gap);
                        if hit((tx, ty, tile, tile), x, y) { hover = Some(i); break; }
                    }
                }
                let changed = { let mut s = a.borrow_mut(); let c = s.menu_hover != hover; s.menu_hover = hover; c };
                if changed { a.borrow().overlay_canvas.queue_draw(); }
            }
            glib::Propagation::Proceed
        });
    }
    {
        let drag = dragging.clone();
        app.borrow().overlay_canvas.connect_button_release_event(move |_, _| { drag.set(false); glib::Propagation::Proceed });
    }
    {
        let a = app.clone();
        app.borrow().overlay_canvas.connect_key_press_event(move |_, ev| {
            use gdk::keys::constants as k;
            let key = ev.keyval();
            let kind = { let s = a.borrow(); match &s.overlay { OverlayState::None => 0, OverlayState::Search { .. } => 2, OverlayState::Alert { .. } => 5, OverlayState::PasteGuard { .. } => 6, _ => 1 } };
            match kind {
                2 => {
                    if key == k::Escape { close_search(&a); return glib::Propagation::Stop; }
                    if key == k::Return || key == k::KP_Enter {
                        let back = ev.state().contains(gdk::ModifierType::SHIFT_MASK);
                        if let Some(p) = a.borrow().active_pane() { terminal::search_step(&p, back); }
                        a.borrow().overlay_canvas.queue_draw();
                        return glib::Propagation::Stop;
                    }
                    if key == k::BackSpace {
                        if let OverlayState::Search { query, .. } = &mut a.borrow_mut().overlay { query.pop(); }
                        update_search(&a); return glib::Propagation::Stop;
                    }
                    if let Some(ch) = key.to_unicode() {
                        if !ch.is_control() {
                            if let OverlayState::Search { query, .. } = &mut a.borrow_mut().overlay { query.push(ch); }
                            update_search(&a); return glib::Propagation::Stop;
                        }
                    }
                    glib::Propagation::Stop
                }
                5 | 6 => {
                    if key == k::Escape {
                        let kind = { let s = a.borrow(); match &s.overlay { OverlayState::PasteGuard { .. } => 6, _ => 5 } };
                        close_overlay(&a);
                        if kind == 6 { terminal::cancel_paste(&a); }
                    }
                    glib::Propagation::Stop
                }
                1 => {
                    if key == k::Escape {
                        if matches!(a.borrow().overlay, OverlayState::Appearance) && a.borrow().font_menu_open {
                            a.borrow_mut().font_menu_open = false;
                            a.borrow().overlay_canvas.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        close_overlay(&a);
                        return glib::Propagation::Stop;
                    }
                    if key == k::F5 && matches!(a.borrow().overlay, OverlayState::FetchExtended) {
                        refresh_fetch(&a); a.borrow().overlay_canvas.queue_draw(); return glib::Propagation::Stop;
                    }
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
    }
}

pub(crate) fn restore_main_after_settings(app: &Rc<RefCell<AppState>>) {
    let w = app.borrow().window.clone();
    w.present();
    focus_active(app);
    app.borrow().queue_draw_all();
}

pub(crate) fn open_appearance(app: &Rc<RefCell<AppState>>) {
    let mut s = app.borrow_mut();
    s.overlay = OverlayState::Appearance;
    s.font_menu_open = false;
    s.scheme_page = (s.config.color_scheme.max(0) as usize) / 8;
    drop(s);
    sync_overlay(app);
}

pub fn handle_key_shortcut(app: &Rc<RefCell<AppState>>, ev: &gdk::EventKey) -> bool {
    use gdk::keys::constants as k;
    let state = ev.state();
    let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
    let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    let key = ev.keyval();
    let lower = key.to_unicode().map(|c| c.to_ascii_lowercase());
    if ctrl && shift && lower == Some('h') {
        let now = Instant::now();
        if let Some((k0, t0)) = app.borrow().last_shortcut {
            if k0 == 0x68 && now.duration_since(t0) < std::time::Duration::from_millis(350) { return true; }
        }
        app.borrow_mut().last_shortcut = Some((0x68, now));
    }
    if ctrl && shift {
        match lower {
            Some('t') => { add_tab(app); return true; }
            Some('w') => { let id = app.borrow().active_id; request_close_tab(app, id); return true; }
            Some('e') => { open_icon_picker(app, None); return true; }
            Some('d') | Some('l') => { toggle_split(app); return true; }
            Some('b') => { toggle_broadcast(app); return true; }
            Some('f') => { open_search(app); return true; }
            Some('a') | Some('p') => { open_appearance(app); return true; }
            Some('h') => { toggle_hacker_scheme(app); return true; }
            Some('c') => {
                let pane = app.borrow().active_pane();
                if let Some(p) = pane { if terminal::copy_selection_or_screen(&p) { notify(app, "Copied to clipboard", "Selection copied", "clipboard"); } }
                return true;
            }
            Some('v') => { let id = app.borrow().active_id; terminal::paste_clipboard(app, id, false); return true; }
            Some('k') => { let p = app.borrow().active_pane(); if let Some(p) = p { terminal::clear_screen(app, &p); } return true; }
            Some('r') => { refresh_fetch(app); return true; }
            Some('s') => { open_settings(app); return true; }
            _ => {}
        }
        match key {
            k::Tab | k::ISO_Left_Tab => { switch_tab(app, -1); return true; }
            k::Up | k::KP_Up => {
                if let Some(p) = app.borrow().active_pane() { terminal::jump_prompt(app, &p, true); }
                return true;
            }
            k::Down | k::KP_Down => {
                if let Some(p) = app.borrow().active_pane() { terminal::jump_prompt(app, &p, false); }
                return true;
            }
            _ => {}
        }
    }
    if ctrl && !shift {
        match key {
            k::Page_Up => { switch_tab(app, -1); return true; }
            k::Page_Down => { switch_tab(app, 1); return true; }
            k::Tab => { switch_tab(app, 1); return true; }
            k::comma => { open_settings(app); return true; }
            _ => {}
        }
    }
    match key {
        k::F2 => {
            let id = app.borrow().active_id;
            let title = app.borrow().tab_by_id(id).map(|p| p.borrow().title.clone()).unwrap_or_default();
            { let mut s = app.borrow_mut(); s.editing_tab = Some(id); s.edit_text = title; }
            { let w = { let s = app.borrow(); if s.config.tab_position == "vertical" { s.rail.clone() } else { s.header.clone() } }; w.grab_focus(); }
            return true;
        }
        k::F5 => {
            if matches!(app.borrow().overlay, OverlayState::FetchExtended) {
                refresh_fetch(app);
                app.borrow().overlay_canvas.queue_draw();
            } else {
                refresh_fetch(app);
                open_fetch_extended(app);
            }
            return true;
        }
        _ => {}
    }
    false
}

fn connect_window_events(app: &Rc<RefCell<AppState>>) {
    let win = app.borrow().window.clone();
    {
        let a = app.clone();
        win.connect_delete_event(move |_, _| {
            if a.borrow().allow_close { return glib::Propagation::Proceed; }
            let (confirm, tabs, split, has_overlay) = {
                let s = a.borrow();
                (s.config.close_confirm, s.tabs.len(), s.is_split(), !matches!(s.overlay, OverlayState::None))
            };
            if has_overlay { close_overlay(&a); return glib::Propagation::Stop; }
            if confirm && (tabs > 1 || split) { show_close_window_alert(&a, tabs, split); glib::Propagation::Stop }
            else { glib::Propagation::Proceed }
        });
    }
    {
        let a = app.clone();
        win.connect_key_press_event(move |_, ev| {
            use gdk::keys::constants as k;
            if ev.keyval() == k::Escape && !matches!(a.borrow().overlay, OverlayState::None) {
                let font_menu = matches!(a.borrow().overlay, OverlayState::Appearance) && a.borrow().font_menu_open;
                if font_menu {
                    a.borrow_mut().font_menu_open = false;
                    a.borrow().overlay_canvas.queue_draw();
                    return glib::Propagation::Stop;
                }
                let kind = { let s = a.borrow(); match &s.overlay { OverlayState::PasteGuard { .. } => 6, OverlayState::Search { .. } => 2, _ => 1 } };
                if kind == 2 { close_search(&a); }
                else { close_overlay(&a); if kind == 6 { terminal::cancel_paste(&a); } }
                return glib::Propagation::Stop;
            }
            if matches!(a.borrow().overlay, OverlayState::None) && a.borrow().editing_tab.is_none() {
                if handle_key_shortcut(&a, ev) { return glib::Propagation::Stop; }
            }
            glib::Propagation::Proceed
        });
    }
}

pub fn open_url(url: &str) { terminal::open_url(url); }
