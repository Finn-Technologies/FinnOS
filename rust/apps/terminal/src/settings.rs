//! Compact Settings window styled after the FinnOS system Settings app.

use std::{cell::{Cell, RefCell}, collections::{HashMap, HashSet}, fs, os::unix::fs::PermissionsExt, process::Command, rc::{Rc, Weak}, time::Instant};

use finn_ui::glass::rounded_rect_path;
use finn_ui::preferences;
use gtk::{cairo, gdk, glib, prelude::*};

use crate::{
    config::{self, Config},
    render::{brand_mark, draw_icon, draw_tab_icon, fill_round, stroke_round, text_mono, text_mono_vcenter, text_ui, text_ui_vcenter, ui_width},
    state::AppState,
    theme::Rgb,
};

const WIN_W: i32 = 800;
const WIN_H: i32 = 500;
const SIDE_W: f64 = 250.0;
const SX: f64 = 262.0;
const SW: f64 = 526.0;
const RX: f64 = 788.0;
const TOP: f64 = 54.0;
const ROW_H: f64 = 38.0;
const GAP: f64 = 10.0;
const NAV_START: f64 = 92.0;
const NAV_H: f64 = 36.0;
const NAV_STEP: f64 = 39.0;
const TOGGLE_W: f64 = 30.0;
const TOGGLE_H: f64 = 18.0;
const TX: f64 = RX - 12.0 - TOGGLE_W;

const PAGE_TITLES: [&str; 7] = ["Appearance", "Tabs", "Status bar", "API keys", "Fetch", "Behaviour", "Configuration"];
const PAGE_ICONS: [&str; 7] = ["palette", "columns-2", "activity", "key-round", "terminal", "sliders-horizontal", "folder"];
const PAGE_BADGES: [u32; 7] = [0x2F3440, 0x007BFF, 0x007BFF, 0xFF9500, 0x00A6A6, 0x5856D6, 0x6B7280];
const PAGE_KEYWORDS: [&str; 7] = ["theme colour scheme font background transparency", "tabs vertical icons session", "status bar cpu ram disk gpu clock load command", "api keys providers tokens agents.env", "fetch banner rain extended", "behaviour cursor copy paste scrollback completion broadcast", "config file reload shortcuts"];

#[derive(Clone)]
struct Provider {
    name: String,
    env: String,
    letter: String,
}

struct Palette {
    dark: bool,
    ink: Rgb,
    dim: Rgb,
    mute: Rgb,
    accent: Rgb,
    card: Rgb,
    card_a: f64,
    border: Rgb,
    border_a: f64,
    sep: Rgb,
    sep_a: f64,
    field: Rgb,
    field_a: f64,
    hover: Rgb,
    hover_a: f64,
}

fn palette() -> Palette {
    let dark = preferences::is_dark();
    let (ar, ag, ab, _) = preferences::accent_rgba();
    let accent = Rgb::new(
        (ar * 255.0).round().clamp(0.0, 255.0) as u8,
        (ag * 255.0).round().clamp(0.0, 255.0) as u8,
        (ab * 255.0).round().clamp(0.0, 255.0) as u8,
    );
    if dark {
        Palette {
            dark, ink: Rgb::hex(0xF2F4F8), dim: Rgb::hex(0xA8B0C0), mute: Rgb::hex(0x6C7586), accent,
            card: Rgb::hex(0x171B24), card_a: 0.94, border: Rgb::hex(0xFFFFFF), border_a: 0.095,
            sep: Rgb::hex(0xFFFFFF), sep_a: 0.08, field: Rgb::hex(0xFFFFFF), field_a: 0.06,
            hover: Rgb::hex(0xFFFFFF), hover_a: 0.10,
        }
    } else {
        Palette {
            dark, ink: Rgb::hex(0x0F141A), dim: Rgb::hex(0x525866), mute: Rgb::hex(0x868E9B), accent,
            card: Rgb::hex(0xFFFFFF), card_a: 0.98, border: Rgb::hex(0x000000), border_a: 0.051,
            sep: Rgb::hex(0x000000), sep_a: 0.06, field: Rgb::hex(0x000000), field_a: 0.045,
            hover: Rgb::hex(0x000000), hover_a: 0.05,
        }
    }
}

fn row_rect(group_y: f64, idx: usize) -> (f64, f64) {
    let y = group_y + idx as f64 * ROW_H;
    (y, y + ROW_H)
}
fn row_center(group_y: f64, idx: usize) -> f64 { group_y + idx as f64 * ROW_H + ROW_H * 0.5 }

fn visible_pages(query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() { return (0..7).collect(); }
    (0..7).filter(|&i| PAGE_TITLES[i].to_lowercase().contains(&q) || PAGE_KEYWORDS[i].contains(&q)).collect()
}

fn nav_layout(query: &str) -> (Vec<(usize, f64)>, Vec<f64>) {
    let mut rows = Vec::new();
    let mut dividers = Vec::new();
    let mut y = NAV_START;
    if query.trim().is_empty() {
        let groups: [&[usize]; 3] = [&[0, 1, 2], &[3, 4], &[5, 6]];
        for (gi, group) in groups.iter().enumerate() {
            if gi > 0 { dividers.push(y + 8.0); y += 16.0; }
            for &page in group.iter() { rows.push((page, y)); y += NAV_STEP; }
        }
    } else {
        for page in visible_pages(query) { rows.push((page, y)); y += NAV_STEP; }
    }
    (rows, dividers)
}

pub struct SettingsWindow {
    pub window: gtk::Window,
    area: gtk::DrawingArea,
    app: Weak<RefCell<AppState>>,
    page: Cell<usize>,
    search: RefCell<String>,
    search_focus: Cell<bool>,
    key_focus: RefCell<Option<usize>>,
    key_values: RefCell<HashMap<String, String>>,
    reveal: RefCell<HashSet<String>>,
    provider_modal: Cell<bool>,
    provider_query: RefCell<String>,
    providers: RefCell<Vec<Provider>>,
    font_modal: Cell<bool>,
    font_hover: Cell<usize>,
    toggle_anim: Rc<RefCell<HashMap<&'static str, (f64, f64, Instant)>>>,
    anim_running: Rc<Cell<bool>>,
}

pub fn open_settings(app: &Rc<RefCell<AppState>>) {
    if let Some(w) = app.borrow().settings_window.clone() {
        w.window.show_all();
        w.window.deiconify();
        w.window.present();
        return;
    }
    if !matches!(app.borrow().overlay, crate::state::OverlayState::None) {
        crate::ui::close_overlay(app);
    }
    let main_window = app.borrow().window.clone();
    let glass = finn_ui::glass::GlassWindow::new("Terminal settings", WIN_W, WIN_H, 12.0);
    glass.set_tint_alpha(0.70);
    glass.window().set_transient_for(Some(&main_window));
    let area = gtk::DrawingArea::new();
    area.set_size_request(WIN_W, WIN_H);
    area.set_can_focus(true);
    area.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK
        | gdk::EventMask::POINTER_MOTION_MASK | gdk::EventMask::KEY_PRESS_MASK);
    glass.set_child(&area);
    glass.show_all();
    preferences::repaint_on_change(&area);

    let providers = vec![
        Provider { name: "Anthropic".into(), env: "ANTHROPIC_API_KEY".into(), letter: "A".into() },
        Provider { name: "OpenAI".into(), env: "OPENAI_API_KEY".into(), letter: "O".into() },
    ];
    let mut key_values = HashMap::new();
    if let Ok(text) = fs::read_to_string(config::agents_env_path()) {
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                key_values.insert(k.trim().to_owned(), v.trim().to_owned());
            }
        }
    }
    let win = Rc::new(SettingsWindow {
        window: glass.window().clone(),
        area: area.clone(),
        app: Rc::downgrade(app),
        page: Cell::new(0),
        search: RefCell::new(String::new()),
        search_focus: Cell::new(false),
        key_focus: RefCell::new(None),
        key_values: RefCell::new(key_values),
        reveal: RefCell::new(HashSet::new()),
        provider_modal: Cell::new(false),
        provider_query: RefCell::new(String::new()),
        providers: RefCell::new(providers),
        font_modal: Cell::new(false),
        font_hover: Cell::new(usize::MAX),
        toggle_anim: Rc::new(RefCell::new(HashMap::new())),
        anim_running: Rc::new(Cell::new(false)),
    });
    app.borrow_mut().settings_window = Some(win.clone());
    setup_window(&win);
    area.grab_focus();
    win.queue_draw();
}

