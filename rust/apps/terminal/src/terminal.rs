//! Terminal pane: PTY I/O, xterm input, selection, smooth scrolling,
//! scrollback search, URL detection, paste guard and broadcast.

use std::{cell::{Cell, RefCell}, rc::Rc, time::Instant};

use gtk::{cairo, gdk, glib, prelude::*, Clipboard, DrawingArea};

use crate::{
    pty::PtySession, render::{self, Metrics, SearchMatch},
    vt::TerminalGrid, AppState,
};

#[derive(Default)]
pub struct Selection {
    pub active: bool,
    pub dragging: bool,
    pub start_row: usize,
    pub start_col: usize,
    pub end_row: usize,
    pub end_col: usize,
}
impl Selection {
    pub fn is_empty(&self) -> bool {
        !self.active || (self.start_row == self.end_row && self.start_col == self.end_col)
    }
    pub fn normalized(&self) -> (usize, usize, usize, usize) {
        if self.start_row < self.end_row || (self.start_row == self.end_row && self.start_col <= self.end_col) {
            (self.start_row, self.start_col, self.end_row, self.end_col)
        } else {
            (self.end_row, self.end_col, self.start_row, self.start_col)
        }
    }
}

pub struct SearchState {
    pub active: bool,
    pub query: String,
    pub case_sensitive: bool,
    pub matches: Vec<SearchMatch>,
    pub idx: Option<usize>,
}
impl Default for SearchState {
    fn default() -> Self {
        Self { active: false, query: String::new(), case_sensitive: false, matches: Vec::new(), idx: None }
    }
}

pub struct Pane {
    pub id: u64,
    pub grid: RefCell<TerminalGrid>,
    pub pty: Option<Rc<PtySession>>,
    pub dead: Rc<Cell<bool>>,
    pub exit_code: RefCell<Option<i32>>,
    pub fd_source: RefCell<Option<glib::SourceId>>,
    pub area: DrawingArea,
    pub title: String,
    pub renamed: bool,
    pub selection: Selection,
    pub search: SearchState,
    pub scroll_offset: usize,
    pub scroll_target: usize,
    pub scroll_from: usize,
    pub scroll_start: Instant,
    pub scroll_anim: bool,
    pub wheel_frac: f64,
    pub cursor_on: bool,
    pub rain_tick: u64,
    pub metrics: Metrics,
    pub pad_x: f64,
    pub pad_y: f64,
    pub has_focus: bool,
    pub banner_visible: bool,
    pub alt_active: bool,
    pub last_clear: u64,
    pub progress: Option<(crate::vt::ProgressState, Option<u8>)>,
    pub last_bell: u64,
    pub input_buffer: String,
    pub suggestions: Vec<String>,
    pub suggestion_sel: usize,
    pub suggestion_active: bool,
    pub suggestion_start: usize,
    pub suggestion_end: usize,
}

fn default_metrics() -> Metrics { Metrics { cw: 8.0, ch: 20.0, ascent: 12.0 } }

pub fn new_pane(app: &Rc<RefCell<AppState>>, id: u64) -> Rc<RefCell<Pane>> {
    new_pane_at(app, id, None)
}

pub fn new_pane_at(app: &Rc<RefCell<AppState>>, id: u64, dir: Option<std::path::PathBuf>) -> Rc<RefCell<Pane>> {
    let (scheme, config, start_dir) = {
        let s = app.borrow();
        let dir = dir.filter(|p| p.is_dir()).or_else(|| Some(s.start_dir.clone()));
        (s.current_scheme(), s.config.clone(), dir.unwrap_or_else(|| std::path::PathBuf::from("/")))
    };
    let mut grid = TerminalGrid::new(80, 24);
    grid.set_scrollback_limit(config.scrollback_limit as usize);

    let pty = match PtySession::spawn_in(80, 24, Some(start_dir), &scheme.name) {
        Ok(p) => Some(Rc::new(p)),
        Err(e) => {
            grid.feed_bytes(format!("\r\n\x1b[1;31mfinn-terminal: failed to start shell PTY: {e}\x1b[0m\r\n").as_bytes());
            None
        }
    };
    let dead = Rc::new(Cell::new(pty.is_none()));
    let area = DrawingArea::new();
    area.set_can_focus(true);
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.set_size_request(120, 80);
    area.add_events(
        gdk::EventMask::KEY_PRESS_MASK | gdk::EventMask::SCROLL_MASK | gdk::EventMask::SMOOTH_SCROLL_MASK
            | gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK
            | gdk::EventMask::POINTER_MOTION_MASK | gdk::EventMask::FOCUS_CHANGE_MASK,
    );
    let user = crate::system::username();
    let host = crate::system::hostname();
    let pane = Rc::new(RefCell::new(Pane {
        id,
        grid: RefCell::new(grid),
        pty,
        dead,
        exit_code: RefCell::new(None),
        fd_source: RefCell::new(None),
        area: area.clone(),
        title: format!("{user}@{host}:~"),
        renamed: false,
        selection: Selection::default(),
        search: SearchState::default(),
        scroll_offset: 0,
        scroll_target: 0,
        scroll_from: 0,
        scroll_start: Instant::now(),
        scroll_anim: false,
        wheel_frac: 0.0,
        cursor_on: true,
        rain_tick: 0,
        metrics: default_metrics(),
        pad_x: 30.0,
        pad_y: if config.fetch_banner { 250.0 } else { 28.0 },
        has_focus: false,
        banner_visible: config.fetch_banner,
        alt_active: false,
        last_clear: 0,
        progress: None,
        last_bell: 0,
        input_buffer: String::new(),
        suggestions: Vec::new(),
        suggestion_sel: 0,
        suggestion_active: false,
        suggestion_start: 0,
        suggestion_end: 0,
    }));
    setup_pane(app, pane.clone());
    pane
}

pub fn resize_pane(app: &Rc<RefCell<AppState>>, pane: &Rc<RefCell<Pane>>, width: i32, height: i32) {
    if width < 20 || height < 20 { return; }
    let (family, font_px, split, vertical, line_height, padding_x, show_sysinfo, scheme) = {
        let s = app.borrow();
        (s.font_family.clone(), s.font_size, s.is_split(), s.config.tab_position == "vertical",
         s.config.line_height, s.config.padding_x, !s.config.show_status_bar || s.config.fetch_sysinfo_always, s.current_scheme())
    };
    let metrics = match cairo::ImageSurface::create(cairo::Format::ARgb32, 16, 16) {
        Ok(surf) => match cairo::Context::new(&surf) { Ok(cr) => render::measure(&cr, &family, font_px, line_height), Err(_) => default_metrics() },
        Err(_) => default_metrics(),
    };
    let mut p = pane.borrow_mut();
    let alt = p.grid.borrow().alt_screen_active();
    let compact = split || width < 760;
    let show_banner = p.banner_visible && !alt;
    let px = render::pad_x(split, padding_x);
    let fscale = render::fetch_scale(font_px);
    let py = render::pad_y(show_banner, split, alt, vertical, compact, fscale, show_sysinfo);
    let cols = (((f64::from(width) - 2.0 * px) / metrics.cw).floor().max(10.0)) as usize;
    let rows = (((f64::from(height) - py - 10.0) / metrics.ch).floor().max(3.0)) as usize;
    p.metrics = metrics;
    p.pad_x = px;
    p.pad_y = py;
    {
        let mut ansi = [((0u8, 0u8, 0u8)); 16];
        for i in 0..8 {
            let n = scheme.normal[i];
            ansi[i] = (n.r, n.g, n.b);
            let b = scheme.bright[i];
            ansi[i + 8] = (b.r, b.g, b.b);
        }
        p.grid.borrow_mut().set_scheme_colors(&scheme.name, (scheme.ink.r, scheme.ink.g, scheme.ink.b), (scheme.bg.r, scheme.bg.g, scheme.bg.b), ansi);
    }
    p.grid.borrow_mut().resize_px(cols, rows, metrics.cw.round().max(1.0) as u32, metrics.ch.round().max(1.0) as u32);
    if let Some(ref pty) = p.pty { pty.resize(cols as u16, rows as u16); }
    let has_search = p.search.active && !p.search.query.is_empty();
    drop(p);
    if has_search { rebuild_search(pane); }
}

