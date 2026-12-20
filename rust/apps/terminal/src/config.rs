//! Persistent terminal preferences (`~/.config/finn/finn-terminal.conf`).

use std::{collections::HashMap, ffi::CString, fs, os::raw::{c_char, c_int, c_void}, path::{Path, PathBuf}, sync::{Once, OnceLock}};
use crate::theme;

#[link(name = "fontconfig")]
extern "C" {
    fn FcInit() -> c_int;
    fn FcConfigGetCurrent() -> *mut c_void;
    fn FcConfigAppFontAddFile(config: *mut c_void, file: *const c_char) -> c_int;
}

const BUNDLED_FONTS: &[(&str, &[u8])] = &[
    ("JetBrainsMono-Regular.ttf", include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf")),
    ("JetBrainsMono-Bold.ttf", include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf")),
    ("ShareTechMono-Regular.ttf", include_bytes!("../assets/fonts/ShareTechMono-Regular.ttf")),
    ("Hack-Regular.ttf", include_bytes!("../assets/fonts/Hack-Regular.ttf")),
    ("Hack-Bold.ttf", include_bytes!("../assets/fonts/Hack-Bold.ttf")),
];

/// Registers the bundled OFL/MIT monospace fonts with fontconfig for this process.
pub fn register_bundled_fonts() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let dir = config_home().join("finn/fonts");
        if fs::create_dir_all(&dir).is_err() { return; }
        unsafe { FcInit(); }
        for (name, bytes) in BUNDLED_FONTS {
            let path = dir.join(name);
            if !path.exists() && fs::write(&path, bytes).is_err() { continue; }
        }
        // Register every font in the drop-in folder, including bundled and user-supplied files.
        if let Ok(entries) = fs::read_dir(&dir) {
            let mut files: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
            files.sort();
            for path in files {
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                if !matches!(ext.as_str(), "ttf" | "otf" | "ttc" | "otc") { continue; }
                if let Ok(cpath) = CString::new(path.to_string_lossy().as_bytes()) {
                    unsafe {
                        let cfg = FcConfigGetCurrent();
                        FcConfigAppFontAddFile(cfg, cpath.as_ptr());
                    }
                }
            }
        }
    });
}

pub fn valid_font_family(family: &str) -> bool {
    let t = family.trim();
    !t.is_empty() && t.chars().count() <= 80 && !t.chars().any(char::is_control) && !t.contains('"') && !t.contains('\'')
}

fn user_font_families() -> Vec<String> {
    let dir = config_home().join("finn/fonts");
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else { return out };
    for path in entries.filter_map(|e| e.ok().map(|e| e.path())) {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if !matches!(ext.as_str(), "ttf" | "otf" | "ttc" | "otc") { continue; }
        if let Ok(output) = std::process::Command::new("fc-scan").args(["--format", "%{family}\n"]).arg(&path).output() {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                for fam in line.split(',') {
                    let fam = fam.trim();
                    if !fam.is_empty() && !out.iter().any(|f: &String| f.eq_ignore_ascii_case(fam)) {
                        out.push(fam.to_owned());
                    }
                }
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub config_version: i32,
    pub color_scheme: i32,
    pub font_family: String,
    pub font_size: i32,
    pub cursor_blink: bool,
    pub copy_on_select: bool,
    pub scrollback_limit: i32,
    pub paste_guard: bool,
    pub smart_predictions: bool,
    pub background: String,
    pub blur_background: bool,
    pub transparency: f64,
    pub tab_position: String,
    pub tab_show_icons: bool,
    pub tab_icon: String,
    pub show_status_bar: bool,
    pub status_cpu: bool,
    pub status_ram: bool,
    pub status_disk: bool,
    pub status_gpu: bool,
    pub status_clock: bool,
    pub status_load: bool,
    pub status_cmd: bool,
    pub close_confirm: bool,
    pub fetch_banner: bool,
    pub fetch_extended: bool,
    pub fetch_rain: i32,
    pub hacker_rain: bool,
    pub hacker_scanlines: bool,
    pub hacker_vignette: bool,
    pub hacker_wanderband: bool,
    pub hacker_glitch: bool,
    pub hacker_cursor_glow: bool,
    pub search_case_sensitive: bool,
    pub broadcast: bool,
    pub padding_x: f64,
    pub line_height: f64,
    pub dim_opacity: f64,
    pub cursor_style: String,
    pub cursor_color: String,
    pub cursor_opacity: f64,
    pub selection_color: String,
    pub selection_opacity: f64,
    pub show_scrollbar: bool,
    pub scroll_speed: f64,
    pub split_ratio: f64,
    pub fetch_sysinfo_always: bool,
    pub contrast_guard: bool,
    pub rain_all_themes: bool,
    pub rain_font: String,
    pub rain_font_size: f64,
    pub rain_speed: f64,
    pub rain_density: i32,
    pub rain_opacity: f64,
    pub rain_glyphs: String,
    pub rain_color: String,
    pub rain_head_color: String,
    pub effects_all_themes: bool,
    pub scanline_spacing: f64,
    pub scanline_opacity: f64,
    pub vignette_strength: f64,
    pub wanderband_speed: f64,
    pub wanderband_opacity: f64,
    pub glitch_interval: i32,
    pub cursor_glow_radius: f64,
    pub cursor_glow_opacity: f64,
    pub custom_theme: bool,
    pub custom_bg: String,
    pub custom_panel: String,
    pub custom_line: String,
    pub custom_ink: String,
    pub custom_dim: String,
    pub custom_accent: String,
    pub custom_normal: String,
    pub custom_bright: String,
    pub custom_palette: String,
    pub custom_swatch: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            config_version: 3,
            color_scheme: 0,
            font_family: String::new(),
            font_size: 13,
            cursor_blink: true,
            copy_on_select: true,
            scrollback_limit: 5000,
            paste_guard: true,
            smart_predictions: true,
            background: "blurred".into(),
            blur_background: true,
            transparency: 25.0,
            tab_position: "horizontal".into(),
            tab_show_icons: true,
            tab_icon: "terminal".into(),
            show_status_bar: true,
            status_cpu: true,
            status_ram: true,
            status_disk: true,
            status_gpu: true,
            status_clock: true,
            status_load: true,
            status_cmd: true,
            close_confirm: true,
            fetch_banner: true,
            fetch_extended: false,
            fetch_rain: 0,
            hacker_rain: true,
            hacker_scanlines: true,
            hacker_vignette: true,
            hacker_wanderband: true,
            hacker_glitch: false,
            hacker_cursor_glow: true,
            search_case_sensitive: false,
            broadcast: false,
            padding_x: 30.0,
            line_height: 1.54,
            dim_opacity: 0.78,
            cursor_style: "block".into(),
            cursor_color: String::new(),
            cursor_opacity: 0.95,
            selection_color: String::new(),
            selection_opacity: 0.24,
            show_scrollbar: true,
            scroll_speed: 1.0,
            split_ratio: 0.5,
            fetch_sysinfo_always: false,
            contrast_guard: true,
            rain_all_themes: false,
            rain_font: String::new(),
            rain_font_size: 11.0,
            rain_speed: 1.0,
            rain_density: 7,
            rain_opacity: 0.55,
            rain_glyphs: "01<>[]{}#$%&*+=/\\;:_.^~abcdefghijklmnopqrstuvwxyz".into(),
            rain_color: String::new(),
            rain_head_color: String::new(),
            effects_all_themes: false,
            scanline_spacing: 8.0,
            scanline_opacity: 0.065,
            vignette_strength: 0.70,
            wanderband_speed: 1.0,
            wanderband_opacity: 0.055,
            glitch_interval: 43,
            cursor_glow_radius: 19.0,
            cursor_glow_opacity: 0.34,
            custom_theme: false,
            custom_bg: String::new(),
            custom_panel: String::new(),
            custom_line: String::new(),
            custom_ink: String::new(),
            custom_dim: String::new(),
            custom_accent: String::new(),
            custom_normal: String::new(),
            custom_bright: String::new(),
            custom_palette: String::new(),
            custom_swatch: String::new(),
        }
    }
}