impl SettingsWindow {
    pub fn queue_draw(&self) { self.area.queue_draw(); }
    fn app(&self) -> Option<Rc<RefCell<AppState>>> { self.app.upgrade() }
    fn close(&self) {
        let app = self.app();
        if let Some(a) = &app {
            let mut s = a.borrow_mut();
            if s.settings_window.as_ref().is_some_and(|w| std::ptr::eq(w.as_ref(), self)) {
                s.settings_window = None;
            }
        }
        self.window.close();
        if let Some(a) = app {
            glib::idle_add_local_once(move || crate::ui::restore_main_after_settings(&a));
        }
    }
    fn save_keys(&self) {
        let mut keys: Vec<(String, String)> = self.key_values.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        keys.sort();
        let text: String = keys.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("{k}={v}\n")).collect();
        let path = config::agents_env_path();
        if let Some(parent) = path.parent() { let _ = fs::create_dir_all(parent); }
        if fs::write(&path, text).is_ok() {
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
    }
    fn toggle_progress(&self, id: &'static str, on: bool) -> f64 {
        let map = self.toggle_anim.borrow();
        if let Some((from, to, started)) = map.get(id).copied() {
            let t = (started.elapsed().as_secs_f64() / 0.16).clamp(0.0, 1.0);
            let e = 1.0 - (1.0 - t) * (1.0 - t);
            from + (to - from) * e
        } else if on { 1.0 } else { 0.0 }
    }
    fn animate_toggle(&self, id: &'static str, from: bool, to: bool) {
        let start = (if from { 1.0 } else { 0.0 }, if to { 1.0 } else { 0.0 }, Instant::now());
        self.toggle_anim.borrow_mut().insert(id, start);
        if self.anim_running.replace(true) { return; }
        let area = self.area.clone();
        let anim = self.toggle_anim.clone();
        let running = self.anim_running.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
            let now = Instant::now();
            anim.borrow_mut().retain(|_, (_, _, started)| now.duration_since(*started).as_secs_f64() < 0.18);
            area.queue_draw();
            if anim.borrow().is_empty() { running.set(false); glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
        });
    }
}

fn setup_window(win: &Rc<SettingsWindow>) {
    {
        let w = win.clone();
        win.area.connect_draw(move |a, cr| {
            let (ww, hh) = (f64::from(a.allocated_width()), f64::from(a.allocated_height()));
            draw_settings(cr, &w, ww, hh);
            glib::Propagation::Proceed
        });
    }
    {
        let w = win.clone();
        win.area.connect_button_press_event(move |a, ev| {
            let width = f64::from(a.allocated_width());
            let height = f64::from(a.allocated_height());
            let (x, y) = ev.position();
            if ev.button() != 1 { return glib::Propagation::Stop; }
            if w.provider_modal.get() {
                handle_provider_modal_click(&w, width, height, x, y);
                return glib::Propagation::Stop;
            }
            if w.font_modal.get() {
                handle_font_modal_click(&w, width, height, x, y);
                return glib::Propagation::Stop;
            }
            let (cx, cy, cw, ch) = controls_rect(width);
            if x >= cx && x <= cx + cw && y >= cy && y <= cy + ch {
                let cell = ((x - (cx + 2.0)) / 28.0).floor();
                if cell < 1.0 { if w.window.is_maximized() { w.window.unmaximize(); } else { w.window.maximize(); } }
                else if cell < 2.0 { w.window.iconify(); }
                else { w.close(); }
                return glib::Propagation::Stop;
            }
            if x >= 12.0 && x <= 238.0 && y >= 44.0 && y <= 74.0 {
                w.search_focus.set(true);
                *w.key_focus.borrow_mut() = None;
                a.grab_focus(); w.queue_draw();
                return glib::Propagation::Stop;
            }
            w.search_focus.set(false);
            let (rows, _) = nav_layout(&w.search.borrow());
            if x >= 12.0 && x <= 238.0 {
                for (page, ny) in rows {
                    if y >= ny && y <= ny + NAV_H {
                        w.page.set(page);
                        *w.key_focus.borrow_mut() = None;
                        w.queue_draw();
                        return glib::Propagation::Stop;
                    }
                }
            }
            if y < 48.0 && x > SIDE_W {
                let (rx, ry) = ev.root();
                w.window.begin_move_drag(1, rx as i32, ry as i32, ev.time());
                return glib::Propagation::Stop;
            }
            if y < 48.0 && x <= SIDE_W {
                let (rx, ry) = ev.root();
                w.window.begin_move_drag(1, rx as i32, ry as i32, ev.time());
                return glib::Propagation::Stop;
            }
            handle_page_click(&w, x, y);
            glib::Propagation::Stop
        });
    }
    {
        let w = win.clone();
        win.area.connect_motion_notify_event(move |a, ev| {
            let (x, y) = ev.position();
            let mut redraw = false;
            if w.font_modal.get() {
                let (fx, fy, fw, _fh) = font_modal_rect(a.allocated_width() as f64, a.allocated_height() as f64);
                let opts = config::font_options().len();
                let rows_h = opts as f64 * 36.0;
                let list_y = fy + 48.0;
                let hover = if x >= fx + 12.0 && x <= fx + fw - 12.0 && y >= list_y && y <= list_y + rows_h {
                    (((y - list_y) / 36.0).floor() as usize).min(opts.saturating_sub(1))
                } else { usize::MAX };
                if w.font_hover.replace(hover) != hover { redraw = true; }
            }
            if redraw { w.queue_draw(); }
            glib::Propagation::Proceed
        });
    }
    {
        let w = win.clone();
        win.area.connect_key_press_event(move |_, ev| {
            use gdk::keys::constants as k;
            let key = ev.keyval();
            if w.font_modal.get() {
                if key == k::Escape { w.font_modal.set(false); w.queue_draw(); return glib::Propagation::Stop; }
                if key == k::Return || key == k::KP_Enter {
                    let opts = config::font_options();
                    if let Some(first) = opts.first() { apply_font(&w, &first.0); }
                    w.font_modal.set(false); w.queue_draw();
                    return glib::Propagation::Stop;
                }
                return glib::Propagation::Stop;
            }
            if w.provider_modal.get() {
                if key == k::Escape { w.provider_modal.set(false); w.provider_query.borrow_mut().clear(); w.queue_draw(); return glib::Propagation::Stop; }
                if key == k::BackSpace { w.provider_query.borrow_mut().pop(); w.queue_draw(); return glib::Propagation::Stop; }
                if key == k::Return || key == k::KP_Enter {
                    let q = w.provider_query.borrow().trim().to_lowercase();
                    let list = filtered_providers(&w, &q);
                    if let Some(first) = list.first() { add_provider(&w, first); }
                    return glib::Propagation::Stop;
                }
                if let Some(ch) = key.to_unicode() {
                    if !ch.is_control() { w.provider_query.borrow_mut().push(ch); w.queue_draw(); return glib::Propagation::Stop; }
                }
                return glib::Propagation::Stop;
            }
            if w.search_focus.get() {
                if key == k::Escape { w.search_focus.set(false); w.queue_draw(); return glib::Propagation::Stop; }
                if key == k::BackSpace { w.search.borrow_mut().pop(); w.queue_draw(); return glib::Propagation::Stop; }
                if let Some(ch) = key.to_unicode() {
                    if !ch.is_control() { w.search.borrow_mut().push(ch); w.queue_draw(); return glib::Propagation::Stop; }
                }
                return glib::Propagation::Stop;
            }
            if let Some(idx) = *w.key_focus.borrow() {
                let env = provider_env_at(&w, idx);
                if key == k::Escape || key == k::Return || key == k::KP_Enter {
                    if key != k::Escape { w.save_keys(); }
                    *w.key_focus.borrow_mut() = None;
                    w.queue_draw();
                    return glib::Propagation::Stop;
                }
                if key == k::BackSpace {
                    if let Some(v) = w.key_values.borrow_mut().get_mut(&env) { v.pop(); }
                    w.queue_draw();
                    return glib::Propagation::Stop;
                }
                if let Some(ch) = key.to_unicode() {
                    if !ch.is_control() {
                        w.key_values.borrow_mut().entry(env.clone()).or_default().push(ch);
                        w.queue_draw();
                        return glib::Propagation::Stop;
                    }
                }
                return glib::Propagation::Stop;
            }
            if key == k::Escape { w.close(); return glib::Propagation::Stop; }
            glib::Propagation::Proceed
        });
    }
    let weak = Rc::downgrade(win);
    win.window.connect_destroy(move |_| {
        if let Some(w) = weak.upgrade() {
            if let Some(a) = w.app() {
                let same = {
                    let mut s = a.borrow_mut();
                    let same = s.settings_window.as_ref().is_some_and(|x| std::ptr::eq(x.as_ref(), w.as_ref()));
                    if same { s.settings_window = None; }
                    same
                };
                if same {
                    let a2 = a.clone();
                    glib::idle_add_local_once(move || crate::ui::restore_main_after_settings(&a2));
                }
            }
        }
    });
}


fn controls_rect(width: f64) -> (f64, f64, f64, f64) { (width - 100.0, 10.0, 88.0, 28.0) }