pub fn resize_all(app: &Rc<RefCell<AppState>>) {
    let panes: Vec<_> = app.borrow().tabs.clone();
    for pane in panes {
        let (w, h) = { let p = pane.borrow(); (p.area.allocated_width(), p.area.allocated_height()) };
        resize_pane(app, &pane, w, h);
        pane.borrow().area.queue_draw();
    }
}

fn setup_pane(app: &Rc<RefCell<AppState>>, pane: Rc<RefCell<Pane>>) {
    {
        let app_d = app.clone();
        let pane_d = pane.clone();
        pane.borrow().area.connect_draw(move |a, cr| {
            let (scheme, config, family, font_px, split, active, fetch_info) = {
                let s = app_d.borrow();
                (s.current_scheme(), s.config.clone(), s.font_family.clone(), s.font_size, s.is_split(), s.active_id == pane_d.borrow().id, s.fetch_info.clone())
            };
            let mut p = pane_d.borrow_mut();
            let width = f64::from(a.allocated_width());
            let height = f64::from(a.allocated_height());
            let metrics = render::measure(cr, &family, font_px, config.line_height);
            p.metrics = metrics;
            let alt = p.grid.borrow().alt_screen_active();
            let compact = split || width < 760.0;
            let show_banner = p.banner_visible && !alt;
            let px = render::pad_x(split, config.padding_x);
            let fscale = render::fetch_scale(font_px);
            let py = render::pad_y(show_banner, split, alt, config.tab_position == "vertical", compact, fscale, !config.show_status_bar || config.fetch_sysinfo_always);
            p.pad_x = px; p.pad_y = py;
            let grid = p.grid.borrow();
            let sel = if p.selection.is_empty() { None } else { Some(p.selection.normalized()) };
            let vertical = config.tab_position == "vertical";
            let rightmost = if split { app_d.borrow().split_right == Some(p.id) } else { true };
            let st = render::RenderState {
                grid: &grid, scheme: &scheme, config: &config, font_family: &family, font_px,
                metrics, focused: p.has_focus, cursor_on: p.cursor_on, selection: sel,
                matches: &p.search.matches, current_match: p.search.idx,
                rain_tick: p.rain_tick, banner: Some(&fetch_info), show_banner, split, active_pane: active,
                suggestions: &p.suggestions, suggestion_sel: p.suggestion_sel, suggestion_active: p.suggestion_active,
                round_top_right: vertical && rightmost,
            };
            render::draw(cr, width, height, &st);
            glib::Propagation::Proceed
        });
    }
    {
        let app_s = app.clone();
        let pane_s = pane.clone();
        pane.borrow().area.connect_size_allocate(move |_, alloc| {
            resize_pane(&app_s, &pane_s, alloc.width(), alloc.height());
        });
    }
    {
        let app_k = app.clone();
        let pane_k = pane.clone();
        pane.borrow().area.connect_key_press_event(move |a, ev| {
            a.grab_focus();
            if crate::handle_key_shortcut(&app_k, ev) { return glib::Propagation::Stop; }
            let mods = ev.state();
            let ctrl = mods.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
            let key = ev.keyval();
            use gdk::keys::constants as k;
            if ctrl && !shift {
                if key == k::c {
                    let has_sel = !pane_k.borrow().selection.is_empty();
                    if has_sel { copy_selection(&pane_k); } else {
                        { let mut p = pane_k.borrow_mut(); p.input_buffer.clear(); close_suggestions(&mut p); p.area.queue_draw(); }
                        write_input(&app_k, &pane_k, b"\x03");
                    }
                    return glib::Propagation::Stop;
                }
                if key == k::v {
                    let pid = pane_k.borrow().id;
                    paste_clipboard(&app_k, pid, false);
                    return glib::Propagation::Stop;
                }
                if key == k::u {
                    let mut p = pane_k.borrow_mut();
                    p.input_buffer.clear();
                    close_suggestions(&mut p);
                    p.area.queue_draw();
                }
            }
            // Completion popup / Tab completion
            {
                let mut p = pane_k.borrow_mut();
                if p.suggestion_active {
                    match key {
                        k::Escape => {
                            close_suggestions(&mut p);
                            p.area.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        k::Tab | k::Down | k::KP_Down => {
                            if !p.suggestions.is_empty() {
                                p.suggestion_sel = (p.suggestion_sel + 1) % p.suggestions.len();
                            }
                            p.area.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        k::Up | k::KP_Up | k::ISO_Left_Tab => {
                            if !p.suggestions.is_empty() {
                                let n = p.suggestions.len();
                                p.suggestion_sel = (p.suggestion_sel + n - 1) % n;
                            }
                            p.area.queue_draw();
                            return glib::Propagation::Stop;
                        }
                        k::Return | k::KP_Enter => {
                            drop(p);
                            apply_suggestion(&app_k, &pane_k);
                            return glib::Propagation::Stop;
                        }
                        _ => { close_suggestions(&mut p); p.area.queue_draw(); }
                    }
                }
                if key == k::Tab && !ctrl && !shift && !p.grid.borrow().alt_screen_active() && app_k.borrow().config.smart_predictions {
                    let line = current_input_line(&p);
                    let cwd = p.pty.as_ref().and_then(|pty| pty.cwd()).unwrap_or_else(|| app_k.borrow().start_dir.clone());
                    if let Some((items, start, end)) = complete_line(&line, &cwd) {
                        if !items.is_empty() {
                            p.suggestions = items;
                            p.suggestion_sel = 0;
                            p.suggestion_active = true;
                            p.suggestion_start = start;
                            p.suggestion_end = end;
                            p.area.queue_draw();
                            return glib::Propagation::Stop;
                        }
                    }
                }
                // keep our input buffer roughly in sync for completion applications
                if key == k::Return || key == k::KP_Enter {
                    p.input_buffer.clear();
                } else if key == k::BackSpace {
                    p.input_buffer.pop();
                } else if !ctrl {
                    if let Some(ch) = key.to_unicode() {
                        if !ch.is_control() {
                            let is_nav = matches!(key, k::Up | k::Down | k::Left | k::Right | k::Home | k::End | k::Page_Up | k::Page_Down | k::Tab | k::ISO_Left_Tab);
                            if is_nav { p.input_buffer.clear(); } else { p.input_buffer.push(ch); }
                        }
                    }
                }
            }
            let (app_cursor, alt_screen, page_lines, gdk_keyval, key_text) = {
                let p = pane_k.borrow();
                let g = p.grid.borrow();
                (g.app_cursor_keys, g.alt_screen_active(), g.rows.saturating_sub(1).max(1) as isize, key, key.to_unicode().map(|c| c.to_string()))
            };
            if matches!(key, k::Page_Up | k::Page_Down) && !alt_screen {
                if key == k::Page_Up { bump_scroll(&pane_k, page_lines); } else { bump_scroll(&pane_k, -page_lines); }
                crate::ui::kick_anim(&app_k);
                app_k.borrow().queue_draw_all();
                return glib::Propagation::Stop;
            }
            scroll_to_bottom(&app_k, &pane_k);
            let alt_m = mods.contains(gdk::ModifierType::MOD1_MASK);
            let super_m = mods.contains(gdk::ModifierType::SUPER_MASK);
            let encoded = {
                let p = pane_k.borrow();
                let g = p.grid.borrow();
                g.encode_key(*gdk_keyval, key_text.as_deref(), shift, alt_m, ctrl, super_m)
            };
            if let Some(bytes) = encoded.or_else(|| encode_key(ev, app_cursor)) {
                write_input(&app_k, &pane_k, &bytes);
                pane_k.borrow().area.queue_draw();
            }
            glib::Propagation::Stop
        });
    }
    {
        let pane_f = pane.clone();
        pane.borrow().area.connect_focus_in_event(move |_, _| {
            if let Ok(mut p) = pane_f.try_borrow_mut() { p.has_focus = true; p.cursor_on = true; p.area.queue_draw(); }
            report_focus(&pane_f, true);
            glib::Propagation::Proceed
        });
    }
    {
        let pane_f = pane.clone();
        pane.borrow().area.connect_focus_out_event(move |_, _| {
            if let Ok(mut p) = pane_f.try_borrow_mut() { p.has_focus = false; p.area.queue_draw(); }
            report_focus(&pane_f, false);
            glib::Propagation::Proceed
        });
    }
    {
        let app_m = app.clone();
        let pane_m = pane.clone();
        pane.borrow().area.connect_button_press_event(move |area, ev| {
            area.grab_focus();
            {
                let mut p = pane_m.borrow_mut();
                if p.suggestion_active { close_suggestions(&mut p); p.area.queue_draw(); }
                let pid = p.id;
                drop(p);
                let changed = { let mut s = app_m.borrow_mut(); if s.active_id != pid { s.active_id = pid; true } else { false } };
                if changed {
                    crate::refresh_tabs(&app_m);
                    app_m.borrow().queue_draw_all();
                }
            }
            let button = ev.button();
            let (x, y) = ev.position();
            let mods_bits = mouse_mod_bits(ev.state());
            if matches!(button, 1..=3) {
                let mb = match button { 1 => 0u8, 2 => 1, _ => 2 };
                if send_mouse(&app_m, &pane_m, mb, false, true, x, y, mods_bits) {
                    return glib::Propagation::Stop;
                }
            }
            match button {
                2 => { let pid = pane_m.borrow().id; paste_clipboard(&app_m, pid, true); return glib::Propagation::Stop; }
                3 => { let pid = pane_m.borrow().id; crate::show_terminal_menu(&app_m, pid, area, x, y); return glib::Propagation::Stop; }
                1 => {
                    if ev.state().contains(gdk::ModifierType::CONTROL_MASK) {
                        let url = url_at_point(&pane_m, x, y);
                        if !url.is_empty() { crate::open_url(&url); return glib::Propagation::Stop; }
                    }
                    if ev.event_type() == gdk::EventType::TripleButtonPress { select_line_at(&pane_m, x, y); return glib::Propagation::Stop; }
                    if ev.event_type() == gdk::EventType::DoubleButtonPress { select_word_at(&pane_m, x, y); return glib::Propagation::Stop; }
                    if let Some((vr, vc)) = cell_at_point(&pane_m, x, y) {
                        let mut p = pane_m.borrow_mut();
                        p.selection.start_row = vr; p.selection.start_col = vc;
                        p.selection.end_row = vr; p.selection.end_col = vc;
                        p.selection.active = true; p.selection.dragging = true;
                        p.area.queue_draw();
                    }
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
            glib::Propagation::Proceed
        });
    }
    {
        let app_m = app.clone();
        let pane_m = pane.clone();
        pane.borrow().area.connect_motion_notify_event(move |_, ev| {
            let (x, y) = ev.position();
            {
                let (modes, dragging) = {
                    let p = pane_m.borrow();
                    let g = p.grid.borrow();
                    (g.mouse_modes(), p.selection.dragging)
                };
                if modes.any || (modes.button && dragging) {
                    let mb = if dragging { 0 } else { 3 };
                    if send_mouse(&app_m, &pane_m, mb, true, true, x, y, mouse_mod_bits(ev.state())) {
                        return glib::Propagation::Stop;
                    }
                }
            }
            if !pane_m.borrow().selection.dragging || !ev.state().contains(gdk::ModifierType::BUTTON1_MASK) {
                return glib::Propagation::Proceed;
            }
            if let Some((vr, vc)) = cell_at_point(&pane_m, x, y) {
                let mut p = pane_m.borrow_mut();
                if p.selection.end_row != vr || p.selection.end_col != vc {
                    p.selection.end_row = vr; p.selection.end_col = vc; p.area.queue_draw();
                }
            }
            glib::Propagation::Stop
        });
    }
    {
        let app_m = app.clone();
        let pane_m = pane.clone();
        pane.borrow().area.connect_button_release_event(move |_, ev| {
            let (x, y) = ev.position();
            if matches!(ev.button(), 1..=3) {
                let mb = match ev.button() { 1 => 0u8, 2 => 1, _ => 2 };
                if send_mouse(&app_m, &pane_m, mb, false, false, x, y, mouse_mod_bits(ev.state())) {
                    return glib::Propagation::Stop;
                }
            }
            if ev.button() != 1 { return glib::Propagation::Proceed; }
            let mut p = pane_m.borrow_mut();
            if !p.selection.dragging { return glib::Propagation::Proceed; }
            p.selection.dragging = false;
            if p.selection.start_row == p.selection.end_row && p.selection.start_col == p.selection.end_col {
                p.selection.active = false;
                p.area.queue_draw();
                return glib::Propagation::Stop;
            }
            let text = selection_text_inner(&p);
            drop(p);
            if !text.is_empty() {
                set_primary_text(&text);
                if app_m.borrow().config.copy_on_select { set_clipboard_text(&text); }
            }
            pane_m.borrow().area.queue_draw();
            glib::Propagation::Stop
        });
    }
    {
        let app_w = app.clone();
        let pane_w = pane.clone();
        pane.borrow().area.connect_scroll_event(move |a, ev| {
            if ev.state().contains(gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Stop;
            }
            {
                let (px, py) = (pane_w.borrow().area.allocated_width() as f64 * 0.5, pane_w.borrow().area.allocated_height() as f64 * 0.5);
                let wheel = match ev.direction() {
                    gdk::ScrollDirection::Up => Some(64u8),
                    gdk::ScrollDirection::Down => Some(65u8),
                    gdk::ScrollDirection::Smooth => {
                        let (_, dy) = ev.delta();
                        if dy > 0.5 { Some(65) } else if dy < -0.5 { Some(64) } else { None }
                    }
                    _ => None,
                };
                if let Some(b) = wheel {
                    if send_mouse(&app_w, &pane_w, b, false, true, px, py, mouse_mod_bits(ev.state())) {
                        return glib::Propagation::Stop;
                    }
                }
            }
            if pane_w.borrow().grid.borrow().alt_screen_active() { return glib::Propagation::Stop; }
            let ch = pane_w.borrow().metrics.ch.max(1.0);
            let speed = app_w.borrow().config.scroll_speed.clamp(0.2, 4.0);
            let lines = match ev.direction() {
                gdk::ScrollDirection::Up => 3.0 * speed,
                gdk::ScrollDirection::Down => -3.0 * speed,
                gdk::ScrollDirection::Smooth => {
                    let (_, dy) = ev.delta();
                    let mut p = pane_w.borrow_mut();
                    p.wheel_frac -= dy * speed;
                    let n = (p.wheel_frac / ch).trunc();
                    if n.abs() >= 1.0 { p.wheel_frac -= n * ch; n * 2.0 } else { 0.0 }
                }
                _ => 0.0,
            };
            if lines != 0.0 { bump_scroll(&pane_w, lines.round() as isize); crate::ui::kick_anim(&app_w); a.queue_draw(); }
            glib::Propagation::Stop
        });
    }

    let pty = pane.borrow().pty.clone();
    if let Some(pty) = pty {
        let app_io = app.clone();
        let pane_io = pane.clone();
        let p_io = pty.clone();
        let src_id = glib::source::unix_fd_add_local(
            p_io.master_fd,
            glib::IOCondition::IN | glib::IOCondition::HUP | glib::IOCondition::ERR,
            move |_, cond| {
                let mut buf = [0u8; 8192];
                let mut responses: Vec<Vec<u8>> = Vec::new();
                let mut clipboard: Option<String> = None;
                let mut title_changed = false;
                let mut eof = false;
                let mut any_data = false;
                let mut need_resize = false;
                let mut render_held = false;
                {
                    let mut p = pane_io.borrow_mut();
                    loop {
                        match p_io.read_available(&mut buf) {
                            Ok(Some(0)) => { eof = true; break; }
                            Ok(Some(n)) => {
                                any_data = true;
                                let (scheme, _) = { let s = app_io.borrow(); (s.current_scheme(), s.config.clone()) };
                                let mut new_title: Option<String> = None;
                                let mut notes: Vec<(String, String)> = Vec::new();
                                {
                                    let mut g = p.grid.borrow_mut();
                                    let prev_title = g.title.clone();
                                    g.feed_bytes(&buf[..n]);
                                    responses.extend(g.take_pty_writes());
                                    if let Some(text) = g.take_clipboard_write() { clipboard = Some(text); }
                                    notes.extend(g.take_notifications().into_iter().map(|n| (n.title, n.body)));
                                    if g.title != prev_title && !g.title.is_empty() { new_title = Some(g.title.clone()); }
                                    let alt = g.alt_screen_active();
                                    let clear = g.clear_count;
                                    let progress = g.progress.clone();
                                    render_held = g.render_held();
                                    let _ = g.take_hold_change();
                                    let bell = g.bell_count;
                                    drop(g);
                                    p.progress = progress;
                                    if bell != p.last_bell {
                                        p.last_bell = bell;
                                        crate::ui::notify(&app_io, "Bell", "Terminal bell", "bell");
                                    }
                                    if alt != p.alt_active { p.alt_active = alt; need_resize = true; }
                                    if clear != p.last_clear {
                                        p.last_clear = clear;
                                        p.banner_visible = false;
                                        need_resize = true;
                                    }
                                }
                                if let Some(t) = new_title { if !p.renamed { p.title = t; title_changed = true; } }
                                for (nt, nb) in notes {
                                    let title = if nt.is_empty() { "Notification".to_owned() } else { nt };
                                    let body = if nb.is_empty() { "Terminal notification".to_owned() } else { nb };
                                    crate::ui::notify(&app_io, &title, &body, "bell");
                                }
                                let _ = &scheme;
                            }
                            Ok(None) => break,
                            Err(_) => { eof = true; break; }
                        }
                    }
                    if any_data {
                        p.cursor_on = true;
                        let new_off = p.grid.borrow().scroll_offset;
                        if new_off != p.scroll_offset {
                            p.scroll_offset = new_off; p.scroll_target = new_off; p.scroll_anim = false;
                            p.grid.borrow_mut().set_scroll_offset(new_off);
                        }
                        if p.search.active && !p.search.query.is_empty() { rebuild_search_locked(&mut p); }
                    }
                }
                for r in responses { p_io.write_all(&r); }
                if let Some(text) = clipboard { set_clipboard_text(&text); }
                if title_changed { crate::refresh_tabs(&app_io); }
                if need_resize {
                    let a = app_io.clone(); let p = pane_io.clone();
                    glib::idle_add_local_once(move || {
                        let (w, h) = { let p = p.borrow(); (p.area.allocated_width(), p.area.allocated_height()) };
                        resize_pane(&a, &p, w, h);
                        p.borrow().area.queue_draw();
                    });
                }
                let reaped = p_io.try_reap();
                if eof || cond.contains(glib::IOCondition::HUP) || reaped.is_some() {
                    let code = reaped.unwrap_or(0);
                    let p = pane_io.borrow_mut();
                    if !p.dead.get() {
                        p.grid.borrow_mut().feed_bytes(b"\r\n[Process exited]\r\n");
                        p.dead.set(true);
                        *p.exit_code.borrow_mut() = Some(code);
                        p.area.queue_draw();
                    }
                    return glib::ControlFlow::Break;
                }
                if any_data && !render_held { pane_io.borrow().area.queue_draw(); }
                glib::ControlFlow::Continue
            },
        );
        *pane.borrow().fd_source.borrow_mut() = Some(src_id);
    }
}

fn encode_key(ev: &gdk::EventKey, app_cursor: bool) -> Option<Vec<u8>> {
    use gdk::keys::constants as k;
    let state = ev.state();
    let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
    let shift = state.contains(gdk::ModifierType::SHIFT_MASK);
    let alt = state.contains(gdk::ModifierType::MOD1_MASK);
    let key = ev.keyval();
    let mods = modifier_code(state);
    let plain_or_mod = |plain: &[u8], fc: char| -> Vec<u8> { if mods == 1 { plain.to_vec() } else { modified_csi(fc, mods) } };
    let mut out: Vec<u8> = match key {
        k::Return | k::KP_Enter => b"\r".to_vec(),
        k::BackSpace => if alt || ctrl { b"\x17".to_vec() } else { vec![0x7f] },
        k::Tab => if shift { b"\x1b[Z".to_vec() } else { b"\t".to_vec() },
        k::ISO_Left_Tab => b"\x1b[Z".to_vec(),
        k::Escape => vec![0x1b],
        k::Up => if mods == 1 && app_cursor { b"\x1bOA".to_vec() } else { plain_or_mod(b"\x1b[A", 'A') },
        k::Down => if mods == 1 && app_cursor { b"\x1bOB".to_vec() } else { plain_or_mod(b"\x1b[B", 'B') },
        k::Right => if mods == 1 && app_cursor { b"\x1bOC".to_vec() } else { plain_or_mod(b"\x1b[C", 'C') },
        k::Left => if mods == 1 && app_cursor { b"\x1bOD".to_vec() } else { plain_or_mod(b"\x1b[D", 'D') },
        k::Home => if mods == 1 && !ctrl && !shift && app_cursor { b"\x1bOH".to_vec() } else if mods == 1 { b"\x1b[H".to_vec() } else { modified_csi('H', mods) },
        k::End => if mods == 1 && !ctrl && !shift && app_cursor { b"\x1bOF".to_vec() } else if mods == 1 { b"\x1b[F".to_vec() } else { modified_csi('F', mods) },
        k::Insert => tilde_key(2, mods),
        k::Delete => tilde_key(3, mods),
        k::Page_Up => tilde_key(5, mods),
        k::Page_Down => tilde_key(6, mods),
        k::F1 => tilde_or_ss3('P', mods), k::F2 => tilde_or_ss3('Q', mods),
        k::F3 => tilde_or_ss3('R', mods), k::F4 => tilde_or_ss3('S', mods),
        k::F5 => tilde_key(15, mods), k::F6 => tilde_key(17, mods), k::F7 => tilde_key(18, mods),
        k::F8 => tilde_key(19, mods), k::F9 => tilde_key(20, mods), k::F10 => tilde_key(21, mods),
        k::F11 => tilde_key(23, mods), k::F12 => tilde_key(24, mods),
        _ => {
            if ctrl {
                let ch = key.to_unicode()?;
                let lower = ch.to_ascii_lowercase();
                let b = lower as u32;
                if (b'a' as u32..=b'z' as u32).contains(&b) { vec![(b - 'a' as u32 + 1) as u8] }
                else { match lower { '[' => vec![0x1b], '\\' => vec![0x1c], ']' => vec![0x1d], '^' => vec![0x1e], '_' => vec![0x1f], ' ' | '@' => vec![0], _ => return None } }
            } else if let Some(ch) = key.to_unicode() {
                let mut b = [0u8; 4]; ch.encode_utf8(&mut b).as_bytes().to_vec()
            } else { return None; }
        }
    };
    if alt && !matches!(key, k::Return | k::Escape | k::Up | k::Down | k::Left | k::Right | k::Home | k::End | k::BackSpace) { out.insert(0, 0x1b); }
    Some(out)
}
fn modifier_code(state: gdk::ModifierType) -> u8 {
    let mut m = 1u8;
    if state.contains(gdk::ModifierType::SHIFT_MASK) { m += 1; }
    if state.contains(gdk::ModifierType::MOD1_MASK) { m += 2; }
    if state.contains(gdk::ModifierType::CONTROL_MASK) { m += 4; }
    m
}
fn modified_csi(fc: char, mods: u8) -> Vec<u8> { format!("\x1b[1;{mods}{fc}").into_bytes() }
fn tilde_key(code: u8, mods: u8) -> Vec<u8> { if mods == 1 { format!("\x1b[{code}~").into_bytes() } else { format!("\x1b[{code};{mods}~").into_bytes() } }
fn tilde_or_ss3(ss3: char, mods: u8) -> Vec<u8> { if mods == 1 { format!("\x1bO{ss3}").into_bytes() } else { format!("\x1b[1;{mods}{ss3}").into_bytes() } }

fn mouse_cell(pane: &Rc<RefCell<Pane>>, x: f64, y: f64) -> (u16, u16) {
    let p = pane.borrow();
    let m = p.metrics;
    let cw = m.cw.max(1.0);
    let ch = m.ch.max(1.0);
    let col = (((x - p.pad_x) / cw).floor() as i64 + 1).clamp(1, p.grid.borrow().cols as i64) as u16;
    let row = (((y - p.pad_y) / ch).floor() as i64 + 1).clamp(1, p.grid.borrow().rows as i64) as u16;
    (col, row)
}

fn mouse_mod_bits(state: gdk::ModifierType) -> u8 {
    let mut m = 0u8;
    if state.contains(gdk::ModifierType::SHIFT_MASK) { m += 4; }
    if state.contains(gdk::ModifierType::MOD1_MASK) { m += 8; }
    if state.contains(gdk::ModifierType::CONTROL_MASK) { m += 16; }
    m
}

/// Send a mouse event to programs that enabled mouse tracking.
/// `button`: 0 left, 1 middle, 2 right, 3 release, 64/65 wheel.
/// `motion`: pointer motion event.
/// Returns true when the event was consumed by mouse tracking.
fn send_mouse(app: &Rc<RefCell<AppState>>, pane: &Rc<RefCell<Pane>>, button: u8, motion: bool, press: bool, x: f64, y: f64, mods: u8) -> bool {
    let (modes, cols, rows) = {
        let p = pane.borrow();
        let g = p.grid.borrow();
        (g.mouse_modes(), g.cols, g.rows)
    };
    let tracking = modes.x10 || modes.normal || modes.button || modes.any;
    if !tracking { return false; }
    if motion && !(modes.any || (modes.button && button != 3)) { return false; }
    let (col, row) = mouse_cell(pane, x, y);
    if col == 0 || row == 0 || col as usize > cols || row as usize > rows { return false; }
    let code = if motion && button == 3 { 35 + mods } else if motion { 32 + button + mods } else { button + mods };
    let payload = if modes.sgr {
        let final_ch = if press || motion { 'M' } else { 'm' };
        format!("\x1b[<{code};{col};{row}{final_ch}").into_bytes()
    } else {
        if !press && !motion && button == 3 && modes.x10 { return true; }
        let cb = if motion && button == 3 { 35 + mods } else if motion { 32 + button + mods } else if !press { 3 + mods } else { button + mods };
        vec![0x1b, b'[', b'M', (cb + 32).min(255), (col.min(223) as u8 + 32), (row.min(223) as u8 + 32)]
    };
    write_input(app, pane, &payload);
    let _ = pane.borrow().area.queue_draw();
    true
}

fn report_focus(pane: &Rc<RefCell<Pane>>, focused: bool) {
    let modes = pane.borrow().grid.borrow().mouse_modes();
    if !modes.focus { return; }
    let seq: &[u8] = if focused { b"\x1b[I" } else { b"\x1b[O" };
    if let Some(ref pty) = pane.borrow().pty { pty.write_all(seq); }
}

pub fn write_input(app: &Rc<RefCell<AppState>>, pane: &Rc<RefCell<Pane>>, bytes: &[u8]) {
    if bytes.is_empty() { return; }
    let id = pane.borrow().id;
    let partner = app.borrow().split_partner_of(id);
    if let Some(ref pty) = pane.borrow().pty { pty.write_all(bytes); }
    if let Some(pid) = partner {
        if let Some(other) = app.borrow().tab_by_id(pid) {
            if let Some(ref pty) = other.borrow().pty { pty.write_all(bytes); }
        }
    }
}
fn set_clipboard_text(text: &str) { Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(text); }
fn set_primary_text(text: &str) { Clipboard::get(&gdk::SELECTION_PRIMARY).set_text(text); }

pub fn paste_clipboard(app: &Rc<RefCell<AppState>>, pane_id: u64, primary: bool) {
    let clip = if primary { Clipboard::get(&gdk::SELECTION_PRIMARY).wait_for_text() } else { Clipboard::get(&gdk::SELECTION_CLIPBOARD).wait_for_text() };
    if let Some(text) = clip { if !text.is_empty() { request_paste(app, pane_id, text.to_string()); } }
}
pub fn request_paste(app: &Rc<RefCell<AppState>>, pane_id: u64, text: String) {
    let guard = app.borrow().config.paste_guard;
    if guard && text.contains('\n') {
        let lines = text.lines().filter(|l| !l.trim().is_empty()).count().max(1);
        app.borrow_mut().pending_paste = Some((pane_id, text, lines));
        crate::show_paste_dialog(app, lines);
    } else { insert_paste(app, pane_id, &text); }
}
pub fn insert_paste(app: &Rc<RefCell<AppState>>, pane_id: u64, text: &str) {
    let Some(pane) = app.borrow().tab_by_id(pane_id) else { return };
    scroll_to_bottom(app, &pane);
    let bracketed = pane.borrow().grid.borrow().bracketed_paste;
    let payload = if bracketed { format!("\x1b[200~{text}\x1b[201~").into_bytes() } else { text.as_bytes().to_vec() };
    write_input(app, &pane, &payload);
    {
        let mut p = pane.borrow_mut();
        close_suggestions(&mut p);
        if text.contains('\n') { p.input_buffer.clear(); } else { p.input_buffer.push_str(text); }
    }
    pane.borrow().area.queue_draw();
}
pub fn confirm_paste(app: &Rc<RefCell<AppState>>) {
    let pending = app.borrow_mut().pending_paste.take();
    if let Some((pid, text, _)) = pending { insert_paste(app, pid, &text); }
    crate::focus_active(app);
}
pub fn cancel_paste(app: &Rc<RefCell<AppState>>) { app.borrow_mut().pending_paste = None; crate::focus_active(app); }

pub fn copy_selection(pane: &Rc<RefCell<Pane>>) {
    let text = selection_text(pane);
    if !text.is_empty() { set_clipboard_text(&text); }
}
pub fn copy_selection_or_screen(pane: &Rc<RefCell<Pane>>) -> bool {
    let p = pane.borrow();
    let text = if p.selection.is_empty() { p.grid.borrow().screen_text() } else { selection_text_inner(&p) };
    if text.is_empty() { return false; }
    set_clipboard_text(&text);
    true
}
pub fn copy_all(pane: &Rc<RefCell<Pane>>) {
    let text = pane.borrow().grid.borrow().all_text();
    if !text.is_empty() { set_clipboard_text(&text); }
}
pub fn select_all(pane: &Rc<RefCell<Pane>>) {
    let mut p = pane.borrow_mut();
    let grid = p.grid.borrow();
    let total = grid.total_lines(); let cols = grid.cols;
    drop(grid);
    p.selection.start_row = 0; p.selection.start_col = 0;
    p.selection.end_row = total.saturating_sub(1); p.selection.end_col = cols.saturating_sub(1);
    p.selection.active = true; p.selection.dragging = false;
    p.area.queue_draw();
}
pub fn clear_screen(app: &Rc<RefCell<AppState>>, pane: &Rc<RefCell<Pane>>) {
    {
        let mut p = pane.borrow_mut();
        let mut grid = p.grid.borrow_mut();
        grid.clear_screen();
        grid.clear_scrollback();
        drop(grid);
        p.scroll_offset = 0; p.scroll_target = 0; p.scroll_anim = false;
        p.selection.active = false;
        p.banner_visible = false;
        if p.search.active { rebuild_search_locked(&mut p); }
    }
    let (w, h) = { let p = pane.borrow(); (p.area.allocated_width(), p.area.allocated_height()) };
    resize_pane(app, pane, w, h);
    pane.borrow().area.queue_draw();
}

fn selection_text(pane: &Rc<RefCell<Pane>>) -> String { selection_text_inner(&pane.borrow()) }
fn selection_text_inner(p: &Pane) -> String {
    if p.selection.is_empty() { return String::new(); }
    let grid = p.grid.borrow();
    let (r0, c0, r1, c1) = p.selection.normalized();
    grid.selection_text(r0, c0, r1, c1)
}

fn cell_at_point(pane: &Rc<RefCell<Pane>>, x: f64, y: f64) -> Option<(usize, usize)> {
    let p = pane.borrow();
    let m = p.metrics;
    if m.cw <= 0.0 || m.ch <= 0.0 { return None; }
    let grid = p.grid.borrow();
    let row = ((y - p.pad_y) / m.ch).floor() as i64;
    let col = ((x - p.pad_x) / m.cw).floor() as i64;
    let row = row.clamp(0, grid.rows as i64 - 1) as usize;
    let col = col.clamp(0, grid.cols as i64 - 1) as usize;
    let sb = grid.scrollback_len();
    let vrow = (sb.saturating_sub(p.scroll_offset) + row).min(sb + grid.rows.saturating_sub(1));
    Some((vrow, col))
}
fn select_line_at(pane: &Rc<RefCell<Pane>>, x: f64, y: f64) {
    let Some((vr, vc)) = cell_at_point(pane, x, y) else { return };
    let line = pane.borrow().grid.borrow().select_line(vr, vc);
    let mut p = pane.borrow_mut();
    if let Some((r0, c0, r1, c1)) = line {
        p.selection.start_row = r0; p.selection.start_col = c0;
        p.selection.end_row = r1; p.selection.end_col = c1;
    }
    p.selection.active = true;
    p.selection.dragging = false;
    drop(p);
    let text = selection_text(pane);
    if !text.is_empty() { set_primary_text(&text); }
    pane.borrow().area.queue_draw();
}

fn select_word_at(pane: &Rc<RefCell<Pane>>, x: f64, y: f64) {
    let Some((vr, vc)) = cell_at_point(pane, x, y) else { return };
    let word = pane.borrow().grid.borrow().select_word(vr, vc);
    let mut p = pane.borrow_mut();
    if let Some((r0, c0, r1, c1)) = word {
        p.selection.start_row = r0; p.selection.start_col = c0;
        p.selection.end_row = r1; p.selection.end_col = c1;
    } else {
        p.selection.start_row = vr; p.selection.start_col = vc;
        p.selection.end_row = vr; p.selection.end_col = vc;
    }
    p.selection.active = true; p.selection.dragging = false;
    drop(p);
    let text = selection_text(pane);
    if !text.is_empty() { set_primary_text(&text); }
    pane.borrow().area.queue_draw();
}

pub fn jump_prompt(_app: &Rc<RefCell<AppState>>, pane: &Rc<RefCell<Pane>>, backward: bool) {
    let mut p = pane.borrow_mut();
    let grid = p.grid.borrow();
    let sb = grid.scrollback_len();
    let total = grid.total_lines();
    if total == 0 { return; }
    let top = sb.saturating_sub(p.scroll_offset);
    let from = if backward { top.saturating_sub(1) } else { (top + grid.rows).min(total) };
    let mut found = None;
    if backward {
        for r in (0..=from.min(total.saturating_sub(1))).rev() {
            if grid.row_is_prompt(r) { found = Some(r); break; }
        }
    } else {
        for r in from..total {
            if grid.row_is_prompt(r) { found = Some(r); break; }
        }
    }
    drop(grid);
    if let Some(row) = found {
        let offset = if row < sb { sb - row } else { 0 };
        p.scroll_offset = offset.min(sb);
        p.scroll_target = p.scroll_offset;
        p.scroll_anim = false;
        p.grid.borrow_mut().set_scroll_offset(p.scroll_offset);
        p.area.queue_draw();
    }
}

pub fn scroll_to_bottom(_app: &Rc<RefCell<AppState>>, pane: &Rc<RefCell<Pane>>) {
    let mut p = pane.borrow_mut();
    p.scroll_target = 0; p.scroll_anim = false;
    if p.scroll_offset != 0 { p.scroll_offset = 0; p.grid.borrow_mut().scroll_to_bottom(); p.area.queue_draw(); }
    else { p.grid.borrow_mut().scroll_to_bottom(); }
}
pub fn bump_scroll(pane: &Rc<RefCell<Pane>>, lines: isize) {
    let mut p = pane.borrow_mut();
    if p.grid.borrow().alt_screen_active() { return; }
    let max = p.grid.borrow().scrollback_len() as isize;
    let next = (p.scroll_target as isize + lines).clamp(0, max) as usize;
    if next != p.scroll_target {
        if !p.scroll_anim { p.scroll_anim = true; p.scroll_from = p.scroll_offset; p.scroll_start = Instant::now(); }
        p.scroll_target = next;
    }
}
pub fn tick_scroll(pane: &Rc<RefCell<Pane>>) -> bool {
    let mut p = pane.borrow_mut();
    if !p.scroll_anim { return false; }
    let elapsed = p.scroll_start.elapsed().as_secs_f64();
    let t = (elapsed / 0.09).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t) * (1.0 - t);
    let want = (p.scroll_from as f64 + (p.scroll_target as f64 - p.scroll_from as f64) * eased).round() as usize;
    let mut changed = false;
    if want != p.scroll_offset { p.scroll_offset = want; p.grid.borrow_mut().set_scroll_offset(want); changed = true; }
    if t >= 1.0 || p.scroll_offset == p.scroll_target {
        if p.scroll_offset != p.scroll_target { p.scroll_offset = p.scroll_target; p.grid.borrow_mut().set_scroll_offset(p.scroll_target); }
        p.scroll_anim = false; changed = true;
    }
    if changed { p.area.queue_draw(); }
    changed
}

pub fn rebuild_search(pane: &Rc<RefCell<Pane>>) { let mut p = pane.borrow_mut(); rebuild_search_locked(&mut p); p.area.queue_draw(); }
fn rebuild_search_locked(p: &mut Pane) {
    p.search.matches.clear();
    if p.search.query.is_empty() { p.search.idx = None; return; }
    let grid = p.grid.borrow();
    for hit in grid.search(&p.search.query, p.search.case_sensitive) {
        p.search.matches.push(SearchMatch { vrow: hit.vrow, col: hit.col, len: hit.len });
    }
    drop(grid);
    let count = p.search.matches.len();
    if count == 0 { p.search.idx = None; }
    else if let Some(i) = p.search.idx { p.search.idx = Some(i.min(count - 1)); }
    else { p.search.idx = Some(0); }
}
pub fn set_search_query(pane: &Rc<RefCell<Pane>>, query: &str, case_sensitive: bool) -> (usize, Option<usize>) {
    let mut p = pane.borrow_mut();
    p.search.active = true; p.search.query = query.to_owned(); p.search.case_sensitive = case_sensitive;
    rebuild_search_locked(&mut p);
    if let Some(idx) = p.search.idx { scroll_to_match_locked(&mut p, idx); }
    let res = (p.search.matches.len(), p.search.idx);
    p.area.queue_draw();
    res
}
pub fn search_step(pane: &Rc<RefCell<Pane>>, backward: bool) -> (usize, Option<usize>) {
    let mut p = pane.borrow_mut();
    let count = p.search.matches.len();
    if count == 0 { return (0, None); }
    let cur = p.search.idx.unwrap_or(0);
    let next = if backward { (cur + count - 1) % count } else { (cur + 1) % count };
    p.search.idx = Some(next);
    scroll_to_match_locked(&mut p, next);
    p.area.queue_draw();
    (count, Some(next))
}
fn scroll_to_match_locked(p: &mut Pane, idx: usize) {
    let Some(mt) = p.search.matches.get(idx) else { return };
    let grid = p.grid.borrow();
    let sb = grid.scrollback_len(); let rows = grid.rows; let vrow = mt.vrow;
    drop(grid);
    let offset = (sb as isize - vrow as isize + (rows as isize) / 2).clamp(0, sb as isize) as usize;
    p.scroll_offset = offset; p.scroll_target = offset; p.scroll_anim = false;
    p.grid.borrow_mut().set_scroll_offset(offset);
}
pub fn end_search(pane: &Rc<RefCell<Pane>>) {
    let mut p = pane.borrow_mut();
    p.search.active = false; p.search.query.clear(); p.search.matches.clear(); p.search.idx = None;
    p.area.queue_draw();
}

pub fn url_at_point(pane: &Rc<RefCell<Pane>>, x: f64, y: f64) -> String {
    let Some((vr, vc)) = cell_at_point(pane, x, y) else { return String::new() };
    let p = pane.borrow();
    let grid = p.grid.borrow();
    if let Some(uri) = grid.hyperlink_at(vr, vc) {
        return uri;
    }
    let Some(row) = grid.virtual_row(vr) else { return String::new() };
    let is_url_char = |cp: char| -> bool {
        let c = cp as u32;
        if cp == '\0' || cp == ' ' || c > 0xFFFF { return false; }
        !matches!(cp, '"' | '\'' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';')
    };
    let mut c0 = vc.min(row.len().saturating_sub(1)); let mut c1 = c0;
    while c0 > 0 && row.get(c0 - 1).map(|c| is_url_char(c.ch)).unwrap_or(false) { c0 -= 1; }
    while c1 + 1 < row.len() && row.get(c1 + 1).map(|c| is_url_char(c.ch)).unwrap_or(false) { c1 += 1; }
    let mut word = String::new();
    for c in c0..=c1 { if let Some(cell) = row.get(c) { if cell.ch != '\0' { word.push(cell.ch); } } }
    let word = word.trim().to_owned();
    if word.starts_with("http://") || word.starts_with("https://") { return word; }
    if word.starts_with("www.") && word.contains('.') { return format!("https://{word}"); }
    String::new()
}
pub fn open_url(url: &str) {
    if url.is_empty() { return; }
    if std::process::Command::new("finn-open").arg(url).spawn().is_err() {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

fn close_suggestions(p: &mut Pane) {
    p.suggestion_active = false;
    p.suggestions.clear();
    p.suggestion_sel = 0;
}

fn current_input_line(p: &Pane) -> String {
    if !p.input_buffer.is_empty() { return p.input_buffer.clone(); }
    let g = p.grid.borrow();
    if g.alt_screen_active() || g.scroll_offset != 0 { return String::new(); }
    let row = g.visible_row(g.cursor_y);
    if row.is_empty() { return String::new(); }
    let cx = g.cursor_x.min(row.len());
    let mut line = String::new();
    for cell in &row[..cx] { if cell.ch != '\0' { line.push(cell.ch); } }
    if let Some(pos) = line.rfind(|c| matches!(c, '>' | '❯' | '$' | '#' | 'λ')) { line = line[pos + 1..].to_owned(); }
    line.trim_start().to_owned()
}

fn path_completions(token: &str, cwd: &std::path::Path, dirs_only: bool) -> Vec<String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let (base, repl_prefix, name_prefix): (std::path::PathBuf, String, String) = if token == "~" || token.starts_with("~/") {
        let rest = token.strip_prefix("~/").unwrap_or("");
        if let Some(pos) = rest.rfind('/') {
            let dir_part = &rest[..=pos];
            (std::path::PathBuf::from(&home).join(dir_part), format!("~/{}", dir_part), rest[pos + 1..].to_owned())
        } else {
            (std::path::PathBuf::from(&home), "~/".into(), rest.to_owned())
        }
    } else if token.starts_with('/') {
        if let Some(pos) = token.rfind('/') {
            let dir_part = &token[..=pos];
            (std::path::PathBuf::from(dir_part), dir_part.to_owned(), token[pos + 1..].to_owned())
        } else { (std::path::PathBuf::from("/"), "/".into(), token.to_owned()) }
    } else if let Some(pos) = token.rfind('/') {
        let dir_part = &token[..=pos];
        (cwd.join(dir_part), dir_part.to_owned(), token[pos + 1..].to_owned())
    } else {
        (cwd.to_path_buf(), String::new(), token.to_owned())
    };
    let Ok(rd) = std::fs::read_dir(&base) else { return Vec::new(); };
    let mut items: Vec<String> = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') && !name_prefix.starts_with('.') { continue; }
        if !name.starts_with(&name_prefix) { continue; }
        let path = entry.path();
        let is_dir = std::fs::metadata(&path).map(|m| m.is_dir()).unwrap_or(false);
        if dirs_only && !is_dir { continue; }
        let mut cand = format!("{repl_prefix}{name}");
        if is_dir { cand.push('/'); } else { cand.push(' '); }
        items.push(cand);
    }
    items.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
    items.dedup();
    items.truncate(160);
    items
}

fn command_completions(prefix: &str) -> Vec<String> {
    if prefix.is_empty() { return Vec::new(); }
    let mut out: Vec<String> = Vec::new();
    let builtins = ["cd", "ls", "pwd", "echo", "export", "source", "cat", "grep", "git", "cargo", "clear", "exit", "finn-terminal", "bash", "sh", "nvim", "nano", "mkdir", "rmdir", "rm", "cp", "mv", "touch", "chmod", "sudo", "less", "tail", "head", "top", "ps", "kill"];
    for b in builtins { if b.starts_with(prefix) { out.push(format!("{b} ")); } }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue; };
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.starts_with(prefix) { continue; }
                let is_exec = entry.metadata().map(|m| {
                    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; m.permissions().mode() & 0o111 != 0 }
                    #[cfg(not(unix))] { true }
                }).unwrap_or(false);
                if is_exec { out.push(format!("{name} ")); }
            }
        }
    }
    if let Ok(hist) = std::fs::read_to_string(format!("{}/.bash_history", std::env::var("HOME").unwrap_or_default())) {
        for line in hist.lines().rev().take(400) {
            let first = line.split_whitespace().next().unwrap_or("");
            if !first.is_empty() && first.starts_with(prefix) { out.push(format!("{first} ")); }
        }
    }
    out.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
    out.dedup();
    out.truncate(160);
    out
}