pub fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").filter(|p| !p.is_empty()).map(PathBuf::from)
        .unwrap_or_else(|| std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp")).join(".config"))
}
pub fn terminal_conf_path() -> PathBuf { config_home().join("finn/finn-terminal.conf") }
pub fn fetch_conf_path() -> PathBuf { config_home().join("finn/fetch.conf") }
pub fn agents_env_path() -> PathBuf { config_home().join("finn/agents.env") }
pub fn session_path() -> PathBuf { config_home().join("finn/terminal-session") }

fn strip_inline_comment(value: &str) -> &str {
    let mut prev_ws = false;
    for (i, ch) in value.char_indices() {
        if (ch == '#' || ch == ';') && i > 0 && prev_ws {
            return value[..i].trim_end();
        }
        prev_ws = ch.is_whitespace();
    }
    value.trim_end()
}

fn parse_ini(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('[') { continue; }
        if let Some((k, v)) = line.split_once('=') {
            let value = strip_inline_comment(v.trim()).trim().trim_matches('"').trim_matches('\'').to_owned();
            map.insert(k.trim().to_owned(), value);
        }
    }
    map
}
fn pb(v: Option<&String>, d: bool) -> bool {
    match v.map(|s| s.to_ascii_lowercase()) {
        Some(s) if matches!(s.as_str(), "true" | "1" | "yes" | "on") => true,
        Some(s) if matches!(s.as_str(), "false" | "0" | "no" | "off") => false,
        _ => d,
    }
}