fn group(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, p: &Palette) {
    fill_round(cr, x, y, w, h, 6.0, p.card, p.card_a);
    stroke_round(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 6.0, p.border, p.border_a, 0.5);
}
fn row_sep(cr: &cairo::Context, x: f64, y: f64, w: f64, p: &Palette) {
    fill_round(cr, x + 10.0, y - 0.5, w - 20.0, 1.0, 0.0, p.sep, p.sep_a);
}
fn label(cr: &cairo::Context, x: f64, cy: f64, text: &str, p: &Palette) {
    text_ui_vcenter(cr, x, cy, text, 13.0, 400, p.ink, 1.0, "left");
}
fn caption(cr: &cairo::Context, x: f64, cy: f64, text: &str, p: &Palette) {
    text_ui_vcenter(cr, x, cy, text, 11.0, 400, p.dim, 0.9, "left");
}
fn draw_switch(cr: &cairo::Context, x: f64, y: f64, progress: f64, p: &Palette) {
    let t = progress.clamp(0.0, 1.0);
    let off = if p.dark { Rgb::hex(0xFFFFFF).mix(Rgb::hex(0x101827), 0.86) } else { Rgb::hex(0xCFD4DD) };
    let track = off.mix(p.accent, t);
    fill_round(cr, x, y, TOGGLE_W, TOGGLE_H, 9.0, track, if p.dark { 0.45 + 0.55 * t } else { 1.0 });
    let kx = x + 2.0 + 12.0 * t;
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.16);
    cr.arc(kx + 7.0, y + 9.6, 7.2, 0.0, std::f64::consts::TAU);
    let _ = cr.fill(); cr.new_path();
    cr.set_source_rgb(0xFC as f64 / 255.0, 0xFC as f64 / 255.0, 0xFC as f64 / 255.0);
    cr.arc(kx + 7.0, y + 9.0, 7.0, 0.0, std::f64::consts::TAU);
    let _ = cr.fill(); cr.new_path();
}
fn draw_button(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, text: &str, primary: bool, enabled: bool, p: &Palette) {
    let (fill, fa, fg, fg_a, border, border_a) = if primary {
        (p.accent, if enabled { 1.0 } else { 0.42 }, Rgb::hex(0xFFFFFF), 1.0, p.accent, 0.0)
    } else {
        (if p.dark { Rgb::hex(0xFFFFFF) } else { Rgb::hex(0x000000) }, if p.dark { 0.08 } else { 0.055 }, p.ink, if enabled { 0.92 } else { 0.45 }, p.border, if p.dark { 0.10 } else { 0.07 })
    };
    fill_round(cr, x, y, w, h, 6.0, fill, fa);
    if border_a > 0.0 { stroke_round(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 6.0, border, border_a, 0.5); }
    text_ui_vcenter(cr, x + w * 0.5, y + h * 0.5, text, 12.0, 500, fg, fg_a, "center");
}
fn draw_segmented(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, labels: &[&str], selected: usize, p: &Palette) {
    fill_round(cr, x, y, w, h, 6.0, p.field, p.field_a);
    stroke_round(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 6.0, p.border, p.border_a, 0.5);
    let n = labels.len().max(1) as f64;
    let iw = (w - 4.0) / n;
    for (i, text) in labels.iter().enumerate() {
        let ix = x + 2.0 + i as f64 * iw;
        let sel = i == selected;
        if sel { fill_round(cr, ix, y + 2.0, iw, h - 4.0, 5.0, p.accent, 1.0); }
        text_ui_vcenter(cr, ix + iw * 0.5, y + h * 0.5, text, 11.5, 500, if sel { Rgb::hex(0xFFFFFF) } else { p.ink }, if sel { 1.0 } else { 0.78 }, "center");
    }
}
fn draw_slider(cr: &cairo::Context, x: f64, cy: f64, w: f64, frac: f64, p: &Palette) {
    let f = frac.clamp(0.0, 1.0);
    fill_round(cr, x, cy - 2.5, w, 5.0, 2.5, if p.dark { Rgb::hex(0xFFFFFF) } else { Rgb::hex(0x000000) }, if p.dark { 0.18 } else { 0.12 });
    if f > 0.0 { fill_round(cr, x, cy - 2.5, w * f, 5.0, 2.5, p.accent, 1.0); }
    let tx = x + w * f;
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.18);
    cr.arc(tx, cy + 1.0, 7.2, 0.0, std::f64::consts::TAU);
    let _ = cr.fill(); cr.new_path();
    cr.set_source_rgb(1.0, 1.0, 1.0);
    cr.arc(tx, cy, 6.5, 0.0, std::f64::consts::TAU);
    let _ = cr.fill(); cr.new_path();
}
fn draw_toggle_at(cr: &cairo::Context, w: &SettingsWindow, id: &'static str, group_y: f64, idx: usize, on: bool, p: &Palette) {
    let cy = row_center(group_y, idx);
    draw_switch(cr, TX, cy - 9.0, w.toggle_progress(id, on), p);
}

fn draw_window_chrome(cr: &cairo::Context, w: &SettingsWindow, width: f64, p: &Palette) {
    let _ = w;
    let (x, y, mw, mh) = controls_rect(width);
    fill_round(cr, x, y, mw, mh, 6.0, if p.dark { Rgb::hex(0x222733) } else { Rgb::hex(0xFFFFFF) }, if p.dark { 0.85 } else { 0.92 });
    stroke_round(cr, x + 0.5, y + 0.5, mw - 1.0, mh - 1.0, 6.0, if p.dark { Rgb::hex(0xFFFFFF) } else { Rgb::hex(0x000000) }, if p.dark { 0.095 } else { 0.051 }, 0.5);
    let icon_col = if p.dark { Rgb::hex(0xF5F7FA) } else { Rgb::hex(0x000000) };
    for i in 0..3 {
        let bx = x + 2.0 + i as f64 * 28.0;
        let by = y + 1.0;
        let (name, size) = match i { 0 => ("maximize-2", 12.0), 1 => ("minus", 14.0), _ => ("x", 14.0) };
        draw_icon(cr, name, bx + (28.0 - size) * 0.5, by + (26.0 - size) * 0.5, size, icon_col, 0.85);
    }
}

fn draw_sidebar(cr: &cairo::Context, w: &SettingsWindow, height: f64, p: &Palette) {
    if p.dark { cr.set_source_rgba(11.0 / 255.0, 13.0 / 255.0, 18.0 / 255.0, 0.34); }
    else { cr.set_source_rgba(251.0 / 255.0, 251.0 / 255.0, 253.0 / 255.0, 0.36); }
    cr.rectangle(0.0, 0.0, SIDE_W, height);
    let _ = cr.fill(); cr.new_path();
    cr.set_line_width(1.0);
    if p.dark { cr.set_source_rgba(1.0, 1.0, 1.0, 0.10); } else { cr.set_source_rgba(0.0, 0.0, 0.0, 0.08); }
    cr.move_to(SIDE_W - 0.5, 0.0); cr.line_to(SIDE_W - 0.5, height);
    let _ = cr.stroke(); cr.new_path();

    text_ui_vcenter(cr, 14.0, 26.0, "Settings", 20.0, 600, p.ink, 1.0, "left");
    // Search pill
    let focused = w.search_focus.get();
    fill_round(cr, 12.0, 44.0, 226.0, 30.0, 15.0, if p.dark { Rgb::hex(0xFFFFFF) } else { Rgb::hex(0xFFFFFF) }, if p.dark { 0.08 } else { 0.72 });
    stroke_round(cr, 12.5, 44.5, 225.0, 29.0, 15.0, if focused { p.accent } else { if p.dark { Rgb::hex(0xFFFFFF) } else { Rgb::hex(0x000000) } }, if focused { 0.75 } else { if p.dark { 0.14 } else { 0.10 } }, if focused { 1.0 } else { 0.5 });
    draw_icon(cr, "search", 21.0, 52.0, 14.0, p.ink, 0.65);
    let query = w.search.borrow();
    let shown = if query.is_empty() { "Search anything" } else { query.as_str() };
    text_ui_vcenter(cr, 42.0, 59.0, shown, 12.0, 400, if query.is_empty() { p.mute } else { p.ink }, if query.is_empty() { 0.95 } else { 1.0 }, "left");
    drop(query);

    let (rows, dividers) = nav_layout(&w.search.borrow());
    for dy in dividers {
        fill_round(cr, 16.0, dy - 0.5, 218.0, 1.0, 0.0, p.sep, p.sep_a);
    }
    let current = w.page.get();
    for (page, ny) in rows {
        let selected = page == current;
        if selected {
            fill_round(cr, 12.0, ny, 226.0, NAV_H, 5.0, p.hover, if p.dark { 0.12 } else { 0.10 });
        }
        let center_y = ny + NAV_H * 0.5;
        let badge = if page == 0 && p.dark { Rgb::hex(0x2F3440) } else { Rgb::hex(PAGE_BADGES[page]) };
        cr.set_source_rgb(badge.r as f64 / 255.0, badge.g as f64 / 255.0, badge.b as f64 / 255.0);
        cr.arc(31.0, center_y, 13.0, 0.0, std::f64::consts::TAU);
        let _ = cr.fill(); cr.new_path();
        draw_icon(cr, PAGE_ICONS[page], 22.5, center_y - 8.5, 17.0, Rgb::hex(0xFFFFFF), 1.0);
        text_ui_vcenter(cr, 54.0, center_y, PAGE_TITLES[page], 13.0, if selected { 500 } else { 400 }, p.ink, 1.0, "left");
    }
    if rows_empty(&w.search.borrow()) {
        text_ui_vcenter(cr, 24.0, NAV_START + 18.0, "No results", 12.0, 400, p.mute, 0.9, "left");
    }
}