fn complete_line(line: &str, cwd: &std::path::Path) -> Option<(Vec<String>, usize, usize)> {
    let trimmed_end = line.trim_end_matches(' ');
    let (start, end) = if line.ends_with(' ') || line.is_empty() {
        (line.len(), line.len())
    } else {
        let start = trimmed_end.rfind(' ').map(|i| i + 1).unwrap_or(0);
        (start, line.len())
    };
    let token: String = line.get(start..end).unwrap_or("").to_owned();
    let first_word = line.split_whitespace().next().unwrap_or("");
    let mut items = if start == 0 {
        command_completions(&token)
    } else if matches!(first_word, "cd" | "pushd") {
        path_completions(&token, cwd, true)
    } else {
        path_completions(&token, cwd, false)
    };
    if items.is_empty() { return None; }
    if items.len() > 1 { // keep exact single command usable too
        items.dedup();
    }
    Some((items, start, end))
}

fn apply_suggestion(app: &Rc<RefCell<AppState>>, pane: &Rc<RefCell<Pane>>) {
    let (new_line, id) = {
        let mut p = pane.borrow_mut();
        if !p.suggestion_active || p.suggestions.is_empty() {
            close_suggestions(&mut p);
            return;
        }
        let sel = p.suggestion_sel.min(p.suggestions.len() - 1);
        let item = p.suggestions[sel].clone();
        let base = if p.input_buffer.is_empty() { current_input_line(&p) } else { p.input_buffer.clone() };
        let start = p.suggestion_start.min(base.len());
        let end = p.suggestion_end.min(base.len());
        let new_line = format!("{}{}{}", &base[..start], item, &base[end..]);
        p.input_buffer = new_line.clone();
        close_suggestions(&mut p);
        let id = p.id;
        p.area.queue_draw();
        (new_line, id)
    };
    let _ = id;
    scroll_to_bottom(app, pane);
    // replace shell's current line and type the completed one
    let mut payload = b"\x15".to_vec();
    payload.extend_from_slice(new_line.as_bytes());
    if let Some(ref pty) = pane.borrow().pty { pty.write_all(&payload); }
    pane.borrow().area.queue_draw();
}