impl Config {
    pub fn load() -> Self {
        let mut cfg = Self::default();
        if let Ok(text) = fs::read_to_string(terminal_conf_path()) {
            let m = parse_ini(&text);
            if let Some(v) = m.get("colorScheme").and_then(|s| s.parse::<i32>().ok()) { cfg.color_scheme = v; }
            if let Some(v) = m.get("fontFamily") { cfg.font_family = v.clone(); }
            if let Some(v) = m.get("fontSize").and_then(|s| s.parse::<i32>().ok()) { cfg.font_size = v.clamp(10, 28); }
            cfg.cursor_blink = pb(m.get("cursorBlink"), cfg.cursor_blink);
            cfg.copy_on_select = pb(m.get("copyOnSelect"), cfg.copy_on_select);
            if let Some(v) = m.get("scrollbackLimit").and_then(|s| s.parse::<i32>().ok()) { cfg.scrollback_limit = v.clamp(500, 50_000); }
            cfg.paste_guard = pb(m.get("pasteGuard"), cfg.paste_guard);
            cfg.smart_predictions = pb(m.get("smartPredictions"), cfg.smart_predictions);
            if let Some(v) = m.get("background").or_else(|| m.get("terminalBackground")) {
                cfg.background = if v.eq_ignore_ascii_case("blurred") { "blurred".into() } else { "black".into() };
            }
            cfg.blur_background = pb(m.get("blurBackground"), cfg.blur_background);
            if let Some(v) = m.get("transparency").and_then(|s| s.parse::<f64>().ok()) {
                cfg.transparency = if v > 0.0 && v <= 1.0 { v * 100.0 } else { v }.clamp(0.0, 100.0);
            }
            if let Some(v) = m.get("tabPosition") {
                cfg.tab_position = if v.eq_ignore_ascii_case("vertical") { "vertical".into() } else { "horizontal".into() };
            }
            cfg.tab_show_icons = pb(m.get("tabShowIcons"), cfg.tab_show_icons);
            if let Some(v) = m.get("tabIcon") { cfg.tab_icon = crate::render::normalize_tab_icon(v); }
            cfg.show_status_bar = pb(m.get("showStatusBar"), cfg.show_status_bar);
            for (key, field) in [
                ("statusCpu", &mut cfg.status_cpu), ("statusRam", &mut cfg.status_ram),
                ("statusDisk", &mut cfg.status_disk), ("statusGpu", &mut cfg.status_gpu),
                ("statusClock", &mut cfg.status_clock), ("statusLoad", &mut cfg.status_load),
                ("statusCmd", &mut cfg.status_cmd),
            ] { *field = pb(m.get(key), *field); }
            cfg.close_confirm = pb(m.get("closeConfirm"), cfg.close_confirm);
            cfg.fetch_banner = pb(m.get("fetchBanner"), cfg.fetch_banner);
            cfg.fetch_extended = pb(m.get("fetchExtended"), cfg.fetch_extended);
            cfg.hacker_rain = pb(m.get("hackerRain"), cfg.hacker_rain);
            cfg.hacker_scanlines = pb(m.get("hackerScanlines"), cfg.hacker_scanlines);
            cfg.hacker_vignette = pb(m.get("hackerVignette"), cfg.hacker_vignette);
            cfg.hacker_wanderband = pb(m.get("hackerWanderband"), cfg.hacker_wanderband);
            cfg.hacker_glitch = pb(m.get("hackerGlitch"), cfg.hacker_glitch);
            cfg.hacker_cursor_glow = pb(m.get("hackerCursorGlow"), cfg.hacker_cursor_glow);
            cfg.search_case_sensitive = pb(m.get("searchCaseSensitive"), cfg.search_case_sensitive);
            cfg.broadcast = pb(m.get("broadcast"), cfg.broadcast);
            if let Some(v) = m.get("fetchRain").and_then(|s| s.parse::<i32>().ok()) { cfg.fetch_rain = v.clamp(0, 2); }
            let pf = |key: &str, d: f64, lo: f64, hi: f64| m.get(key).and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite()).map(|v| v.clamp(lo, hi)).unwrap_or(d);
            cfg.padding_x = pf("paddingX", cfg.padding_x, 0.0, 80.0);
            cfg.line_height = pf("lineHeight", cfg.line_height, 1.0, 2.4);
            cfg.dim_opacity = pf("dimOpacity", cfg.dim_opacity, 0.2, 1.0);
            if let Some(v) = m.get("cursorStyle") {
                let lv = v.to_ascii_lowercase();
                if matches!(lv.as_str(), "block" | "underline" | "bar" | "beam") {
                    cfg.cursor_style = if lv == "beam" { "bar".into() } else { lv };
                }
            }
            if let Some(v) = m.get("cursorColor") { cfg.cursor_color = v.trim().to_owned(); }
            cfg.cursor_opacity = pf("cursorOpacity", cfg.cursor_opacity, 0.1, 1.0);
            if let Some(v) = m.get("selectionColor") { cfg.selection_color = v.trim().to_owned(); }
            cfg.selection_opacity = pf("selectionOpacity", cfg.selection_opacity, 0.05, 1.0);
            cfg.show_scrollbar = pb(m.get("showScrollbar"), cfg.show_scrollbar);
            cfg.scroll_speed = pf("scrollSpeed", cfg.scroll_speed, 0.2, 4.0);
            cfg.split_ratio = pf("splitRatio", cfg.split_ratio, 0.15, 0.85);
            cfg.fetch_sysinfo_always = pb(m.get("fetchSysinfoAlways"), cfg.fetch_sysinfo_always);
            cfg.contrast_guard = pb(m.get("contrastGuard"), cfg.contrast_guard);
            cfg.rain_all_themes = pb(m.get("rainAllThemes"), cfg.rain_all_themes);
            if let Some(v) = m.get("rainFont") { cfg.rain_font = v.trim().to_owned(); }
            cfg.rain_font_size = pf("rainFontSize", cfg.rain_font_size, 6.0, 32.0);
            cfg.rain_speed = pf("rainSpeed", cfg.rain_speed, 0.1, 6.0);
            cfg.rain_density = m.get("rainDensity").and_then(|s| s.parse::<i32>().ok()).map(|v| v.clamp(1, 12)).unwrap_or(cfg.rain_density);
            cfg.rain_opacity = pf("rainOpacity", cfg.rain_opacity, 0.05, 1.0);
            if let Some(v) = m.get("rainGlyphs") { cfg.rain_glyphs = v.clone(); }
            if let Some(v) = m.get("rainColor") { cfg.rain_color = v.trim().to_owned(); }
            if let Some(v) = m.get("rainHeadColor") { cfg.rain_head_color = v.trim().to_owned(); }
            cfg.effects_all_themes = pb(m.get("effectsAllThemes"), cfg.effects_all_themes);
            cfg.scanline_spacing = pf("scanlineSpacing", cfg.scanline_spacing, 2.0, 24.0);
            cfg.scanline_opacity = pf("scanlineOpacity", cfg.scanline_opacity, 0.0, 0.4);
            cfg.vignette_strength = pf("vignetteStrength", cfg.vignette_strength, 0.0, 1.0);
            cfg.wanderband_speed = pf("wanderbandSpeed", cfg.wanderband_speed, 0.1, 4.0);
            cfg.wanderband_opacity = pf("wanderbandOpacity", cfg.wanderband_opacity, 0.0, 0.35);
            cfg.glitch_interval = m.get("glitchInterval").and_then(|s| s.parse::<i32>().ok()).map(|v| v.clamp(5, 200)).unwrap_or(cfg.glitch_interval);
            cfg.cursor_glow_radius = pf("cursorGlowRadius", cfg.cursor_glow_radius, 4.0, 60.0);
            cfg.cursor_glow_opacity = pf("cursorGlowOpacity", cfg.cursor_glow_opacity, 0.0, 1.0);
            cfg.custom_theme = pb(m.get("customTheme"), cfg.custom_theme);
            for (key, field) in [
                ("customBg", &mut cfg.custom_bg), ("customPanel", &mut cfg.custom_panel),
                ("customLine", &mut cfg.custom_line), ("customInk", &mut cfg.custom_ink),
                ("customDim", &mut cfg.custom_dim), ("customAccent", &mut cfg.custom_accent),
                ("customNormal", &mut cfg.custom_normal), ("customBright", &mut cfg.custom_bright),
                ("customPalette", &mut cfg.custom_palette), ("customSwatch", &mut cfg.custom_swatch),
            ] { if let Some(v) = m.get(key) { *field = v.trim().to_owned(); } }
        }
        if let Ok(text) = fs::read_to_string(fetch_conf_path()) {
            let m = parse_ini(&text);
            if let Some(v) = m.get("rain").and_then(|s| s.parse::<i32>().ok()) { cfg.fetch_rain = v.clamp(0, 2); }
        }
        let mut main_fetch_rain = None;
        if let Ok(text) = fs::read_to_string(terminal_conf_path()) {
            let m = parse_ini(&text);
            if !m.contains_key("configVersion") {
                cfg.background = "blurred".into();
                cfg.blur_background = true;
                cfg.transparency = 25.0;
                cfg.hacker_rain = true;
                cfg.hacker_scanlines = true;
                cfg.hacker_vignette = true;
                cfg.hacker_wanderband = true;
                cfg.hacker_glitch = false;
                cfg.hacker_cursor_glow = true;
            }
            main_fetch_rain = m.get("fetchRain").and_then(|s| s.parse::<i32>().ok());
        }
        if let Some(v) = main_fetch_rain { cfg.fetch_rain = v.clamp(0, 2); }
        cfg.config_version = 3;
        cfg.tab_icon = crate::render::normalize_tab_icon(&cfg.tab_icon);
        let schemes = theme::scheme_names();
        if cfg.color_scheme < 0 || cfg.color_scheme as usize >= schemes.len() { cfg.color_scheme = 0; }
        cfg
    }
    pub fn save(&self) {
        let path = terminal_conf_path();
        let existing = fs::read_to_string(&path).unwrap_or_default();
        let out = if existing.trim().is_empty() || !existing.contains('#') {
            self.render_config()
        } else {
            update_conf_preserving(&existing, &self.config_values())
        };
        write_atomic(&path, &out);
        write_atomic(&fetch_conf_path(), &format!("banner=0\nrain={}\n", self.fetch_rain));
    }

    fn config_values(&self) -> Vec<(&'static str, String)> {
        let b = |v: bool| if v { "true" } else { "false" }.to_owned();
        vec![
            ("configVersion", self.config_version.max(3).to_string()),
            ("colorScheme", self.color_scheme.to_string()),
            ("fontFamily", self.font_family.clone()),
            ("fontSize", self.font_size.to_string()),
            ("background", self.background.clone()),
            ("blurBackground", b(self.blur_background)),
            ("transparency", format!("{:.0}", self.transparency)),
            ("cursorBlink", b(self.cursor_blink)),
            ("copyOnSelect", b(self.copy_on_select)),
            ("scrollbackLimit", self.scrollback_limit.to_string()),
            ("pasteGuard", b(self.paste_guard)),
            ("smartPredictions", b(self.smart_predictions)),
            ("searchCaseSensitive", b(self.search_case_sensitive)),
            ("tabPosition", self.tab_position.clone()),
            ("tabShowIcons", b(self.tab_show_icons)),
            ("tabIcon", self.tab_icon.clone()),
            ("broadcast", b(self.broadcast)),
            ("showStatusBar", b(self.show_status_bar)),
            ("statusCpu", b(self.status_cpu)),
            ("statusRam", b(self.status_ram)),
            ("statusDisk", b(self.status_disk)),
            ("statusGpu", b(self.status_gpu)),
            ("statusClock", b(self.status_clock)),
            ("statusLoad", b(self.status_load)),
            ("statusCmd", b(self.status_cmd)),
            ("closeConfirm", b(self.close_confirm)),
            ("fetchBanner", b(self.fetch_banner)),
            ("fetchExtended", b(self.fetch_extended)),
            ("fetchRain", self.fetch_rain.clamp(0, 2).to_string()),
            ("hackerRain", b(self.hacker_rain)),
            ("hackerScanlines", b(self.hacker_scanlines)),
            ("hackerVignette", b(self.hacker_vignette)),
            ("hackerWanderband", b(self.hacker_wanderband)),
            ("hackerGlitch", b(self.hacker_glitch)),
            ("hackerCursorGlow", b(self.hacker_cursor_glow)),
            ("paddingX", format!("{:.0}", self.padding_x)),
            ("lineHeight", format!("{:.2}", self.line_height)),
            ("dimOpacity", format!("{:.2}", self.dim_opacity)),
            ("cursorStyle", self.cursor_style.clone()),
            ("cursorColor", self.cursor_color.clone()),
            ("cursorOpacity", format!("{:.2}", self.cursor_opacity)),
            ("selectionColor", self.selection_color.clone()),
            ("selectionOpacity", format!("{:.2}", self.selection_opacity)),
            ("showScrollbar", b(self.show_scrollbar)),
            ("scrollSpeed", format!("{:.2}", self.scroll_speed)),
            ("splitRatio", format!("{:.2}", self.split_ratio)),
            ("fetchSysinfoAlways", b(self.fetch_sysinfo_always)),
            ("contrastGuard", b(self.contrast_guard)),
            ("rainAllThemes", b(self.rain_all_themes)),
            ("rainFont", self.rain_font.clone()),
            ("rainFontSize", format!("{:.1}", self.rain_font_size)),
            ("rainSpeed", format!("{:.2}", self.rain_speed)),
            ("rainDensity", self.rain_density.to_string()),
            ("rainOpacity", format!("{:.2}", self.rain_opacity)),
            ("rainGlyphs", self.rain_glyphs.clone()),
            ("rainColor", self.rain_color.clone()),
            ("rainHeadColor", self.rain_head_color.clone()),
            ("effectsAllThemes", b(self.effects_all_themes)),
            ("scanlineSpacing", format!("{:.1}", self.scanline_spacing)),
            ("scanlineOpacity", format!("{:.3}", self.scanline_opacity)),
            ("vignetteStrength", format!("{:.2}", self.vignette_strength)),
            ("wanderbandSpeed", format!("{:.2}", self.wanderband_speed)),
            ("wanderbandOpacity", format!("{:.3}", self.wanderband_opacity)),
            ("glitchInterval", self.glitch_interval.to_string()),
            ("cursorGlowRadius", format!("{:.1}", self.cursor_glow_radius)),
            ("cursorGlowOpacity", format!("{:.2}", self.cursor_glow_opacity)),
            ("customTheme", b(self.custom_theme)),
            ("customBg", self.custom_bg.clone()),
            ("customPanel", self.custom_panel.clone()),
            ("customLine", self.custom_line.clone()),
            ("customInk", self.custom_ink.clone()),
            ("customDim", self.custom_dim.clone()),
            ("customAccent", self.custom_accent.clone()),
            ("customNormal", self.custom_normal.clone()),
            ("customBright", self.custom_bright.clone()),
            ("customPalette", self.custom_palette.clone()),
            ("customSwatch", self.custom_swatch.clone()),
        ]
    }

    /// Full, commented configuration file. Every key loaded by `Config::load`
    /// is present here so the terminal can be customised entirely from disk.
    pub fn render_config(&self) -> String {
        let b = |v: bool| if v { "true" } else { "false" };
        let mut o = String::new();
        o.push_str("# FinnOS Terminal configuration\n");
        o.push_str("# ============================\n");
        o.push_str("# Every key is optional; missing keys use the defaults shown in Settings.\n");
        o.push_str("# Lines starting with # or ; are ignored. Inline comments after a value are allowed.\n");
        o.push_str("# The running terminal reloads this file automatically when it changes.\n");
        o.push_str("# UI: Settings (Ctrl+,) -> Appearance / Tabs / Status bar / Fetch / Behaviour.\n");
        o.push_str("# Custom themes: drop *.conf files with name/bg/fg/normal/bright into\n");
        o.push_str("#   ~/.config/finn/terminal-themes/  (indices continue after the built-ins).\n");
        o.push_str("#\n\n");

        o.push_str("[General]\n");
        o.push_str("# Config format version; leave at 3.\n");
        o.push_str(&format!("configVersion={}\n", self.config_version.max(3)));
        o.push_str("# Colour scheme index: 0 FinnOS (dark), 1 Dracula, 2 Nord, 3 Gruvbox Dark,\n");
        o.push_str("# 4 Tokyo Night, 5 Solarized Light, 6 Hacker, then custom themes in filename order.\n");
        o.push_str(&format!("colorScheme={}\n", self.color_scheme));
        o.push_str("# Monospace font family. Bundled: JetBrains Mono, Share Tech Mono, Hack.\n");
        o.push_str("# Installed system fonts such as DejaVu Sans Mono / Adwaita Mono also work.\n");
        o.push_str("# To use your own font, drop .ttf/.otf files into ~/.config/finn/fonts/ and set\n");
        o.push_str("# fontFamily to the family name (listed automatically in the picker).\n");
        o.push_str(&format!("fontFamily={}\n", self.font_family));
        o.push_str("# Terminal font size in pixels (10-28). The Fetch card scales with it.\n");
        o.push_str(&format!("fontSize={}\n\n", self.font_size));

        o.push_str("[Window]\n");
        o.push_str("# Background mode: blurred = frosted wallpaper behind the text; black = solid.\n");
        o.push_str(&format!("background={}\n", self.background));
        o.push_str("# false forces a fully opaque background even when background=blurred.\n");
        o.push_str(&format!("blurBackground={}\n", b(self.blur_background)));
        o.push_str("# Background transparency 0-100: 0 = solid black, 100 = wallpaper only.\n");
        o.push_str("# Slightly lower = more opaque/readable, higher = more wallpaper. Default 25.\n");
        o.push_str(&format!("transparency={:.0}\n\n", self.transparency));

        o.push_str("[Cursor and input]\n");
        o.push_str("# Blink the terminal cursor.\n");
        o.push_str(&format!("cursorBlink={}\n", b(self.cursor_blink)));
        o.push_str("# Copy selected text to the clipboard as soon as it is selected.\n");
        o.push_str(&format!("copyOnSelect={}\n", b(self.copy_on_select)));
        o.push_str("# Number of scrollback lines kept per tab (500-50000).\n");
        o.push_str(&format!("scrollbackLimit={}\n", self.scrollback_limit));
        o.push_str("# Warn before pasting text with more than one line.\n");
        o.push_str(&format!("pasteGuard={}\n", b(self.paste_guard)));
        o.push_str("# Tab/arrow command and path completion in the input line.\n");
        o.push_str(&format!("smartPredictions={}\n", b(self.smart_predictions)));
        o.push_str("# Start scrollback search with case sensitivity enabled.\n");
        o.push_str(&format!("searchCaseSensitive={}\n\n", b(self.search_case_sensitive)));

        o.push_str("[Tabs]\n");
        o.push_str("# horizontal = tabs across the top; vertical = left sidebar rail.\n");
        o.push_str(&format!("tabPosition={}\n", self.tab_position));
        o.push_str("# Show vector icons left of tab titles.\n");
        o.push_str(&format!("tabShowIcons={}\n", b(self.tab_show_icons)));
        o.push_str("# Default icon for new tabs: terminal, code, rocket, server, database, globe,\n");
        o.push_str("# folder, git-branch, package, settings, star, sparkles, shield, cloud, cpu,\n");
        o.push_str("# activity, wrench, play, layers, zap, bookmark, search, key-round, file-text, none.\n");
        o.push_str(&format!("tabIcon={}\n", self.tab_icon));
        o.push_str("# Share typed input between both panes while split screen is active.\n");
        o.push_str(&format!("broadcast={}\n\n", b(self.broadcast)));

        o.push_str("[Status bar]\n");
        o.push_str("# Show the bottom status bar. When hidden, system stats move into the Fetch card.\n");
        o.push_str(&format!("showStatusBar={}\n", b(self.show_status_bar)));
        o.push_str(&format!("statusCpu={}\n", b(self.status_cpu)));
        o.push_str(&format!("statusRam={}\n", b(self.status_ram)));
        o.push_str(&format!("statusDisk={}\n", b(self.status_disk)));
        o.push_str(&format!("statusGpu={}\n", b(self.status_gpu)));
        o.push_str(&format!("statusClock={}\n", b(self.status_clock)));
        o.push_str(&format!("statusLoad={}\n", b(self.status_load)));
        o.push_str(&format!("statusCmd={}\n\n", b(self.status_cmd)));

        o.push_str("[Behaviour]\n");
        o.push_str("# Ask before closing a window with several tabs or a split screen.\n");
        o.push_str(&format!("closeConfirm={}\n\n", b(self.close_confirm)));

        o.push_str("[Fetch]\n");
        o.push_str("# Show the Fetch banner at the top of each terminal pane.\n");
        o.push_str(&format!("fetchBanner={}\n", b(self.fetch_banner)));
        o.push_str("# Start with the full Fetch Extended report open.\n");
        o.push_str(&format!("fetchExtended={}\n", b(self.fetch_extended)));
        o.push_str("# Matrix rain inside the Fetch card in Hacker mode: 0 off, 1 subtle, 2 strong.\n");
        o.push_str(&format!("fetchRain={}\n\n", self.fetch_rain.clamp(0, 2)));

        o.push_str("[Hacker effects]\n");
        o.push_str("# Applied only while a scheme whose name contains \"Hacker\" is active.\n");
        o.push_str(&format!("hackerRain={}\n", b(self.hacker_rain)));
        o.push_str(&format!("hackerScanlines={}\n", b(self.hacker_scanlines)));
        o.push_str(&format!("hackerVignette={}\n", b(self.hacker_vignette)));
        o.push_str(&format!("hackerWanderband={}\n", b(self.hacker_wanderband)));
        o.push_str(&format!("hackerGlitch={}\n", b(self.hacker_glitch)));
        o.push_str(&format!("hackerCursorGlow={}\n\n", b(self.hacker_cursor_glow)));

        o.push_str("[Typography and layout]\n");
        o.push_str("# Horizontal content padding in pixels (0-80). Split panes use 80% of this.\n");
        o.push_str(&format!("paddingX={:.0}\n", self.padding_x));
        o.push_str("# Line height multiplier (1.0-2.4): 1.54 is the default spacing.\n");
        o.push_str(&format!("lineHeight={:.2}\n", self.line_height));
        o.push_str("# Alpha of SGR dim text (0.2-1.0). Higher = more readable.\n");
        o.push_str(&format!("dimOpacity={:.2}\n", self.dim_opacity));
        o.push_str("# Cursor shape: block, underline or bar; colour is #rrggbb or empty for accent.\n");
        o.push_str(&format!("cursorStyle={}\n", self.cursor_style));
        o.push_str(&format!("cursorColor={}\n", self.cursor_color));
        o.push_str(&format!("cursorOpacity={:.2}\n", self.cursor_opacity));
        o.push_str("# Selection colour (#rrggbb or empty for accent) and opacity 0.05-1.0.\n");
        o.push_str(&format!("selectionColor={}\n", self.selection_color));
        o.push_str(&format!("selectionOpacity={:.2}\n", self.selection_opacity));
        o.push_str("# Show the slim scrollbar; wheel scroll speed 0.2-4.0; split divider position 0.15-0.85.\n");
        o.push_str(&format!("showScrollbar={}\n", b(self.show_scrollbar)));
        o.push_str(&format!("scrollSpeed={:.2}\n", self.scroll_speed));
        o.push_str(&format!("splitRatio={:.2}\n\n", self.split_ratio));

        o.push_str("[Contrast and Fetch]\n");
        o.push_str("# Keep dim text readable when the status bar is hidden (show extra Fetch stats).\n");
        o.push_str(&format!("fetchSysinfoAlways={}\n", b(self.fetch_sysinfo_always)));
        o.push_str("# Automatically lift dark ANSI bright-black/dim colours to readable contrast.\n");
        o.push_str(&format!("contrastGuard={}\n\n", b(self.contrast_guard)));

        o.push_str("[Rain — any theme]\n");
        o.push_str("# rainAllThemes=true shows rain outside Hacker too. hackerRain controls Hacker.\n");
        o.push_str("# rainFont is a font family or empty for the terminal font. rainGlyphs is the\n");
        o.push_str("# falling character set; rainColor/rainHeadColor are #rrggbb or empty.\n");
        o.push_str("# rainSpeed 0.1-6.0, rainDensity 1-12 columns per side, rainOpacity 0.05-1.0.\n");
        o.push_str(&format!("rainAllThemes={}\n", b(self.rain_all_themes)));
        o.push_str(&format!("rainFont={}\n", self.rain_font));
        o.push_str(&format!("rainFontSize={:.1}\n", self.rain_font_size));
        o.push_str(&format!("rainSpeed={:.2}\n", self.rain_speed));
        o.push_str(&format!("rainDensity={}\n", self.rain_density));
        o.push_str(&format!("rainOpacity={:.2}\n", self.rain_opacity));
        o.push_str(&format!("rainGlyphs={}\n", self.rain_glyphs));
        o.push_str(&format!("rainColor={}\n", self.rain_color));
        o.push_str(&format!("rainHeadColor={}\n\n", self.rain_head_color));

        o.push_str("[Effects — Hacker or all themes]\n");
        o.push_str("# effectsAllThemes=true applies scanlines, vignette, wanderband, glitch and\n");
        o.push_str("# cursor glow to every colour scheme (still switch each one individually).\n");
        o.push_str(&format!("effectsAllThemes={}\n", b(self.effects_all_themes)));
        o.push_str(&format!("scanlineSpacing={:.1}\n", self.scanline_spacing));
        o.push_str(&format!("scanlineOpacity={:.3}\n", self.scanline_opacity));
        o.push_str(&format!("vignetteStrength={:.2}\n", self.vignette_strength));
        o.push_str(&format!("wanderbandSpeed={:.2}\n", self.wanderband_speed));
        o.push_str(&format!("wanderbandOpacity={:.3}\n", self.wanderband_opacity));
        o.push_str(&format!("glitchInterval={}\n", self.glitch_interval));
        o.push_str(&format!("cursorGlowRadius={:.1}\n", self.cursor_glow_radius));
        o.push_str(&format!("cursorGlowOpacity={:.2}\n\n", self.cursor_glow_opacity));

        o.push_str("[Custom colours — build your own theme in this file]\n");
        o.push_str("# customTheme=true overrides the active scheme with the colours below.\n");
        o.push_str("# Every colour is #rrggbb; leave empty to keep the scheme colour.\n");
        o.push_str("# customNormal/customBright are 8 comma-separated ANSI colours (0-7 / 8-15).\n");
        o.push_str("# customPalette = 8 accent/palette colours, customSwatch = 4 scheme-grid dots.\n");
        o.push_str(&format!("customTheme={}\n", b(self.custom_theme)));
        o.push_str(&format!("customBg={}\n", self.custom_bg));
        o.push_str(&format!("customPanel={}\n", self.custom_panel));
        o.push_str(&format!("customLine={}\n", self.custom_line));
        o.push_str(&format!("customInk={}\n", self.custom_ink));
        o.push_str(&format!("customDim={}\n", self.custom_dim));
        o.push_str(&format!("customAccent={}\n", self.custom_accent));
        o.push_str(&format!("customNormal={}\n", self.custom_normal));
        o.push_str(&format!("customBright={}\n", self.custom_bright));
        o.push_str(&format!("customPalette={}\n", self.custom_palette));
        o.push_str(&format!("customSwatch={}\n", self.custom_swatch));
        o
    }

    pub fn save_runtime_theme(&self) {
        let name = theme::scheme_name(self.color_scheme as usize);
        let dir = match std::env::var_os("XDG_RUNTIME_DIR") {
            Some(d) if !d.is_empty() => PathBuf::from(d).join("finn"),
            _ => config_home().parent().map(|p| p.join(".cache/finn")).unwrap_or_else(|| PathBuf::from("/tmp/finn")),
        };
        let _ = fs::create_dir_all(&dir);
        let _ = fs::write(dir.join("terminal-theme"), format!("{name}\n"));
    }
}