fn rows_empty(query: &str) -> bool { visible_pages(query).is_empty() }

fn draw_page_appearance(cr: &cairo::Context, w: &SettingsWindow, s: &AppState, p: &Palette) {
    let mono = config::preferred_mono_font();
    let y1 = TOP;
    let h1 = 4.0 * ROW_H;
    group(cr, SX, y1, SW, h1, p);
    for i in 1..4 { row_sep(cr, SX, y1 + i as f64 * ROW_H, SW, p); }
    // Row 0: colour scheme
    let cy = row_center(y1, 0);
    label(cr, SX + 12.0, cy, "Colour scheme", p);
    draw_button(cr, RX - 12.0 - 76.0, cy - 13.0, 76.0, 26.0, "Change…", false, true, p);
    let name = s.current_scheme().name;
    text_ui_vcenter(cr, RX - 12.0 - 76.0 - 10.0 - 48.0, cy, &name, 12.0, 500, p.dim, 0.95, "right");
    for (j, c) in s.current_scheme().swatch.iter().enumerate() {
        let (r, g, b) = c.f();
        cr.set_source_rgba(r, g, b, 1.0);
        cr.arc(RX - 12.0 - 76.0 - 10.0 - 38.0 + j as f64 * 11.0, cy, 3.5, 0.0, std::f64::consts::TAU);
        let _ = cr.fill(); cr.new_path();
    }
    // Row 1: Appearance panel
    let cy = row_center(y1, 1);
    label(cr, SX + 12.0, cy, "Appearance panel", p);
    draw_button(cr, RX - 12.0 - 64.0, cy - 13.0, 64.0, 26.0, "Open", false, true, p);
    // Row 2: Font
    let cy = row_center(y1, 2);
    label(cr, SX + 12.0, cy, "Font", p);
    text_mono_vcenter(cr, &s.font_family, RX - 12.0 - 86.0 - 10.0, cy, &s.font_family, 12.5, 500, p.dim, 0.95, "right");
    draw_button(cr, RX - 12.0 - 86.0, cy - 13.0, 86.0, 26.0, "Choose…", false, true, p);
    // Row 3: Font size
    let cy = row_center(y1, 3);
    label(cr, SX + 12.0, cy, "Font size", p);
    let sx = RX - 12.0 - 100.0;
    fill_round(cr, sx, cy - 13.0, 100.0, 26.0, 6.0, if p.dark { Rgb::hex(0xFFFFFF) } else { Rgb::hex(0x000000) }, if p.dark { 0.08 } else { 0.055 });
    stroke_round(cr, sx + 0.5, cy - 12.5, 99.0, 25.0, 6.0, p.border, if p.dark { 0.10 } else { 0.07 }, 0.5);
    draw_icon(cr, "minus", sx + 8.0, cy - 6.5, 13.0, p.ink, 0.85);
    text_mono_vcenter(cr, &mono, sx + 50.0, cy, &format!("{} px", s.config.font_size), 11.5, 500, p.ink, 0.95, "center");
    draw_icon(cr, "plus", sx + 79.0, cy - 6.5, 13.0, p.ink, 0.85);

    // Group 2: background + cursor + copy
    let y2 = TOP + h1 + GAP;
    let h2 = 3.0 * ROW_H;
    group(cr, SX, y2, SW, h2, p);
    for i in 1..3 { row_sep(cr, SX, y2 + i as f64 * ROW_H, SW, p); }
    let cy = row_center(y2, 0);
    label(cr, SX + 12.0, cy, "Background", p);
    let pct = format!("{:.0}%", s.config.transparency);
    text_mono_vcenter(cr, &mono, RX - 12.0, cy, &pct, 11.5, 400, p.dim, 0.95, "right");
    let slider_x = SX + 140.0;
    let slider_w = (RX - 12.0 - 48.0 - slider_x).max(80.0);
    draw_slider(cr, slider_x, cy, slider_w, s.config.transparency / 100.0, p);
    let cy = row_center(y2, 1);
    label(cr, SX + 12.0, cy, "Cursor blink", p);
    draw_toggle_at(cr, w, "cursor_blink", y2, 1, s.config.cursor_blink, p);
    let cy = row_center(y2, 2);
    label(cr, SX + 12.0, cy, "Copy on select", p);
    draw_toggle_at(cr, w, "copy_on_select", y2, 2, s.config.copy_on_select, p);

    // Group 3: config file shortcut
    let y3 = y2 + h2 + GAP;
    group(cr, SX, y3, SW, ROW_H, p);
    let cy = row_center(y3, 0);
    label(cr, SX + 12.0, cy, "Config file", p);
    draw_button(cr, RX - 12.0 - 86.0, cy - 13.0, 86.0, 26.0, "Open file", false, true, p);
}

fn draw_page_tabs(cr: &cairo::Context, w: &SettingsWindow, s: &AppState, p: &Palette) {
    let y1 = TOP;
    let h1 = 3.0 * ROW_H;
    group(cr, SX, y1, SW, h1, p);
    for i in 1..3 { row_sep(cr, SX, y1 + i as f64 * ROW_H, SW, p); }
    let cy = row_center(y1, 0);
    label(cr, SX + 12.0, cy, "Vertical tab rail", p);
    draw_toggle_at(cr, w, "tab_vertical", y1, 0, s.config.tab_position == "vertical", p);
    let cy = row_center(y1, 1);
    label(cr, SX + 12.0, cy, "Show tab icons", p);
    draw_toggle_at(cr, w, "tab_icons", y1, 1, s.config.tab_show_icons, p);
    let cy = row_center(y1, 2);
    label(cr, SX + 12.0, cy, "Tab icon", p);
    let tab_icon = s.tab_icon(s.active_id);
    draw_tab_icon(cr, &render_icon(&tab_icon), RX - 12.0 - 86.0 - 22.0, cy - 9.0, 18.0, p.dim, 0.95);
    draw_button(cr, RX - 12.0 - 86.0, cy - 13.0, 86.0, 26.0, "Choose…", false, true, p);

    let y2 = y1 + h1 + GAP;
    let h2 = 2.0 * ROW_H;
    group(cr, SX, y2, SW, h2, p);
    row_sep(cr, SX, y2 + ROW_H, SW, p);
    let cy = row_center(y2, 0);
    label(cr, SX + 12.0, cy, "Saved session", p);
    draw_button(cr, RX - 12.0 - 64.0, cy - 13.0, 64.0, 26.0, "Clear", false, true, p);
    let cy = row_center(y2, 1);
    label(cr, SX + 12.0, cy, "Close confirmation", p);
    draw_toggle_at(cr, w, "close_confirm", y2, 1, s.config.close_confirm, p);
}

fn render_icon(icon: &str) -> String { crate::render::normalize_tab_icon(icon) }

