//! Shared application state for the standalone FinnOS terminal.

use std::{cell::{Cell, RefCell}, collections::HashMap, path::PathBuf, rc::Rc, time::Instant};

use gtk::prelude::*;

use crate::{
    config::Config,
    fetch::FetchInfo,
    system::CpuSampler,
    terminal::Pane,
    theme::{self, Scheme},
};

pub struct Toast {
    pub title: String,
    pub detail: String,
    pub kind: String,
    pub started: Instant,
    pub expires: Instant,
}

pub struct TabDrag {
    pub id: u64,
    pub vertical: bool,
    pub start_x: f64,
    pub start_y: f64,
    pub x: f64,
    pub y: f64,
    pub started: Instant,
    pub active: bool,
}

#[derive(Clone)]
pub struct MenuEntry {
    pub label: String,
    pub shortcut: String,
    pub icon: String,
    pub enabled: bool,
    pub separator: bool,
    pub action: Option<Rc<dyn Fn()>>,
}

impl MenuEntry {
    pub fn action(label: &str, shortcut: &str, icon: &str, enabled: bool, f: impl Fn() + 'static) -> Self {
        Self { label: label.into(), shortcut: shortcut.into(), icon: icon.into(), enabled, separator: false, action: Some(Rc::new(f)) }
    }
    pub fn sep() -> Self {
        Self { label: String::new(), shortcut: String::new(), icon: String::new(), enabled: true, separator: true, action: None }
    }
}

pub enum OverlayState {
    None,
    Appearance,
    FetchExtended,
    Search { query: String, case_sensitive: bool },
    Menu { x: f64, y: f64, w: f64, entries: Vec<MenuEntry>, title: String },
    Alert { title: String, body: String, confirm: String, danger: bool, on_confirm: Rc<dyn Fn()> },
    PasteGuard { lines: usize },
    IconPicker { tab_id: u64, selected: String },
    ApiKeyPrompt { provider: String, env: String, value: String, reveal: bool },
}

pub struct StatusData {
    pub cpu: f64,
    pub mem_used: f64,
    pub mem_total: f64,
    pub mem_pct: f64,
    pub disk_pct: f64,
    pub gpu: Option<f64>,
    pub load: f64,
    pub time: String,
    pub exit: Option<i32>,
    pub cmd_text: String,
    pub cmd_ok: bool,
}

impl Default for StatusData {
    fn default() -> Self {
        Self { cpu: 0.0, mem_used: 0.0, mem_total: 1.0, mem_pct: 0.0, disk_pct: 0.0, gpu: None, load: 0.0, time: String::new(), exit: None, cmd_text: "ready".into(), cmd_ok: true }
    }
}

pub struct AppState {
    pub config: Config,
    pub schemes: Vec<Scheme>,
    pub font_family: String,
    pub font_size: f64,
    pub tabs: Vec<Rc<RefCell<Pane>>>,
    pub tab_icons: HashMap<u64, String>,
    pub active_id: u64,
    pub next_id: u64,
    pub split_left: Option<u64>,
    pub split_right: Option<u64>,
    pub broadcast: bool,
    pub window: gtk::Window,
    pub root_overlay: gtk::Overlay,
    pub root_box: gtk::Box,
    pub header: gtk::DrawingArea,
    pub rail: gtk::DrawingArea,
    pub status: gtk::DrawingArea,
    pub content_holder: gtk::Box,
    pub overlay_canvas: gtk::DrawingArea,
    pub overlay: OverlayState,
    pub toasts: Vec<Toast>,
    pub fetch_info: FetchInfo,
    pub status_data: RefCell<StatusData>,
    pub cpu: CpuSampler,
    pub editing_tab: Option<u64>,
    pub edit_text: String,
    pub pending_paste: Option<(u64, String, usize)>,
    pub allow_close: bool,
    pub start_dir: PathBuf,
    pub rain_tick: u64,
    pub started: Instant,
    pub split_ratio: f64,
    pub drag_tab: Option<TabDrag>,
    pub anim_running: Cell<bool>,
    pub rail_hover: Option<usize>,
    pub tab_slide: HashMap<u64, (f64, Instant)>,
    pub overlay_toggles: HashMap<&'static str, (f64, f64, Instant)>,
    pub controls: gtk::DrawingArea,
    pub last_shortcut: Option<(u32, Instant)>,
    pub settings_window: Option<Rc<crate::settings::SettingsWindow>>,
    pub reopen_settings: bool,
    pub search_focus_tick: u64,
    pub last_bell: bool,
    pub menu_hover: Option<usize>,
    pub font_menu_open: bool,
    pub scheme_page: usize,
    pub prev_font: String,
    pub vertical_box: Option<gtk::Box>,
    pub right_col: Option<gtk::Box>,
}

impl AppState {
    pub fn current_scheme(&self) -> Scheme {
        let idx = self.config.color_scheme.max(0) as usize;
        self.schemes.get(idx).or_else(|| self.schemes.first()).cloned()
            .unwrap_or_else(|| theme::load_schemes().remove(0))
    }
    pub fn rain_active(&self) -> bool {
        self.current_scheme().is_hacker() && self.config.hacker_rain
    }
    pub fn tab_by_id(&self, id: u64) -> Option<Rc<RefCell<Pane>>> {
        self.tabs.iter().find(|t| t.borrow().id == id).cloned()
    }
    pub fn active_pane(&self) -> Option<Rc<RefCell<Pane>>> { self.tab_by_id(self.active_id) }
    pub fn is_split(&self) -> bool { self.split_left.is_some() && self.split_right.is_some() }
    pub fn split_partner_of(&self, id: u64) -> Option<u64> {
        if !self.broadcast || !self.is_split() { return None; }
        match (self.split_left, self.split_right) {
            (Some(l), Some(r)) if l == id => Some(r),
            (Some(l), Some(r)) if r == id => Some(l),
            _ => None,
        }
    }
    pub fn queue_draw_all(&self) {
        for tab in &self.tabs { tab.borrow().area.queue_draw(); }
        self.header.queue_draw();
        self.status.queue_draw();
        self.rail.queue_draw();
        self.controls.queue_draw();
    }
    pub fn tab_icon(&self, id: u64) -> String {
        self.tab_icons.get(&id).cloned().unwrap_or_else(|| self.config.tab_icon.clone())
    }
    pub fn notify(&mut self, title: &str, detail: &str, kind: &str) {
        let now = Instant::now();
        self.toasts.insert(0, Toast {
            title: title.into(), detail: detail.into(), kind: kind.into(),
            started: now, expires: now + std::time::Duration::from_millis(3200),
        });
        if self.toasts.len() > 2 { self.toasts.truncate(2); }
    }
}