fn update_conf_preserving(existing: &str, values: &[(&'static str, String)]) -> String {
    let mut lines: Vec<String> = existing.lines().map(str::to_owned).collect();
    for (key, value) in values {
        let mut replaced = false;
        for line in lines.iter_mut() {
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') || trimmed.starts_with('[') {
                continue;
            }
            if let Some((k, _)) = trimmed.split_once('=') {
                if k.trim() == *key {
                    let indent = &line[..line.len() - trimmed.len()];
                    *line = format!("{indent}{key}={value}");
                    replaced = true;
                    break;
                }
            }
        }
        if !replaced {
            if !lines.is_empty() && !lines.last().map(|l| l.trim().is_empty()).unwrap_or(true) {
                lines.push(String::new());
            }
            lines.push(format!("{key}={value}"));
        }
    }
    let mut out = lines.join("\n");
    if !out.ends_with('\n') { out.push('\n'); }
    out
}

fn write_atomic(path: &Path, content: &str) {
    if let Some(parent) = path.parent() { let _ = fs::create_dir_all(parent); }
    let tmp = path.with_extension("tmp");
    if fs::write(&tmp, content).is_ok() { let _ = fs::rename(&tmp, path); }
}

fn system_mono_fonts() -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    if let Ok(output) = std::process::Command::new("fc-list").args([":spacing=mono", "family"]).output() {
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            for fam in line.split(',') {
                let fam = fam.trim();
                if fam.is_empty() || fam.eq_ignore_ascii_case("monospace") { continue; }
                if fam.contains("Emoji") || fam.contains("Symbols") || fam.contains("Icons") || fam.contains("Color") { continue; }
                if !found.iter().any(|f| f.eq_ignore_ascii_case(fam)) { found.push(fam.to_owned()); }
            }
        }
    }
    found
}