pub fn refresh_fetch_pane(app: &Rc<RefCell<AppState>>, pane: &Rc<RefCell<Pane>>) {
    {
        let mut p = pane.borrow_mut();
        p.banner_visible = true;
    }
    let (w, h) = { let p = pane.borrow(); (p.area.allocated_width(), p.area.allocated_height()) };
    resize_pane(app, pane, w, h);
    pane.borrow().area.queue_draw();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_completion_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("finn-completion-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Documents")).unwrap();
        fs::create_dir_all(dir.join("Downloads")).unwrap();
        fs::write(dir.join("notes.txt"), "x").unwrap();
        dir
    }

    #[test]
    fn cd_completion_lists_directories_with_slash() {
        let dir = temp_completion_dir("dirs");
        let items = path_completions("", &dir, true);
        assert!(items.contains(&"Documents/".to_string()));
        assert!(items.contains(&"Downloads/".to_string()));
        assert!(!items.iter().any(|i| i.starts_with("notes")));
        let items = path_completions("Do", &dir, true);
        assert!(items.iter().any(|i| i == "Documents/"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn complete_line_targets_last_token() {
        let dir = temp_completion_dir("line");
        let (items, start, end) = complete_line("cd Do", &dir).expect("completion");
        assert_eq!((start, end), (3, 5));
        assert!(items.iter().any(|i| i == "Documents/"));
        let (items, start, end) = complete_line("cd ", &dir).expect("dir list");
        assert_eq!((start, end), (3, 3));
        assert!(items.len() >= 2);
        let _ = fs::remove_dir_all(dir);
    }
}