fn draw_page_status(cr: &cairo::Context, w: &SettingsWindow, s: &AppState, p: &Palette) {
    let y1 = TOP;
    group(cr, SX, y1, SW, ROW_H, p);
    let cy = row_center(y1, 0);
    label(cr, SX + 12.0, cy, "Show status bar", p);
    draw_toggle_at(cr, w, "show_status", y1, 0, s.config.show_status_bar, p);
    let y2 = y1 + ROW_H + GAP;
    let items: [(&str, bool, &'static str); 7] = [
        ("CPU", s.config.status_cpu, "status_cpu"), ("RAM", s.config.status_ram, "status_ram"),
        ("Disk", s.config.status_disk, "status_disk"), ("GPU", s.config.status_gpu, "status_gpu"),
        ("Clock", s.config.status_clock, "status_clock"), ("Load", s.config.status_load, "status_load"),
        ("Command", s.config.status_cmd, "status_cmd"),
    ];
    group(cr, SX, y2, SW, 7.0 * ROW_H, p);
    for i in 1..7 { row_sep(cr, SX, y2 + i as f64 * ROW_H, SW, p); }
    for (i, (name, on, id)) in items.iter().enumerate() {
        let cy = row_center(y2, i);
        label(cr, SX + 12.0, cy, name, p);
        draw_toggle_at(cr, w, id, y2, i, *on, p);
    }
}

fn draw_page_api(cr: &cairo::Context, w: &SettingsWindow, p: &Palette) {
    let mono = config::preferred_mono_font();
    caption(cr, SX + 2.0, 64.0, "Stored in agents.env (mode 0600)", p);
    let providers: Vec<Provider> = w.providers.borrow().clone();
    let focus_idx = *w.key_focus.borrow();
    for (i, prov) in providers.iter().take(3).enumerate() {
        let y = 76.0 + i as f64 * 84.0;
        group(cr, SX, y, SW, 76.0, p);
        text_ui_vcenter(cr, SX + 12.0, y + 17.0, &prov.name, 13.0, 600, p.ink, 1.0, "left");
        text_mono_vcenter(cr, &mono, SX + 12.0, y + 34.0, &prov.env, 10.5, 400, p.dim, 0.85, "left");
        let val = w.key_values.borrow().get(&prov.env).cloned().unwrap_or_default();
        let has_key = !val.is_empty();
        let chip = if has_key { "Saved" } else { "No key" };
        text_ui_vcenter(cr, RX - 12.0 - 76.0 - 10.0, y + 17.0, chip, 10.5, 500, if has_key { p.accent } else { p.mute }, if has_key { 0.95 } else { 0.85 }, "right");
        let input_x = SX + 12.0;
        let input_w = RX - 12.0 - 76.0 - 10.0 - input_x;
        let input_y = y + 44.0;
        fill_round(cr, input_x, input_y, input_w, 26.0, 6.0, p.field, p.field_a);
        stroke_round(cr, input_x + 0.5, input_y + 0.5, input_w - 1.0, 25.0, 6.0, if focus_idx == Some(i) { p.accent } else { p.border }, if focus_idx == Some(i) { 0.8 } else { p.border_a }, if focus_idx == Some(i) { 1.0 } else { 0.5 });
        let reveal = w.reveal.borrow().contains(&prov.env);
        let shown = if focus_idx == Some(i) { if val.is_empty() { String::new() } else { val.clone() } }
            else if has_key { if reveal { val.clone() } else { mask_key(&val) } } else { "Paste API key…".to_owned() };
        let shown_clip = crate::render::truncate_mono(cr, &mono, &shown, 11.5, 400, (input_w - 44.0).max(30.0));
        text_mono_vcenter(cr, &mono, input_x + 10.0, input_y + 13.0, &shown_clip, 11.5, 400, if has_key || focus_idx == Some(i) { p.ink } else { p.mute }, if has_key || focus_idx == Some(i) { 1.0 } else { 0.85 }, "left");
        if has_key { draw_icon(cr, "eye", input_x + input_w - 28.0, input_y + 5.0, 16.0, p.dim, if reveal { 1.0 } else { 0.65 }); }
        draw_button(cr, RX - 12.0 - 76.0, input_y, 76.0, 26.0, "Save", true, has_key, p);
    }
    let add_y = 76.0 + providers.len().min(3) as f64 * 84.0;
    if add_y + 44.0 <= 488.0 {
        group(cr, SX, add_y, SW, 44.0, p);
        label(cr, SX + 12.0, add_y + 22.0, "Add another provider", p);
        draw_button(cr, RX - 12.0 - 104.0, add_y + 9.0, 104.0, 26.0, "Add provider", false, true, p);
    }
}


fn draw_page_fetch(cr: &cairo::Context, w: &SettingsWindow, s: &AppState, p: &Palette) {
    let y1 = TOP;
    let h1 = 4.0 * ROW_H;
    group(cr, SX, y1, SW, h1, p);
    for i in 1..4 { row_sep(cr, SX, y1 + i as f64 * ROW_H, SW, p); }
    let cy = row_center(y1, 0);
    label(cr, SX + 12.0, cy, "Fetch banner", p);
    draw_toggle_at(cr, w, "fetch_banner", y1, 0, s.config.fetch_banner, p);
    let cy = row_center(y1, 1);
    label(cr, SX + 12.0, cy, "Refresh fetch", p);
    draw_button(cr, RX - 12.0 - 78.0, cy - 13.0, 78.0, 26.0, "Refresh", false, true, p);
    let cy = row_center(y1, 2);
    label(cr, SX + 12.0, cy, "Fetch extended", p);
    draw_button(cr, RX - 12.0 - 64.0, cy - 13.0, 64.0, 26.0, "Open", false, true, p);
    let cy = row_center(y1, 3);
    label(cr, SX + 12.0, cy, "Fetch rain", p);
    draw_segmented(cr, RX - 12.0 - 174.0, cy - 13.0, 174.0, 26.0, &["Off", "Subtle", "Strong"], s.config.fetch_rain.clamp(0, 2) as usize, p);

    // Mini fetch preview card
    let y2 = TOP + h1 + GAP;
    let h2 = 158.0;
    let scheme = s.current_scheme();
    let ch = &scheme.chrome;
    let (sr, sg, sb) = scheme.bg.f();
    fill_round(cr, SX, y2, SW, h2, 8.0, scheme.bg, 1.0);
    stroke_round(cr, SX + 0.5, y2 + 0.5, SW - 1.0, h2 - 1.0, 8.0, scheme.line, 0.8, 0.5);
    cr.save().ok();
    rounded_rect_path(cr, SX, y2, SW, h2, 8.0);
    cr.clip();
    let grad = cairo::LinearGradient::new(SX, y2, SX + SW, y2 + h2);
    grad.add_color_stop_rgba(0.0, sr, sg, sb, 1.0);
    grad.add_color_stop_rgba(1.0, (sr * 0.85 + scheme.accent.f().0 * 0.15), (sg * 0.85 + scheme.accent.f().1 * 0.15), (sb * 0.85 + scheme.accent.f().2 * 0.15), 1.0);
    let _ = cr.set_source(&grad);
    cr.paint(); cr.new_path();
    let pad = 16.0;
    brand_mark(cr, SX + pad, y2 + pad - 1.0, 40.0, ch, 1.0);
    let mono = s.font_family.as_str();
    text_mono(cr, mono, SX + pad + 52.0, y2 + pad + 5.0, &format!("{}@{}", s.fetch_info.user, s.fetch_info.host), 13.5, 700, ch.fetch_header, 1.0, "left");
    let badge = s.fetch_info.session.clone();
    let bw = crate::render::mono_width(cr, mono, &badge, 10.5, 500) + 20.0;
    let by = y2 + pad + 18.0;
    fill_round(cr, SX + pad + 52.0, by, bw, 17.0, 8.5, ch.fetch_dot, 0.12);
    stroke_round(cr, SX + pad + 52.5, by + 0.5, bw - 1.0, 16.0, 8.5, ch.fetch_dot, 0.28, 0.5);
    text_mono_vcenter(cr, mono, SX + pad + 61.0, by + 8.5, &badge, 10.5, 500, ch.fetch_value, 0.95, "left");
    // scheme pill
    let pill = scheme.name.clone();
    let ps = 10.0;
    let pw = crate::render::mono_width(cr, mono, &pill, ps, 500) + 18.0;
    fill_round(cr, SX + SW - pad - pw, y2 + pad, pw, 19.0, 6.0, scheme.accent, 0.14);
    stroke_round(cr, SX + SW - pad - pw + 0.5, y2 + pad + 0.5, pw - 1.0, 18.0, 6.0, scheme.accent, 0.26, 0.5);
    text_mono_vcenter(cr, mono, SX + SW - pad - pw * 0.5, y2 + pad + 9.5, &pill, ps, 500, ch.fetch_scheme, 1.0, "center");
    let rows_l = [("OS", s.fetch_info.os.clone()), ("Session", s.fetch_info.session.clone()), ("Shell", s.fetch_info.shell.clone())];
    let rows_r = [("Display", s.fetch_info.display.clone()), ("Dir", s.fetch_info.dir.clone()), ("Host", s.fetch_info.host.clone())];
    let col_w = (SW - 2.0 * pad - 18.0) * 0.5;
    let fs = 10.5;
    let key_w = 54.0;
    for (ci, rows) in [rows_l, rows_r].into_iter().enumerate() {
        let cx = SX + pad + ci as f64 * (col_w + 18.0);
        for (i, (k, v)) in rows.iter().enumerate() {
            let yy = y2 + pad + 50.0 + i as f64 * 16.0;
            text_mono(cr, mono, cx, yy, k, fs, 400, ch.fetch_key, 1.0, "left");
            let val = crate::render::truncate_mono(cr, mono, v, fs, 400, (col_w - key_w).max(24.0));
            text_mono(cr, mono, cx + key_w, yy, &val, fs, 400, ch.fetch_value, 1.0, "left");
        }
    }
    let fy = y2 + h2 - 24.0;
    fill_round(cr, SX + pad, fy, SW - 2.0 * pad, 1.0, 0.0, ch.fetch_rule, 0.7);
    let mut dx = SX + pad;
    for col in scheme.palette.iter().take(7) { fill_round(cr, dx, fy + 8.0, 16.0, 4.0, 2.0, *col, 1.0); dx += 21.0; }
    text_mono(cr, mono, SX + SW - pad, fy + 6.0, "F5 · Fetch Extended", 9.5, 400, ch.fetch_scheme, 0.9, "right");
    cr.restore().ok();
}

fn draw_page_behaviour(cr: &cairo::Context, w: &SettingsWindow, s: &AppState, p: &Palette) {
    let y1 = TOP;
    let items: [(&str, bool, &'static str); 4] = [
        ("Cursor blink", s.config.cursor_blink, "beh_cursor"),
        ("Copy on select", s.config.copy_on_select, "beh_copy"),
        ("Command completion", s.config.smart_predictions, "beh_smart"),
        ("Paste warning", s.config.paste_guard, "beh_paste"),
    ];
    group(cr, SX, y1, SW, 4.0 * ROW_H, p);
    for i in 1..4 { row_sep(cr, SX, y1 + i as f64 * ROW_H, SW, p); }
    for (i, (name, on, id)) in items.iter().enumerate() {
        let cy = row_center(y1, i);
        label(cr, SX + 12.0, cy, name, p);
        draw_toggle_at(cr, w, id, y1, i, *on, p);
    }
    let y2 = y1 + 4.0 * ROW_H + GAP;
    group(cr, SX, y2, SW, 2.0 * ROW_H, p);
    row_sep(cr, SX, y2 + ROW_H, SW, p);
    let cy = row_center(y2, 0);
    label(cr, SX + 12.0, cy, "Scrollback", p);
    let steps = [1000, 5000, 10000, 50000];
    let sel = steps.iter().position(|v| *v == s.config.scrollback_limit).unwrap_or(1);
    draw_segmented(cr, RX - 12.0 - 220.0, cy - 13.0, 220.0, 26.0, &["1 000", "5 000", "10 000", "50 000"], sel, p);
    let cy = row_center(y2, 1);
    label(cr, SX + 12.0, cy, "Broadcast input", p);
    draw_toggle_at(cr, w, "beh_broadcast", y2, 1, s.broadcast, p);
}

const SHORTCUTS: [(&str, &str); 8] = [
    ("New tab", "Ctrl+Shift+T"),
    ("Close tab", "Ctrl+Shift+W"),
    ("Split screen", "Ctrl+Shift+D"),
    ("Broadcast input", "Ctrl+Shift+B"),
    ("Search", "Ctrl+Shift+F"),
    ("Appearance", "Ctrl+Shift+A"),
    ("Fetch extended", "F5"),
    ("Settings", "Ctrl+,"),
];

fn draw_page_config(cr: &cairo::Context, _w: &SettingsWindow, p: &Palette) {
    let mono = config::preferred_mono_font();
    let y1 = TOP;
    let h1 = 3.0 * ROW_H;
    group(cr, SX, y1, SW, h1, p);
    for i in 1..3 { row_sep(cr, SX, y1 + i as f64 * ROW_H, SW, p); }
    let cy = row_center(y1, 0);
    label(cr, SX + 12.0, cy, "Config file", p);
    draw_button(cr, RX - 12.0 - 86.0, cy - 13.0, 86.0, 26.0, "Open file", false, true, p);
    let cy = row_center(y1, 1);
    label(cr, SX + 12.0, cy, "Config folder", p);
    draw_button(cr, RX - 12.0 - 104.0, cy - 13.0, 104.0, 26.0, "Open folder", false, true, p);
    let cy = row_center(y1, 2);
    label(cr, SX + 12.0, cy, "Reload config", p);
    draw_button(cr, RX - 12.0 - 78.0, cy - 13.0, 78.0, 26.0, "Reload", false, true, p);

    let y2 = y1 + h1 + GAP;
    let row_h = 26.0;
    let h2 = SHORTCUTS.len() as f64 * row_h;
    group(cr, SX, y2, SW, h2, p);
    for i in 1..SHORTCUTS.len() { row_sep(cr, SX, y2 + i as f64 * row_h, SW, p); }
    for (i, (name, shortcut)) in SHORTCUTS.iter().enumerate() {
        let cy = y2 + i as f64 * row_h + row_h * 0.5;
        text_ui_vcenter(cr, SX + 12.0, cy, name, 12.5, 400, p.ink, 0.95, "left");
        text_mono_vcenter(cr, &mono, RX - 12.0, cy, shortcut, 10.5, 400, p.dim, 0.85, "right");
    }
}

fn draw_settings(cr: &cairo::Context, w: &SettingsWindow, width: f64, height: f64) {
    let p = palette();
    let rad = if w.window.is_maximized() { 0.0 } else { 12.0 };
    cr.save().ok();
    rounded_rect_path(cr, 0.0, 0.0, width, height, rad);
    cr.clip();
    draw_sidebar(cr, w, height, &p);
    let page = w.page.get().min(6);
    text_ui_vcenter(cr, SX, 28.0, PAGE_TITLES[page], 20.0, 600, p.ink, 1.0, "left");
    if let Some(a) = w.app() {
        let s = a.borrow();
        match page {
            0 => draw_page_appearance(cr, w, &s, &p),
            1 => draw_page_tabs(cr, w, &s, &p),
            2 => draw_page_status(cr, w, &s, &p),
            3 => draw_page_api(cr, w, &p),
            4 => draw_page_fetch(cr, w, &s, &p),
            5 => draw_page_behaviour(cr, w, &s, &p),
            _ => draw_page_config(cr, w, &p),
        }
    }
    draw_window_chrome(cr, w, width, &p);
    if w.font_modal.get() { draw_font_modal(cr, w, width, height, &p); }
    if w.provider_modal.get() { draw_provider_modal(cr, w, width, height, &p); }
    cr.restore().ok();
}

fn modal_backdrop(cr: &cairo::Context, width: f64, height: f64, dark: bool) {
    cr.set_source_rgba(0.0, 0.0, 0.0, if dark { 0.48 } else { 0.26 });
    cr.rectangle(0.0, 0.0, width, height);
    let _ = cr.fill(); cr.new_path();
}

fn font_modal_rect(width: f64, height: f64) -> (f64, f64, f64, f64) {
    let opts = config::font_options().len() as f64;
    let mw = 420.0;
    let mh = 60.0 + opts * 36.0 + 14.0;
    ((width - mw) * 0.5, (height - mh) * 0.5, mw, mh)
}

fn draw_font_modal(cr: &cairo::Context, w: &SettingsWindow, width: f64, height: f64, p: &Palette) {
    modal_backdrop(cr, width, height, p.dark);
    let (mx, my, mw, mh) = font_modal_rect(width, height);
    fill_round(cr, mx, my, mw, mh, 12.0, p.card, 0.98);
    stroke_round(cr, mx + 0.5, my + 0.5, mw - 1.0, mh - 1.0, 12.0, p.border, if p.dark { 0.16 } else { 0.09 }, 0.5);
    text_ui_vcenter(cr, mx + 18.0, my + 24.0, "Font", 16.0, 600, p.ink, 1.0, "left");
    let opts = config::font_options();
    let hover = w.font_hover.get();
    let current = w.app().map(|a| a.borrow().font_family.clone()).unwrap_or_default();
    let list_y = my + 48.0;
    for (i, (name, license)) in opts.iter().enumerate() {
        let ry = list_y + i as f64 * 36.0;
        let selected = name == &current;
        if i == hover && !selected { fill_round(cr, mx + 10.0, ry + 1.0, mw - 20.0, 34.0, 7.0, p.hover, if p.dark { 0.08 } else { 0.05 }); }
        if selected { fill_round(cr, mx + 10.0, ry + 1.0, mw - 20.0, 34.0, 7.0, p.accent, 0.13); }
        text_mono_vcenter(cr, name, mx + 22.0, ry + 18.0, name, 13.5, if selected { 600 } else { 500 }, p.ink, 1.0, "left");
        text_ui_vcenter(cr, mx + mw - 22.0, ry + 18.0, license, 11.0, 400, p.dim, 0.8, "right");
    }
}

fn provider_modal_rect(width: f64, height: f64) -> (f64, f64, f64, f64) {
    let mw = 460.0;
    let mh = 360.0;
    ((width - mw) * 0.5, (height - mh) * 0.5, mw, mh)
}

fn draw_provider_modal(cr: &cairo::Context, w: &SettingsWindow, width: f64, height: f64, p: &Palette) {
    modal_backdrop(cr, width, height, p.dark);
    let (mx, my, mw, mh) = provider_modal_rect(width, height);
    fill_round(cr, mx, my, mw, mh, 12.0, p.card, 0.98);
    stroke_round(cr, mx + 0.5, my + 0.5, mw - 1.0, mh - 1.0, 12.0, p.border, if p.dark { 0.16 } else { 0.09 }, 0.5);
    text_ui_vcenter(cr, mx + 20.0, my + 26.0, "Add provider", 16.0, 600, p.ink, 1.0, "left");
    fill_round(cr, mx + 20.0, my + 48.0, mw - 40.0, 34.0, 8.0, p.field, p.field_a);
    stroke_round(cr, mx + 20.5, my + 48.5, mw - 41.0, 33.0, 8.0, p.border, p.border_a, 0.5);
    draw_icon(cr, "search", mx + 30.0, my + 58.0, 14.0, p.dim, 0.7);
    let q = w.provider_query.borrow();
    let shown = if q.is_empty() { "Search providers" } else { q.as_str() };
    text_ui_vcenter(cr, mx + 52.0, my + 65.0, shown, 12.5, 400, if q.is_empty() { p.mute } else { p.ink }, 1.0, "left");
    let query = q.trim().to_lowercase();
    drop(q);
    let list = filtered_providers(w, &query);
    let list_y = my + 94.0;
    if list.is_empty() {
        text_ui_vcenter(cr, mx + 24.0, list_y + 18.0, "No matching providers", 12.0, 400, p.mute, 0.9, "left");
    }
    for (i, prov) in list.iter().take(5).enumerate() {
        let ry = list_y + i as f64 * 36.0;
        fill_round(cr, mx + 14.0, ry, mw - 28.0, 34.0, 7.0, p.hover, if p.dark { 0.05 } else { 0.03 });
        text_ui_vcenter(cr, mx + 26.0, ry + 17.0, &prov.name, 12.5, 500, p.ink, 1.0, "left");
        text_ui_vcenter(cr, mx + mw - 26.0, ry + 17.0, &prov.env, 10.0, 400, p.dim, 0.8, "right");
    }
    let by = my + mh - 20.0 - 30.0;
    draw_button(cr, mx + mw - 20.0 - 84.0 - 10.0 - 110.0, by, 84.0, 30.0, "Cancel", false, true, p);
    draw_button(cr, mx + mw - 20.0 - 110.0, by, 110.0, 30.0, "Add provider", true, !list.is_empty(), p);
}

fn handle_font_modal_click(w: &SettingsWindow, width: f64, height: f64, x: f64, y: f64) {
    let (mx, my, mw, mh) = font_modal_rect(width, height);
    if x < mx || x > mx + mw || y < my || y > my + mh { w.font_modal.set(false); w.queue_draw(); return; }
    let list_y = my + 48.0;
    let opts = config::font_options();
    let count = opts.len();
    if y >= list_y && y < list_y + count as f64 * 36.0 {
        let idx = (((y - list_y) / 36.0).floor() as usize).min(count - 1);
        apply_font(w, &opts[idx].0);
        w.font_modal.set(false);
        w.queue_draw();
    }
}
fn apply_font(w: &SettingsWindow, family: &str) {
    if let Some(a) = w.app() { crate::ui::set_font_family(&a, family); }
    w.queue_draw();
}

fn handle_provider_modal_click(w: &SettingsWindow, width: f64, height: f64, x: f64, y: f64) {
    let (mx, my, mw, mh) = provider_modal_rect(width, height);
    if x < mx || x > mx + mw || y < my || y > my + mh {
        w.provider_modal.set(false);
        w.provider_query.borrow_mut().clear();
        w.queue_draw();
        return;
    }
    let query = w.provider_query.borrow().trim().to_lowercase();
    let list = filtered_providers(w, &query);
    let list_y = my + 94.0;
    if y >= list_y && y < list_y + 5.0 * 36.0 {
        let idx = ((y - list_y) / 36.0).floor() as usize;
        if let Some(p) = list.get(idx) { add_provider(w, p); return; }
    }
    let by = my + mh - 20.0 - 30.0;
    if y >= by && y <= by + 30.0 {
        if x >= mx + mw - 20.0 - 84.0 - 10.0 - 110.0 && x <= mx + mw - 20.0 - 10.0 - 110.0 {
            w.provider_modal.set(false);
            w.provider_query.borrow_mut().clear();
            w.queue_draw();
        } else if x >= mx + mw - 20.0 - 110.0 && x <= mx + mw - 20.0 {
            if let Some(first) = list.first() { add_provider(w, first); }
        }
    }
}

fn mask_key(v: &str) -> String {
    let chars: Vec<char> = v.chars().collect();
    if chars.len() <= 8 { return "•".repeat(chars.len()); }
    let prefix: String = chars.iter().take(7).collect();
    let suffix: String = chars.iter().skip(chars.len() - 4).collect();
    format!("{prefix}{}{suffix}", "•".repeat(10))
}
fn provider_env_at(w: &SettingsWindow, idx: usize) -> String {
    w.providers.borrow().get(idx).map(|p| p.env.clone()).unwrap_or_default()
}
fn filtered_providers(w: &SettingsWindow, q: &str) -> Vec<Provider> {
    let mut list = w.providers.borrow().clone();
    let extras = [
        Provider { name: "Anthropic Bedrock".into(), env: "ANTHROPIC_BEDROCK_API_KEY".into(), letter: "A".into() },
        Provider { name: "Anthropic Vertex".into(), env: "ANTHROPIC_VERTEX_API_KEY".into(), letter: "A".into() },
        Provider { name: "Google Gemini".into(), env: "GEMINI_API_KEY".into(), letter: "G".into() },
        Provider { name: "OpenRouter".into(), env: "OPENROUTER_API_KEY".into(), letter: "O".into() },
        Provider { name: "DeepSeek".into(), env: "DEEPSEEK_API_KEY".into(), letter: "D".into() },
        Provider { name: "Groq".into(), env: "GROQ_API_KEY".into(), letter: "G".into() },
        Provider { name: "Mistral".into(), env: "MISTRAL_API_KEY".into(), letter: "M".into() },
    ];
    for e in extras { if !list.iter().any(|p| p.name == e.name) { list.push(e); } }
    if q.is_empty() { return list; }
    list.into_iter().filter(|p| p.name.to_lowercase().contains(q) || p.env.to_lowercase().contains(q)).collect()
}
fn add_provider(w: &SettingsWindow, p: &Provider) {
    { let mut list = w.providers.borrow_mut(); if !list.iter().any(|x| x.name == p.name) { list.push(p.clone()); } }
    w.provider_modal.set(false);
    w.provider_query.borrow_mut().clear();
    w.queue_draw();
}

fn persist(a: &Rc<RefCell<AppState>>) {
    let cfg = a.borrow().config.clone();
    cfg.save();
}
fn set_toggle(w: &SettingsWindow, a: &Rc<RefCell<AppState>>, id: &'static str, before: bool, new: bool) {
    w.animate_toggle(id, before, new);
    persist(a);
}

fn open_folder(path: &std::path::Path) {
    for prog in ["finn-files", "xdg-open"] {
        if Command::new(prog).arg(path).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().is_ok() {
            return;
        }
    }
}

fn open_config_in_editor(w: &SettingsWindow, a: &Rc<RefCell<AppState>>) {
    w.close();
    a.borrow().window.present();
    let path = config::terminal_conf_path();
    crate::ui::open_config_in_tab(a, &path);
    crate::ui::notify(a, "Opened config file", "nano · finn-terminal.conf", "type");
}

fn hit(x: f64, y: f64, rx: f64, ry: f64, rw: f64, rh: f64) -> bool {
    x >= rx && x <= rx + rw && y >= ry && y <= ry + rh
}

fn handle_page_click(w: &SettingsWindow, x: f64, y: f64) {
    let Some(a) = w.app() else { return };
    let page = w.page.get();
    let mono = config::preferred_mono_font();
    let _ = &mono;
    match page {
        0 => {
            let y1 = TOP;
            let cy = row_center(y1, 0);
            if hit(x, y, RX - 12.0 - 76.0, cy - 14.0, 76.0, 28.0) {
                let n = a.borrow().schemes.len().max(1) as i32;
                let next = (a.borrow().config.color_scheme + 1) % n;
                crate::ui::set_scheme(&a, next);
            } else if hit(x, y, RX - 12.0 - 64.0, row_center(y1, 1) - 14.0, 64.0, 28.0) {
                a.borrow_mut().reopen_settings = true;
                if let Some(sw) = a.borrow().settings_window.clone() { sw.window.hide(); }
                crate::ui::open_appearance(&a);
                a.borrow().window.present();
            } else if hit(x, y, RX - 12.0 - 86.0, row_center(y1, 2) - 14.0, 86.0, 28.0) {
                w.font_modal.set(true);
                w.font_hover.set(usize::MAX);
            } else if hit(x, y, RX - 12.0 - 100.0, row_center(y1, 3) - 14.0, 100.0, 28.0) {
                crate::ui::zoom_font(&a, if x < RX - 12.0 - 50.0 { -1 } else { 1 });
            } else {
                let y2 = TOP + 4.0 * ROW_H + GAP;
                let cy = row_center(y2, 0);
                let slider_x = SX + 140.0;
                let slider_w = (RX - 12.0 - 48.0 - slider_x).max(80.0);
                if hit(x, y, slider_x, cy - 14.0, slider_w, 28.0) {
                    let frac = ((x - slider_x) / slider_w).clamp(0.0, 1.0);
                    { let mut s = a.borrow_mut(); s.config.background = "blurred".into(); s.config.blur_background = true; s.config.transparency = (frac * 100.0).round(); }
                    persist(&a);
                    a.borrow().queue_draw_all();
                } else if hit(x, y, TX - 5.0, row_center(y2, 1) - 14.0, 40.0, 28.0) {
                    let before = a.borrow().config.cursor_blink;
                    { let mut s = a.borrow_mut(); s.config.cursor_blink = !before; }
                    set_toggle(w, &a, "cursor_blink", before, !before);
                    a.borrow().queue_draw_all();
                } else if hit(x, y, TX - 5.0, row_center(y2, 2) - 14.0, 40.0, 28.0) {
                    let before = a.borrow().config.copy_on_select;
                    { let mut s = a.borrow_mut(); s.config.copy_on_select = !before; }
                    set_toggle(w, &a, "copy_on_select", before, !before);
                } else {
                    let y3 = y2 + 3.0 * ROW_H + GAP;
                    let cy = row_center(y3, 0);
                    if hit(x, y, RX - 12.0 - 86.0, cy - 14.0, 86.0, 28.0) {
                        open_config_in_editor(w, &a);
                    }
                }
            }
        }
        1 => {
            let y1 = TOP;
            if hit(x, y, TX - 5.0, row_center(y1, 0) - 14.0, 40.0, 28.0) {
                let before = a.borrow().config.tab_position == "vertical";
                { let mut s = a.borrow_mut(); s.config.tab_position = if before { "horizontal".into() } else { "vertical".into() }; }
                set_toggle(w, &a, "tab_vertical", before, !before);
                crate::ui::apply_layout(&a, true);
            } else if hit(x, y, TX - 5.0, row_center(y1, 1) - 14.0, 40.0, 28.0) {
                let before = a.borrow().config.tab_show_icons;
                { let mut s = a.borrow_mut(); s.config.tab_show_icons = !before; }
                set_toggle(w, &a, "tab_icons", before, !before);
                crate::ui::refresh_tabs(&a);
                a.borrow().queue_draw_all();
            } else if hit(x, y, RX - 12.0 - 86.0, row_center(y1, 2) - 14.0, 86.0, 28.0) {
                a.borrow_mut().reopen_settings = true;
                if let Some(sw) = a.borrow().settings_window.clone() { sw.window.hide(); }
                crate::ui::open_icon_picker(&a, None);
                a.borrow().window.present();
            } else {
                let y2 = y1 + 3.0 * ROW_H + GAP;
                if hit(x, y, RX - 12.0 - 64.0, row_center(y2, 0) - 14.0, 64.0, 28.0) {
                    let _ = fs::remove_file(config::session_path());
                    crate::ui::notify(&a, "Saved session cleared", "Tabs start fresh next launch", "info");
                } else if hit(x, y, TX - 5.0, row_center(y2, 1) - 14.0, 40.0, 28.0) {
                    let before = a.borrow().config.close_confirm;
                    { let mut s = a.borrow_mut(); s.config.close_confirm = !before; }
                    set_toggle(w, &a, "close_confirm", before, !before);
                }
            }
        }
        2 => {
            let y1 = TOP;
            if hit(x, y, TX - 5.0, row_center(y1, 0) - 14.0, 40.0, 28.0) {
                let before = a.borrow().config.show_status_bar;
                { let mut s = a.borrow_mut(); s.config.show_status_bar = !before; }
                set_toggle(w, &a, "show_status", before, !before);
                crate::ui::apply_layout(&a, true);
            } else {
                let y2 = y1 + ROW_H + GAP;
                for i in 0..7 {
                    if hit(x, y, TX - 5.0, row_center(y2, i) - 14.0, 40.0, 28.0) {
                        let ids: [&'static str; 7] = ["status_cpu", "status_ram", "status_disk", "status_gpu", "status_clock", "status_load", "status_cmd"];
                        let before = {
                            let s = a.borrow();
                            match i { 0 => s.config.status_cpu, 1 => s.config.status_ram, 2 => s.config.status_disk, 3 => s.config.status_gpu, 4 => s.config.status_clock, 5 => s.config.status_load, _ => s.config.status_cmd }
                        };
                        {
                            let mut s = a.borrow_mut();
                            match i {
                                0 => s.config.status_cpu = !before, 1 => s.config.status_ram = !before, 2 => s.config.status_disk = !before,
                                3 => s.config.status_gpu = !before, 4 => s.config.status_clock = !before, 5 => s.config.status_load = !before,
                                _ => s.config.status_cmd = !before,
                            }
                        }
                        set_toggle(w, &a, ids[i], before, !before);
                        crate::ui::update_status(&a);
                        a.borrow().queue_draw_all();
                    }
                }
            }
        }
        3 => {
            let providers: Vec<Provider> = w.providers.borrow().clone();
            let add_y = 76.0 + providers.len().min(3) as f64 * 84.0;
            if add_y + 44.0 <= 488.0 && hit(x, y, RX - 12.0 - 104.0, add_y + 8.0, 104.0, 28.0) {
                w.provider_query.borrow_mut().clear();
                w.provider_modal.set(true);
                w.queue_draw();
                return;
            }
            for (i, prov) in providers.iter().enumerate().take(3) {
                let cy = 76.0 + i as f64 * 84.0;
                let input_x = SX + 12.0;
                let input_w = RX - 12.0 - 76.0 - 10.0 - input_x;
                let input_y = cy + 44.0;
                if hit(x, y, input_x, input_y, input_w, 28.0) {
                    if hit(x, y, input_x + input_w - 34.0, input_y, 30.0, 28.0) && !w.key_values.borrow().get(&prov.env).map(|v| v.is_empty()).unwrap_or(true) {
                        let mut r = w.reveal.borrow_mut();
                        if r.contains(&prov.env) { r.remove(&prov.env); } else { r.insert(prov.env.clone()); }
                        drop(r);
                        *w.key_focus.borrow_mut() = None;
                    } else {
                        *w.key_focus.borrow_mut() = Some(i);
                    }
                    w.queue_draw();
                } else if hit(x, y, RX - 12.0 - 76.0, input_y, 76.0, 28.0) {
                    let has = w.key_values.borrow().get(&prov.env).map(|v| !v.is_empty()).unwrap_or(false);
                    if has {
                        w.save_keys();
                        *w.key_focus.borrow_mut() = None;
                        crate::ui::notify(&a, "Key saved", &prov.name, "key-round");
                    }
                    w.queue_draw();
                }
            }
        }
        4 => {
            let y1 = TOP;
            if hit(x, y, TX - 5.0, row_center(y1, 0) - 14.0, 40.0, 28.0) {
                let before = a.borrow().config.fetch_banner;
                { let mut s = a.borrow_mut(); s.config.fetch_banner = !before; }
                set_toggle(w, &a, "fetch_banner", before, !before);
                crate::ui::refresh_fetch(&a);
            } else if hit(x, y, RX - 12.0 - 78.0, row_center(y1, 1) - 14.0, 78.0, 28.0) {
                crate::ui::refresh_fetch(&a);
                a.borrow().overlay_canvas.queue_draw();
            } else if hit(x, y, RX - 12.0 - 64.0, row_center(y1, 2) - 14.0, 64.0, 28.0) {
                a.borrow_mut().reopen_settings = true;
                if let Some(sw) = a.borrow().settings_window.clone() { sw.window.hide(); }
                crate::ui::open_fetch_extended(&a);
                a.borrow().window.present();
            } else if hit(x, y, RX - 12.0 - 174.0, row_center(y1, 3) - 14.0, 174.0, 28.0) {
                let idx = (((x - (RX - 12.0 - 174.0)) / 58.0).floor() as i32).clamp(0, 2);
                { let mut s = a.borrow_mut(); s.config.fetch_rain = idx; if idx > 0 { s.config.hacker_rain = true; } }
                persist(&a);
                a.borrow().queue_draw_all();
                a.borrow().overlay_canvas.queue_draw();
            }
        }
        5 => {
            let y1 = TOP;
            let mut handled = false;
            for row in 0..4 {
                if hit(x, y, TX - 5.0, row_center(y1, row) - 14.0, 40.0, 28.0) {
                    let ids: [&'static str; 4] = ["beh_cursor", "beh_copy", "beh_smart", "beh_paste"];
                    let before = {
                        let s = a.borrow();
                        match row { 0 => s.config.cursor_blink, 1 => s.config.copy_on_select, 2 => s.config.smart_predictions, _ => s.config.paste_guard }
                    };
                    {
                        let mut s = a.borrow_mut();
                        match row {
                            0 => s.config.cursor_blink = !before, 1 => s.config.copy_on_select = !before,
                            2 => s.config.smart_predictions = !before, _ => s.config.paste_guard = !before,
                        }
                    }
                    set_toggle(w, &a, ids[row], before, !before);
                    a.borrow().queue_draw_all();
                    handled = true;
                    break;
                }
            }
            if !handled {
                let y2 = y1 + 4.0 * ROW_H + GAP;
                let cy = row_center(y2, 0);
                if hit(x, y, RX - 12.0 - 220.0, cy - 14.0, 220.0, 28.0) {
                    let steps = [1000, 5000, 10000, 50000];
                    let idx = (((x - (RX - 12.0 - 220.0)) / 55.0).floor() as usize).min(3);
                    { let mut s = a.borrow_mut(); s.config.scrollback_limit = steps[idx]; }
                    persist(&a);
                    for t in a.borrow().tabs.clone() { t.borrow().grid.borrow_mut().set_scrollback_limit(steps[idx] as usize); }
                } else if hit(x, y, TX - 5.0, row_center(y2, 1) - 14.0, 40.0, 28.0) {
                    let before = a.borrow().broadcast;
                    { let mut s = a.borrow_mut(); s.broadcast = !before; s.config.broadcast = s.broadcast; }
                    set_toggle(w, &a, "beh_broadcast", before, !before);
                    crate::ui::update_status(&a);
                    a.borrow().queue_draw_all();
                }
            }
        }
        _ => {
            let y1 = TOP;
            if hit(x, y, RX - 12.0 - 86.0, row_center(y1, 0) - 14.0, 86.0, 28.0) {
                open_config_in_editor(w, &a);
            } else if hit(x, y, RX - 12.0 - 104.0, row_center(y1, 1) - 14.0, 104.0, 28.0) {
                let path = config::terminal_conf_path();
                if let Some(dir) = path.parent() { open_folder(dir); }
            } else if hit(x, y, RX - 12.0 - 78.0, row_center(y1, 2) - 14.0, 78.0, 28.0) {
                crate::ui::reload_config_from_disk(&a, true);
            }
        }
    }
    w.queue_draw();
}