/// Curated list of installed monospace families with known open licenses,
/// plus user-supplied fonts dropped into `~/.config/finn/fonts/`.
pub fn font_options() -> Vec<(String, String)> {
    static CACHE: OnceLock<Vec<(String, String)>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut out: Vec<(String, String)> = vec![
            ("JetBrains Mono".into(), "OFL 1.1".into()),
            ("Share Tech Mono".into(), "OFL 1.1".into()),
            ("Hack".into(), "MIT".into()),
        ];
        let sys = system_mono_fonts();
        for (name, license) in [
            ("DejaVu Sans Mono", "Bitstream Vera"),
            ("Adwaita Mono", "OFL 1.1"),
            ("Noto Sans Mono", "OFL 1.1"),
            ("Liberation Mono", "OFL 1.1"),
            ("Fira Code", "OFL 1.1"),
            ("IBM Plex Mono", "OFL 1.1"),
            ("Cascadia Mono", "OFL 1.1"),
        ] {
            if sys.iter().any(|f| f.eq_ignore_ascii_case(name)) && !out.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
                out.push((name.into(), license.into()));
            }
        }
        for name in user_font_families() {
            if !out.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                out.push((name, "User".into()));
            }
        }
        out
    }).clone()
}

pub fn font_options_with(current: &str) -> Vec<(String, String)> {
    let mut out = font_options();
    if !current.trim().is_empty() && !out.iter().any(|(n, _)| n.eq_ignore_ascii_case(current)) {
        out.push((current.to_owned(), "Custom".into()));
    }
    out
}

pub fn monospace_fonts() -> Vec<String> {
    font_options().into_iter().map(|(n, _)| n).collect()
}

pub fn preferred_mono_font() -> String {
    "JetBrains Mono".into()
}

pub fn hacker_mono_font() -> String {
    "Share Tech Mono".into()
}

pub fn ui_font_family(weight: u16) -> &'static str {
    // Fixel Display is the FinnOS product typeface; variants are separate families.
    match weight {
        700.. => "Fixel Display Bold",
        600 => "Fixel Display SemiBold",
        500 => "Fixel Display Medium",
        _ => "Fixel Display",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ini_and_bool_parsing() {
        let m = parse_ini("[General]\ncolorScheme=3\ncursorBlink=false\nbackground=blurred\n");
        assert_eq!(m.get("colorScheme").map(String::as_str), Some("3"));
        assert!(pb(m.get("cursorBlink"), true) == false);
        assert!(pb(m.get("missing"), true));
    }
    #[test]
    fn monospace_fonts_has_entries() {
        let fonts = monospace_fonts();
        assert!(fonts.iter().any(|f| f == "JetBrains Mono"));
        assert!(fonts.iter().any(|f| f == "Share Tech Mono"));
        assert!(font_options().iter().all(|(_, license)| !license.is_empty()));
    }
    #[test]
    fn defaults_use_glass_and_vector_tab_icons() {
        let cfg = Config::default();
        assert_eq!(cfg.config_version, 3);
        assert_eq!(cfg.background, "blurred");
        assert!(cfg.blur_background);
        assert_eq!(cfg.transparency, 25.0);
        assert_eq!(cfg.tab_icon, "terminal");
        assert!(cfg.hacker_scanlines);
    }
    #[test]
    fn legacy_emoji_tab_icons_normalize() {
        assert_eq!(crate::render::normalize_tab_icon("🚀"), "rocket");
        assert_eq!(crate::render::normalize_tab_icon("🐍"), "code");
        assert_eq!(crate::render::normalize_tab_icon("database"), "database");
    }

    #[test]
    fn rendered_config_is_commented_and_roundtrips() {
        let cfg = Config { font_family: "Hack".into(), font_size: 16, transparency: 42.0, fetch_rain: 1, ..Config::default() };
        let text = cfg.render_config();
        assert!(text.contains("# Background transparency 0-100"));
        assert!(text.contains("transparency=42"));
        assert!(text.contains("fontFamily=Hack"));
        assert!(text.contains("fetchRain=1"));
        assert!(text.contains("rainSpeed="));
        assert!(text.contains("customTheme="));
        assert!(text.contains("lineHeight="));
        assert!(text.contains("effectsAllThemes="));
        let m = parse_ini(&text);
        assert_eq!(m.get("fontFamily").map(String::as_str), Some("Hack"));
        assert_eq!(m.get("fontSize").map(String::as_str), Some("16"));
        assert_eq!(m.get("transparency").map(String::as_str), Some("42"));
        assert_eq!(m.get("fetchRain").map(String::as_str), Some("1"));
        assert_eq!(m.get("colorScheme").map(String::as_str), Some("0"));
    }

    #[test]
    fn saving_preserves_custom_comments() {
        let existing = "# my custom note\n# keep this comment\nfontSize=13\nunknownKey=hello\n";
        let cfg = Config { font_family: "Hack".into(), font_size: 18, ..Config::default() };
        let out = update_conf_preserving(existing, &cfg.config_values());
        assert!(out.contains("# my custom note"));
        assert!(out.contains("# keep this comment"));
        assert!(out.contains("unknownKey=hello"));
        assert!(out.contains("fontSize=18"));
        assert!(out.contains("fontFamily=Hack"));
    }

    #[test]
    fn inline_comments_do_not_eat_hex_colours() {
        let m = parse_ini("customBg=#101820 # dark blue\nrainColor=#ff5500\nfontFamily=JetBrains Mono # comment\n");
        assert_eq!(m.get("customBg").map(String::as_str), Some("#101820"));
        assert_eq!(m.get("rainColor").map(String::as_str), Some("#ff5500"));
        assert_eq!(m.get("fontFamily").map(String::as_str), Some("JetBrains Mono"));
    }
}
