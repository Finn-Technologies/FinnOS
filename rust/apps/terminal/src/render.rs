//! Cairo rendering for the v6 terminal canvas, fetch banner, icons and chrome.

use finn_ui::glass::rounded_rect_path;
use gtk::cairo;

use crate::{
    config::{self, Config},
    fetch::FetchInfo,
    theme::{Chrome, Rgb, Scheme},
    vt::{Color, TerminalGrid},
};

#[derive(Clone, Copy, Debug)]
pub struct Metrics { pub cw: f64, pub ch: f64, pub ascent: f64 }

#[derive(Clone, Debug)]
pub struct SearchMatch { pub vrow: usize, pub col: usize, pub len: usize }

pub fn measure(cr: &cairo::Context, font_family: &str, font_px: f64, line_height: f64) -> Metrics {
    cr.select_font_face(font_family, cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(font_px);
    let (height, ascent) = match cr.font_extents() { Ok(fe) => (fe.height(), fe.ascent()), Err(_) => (font_px * 1.4, font_px) };
    let cw = match cr.text_extents("M") { Ok(te) => te.x_advance().max(5.0), Err(_) => font_px * 0.6 };
    let ch = (font_px * line_height.clamp(1.0, 2.4)).round().max(14.0);
    let _ = height;
    Metrics { cw, ch, ascent }
}

pub fn pad_x(split: bool, padding_x: f64) -> f64 {
    let base = padding_x.clamp(0.0, 80.0);
    if split { (base * 0.8).max(4.0) } else { base }
}
pub fn fetch_scale(font_px: f64) -> f64 { (font_px / 13.0).clamp(0.75, 1.75) }
pub fn pad_y(banner_visible: bool, split: bool, alt: bool, vertical: bool, compact: bool, scale: f64, show_sysinfo: bool) -> f64 {
    if alt { if split { 10.0 } else { 14.0 } }
    else if banner_visible {
        let s = scale.clamp(0.75, 1.75);
        let extra = if show_sysinfo { if compact { 3.0 * 16.0 } else { 3.0 * 17.5 } } else { 0.0 };
        if compact { 14.0 + (136.0 + extra) * s + 12.0 } else { 18.0 + (198.0 + extra) * s + 28.0 }
    }
    else if split { 28.0 }
    else if vertical { 50.0 }
    else { 28.0 }
}

fn set_rgb(cr: &cairo::Context, c: Rgb, a: f64) {
    let (r, g, b) = c.f();
    cr.set_source_rgba(r, g, b, a.clamp(0.0, 1.0));
}

pub fn set_ui_font(cr: &cairo::Context, size: f64, weight: u16) {
    cr.select_font_face(config::ui_font_family(weight), cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(size);
}

pub fn set_mono_font(cr: &cairo::Context, family: &str, size: f64, weight: u16) {
    let w = if weight >= 600 { cairo::FontWeight::Bold } else { cairo::FontWeight::Normal };
    cr.select_font_face(family, cairo::FontSlant::Normal, w);
    cr.set_font_size(size);
}

pub fn ui_width(cr: &cairo::Context, text: &str, size: f64, weight: u16) -> f64 {
    set_ui_font(cr, size, weight);
    cr.text_extents(text).map(|e| e.x_advance()).unwrap_or(0.0)
}

pub fn mono_width(cr: &cairo::Context, family: &str, text: &str, size: f64, weight: u16) -> f64 {
    set_mono_font(cr, family, size, weight);
    cr.text_extents(text).map(|e| e.x_advance()).unwrap_or(0.0)
}

#[allow(clippy::too_many_arguments)]
pub fn text_ui(cr: &cairo::Context, x: f64, y: f64, text: &str, size: f64, weight: u16, color: Rgb, alpha: f64, align: &str) {
    cr.new_path();
    set_ui_font(cr, size, weight);
    let w = cr.text_extents(text).map(|e| e.x_advance()).unwrap_or(0.0);
    let ascent = cr.font_extents().map(|e| e.ascent()).unwrap_or(size * 0.8);
    let tx = match align { "center" => x - w * 0.5, "right" => x - w, _ => x };
    set_rgb(cr, color, alpha);
    cr.move_to(tx, y + ascent);
    let _ = cr.show_text(text);
    cr.new_path();
}

#[allow(clippy::too_many_arguments)]
pub fn text_mono(cr: &cairo::Context, family: &str, x: f64, y: f64, text: &str, size: f64, weight: u16, color: Rgb, alpha: f64, align: &str) {
    cr.new_path();
    set_mono_font(cr, family, size, weight);
    let w = cr.text_extents(text).map(|e| e.x_advance()).unwrap_or(0.0);
    let ascent = cr.font_extents().map(|e| e.ascent()).unwrap_or(size * 0.8);
    let tx = match align { "center" => x - w * 0.5, "right" => x - w, _ => x };
    set_rgb(cr, color, alpha);
    cr.move_to(tx, y + ascent);
    let _ = cr.show_text(text);
    cr.new_path();
}

#[allow(clippy::too_many_arguments)]
pub fn text_ui_vcenter(cr: &cairo::Context, x: f64, cy: f64, text: &str, size: f64, weight: u16, color: Rgb, alpha: f64, align: &str) {
    cr.new_path();
    set_ui_font(cr, size, weight);
    let w = cr.text_extents(text).map(|e| e.x_advance()).unwrap_or(0.0);
    let (ascent, descent) = cr.font_extents().map(|e| (e.ascent(), e.descent())).unwrap_or((size * 0.8, size * 0.2));
    let tx = match align { "center" => x - w * 0.5, "right" => x - w, _ => x };
    set_rgb(cr, color, alpha);
    cr.move_to(tx, cy + (ascent - descent) * 0.5);
    let _ = cr.show_text(text);
    cr.new_path();
}

#[allow(clippy::too_many_arguments)]
pub fn text_mono_vcenter(cr: &cairo::Context, family: &str, x: f64, cy: f64, text: &str, size: f64, weight: u16, color: Rgb, alpha: f64, align: &str) {
    cr.new_path();
    set_mono_font(cr, family, size, weight);
    let w = cr.text_extents(text).map(|e| e.x_advance()).unwrap_or(0.0);
    let (ascent, descent) = cr.font_extents().map(|e| (e.ascent(), e.descent())).unwrap_or((size * 0.8, size * 0.2));
    let tx = match align { "center" => x - w * 0.5, "right" => x - w, _ => x };
    set_rgb(cr, color, alpha);
    cr.move_to(tx, cy + (ascent - descent) * 0.5);
    let _ = cr.show_text(text);
    cr.new_path();
}

pub fn truncate_ui(cr: &cairo::Context, text: &str, size: f64, weight: u16, max_w: f64) -> String {
    if ui_width(cr, text, size, weight) <= max_w { return text.to_owned(); }
    let mut out = String::new();
    for ch in text.chars() {
        let cand = format!("{out}{ch}…");
        if ui_width(cr, &cand, size, weight) > max_w { break; }
        out.push(ch);
    }
    out.push('…');
    out
}

pub fn truncate_mono(cr: &cairo::Context, family: &str, text: &str, size: f64, weight: u16, max_w: f64) -> String {
    if mono_width(cr, family, text, size, weight) <= max_w { return text.to_owned(); }
    let mut out = String::new();
    for ch in text.chars() {
        let cand = format!("{out}{ch}…");
        if mono_width(cr, family, &cand, size, weight) > max_w { break; }
        out.push(ch);
    }
    out.push('…');
    out
}

pub const TAB_ICON_CHOICES: &[(&str, &str)] = &[
    ("terminal", "Terminal"), ("code", "Code"), ("rocket", "Launch"), ("server", "Server"),
    ("database", "Database"), ("globe", "Web"), ("folder", "Files"), ("git-branch", "Git"),
    ("package", "Package"), ("settings", "Settings"), ("star", "Star"), ("sparkles", "Sparkles"),
    ("shield", "Shield"), ("cloud", "Cloud"), ("cpu", "System"), ("activity", "Monitor"),
    ("wrench", "Tools"), ("play", "Run"), ("layers", "Layers"), ("zap", "Fast"),
    ("bookmark", "Bookmark"), ("search", "Search"), ("key-round", "Keys"), ("file-text", "Docs"),
];

pub fn normalize_tab_icon(icon: &str) -> String {
    match icon {
        "🚀" => "rocket", "🐍" => "code", "📊" => "activity", "🌐" => "globe",
        "⚙️" | "⚙" => "settings", "📁" => "folder", "✦" => "sparkles",
        "🛠" | "🛠️" => "wrench", "💻" => "terminal", _ => icon,
    }.to_owned()
}

pub fn draw_tab_icon(cr: &cairo::Context, icon: &str, x: f64, y: f64, size: f64, color: Rgb, alpha: f64) {
    let id = normalize_tab_icon(icon);
    if id == "none" { return; }
    draw_icon(cr, &id, x, y, size, color, alpha);
}

pub fn fill_round(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64, color: Rgb, alpha: f64) {
    cr.new_path();
    rounded_rect_path(cr, x, y, w, h, r);
    set_rgb(cr, color, alpha);
    let _ = cr.fill(); cr.new_path();
}

pub fn stroke_round(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64, color: Rgb, alpha: f64, lw: f64) {
    cr.new_path();
    rounded_rect_path(cr, x, y, w, h, r);
    set_rgb(cr, color, alpha);
    cr.set_line_width(lw);
    let _ = cr.stroke(); cr.new_path();
}

pub fn brand_mark(cr: &cairo::Context, x: f64, y: f64, size: f64, chrome: &Chrome, alpha: f64) {
    let gap = if size >= 40.0 { 4.0 } else if size >= 16.0 { 2.0 } else { 1.2 };
    let s = (size - gap) * 0.5;
    let draw = |idx: usize, ox: f64, oy: f64| {
        let (c1, c2) = chrome.brand[idx];
        let grad = cairo::LinearGradient::new(x + ox, y + oy, x + ox + s, y + oy + s);
        let (r1, g1, b1) = c1.f();
        let (r2, g2, b2) = c2.f();
        grad.add_color_stop_rgba(0.0, r1, g1, b1, alpha);
        grad.add_color_stop_rgba(1.0, r2, g2, b2, alpha);
        let _ = cr.set_source(&grad);
        match idx {
            0 => { rounded_rect_path(cr, x + ox, y + oy, s, s, s * 0.32); let _ = cr.fill(); cr.new_path(); }
            1 => { cr.arc(x + ox + s * 0.5, y + oy + s * 0.5, s * 0.5, 0.0, std::f64::consts::TAU); let _ = cr.fill(); cr.new_path(); }
            2 => {
                let (cx, cy) = (x + ox + s * 0.5, y + oy + s * 0.5);
                let outer = s * 0.52; let inner = s * 0.18;
                cr.move_to(cx, cy - outer);
                cr.curve_to(cx + inner * 0.4, cy - inner, cx + inner, cy - inner * 0.4, cx + outer, cy);
                cr.curve_to(cx + inner, cy + inner * 0.4, cx + inner * 0.4, cy + inner, cx, cy + outer);
                cr.curve_to(cx - inner * 0.4, cy + inner, cx - inner, cy + inner * 0.4, cx - outer, cy);
                cr.curve_to(cx - inner, cy - inner * 0.4, cx - inner * 0.4, cy - inner, cx, cy - outer);
                let _ = cr.fill(); cr.new_path();
            }
            _ => {
                let (cx, cy) = (x + ox + s * 0.5, y + oy + s * 0.5);
                cr.move_to(cx, cy - s * 0.52);
                cr.line_to(cx + s * 0.52, cy);
                cr.line_to(cx, cy + s * 0.52);
                cr.line_to(cx - s * 0.52, cy);
                cr.close_path();
                let _ = cr.fill(); cr.new_path();
            }
        }
    };
    draw(0, 0.0, 0.0);
    draw(1, s + gap, 0.0);
    draw(2, 0.0, s + gap);
    draw(3, s + gap, s + gap);
}

pub fn draw_icon(cr: &cairo::Context, name: &str, x: f64, y: f64, size: f64, color: Rgb, alpha: f64) {
    cr.new_path();
    let lw = (size * 0.11).max(1.3);
    cr.save().ok();
    cr.set_line_width(lw);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    set_rgb(cr, color, alpha);
    let (cx, cy) = (x + size * 0.5, y + size * 0.5);
    let r = size * 0.36;
    match name {
        "x" => {
            cr.move_to(x + size * 0.2, y + size * 0.2);
            cr.line_to(x + size * 0.8, y + size * 0.8);
            cr.move_to(x + size * 0.8, y + size * 0.2);
            cr.line_to(x + size * 0.2, y + size * 0.8);
            let _ = cr.stroke(); cr.new_path();
        }
        "plus" => {
            cr.move_to(cx, y + size * 0.2); cr.line_to(cx, y + size * 0.8);
            cr.move_to(x + size * 0.2, cy); cr.line_to(x + size * 0.8, cy);
            let _ = cr.stroke(); cr.new_path();
        }
        "minus" => {
            cr.move_to(x + size * 0.2, cy); cr.line_to(x + size * 0.8, cy);
            let _ = cr.stroke(); cr.new_path();
        }
        "more-horizontal" | "more" => {
            for dx in [-0.28, 0.0, 0.28] {
                cr.arc(cx + dx * size, cy, size * 0.075, 0.0, std::f64::consts::TAU);
                let _ = cr.fill(); cr.new_path();
            }
        }
        "columns-2" => {
            let w = size * 0.28; let h = size * 0.64;
            rounded_rect_path(cr, x + size * 0.14, cy - h * 0.5, w, h, size * 0.06); let _ = cr.stroke(); cr.new_path();
            rounded_rect_path(cr, x + size * 0.58, cy - h * 0.5, w, h, size * 0.06); let _ = cr.stroke(); cr.new_path();
        }
        "refresh-cw" => {
            cr.arc(cx, cy, r, -std::f64::consts::FRAC_PI_2 - 0.2, std::f64::consts::PI * 1.15);
            let _ = cr.stroke(); cr.new_path();
            let ax = cx + r * (std::f64::consts::PI * 1.15).cos();
            let ay = cy + r * (std::f64::consts::PI * 1.15).sin();
            cr.move_to(ax - size * 0.16, ay - size * 0.04);
            cr.line_to(ax, ay);
            cr.line_to(ax + size * 0.03, ay - size * 0.16);
            let _ = cr.stroke(); cr.new_path();
        }
        "maximize-2" => {
            cr.move_to(x + size * 0.22, y + size * 0.42); cr.line_to(x + size * 0.22, y + size * 0.22);
            cr.line_to(x + size * 0.42, y + size * 0.22);
            cr.move_to(x + size * 0.78, y + size * 0.58); cr.line_to(x + size * 0.78, y + size * 0.78);
            cr.line_to(x + size * 0.58, y + size * 0.78);
            cr.move_to(x + size * 0.22, y + size * 0.22); cr.line_to(x + size * 0.46, y + size * 0.46);
            cr.move_to(x + size * 0.78, y + size * 0.78); cr.line_to(x + size * 0.54, y + size * 0.54);
            let _ = cr.stroke(); cr.new_path();
        }
        "search" => {
            cr.arc(cx - size * 0.08, cy - size * 0.08, size * 0.25, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke(); cr.new_path();
            cr.move_to(cx + size * 0.1, cy + size * 0.1);
            cr.line_to(x + size * 0.8, y + size * 0.8);
            let _ = cr.stroke(); cr.new_path();
        }
        "chevron-down" => {
            cr.move_to(x + size * 0.25, y + size * 0.38);
            cr.line_to(cx, y + size * 0.63);
            cr.line_to(x + size * 0.75, y + size * 0.38);
            let _ = cr.stroke(); cr.new_path();
        }
        "chevron-up" => {
            cr.move_to(x + size * 0.25, y + size * 0.62);
            cr.line_to(cx, y + size * 0.37);
            cr.line_to(x + size * 0.75, y + size * 0.62);
            let _ = cr.stroke(); cr.new_path();
        }
        "check" => {
            cr.move_to(x + size * 0.2, cy);
            cr.line_to(x + size * 0.42, y + size * 0.72);
            cr.line_to(x + size * 0.8, y + size * 0.28);
            let _ = cr.stroke(); cr.new_path();
        }
        "arrow-right" => {
            cr.move_to(x + size * 0.2, cy); cr.line_to(x + size * 0.8, cy);
            cr.move_to(x + size * 0.58, y + size * 0.28); cr.line_to(x + size * 0.8, cy);
            cr.line_to(x + size * 0.58, y + size * 0.72);
            let _ = cr.stroke(); cr.new_path();
        }
        "info" => {
            cr.arc(cx, cy, size * 0.38, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path();
            cr.move_to(cx, cy - size * 0.02); cr.line_to(cx, cy + size * 0.24); let _ = cr.stroke(); cr.new_path();
            cr.arc(cx, cy - size * 0.2, size * 0.04, 0.0, std::f64::consts::TAU); let _ = cr.fill(); cr.new_path();
        }
        "triangle-alert" => {
            cr.move_to(cx, y + size * 0.16);
            cr.line_to(x + size * 0.86, y + size * 0.82);
            cr.line_to(x + size * 0.14, y + size * 0.82);
            cr.close_path(); let _ = cr.stroke(); cr.new_path();
            cr.move_to(cx, y + size * 0.4); cr.line_to(cx, y + size * 0.6); let _ = cr.stroke(); cr.new_path();
            cr.arc(cx, y + size * 0.72, size * 0.035, 0.0, std::f64::consts::TAU); let _ = cr.fill(); cr.new_path();
        }
        "key-round" => {
            cr.arc(x + size * 0.32, cy, size * 0.16, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.45, cy); cr.line_to(x + size * 0.82, cy); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.7, cy); cr.line_to(x + size * 0.7, cy + size * 0.16); let _ = cr.stroke(); cr.new_path();
        }
        "palette" => {
            // painter's palette: open ring with thumb notch and paint dots
            cr.arc(cx, cy, size * 0.34, 0.35, 5.72);
            let _ = cr.stroke(); cr.new_path();
            cr.move_to(cx + size * 0.16, cy + size * 0.29);
            cr.curve_to(cx + size * 0.05, cy + size * 0.21, cx + size * 0.08, cy + size * 0.09, cx + size * 0.20, cy + size * 0.13);
            let _ = cr.stroke(); cr.new_path();
            for (dx, dy) in [(-0.16, -0.12), (0.02, -0.19), (0.17, -0.03), (-0.14, 0.12)] {
                cr.arc(cx + size * dx, cy + size * dy, size * 0.052, 0.0, std::f64::consts::TAU);
                let _ = cr.fill(); cr.new_path();
            }
        }
        "trash" => {
            cr.move_to(x + size * 0.22, y + size * 0.28); cr.line_to(x + size * 0.78, y + size * 0.28); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.4, y + size * 0.2); cr.line_to(x + size * 0.6, y + size * 0.2); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.28, y + size * 0.28); cr.line_to(x + size * 0.32, y + size * 0.8); cr.line_to(x + size * 0.68, y + size * 0.8); cr.line_to(x + size * 0.72, y + size * 0.28); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.42, y + size * 0.42); cr.line_to(x + size * 0.44, y + size * 0.68); cr.move_to(x + size * 0.58, y + size * 0.42); cr.line_to(x + size * 0.56, y + size * 0.68); let _ = cr.stroke(); cr.new_path();
        }
        "panel-left" => {
            rounded_rect_path(cr, x + size * 0.16, y + size * 0.18, size * 0.68, size * 0.64, size * 0.08); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.4, y + size * 0.2); cr.line_to(x + size * 0.4, y + size * 0.8); let _ = cr.stroke(); cr.new_path();
        }
        "activity" => {
            cr.move_to(x + size * 0.12, cy);
            cr.line_to(x + size * 0.32, cy);
            cr.line_to(x + size * 0.42, y + size * 0.24);
            cr.line_to(x + size * 0.56, y + size * 0.76);
            cr.line_to(x + size * 0.66, cy);
            cr.line_to(x + size * 0.88, cy);
            let _ = cr.stroke(); cr.new_path();
        }
        "monitor" => {
            rounded_rect_path(cr, x + size * 0.14, y + size * 0.16, size * 0.72, size * 0.48, size * 0.07); let _ = cr.stroke(); cr.new_path();
            cr.move_to(cx, y + size * 0.66); cr.line_to(cx, y + size * 0.8);
            cr.move_to(x + size * 0.34, y + size * 0.82); cr.line_to(x + size * 0.66, y + size * 0.82);
            let _ = cr.stroke(); cr.new_path();
        }
        "sliders-horizontal" | "settings" => {
            for (i, dy) in [0.28, 0.5, 0.72].iter().enumerate() {
                let yy = y + size * dy;
                cr.move_to(x + size * 0.16, yy); cr.line_to(x + size * 0.84, yy); let _ = cr.stroke(); cr.new_path();
                let kx = if i == 1 { x + size * 0.36 } else if i == 0 { x + size * 0.62 } else { x + size * 0.7 };
                cr.arc(kx, yy, size * 0.065, 0.0, std::f64::consts::TAU); let _ = cr.fill(); cr.new_path();
            }
        }
        "file-text" => {
            rounded_rect_path(cr, x + size * 0.22, y + size * 0.14, size * 0.56, size * 0.72, size * 0.06); let _ = cr.stroke(); cr.new_path();
            for dy in [0.38, 0.52, 0.66] {
                cr.move_to(x + size * 0.34, y + size * dy); cr.line_to(x + size * 0.66, y + size * dy); let _ = cr.stroke(); cr.new_path();
            }
        }
        "copy" => {
            rounded_rect_path(cr, x + size * 0.3, y + size * 0.28, size * 0.46, size * 0.52, size * 0.05); let _ = cr.stroke(); cr.new_path();
            rounded_rect_path(cr, x + size * 0.18, y + size * 0.16, size * 0.46, size * 0.52, size * 0.05); let _ = cr.stroke(); cr.new_path();
        }
        "folder" => {
            cr.move_to(x + size * 0.14, y + size * 0.3);
            cr.line_to(x + size * 0.42, y + size * 0.3);
            cr.line_to(x + size * 0.5, y + size * 0.4);
            cr.line_to(x + size * 0.86, y + size * 0.4);
            cr.line_to(x + size * 0.86, y + size * 0.78);
            cr.line_to(x + size * 0.14, y + size * 0.78);
            cr.close_path(); let _ = cr.stroke(); cr.new_path();
        }
        "eye" => {
            cr.move_to(x + size * 0.12, cy);
            cr.curve_to(x + size * 0.32, y + size * 0.26, x + size * 0.68, y + size * 0.26, x + size * 0.88, cy);
            cr.curve_to(x + size * 0.68, y + size * 0.74, x + size * 0.32, y + size * 0.74, x + size * 0.12, cy);
            let _ = cr.stroke(); cr.new_path();
            cr.arc(cx, cy, size * 0.14, 0.0, std::f64::consts::TAU); let _ = cr.fill(); cr.new_path();
        }
        "terminal" => {
            rounded_rect_path(cr, x + size * 0.14, y + size * 0.18, size * 0.72, size * 0.64, size * 0.1); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.32, y + size * 0.38); cr.line_to(x + size * 0.46, y + size * 0.5); cr.line_to(x + size * 0.32, y + size * 0.62); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.54, y + size * 0.64); cr.line_to(x + size * 0.7, y + size * 0.64); let _ = cr.stroke(); cr.new_path();
        }
        "code" => {
            cr.move_to(x + size * 0.38, y + size * 0.28); cr.line_to(x + size * 0.16, cy); cr.line_to(x + size * 0.38, y + size * 0.72); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.62, y + size * 0.28); cr.line_to(x + size * 0.84, cy); cr.line_to(x + size * 0.62, y + size * 0.72); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.56, y + size * 0.14); cr.line_to(x + size * 0.44, y + size * 0.86); let _ = cr.stroke(); cr.new_path();
        }
        "rocket" => {
            cr.move_to(cx, y + size * 0.1);
            cr.curve_to(x + size * 0.74, y + size * 0.3, x + size * 0.74, y + size * 0.56, x + size * 0.6, y + size * 0.72);
            cr.line_to(x + size * 0.4, y + size * 0.72);
            cr.curve_to(x + size * 0.26, y + size * 0.56, x + size * 0.26, y + size * 0.3, cx, y + size * 0.1);
            let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.4, y + size * 0.72); cr.line_to(x + size * 0.3, y + size * 0.86); cr.line_to(x + size * 0.42, y + size * 0.82); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.6, y + size * 0.72); cr.line_to(x + size * 0.7, y + size * 0.86); cr.line_to(x + size * 0.58, y + size * 0.82); let _ = cr.stroke(); cr.new_path();
            cr.arc(cx, y + size * 0.42, size * 0.075, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path();
            cr.move_to(cx, y + size * 0.82); cr.line_to(cx, y + size * 0.95); let _ = cr.stroke(); cr.new_path();
        }
        "server" => {
            rounded_rect_path(cr, x + size * 0.16, y + size * 0.16, size * 0.68, size * 0.28, size * 0.06); let _ = cr.stroke(); cr.new_path();
            rounded_rect_path(cr, x + size * 0.16, y + size * 0.56, size * 0.68, size * 0.28, size * 0.06); let _ = cr.stroke(); cr.new_path();
            cr.arc(x + size * 0.28, y + size * 0.3, size * 0.03, 0.0, std::f64::consts::TAU); let _ = cr.fill(); cr.new_path();
            cr.arc(x + size * 0.28, y + size * 0.7, size * 0.03, 0.0, std::f64::consts::TAU); let _ = cr.fill(); cr.new_path();
            cr.move_to(x + size * 0.46, y + size * 0.3); cr.line_to(x + size * 0.72, y + size * 0.3); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.46, y + size * 0.7); cr.line_to(x + size * 0.72, y + size * 0.7); let _ = cr.stroke(); cr.new_path();
        }
        "database" => {
            cr.save().ok();
            cr.translate(cx, y + size * 0.28);
            cr.scale(1.0, 0.38);
            cr.arc(0.0, 0.0, size * 0.32, 0.0, std::f64::consts::TAU);
            cr.restore().ok();
            let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.18, y + size * 0.28); cr.line_to(x + size * 0.18, y + size * 0.72); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.82, y + size * 0.28); cr.line_to(x + size * 0.82, y + size * 0.72); let _ = cr.stroke(); cr.new_path();
            cr.save().ok(); cr.translate(cx, y + size * 0.5); cr.scale(1.0, 0.38); cr.arc(0.0, 0.0, size * 0.32, 0.0, std::f64::consts::PI); cr.restore().ok(); let _ = cr.stroke(); cr.new_path();
            cr.save().ok(); cr.translate(cx, y + size * 0.74); cr.scale(1.0, 0.38); cr.arc(0.0, 0.0, size * 0.32, 0.0, std::f64::consts::PI); cr.restore().ok(); let _ = cr.stroke(); cr.new_path();
        }
        "globe" => {
            cr.arc(cx, cy, size * 0.36, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path();
            cr.save().ok(); cr.translate(cx, cy); cr.scale(0.45, 1.0); cr.arc(0.0, 0.0, size * 0.36, 0.0, std::f64::consts::TAU); cr.restore().ok(); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.16, cy); cr.line_to(x + size * 0.84, cy); let _ = cr.stroke(); cr.new_path();
        }
        "git-branch" => {
            cr.arc(x + size * 0.28, y + size * 0.24, size * 0.09, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path();
            cr.arc(x + size * 0.28, y + size * 0.76, size * 0.09, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path();
            cr.arc(x + size * 0.72, y + size * 0.42, size * 0.09, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.28, y + size * 0.33); cr.line_to(x + size * 0.28, y + size * 0.67); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.28, y + size * 0.5); cr.curve_to(x + size * 0.28, y + size * 0.38, x + size * 0.72, y + size * 0.58, x + size * 0.72, y + size * 0.42); let _ = cr.stroke(); cr.new_path();
        }
        "package" => {
            cr.move_to(x + size * 0.18, y + size * 0.3); cr.line_to(cx, y + size * 0.16); cr.line_to(x + size * 0.82, y + size * 0.3); cr.line_to(x + size * 0.82, y + size * 0.7); cr.line_to(cx, y + size * 0.84); cr.line_to(x + size * 0.18, y + size * 0.7); cr.close_path(); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.18, y + size * 0.3); cr.line_to(cx, y + size * 0.46); cr.line_to(x + size * 0.82, y + size * 0.3); let _ = cr.stroke(); cr.new_path();
            cr.move_to(cx, y + size * 0.46); cr.line_to(cx, y + size * 0.84); let _ = cr.stroke(); cr.new_path();
        }
        "shield" => {
            cr.move_to(cx, y + size * 0.12); cr.line_to(x + size * 0.8, y + size * 0.26); cr.line_to(x + size * 0.76, y + size * 0.58); cr.curve_to(x + size * 0.72, y + size * 0.76, x + size * 0.58, y + size * 0.86, cx, y + size * 0.9); cr.curve_to(x + size * 0.42, y + size * 0.86, x + size * 0.28, y + size * 0.76, x + size * 0.24, y + size * 0.58); cr.line_to(x + size * 0.2, y + size * 0.26); cr.close_path(); let _ = cr.stroke(); cr.new_path();
        }
        "cloud" => {
            cr.arc(x + size * 0.34, y + size * 0.56, size * 0.18, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path();
            cr.arc(x + size * 0.54, y + size * 0.44, size * 0.22, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path();
            cr.arc(x + size * 0.72, y + size * 0.6, size * 0.14, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.24, y + size * 0.72); cr.line_to(x + size * 0.76, y + size * 0.72); let _ = cr.stroke(); cr.new_path();
        }
        "cpu" => {
            rounded_rect_path(cr, x + size * 0.28, y + size * 0.28, size * 0.44, size * 0.44, size * 0.06); let _ = cr.stroke(); cr.new_path();
            rounded_rect_path(cr, x + size * 0.4, y + size * 0.4, size * 0.2, size * 0.2, size * 0.03); let _ = cr.stroke(); cr.new_path();
            for d in [0.3, 0.5, 0.7] {
                cr.move_to(x + size * d, y + size * 0.16); cr.line_to(x + size * d, y + size * 0.28);
                cr.move_to(x + size * d, y + size * 0.72); cr.line_to(x + size * d, y + size * 0.84);
                cr.move_to(x + size * 0.16, y + size * d); cr.line_to(x + size * 0.28, y + size * d);
                cr.move_to(x + size * 0.72, y + size * d); cr.line_to(x + size * 0.84, y + size * d);
            }
            let _ = cr.stroke(); cr.new_path();
        }
        "star" => {
            for i in 0..10 {
                let ang = -std::f64::consts::FRAC_PI_2 + i as f64 * std::f64::consts::PI / 5.0;
                let rad = if i % 2 == 0 { size * 0.38 } else { size * 0.16 };
                let px = cx + rad * ang.cos(); let py = cy + rad * ang.sin();
                if i == 0 { cr.move_to(px, py); } else { cr.line_to(px, py); }
            }
            cr.close_path(); let _ = cr.stroke(); cr.new_path();
        }
        "sparkles" => {
            let diamond = |ox: f64, oy: f64, sz: f64| {
                cr.move_to(ox, oy - sz); cr.curve_to(ox + sz * 0.18, oy - sz * 0.18, ox + sz * 0.18, oy - sz * 0.18, ox + sz, oy);
                cr.curve_to(ox + sz * 0.18, oy + sz * 0.18, ox + sz * 0.18, oy + sz * 0.18, ox, oy + sz);
                cr.curve_to(ox - sz * 0.18, oy + sz * 0.18, ox - sz * 0.18, oy + sz * 0.18, ox - sz, oy);
                cr.curve_to(ox - sz * 0.18, oy - sz * 0.18, ox - sz * 0.18, oy - sz * 0.18, ox, oy - sz);
                let _ = cr.fill(); cr.new_path();
            };
            diamond(x + size * 0.44, y + size * 0.52, size * 0.26);
            diamond(x + size * 0.76, y + size * 0.26, size * 0.12);
            diamond(x + size * 0.78, y + size * 0.74, size * 0.09);
        }
        "wrench" => {
            cr.move_to(x + size * 0.26, y + size * 0.74); cr.line_to(x + size * 0.62, y + size * 0.38); let _ = cr.stroke(); cr.new_path();
            cr.arc(x + size * 0.7, y + size * 0.3, size * 0.14, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.78, y + size * 0.38); cr.line_to(x + size * 0.62, y + size * 0.22); let _ = cr.stroke(); cr.new_path();
        }
        "play" => {
            cr.move_to(x + size * 0.3, y + size * 0.2); cr.line_to(x + size * 0.82, cy); cr.line_to(x + size * 0.3, y + size * 0.8); cr.close_path(); let _ = cr.stroke(); cr.new_path();
        }
        "layers" => {
            cr.move_to(cx, y + size * 0.18); cr.line_to(x + size * 0.84, y + size * 0.44); cr.line_to(cx, y + size * 0.7); cr.line_to(x + size * 0.16, y + size * 0.44); cr.close_path(); let _ = cr.stroke(); cr.new_path();
            cr.move_to(x + size * 0.18, y + size * 0.62); cr.line_to(cx, y + size * 0.84); cr.line_to(x + size * 0.82, y + size * 0.62); let _ = cr.stroke(); cr.new_path();
        }
        "zap" => {
            cr.move_to(x + size * 0.54, y + size * 0.12); cr.line_to(x + size * 0.22, y + size * 0.56); cr.line_to(x + size * 0.48, y + size * 0.56); cr.line_to(x + size * 0.44, y + size * 0.88); cr.line_to(x + size * 0.78, y + size * 0.42); cr.line_to(x + size * 0.52, y + size * 0.42); cr.close_path(); let _ = cr.stroke(); cr.new_path();
        }
        "bookmark" => {
            cr.move_to(x + size * 0.3, y + size * 0.16); cr.line_to(x + size * 0.7, y + size * 0.16); cr.line_to(x + size * 0.7, y + size * 0.84); cr.line_to(cx, y + size * 0.68); cr.line_to(x + size * 0.3, y + size * 0.84); cr.close_path(); let _ = cr.stroke(); cr.new_path();
        }
        _ => { cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU); let _ = cr.stroke(); cr.new_path(); }
    }
    cr.restore().ok();
}

pub struct RenderState<'a> {
    pub grid: &'a TerminalGrid,
    pub scheme: &'a Scheme,
    pub config: &'a Config,
    pub font_family: &'a str,
    pub font_px: f64,
    pub metrics: Metrics,
    pub focused: bool,
    pub cursor_on: bool,
    pub selection: Option<(usize, usize, usize, usize)>,
    pub matches: &'a [SearchMatch],
    pub current_match: Option<usize>,
    pub rain_tick: u64,
    pub banner: Option<&'a FetchInfo>,
    pub show_banner: bool,
    pub split: bool,
    pub active_pane: bool,
    pub suggestions: &'a [String],
    pub suggestion_sel: usize,
    pub suggestion_active: bool,
    pub round_top_right: bool,
}

pub fn draw(cr: &cairo::Context, width: f64, height: f64, st: &RenderState) {
    let scheme = st.scheme;
    let chrome = &scheme.chrome;
    let grid = st.grid;
    let m = st.metrics;

    if st.round_top_right {
        cr.save().ok();
        let r = 18.0_f64.min(width * 0.5).min(height * 0.5);
        cr.move_to(0.0, 0.0);
        cr.line_to(width - r, 0.0);
        cr.arc(width - r, r, r, -std::f64::consts::FRAC_PI_2, 0.0);
        cr.line_to(width, height);
        cr.line_to(0.0, height);
        cr.close_path();
        cr.clip();
    }
    let blurred = st.config.background == "blurred" && st.config.blur_background;
    let alpha = if blurred {
        (1.0 - st.config.transparency / 100.0).clamp(0.0, 1.0)
    } else { 1.0 };
    cr.save().ok();
    cr.set_operator(cairo::Operator::Source);
    set_rgb(cr, scheme.bg, alpha);
    cr.rectangle(0.0, 0.0, width, height);
    let _ = cr.fill();
    cr.restore().ok();
    cr.new_path();

    if st.split && st.active_pane {
        set_rgb(cr, scheme.accent, 0.90);
        cr.rectangle(0.0, 0.0, width, 2.0);
        let _ = cr.fill(); cr.new_path();
    }

    let hacker = scheme.is_hacker();
    let effects = hacker || st.config.effects_all_themes;
    if effects {
        if st.config.hacker_scanlines {
            set_rgb(cr, scheme.accent, st.config.scanline_opacity.clamp(0.0, 0.4));
            let spacing = st.config.scanline_spacing.clamp(2.0, 24.0).max(2.0);
            let mut y = 1.0;
            while y < height { cr.rectangle(0.0, y, width, 1.0); y += spacing; }
            let _ = cr.fill(); cr.new_path();
        }
        if st.config.hacker_wanderband {
            let band_h = 80.0;
            let speed = st.config.wanderband_speed.clamp(0.1, 4.0);
            let y = ((st.rain_tick as f64 * speed * 1.8) % (height + band_h * 2.0)) - band_h;
            let grad = cairo::LinearGradient::new(0.0, y, 0.0, y + band_h);
            let (r, g, b) = scheme.accent.f();
            let wa = st.config.wanderband_opacity.clamp(0.0, 0.35);
            grad.add_color_stop_rgba(0.0, r, g, b, 0.0);
            grad.add_color_stop_rgba(0.5, r, g, b, wa);
            grad.add_color_stop_rgba(1.0, r, g, b, 0.0);
            let _ = cr.set_source(&grad);
            cr.rectangle(0.0, y, width, band_h);
            let _ = cr.fill(); cr.new_path();
        }
        if st.config.hacker_glitch {
            let interval = st.config.glitch_interval.clamp(5, 200) as u64;
            if st.rain_tick % interval < 2 {
                for i in 0..4 {
                    let gy = 60.0 + ((hash3(i, st.rain_tick as i64 / interval as i64, 7) % (height as i64 - 80)).max(0)) as f64;
                    let gh = 2.0 + (hash3(i, 2, 0) % 5) as f64;
                    let c = if i % 2 == 0 { scheme.accent } else { scheme.normal[1] };
                    set_rgb(cr, c, st.config.scanline_opacity.clamp(0.0, 0.4).max(0.04));
                    cr.rectangle(0.0, gy, width, gh);
                    let _ = cr.fill(); cr.new_path();
                }
            }
        }
    }
    let rain_enabled = (hacker && st.config.hacker_rain) || st.config.rain_all_themes;
    if rain_enabled {
        draw_side_rain(cr, width, height, st);
    }

    let alt = grid.alt_screen_active();
    let px = pad_x(st.split, st.config.padding_x);
    let compact_banner = st.split || width < 760.0;
    let fscale = fetch_scale(st.font_px);
    let show_sysinfo = !st.config.show_status_bar || st.config.fetch_sysinfo_always;
    let py = pad_y(st.show_banner && !alt, st.split, alt, st.config.tab_position == "vertical", compact_banner, fscale, show_sysinfo);

    if st.show_banner && !alt {
        if let Some(info) = st.banner {
            let rain_level = if hacker || st.config.rain_all_themes { st.config.fetch_rain } else { 0 };
            draw_fetch_banner(cr, px, if compact_banner { 14.0 } else { 18.0 }, width - 2.0 * px, scheme, info, st.font_family, compact_banner, fscale, rain_level, st.rain_tick, show_sysinfo, st.config);
        }
    }

    draw_inline_images(cr, st, px, py, |layer| layer < 2);
    let sb_len = grid.scrollback_len();
    for vy in 0..grid.rows {
        let abs = sb_len.saturating_sub(grid.scroll_offset) + vy;
        let row = grid.visible_row(vy);
        if row.is_empty() { continue; }
        let row_top = py + vy as f64 * m.ch;

        if let Some((r0, c0, r1, c1)) = st.selection {
            if abs >= r0 && abs <= r1 {
                let w = row.len();
                let sc0 = if abs == r0 { c0.min(w.saturating_sub(1)) } else { 0 };
                let sc1 = if abs == r1 { c1.min(w.saturating_sub(1)) } else { w.saturating_sub(1) };
                if sc1 >= sc0 {
                    let sel_col = Rgb::from_str(&st.config.selection_color).unwrap_or(scheme.accent);
                    fill_round(cr, px + sc0 as f64 * m.cw, row_top, (sc1 - sc0 + 1) as f64 * m.cw, m.ch, 3.0, sel_col, st.config.selection_opacity.clamp(0.05, 1.0));
                }
            }
        }
        if !st.matches.is_empty() {
            for (idx, mt) in st.matches.iter().enumerate() {
                if mt.vrow != abs { continue; }
                let is_cur = st.current_match == Some(idx);
                let (color, a) = if is_cur {
                    if hacker { (scheme.accent, 0.42) } else { (Rgb::hex(0xD6B274), 0.72) }
                } else if hacker {
                    (scheme.accent, 0.20)
                } else {
                    (Rgb::hex(0xFBBF24), 0.30)
                };
                fill_round(cr, px + mt.col as f64 * m.cw, row_top, mt.len.max(1) as f64 * m.cw, m.ch - 1.0, 4.0, color, a);
            }
        }

        let cols = grid.cols.min(row.len());
        let mut c = 0usize;
        while c < cols {
            if row[c].wide { c += 1; continue; }
            let cell = &row[c];
            let mut end = c + 1;
            while end < cols {
                let n = &row[end];
                if n.wide
                    || n.style.fg != cell.style.fg || n.style.bg != cell.style.bg
                    || n.style.bold != cell.style.bold || n.style.dim != cell.style.dim
                    || n.style.italic != cell.style.italic || n.style.underline != cell.style.underline
                    || n.style.inverse != cell.style.inverse || n.style.strike != cell.style.strike
                    || n.hyperlink != cell.hyperlink
                { break; }
                end += 1;
            }
            let mut fg = scheme.resolve(cell.style.fg, true);
            let mut bg = scheme.resolve(cell.style.bg, false);
            if cell.style.inverse { std::mem::swap(&mut fg, &mut bg); }
            let fg_alpha = if cell.style.dim { st.config.dim_opacity.clamp(0.2, 1.0) } else { 1.0 };
            if cell.style.bg != Color::DefaultBg || cell.style.inverse {
                set_rgb(cr, bg, 0.94);
                cr.rectangle(px + c as f64 * m.cw, row_top, (end - c) as f64 * m.cw + 0.4, m.ch + 0.4);
                let _ = cr.fill(); cr.new_path();
            }
            let mut seg_start = c;
            for i in c..=end {
                let custom = i < end && is_custom_cell(row[i].ch);
                if custom || i == end {
                    if i > seg_start {
                        draw_text_span(cr, st, row, seg_start, i, row_top, px, py, fg, fg_alpha, cell);
                    }
                    if custom {
                        draw_custom_cell(cr, st, row[i].ch, i, row_top, px, py, fg, fg_alpha);
                    }
                    seg_start = i + 1;
                }
            }
            c = end;
        }
    }

    draw_inline_images(cr, st, px, py, |layer| layer >= 2);
    if grid.scroll_offset == 0 && grid.cursor_visible {
        let cx = px + grid.cursor_x as f64 * m.cw;
        let cy = py + grid.cursor_y as f64 * m.ch + 2.0;
        let radius = st.config.cursor_glow_radius.clamp(4.0, 60.0);
        let glow_a = st.config.cursor_glow_opacity.clamp(0.0, 1.0);
        if effects && st.config.hacker_cursor_glow && glow_a > 0.001 {
            let glow = cairo::RadialGradient::new(cx + m.cw * 0.5, cy + 8.0, 2.0, cx + m.cw * 0.5, cy + 8.0, radius);
            let (r, g, b) = scheme.accent.f();
            glow.add_color_stop_rgba(0.0, r, g, b, glow_a);
            glow.add_color_stop_rgba(1.0, r, g, b, 0.0);
            let _ = cr.set_source(&glow);
            cr.rectangle(cx - radius, cy + 8.0 - radius, radius * 2.0 + m.cw, radius * 2.0);
            let _ = cr.fill(); cr.new_path();
        }
        let cursor_color = Rgb::from_str(&st.config.cursor_color).unwrap_or(if hacker { scheme.bright[2] } else { scheme.accent });
        let cop = st.config.cursor_opacity.clamp(0.1, 1.0);
        let a = if st.focused {
            if st.cursor_on || !st.config.cursor_blink { cop } else { cop * 0.30 }
        } else { cop * 0.68 };
        match st.config.cursor_style.as_str() {
            "underline" => {
                if st.focused {
                    fill_round(cr, cx, cy + 13.5, m.cw.max(7.0), 2.6, 1.3, cursor_color, a);
                } else {
                    stroke_round(cr, cx + 0.5, cy + 13.5, (m.cw - 1.0).max(6.0), 2.0, 1.0, cursor_color, a, 1.0);
                }
            }
            "bar" => {
                fill_round(cr, cx, cy, 2.8, 16.0, 1.4, cursor_color, a);
            }
            _ => {
                if st.focused {
                    fill_round(cr, cx, cy, m.cw.max(7.0), 16.0, 1.5, cursor_color, a);
                } else {
                    stroke_round(cr, cx + 0.5, cy + 0.5, (m.cw - 1.0).max(6.0), 15.0, 1.5, cursor_color, a, 1.0);
                }
            }
        }
    }

    if st.config.show_scrollbar && sb_len > 0 && !alt {
        let track_h = height - 2.0 * py;
        let total = (sb_len + grid.rows) as f64;
        let thumb_h = (track_h * grid.rows as f64 / total).max(24.0);
        let max_scroll = sb_len as f64;
        let frac = if max_scroll > 0.0 { (max_scroll - grid.scroll_offset as f64) / max_scroll } else { 1.0 };
        let y = py + frac * (track_h - thumb_h).max(0.0);
        fill_round(cr, width - 6.0, y, 3.0, thumb_h, 1.5, scheme.ink, if grid.scroll_offset > 0 { 0.38 } else { 0.14 });
    }

    if effects && st.config.hacker_vignette {
        let strength = st.config.vignette_strength.clamp(0.0, 1.0);
        let grad = cairo::RadialGradient::new(width * 0.5, height * 0.52, height * 0.22, width * 0.5, height * 0.52, width * 0.68);
        grad.add_color_stop_rgba(0.0, 0.0, 0.0, 0.0, 0.0);
        grad.add_color_stop_rgba(0.58, 0.0, 0.0, 0.0, 0.0);
        grad.add_color_stop_rgba(1.0, 0.0, 0.0, 0.0, strength);
        let _ = cr.set_source(&grad);
        cr.rectangle(0.0, 0.0, width, height);
        let _ = cr.fill(); cr.new_path();
    }
    if st.suggestion_active && !st.suggestions.is_empty() {
        draw_suggestions(cr, st, width, height, px);
    }
    if st.round_top_right { cr.restore().ok(); }
}

fn draw_inline_images(cr: &cairo::Context, st: &RenderState, px: f64, py: f64, want: impl Fn(u8) -> bool) {
    let m = st.metrics;
    let grid = st.grid;
    for img in grid.images().iter().chain(grid.sixel_images().iter()) {
        if !want(img.layer) { continue; }
        if img.width == 0 || img.height == 0 || img.rgba.is_empty() { continue; }
        // Convert RGBA to premultiplied BGRA for cairo's ARGB32 surfaces.
        let mut bgra = Vec::with_capacity(img.rgba.len());
        for px4 in img.rgba.chunks_exact(4) {
            let a = px4[3] as u32;
            let r = (px4[0] as u32 * a / 255) as u8;
            let g = (px4[1] as u32 * a / 255) as u8;
            let b = (px4[2] as u32 * a / 255) as u8;
            bgra.extend_from_slice(&[b, g, r, px4[3]]);
        }
        let stride = (img.width * 4) as i32;
        let Ok(surface) = cairo::ImageSurface::create_for_data(bgra, cairo::Format::ARgb32, img.width as i32, img.height as i32, stride) else { continue };
        let dx = px + img.viewport_col as f64 * m.cw + img.offset_x as f64;
        let dy = py + img.viewport_row as f64 * m.ch + img.offset_y as f64;
        let dw = if img.pixel_width > 0 { img.pixel_width as f64 } else { img.width as f64 };
        let dh = if img.pixel_height > 0 { img.pixel_height as f64 } else { img.height as f64 };
        let sx = img.source_x.min(img.width.saturating_sub(1)) as f64;
        let sy = img.source_y.min(img.height.saturating_sub(1)) as f64;
        let sw = if img.source_width > 0 { img.source_width as f64 } else { img.width as f64 - sx };
        let sh = if img.source_height > 0 { img.source_height as f64 } else { img.height as f64 - sy };
        if sw <= 0.0 || sh <= 0.0 { continue; }
        cr.save().ok();
        cr.rectangle(dx, dy, dw, dh);
        cr.clip();
        cr.translate(dx, dy);
        cr.scale(dw / sw, dh / sh);
        cr.set_source_surface(&surface, -sx, -sy).ok();
        let _ = cr.paint();
        cr.restore().ok();
        cr.new_path();
    }
}

fn draw_suggestions(cr: &cairo::Context, st: &RenderState, width: f64, height: f64, px: f64) {
    let scheme = st.scheme;
    let chrome = &scheme.chrome;
    let total = st.suggestions.len();
    let visible = total.min(5);
    let sel = st.suggestion_sel.min(total - 1);
    let start = if sel < visible { 0 } else { (sel + 1 - visible).min(total - visible) };
    let row_h = 25.0;
    let header_h = 30.0;
    let footer_h = 22.0;
    let w = (width - 2.0 * px).min(440.0).max(240.0);
    let h = header_h + visible as f64 * row_h + footer_h;
    let x = px;
    let y = (height - 14.0 - h).max(10.0);
    for i in 0..4 {
        let spread = 2.0 + i as f64 * 2.0;
        fill_round(cr, x - spread, y - spread * 0.3 + 3.0, w + spread * 2.0, h + spread, 15.0, Rgb::new(0, 0, 0), 0.028 - i as f64 * 0.004);
    }
    fill_round(cr, x, y, w, h, 13.0, scheme.panel.mix(scheme.bg, 0.15), 0.975);
    stroke_round(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, 13.0, scheme.accent, 0.34, 1.0);
    // header
    draw_icon(cr, "zap", x + 12.0, y + 8.0, 14.0, scheme.accent, 0.95);
    text_ui_vcenter(cr, x + 31.0, y + 15.0, "Completions", 11.5, 600, chrome.ink, 1.0, "left");
    text_mono_vcenter(cr, st.font_family, x + w - 12.0, y + 15.0, &format!("{} / {}", sel + 1, total), 10.0, 500, chrome.fetch_scheme, 0.95, "right");
    // rows
    for (vi, idx) in (start..start + visible).enumerate() {
        let item = &st.suggestions[idx];
        let ry = y + header_h + vi as f64 * row_h;
        if idx == sel {
            fill_round(cr, x + 6.0, ry, w - 12.0, row_h - 2.0, 7.0, scheme.accent, 0.16);
            fill_round(cr, x + 6.0, ry + 3.0, 2.5, row_h - 8.0, 1.2, scheme.accent, 0.95);
        }
        let is_dir = item.ends_with('/');
        let icon = if is_dir { "folder" } else { "terminal" };
        draw_icon(cr, icon, x + 16.0, ry + 5.5, 13.0, if idx == sel { scheme.accent } else { chrome.dim }, if idx == sel { 1.0 } else { 0.85 });
        let shown = truncate_mono(cr, st.font_family, item.trim_end(), 11.5, if idx == sel { 600 } else { 400 }, w - 64.0);
        text_mono_vcenter(cr, st.font_family, x + 36.0, ry + row_h * 0.5 - 1.0, &shown, 11.5, if idx == sel { 600 } else { 400 }, if idx == sel { chrome.ink } else { chrome.fetch_value }, 0.98, "left");
    }
    // scrollbar
    if total > visible {
        let track_h = visible as f64 * row_h - 8.0;
        let thumb_h = (track_h * visible as f64 / total as f64).max(16.0);
        let frac = if total > visible { start as f64 / (total - visible) as f64 } else { 0.0 };
        fill_round(cr, x + w - 6.0, y + header_h + 4.0, 2.5, track_h, 1.2, chrome.status_track, 0.8);
        fill_round(cr, x + w - 6.0, y + header_h + 4.0 + frac * (track_h - thumb_h), 2.5, thumb_h, 1.2, scheme.accent, 0.8);
    }
    // footer hint
    text_ui_vcenter(cr, x + 12.0, y + h - 12.0, "Tab / ↑↓ select · Enter apply · Esc close", 9.8, 400, chrome.fetch_scheme, 0.95, "left");
}

#[allow(clippy::too_many_arguments)]
pub fn draw_fetch_banner(cr: &cairo::Context, x: f64, y: f64, max_width: f64, scheme: &Scheme, info: &FetchInfo, mono: &str, compact: bool, scale: f64, rain_level: i32, rain_tick: u64, show_sysinfo: bool, config: &Config) -> f64 {
    let scale = scale.clamp(0.75, 1.75);
    cr.save().ok();
    cr.translate(x, y);
    cr.scale(scale, scale);
    let x = 0.0f64;
    let y = 0.0f64;
    let max_width = (max_width / scale).max(220.0);
    let chrome = &scheme.chrome;
    let card_w = if compact { max_width.max(260.0) } else { max_width.min(640.0) };
    let row_h = if compact { 16.0 } else { 17.5 };
    let extra_rows = if show_sysinfo { 3.0 } else { 0.0 };
    let card_h = (if compact { 136.0 } else { 198.0 }) + extra_rows * row_h;
    // soft layered shadow (no harsh offset blob)
    for i in 0..4 {
        let spread = 2.0 + i as f64 * 2.0;
        let a = 0.030 - i as f64 * 0.005;
        fill_round(cr, x - spread, y - spread * 0.4 + 3.0, card_w + spread * 2.0, card_h + spread, 18.0, Rgb::new(0, 0, 0), a);
    }
    let card_fill = scheme.panel.mix(scheme.bg, 0.28);
    fill_round(cr, x, y, card_w, card_h, 16.0, card_fill, 0.86);
    stroke_round(cr, x + 0.5, y + 0.5, card_w - 1.0, card_h - 1.0, 16.0, scheme.line.mix(Rgb::new(255, 255, 255), 0.18), 0.72, 1.0);
    // Fetch rain drawn inside the card, behind the text, animated by `rain_tick`.
    if rain_level > 0 {
        cr.save().ok();
        rounded_rect_path(cr, x, y, card_w, card_h, 16.0);
        cr.clip();
        let default_glyphs: Vec<char> = "01<>[]{}#$%&*+=/\\;:_.^~abcdefghijklmnopqrstuvwxyz".chars().collect();
        let configured: Vec<char> = config.rain_glyphs.chars().collect();
        let glyphs = if configured.is_empty() { &default_glyphs } else { &configured };
        let gn = glyphs.len() as i64;
        let tick = (rain_tick as f64 * config.rain_speed.clamp(0.1, 6.0)) as i64;
        let fs = config.rain_font_size.clamp(6.0, 32.0);
        let rain_family = if config.rain_font.trim().is_empty() { mono } else { config.rain_font.trim() };
        cr.select_font_face(rain_family, cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(fs);
        let col_w = (fs * 0.92).max(6.0);
        let row_h = (fs * 1.25).max(7.0);
        let cols = (card_w / col_w).floor() as i64;
        let rows = (card_h / row_h).ceil() as i64;
        let len = if rain_level >= 2 { 10 } else { 7 };
        let trail_col = Rgb::from_str(&config.rain_color).unwrap_or(scheme.accent);
        let head_col = Rgb::from_str(&config.rain_head_color).unwrap_or(scheme.bright[2]);
        let base_op = config.rain_opacity.clamp(0.05, 1.0) * if rain_level >= 2 { 0.72 } else { 0.48 };
        for col in 0..cols {
            let speed = 1 + hash3(col, 11, 0) % 2;
            let head = ((hash3(col, 5, 0) + tick * speed / 2) % (rows + 6)) - 3;
            for i in 0..len {
                let r = head - i;
                if r < 0 || r >= rows { continue; }
                if rain_level == 1 && (col + i + r) % 2 == 0 { continue; }
                let gi = hash3(col * 131 + r, tick / 4, 17).rem_euclid(gn) as usize;
                let alpha = if i == 0 { base_op } else { (base_op * (1.0 - i as f64 / (len as f64 + 1.0)) * 0.72).max(0.02) };
                set_rgb(cr, if i == 0 { head_col } else { trail_col }, alpha);
                cr.move_to(x + col as f64 * col_w + 2.0, y + r as f64 * row_h + fs);
                let mut b = [0u8; 4];
                let _ = cr.show_text(glyphs[gi].encode_utf8(&mut b));
            }
        }
        cr.new_path();
        cr.restore().ok();
    }
    // top accent hairline
    {
        let (r, g, b) = scheme.accent.f();
        let grad = cairo::LinearGradient::new(x + 18.0, y + 0.5, x + card_w - 18.0, y + 0.5);
        grad.add_color_stop_rgba(0.0, r, g, b, 0.0);
        grad.add_color_stop_rgba(0.2, r, g, b, 0.55);
        grad.add_color_stop_rgba(0.8, r, g, b, 0.55);
        grad.add_color_stop_rgba(1.0, r, g, b, 0.0);
        let _ = cr.set_source(&grad);
        cr.rectangle(x + 18.0, y + 0.5, card_w - 36.0, 1.2);
        let _ = cr.fill(); cr.new_path();
    }
    let pad = if compact { 12.0 } else { 16.0 };
    let brand = if compact { 32.0 } else { 50.0 };
    brand_mark(cr, x + pad, y + pad - 1.0, brand, chrome, 1.0);
    let tx = x + pad + brand + if compact { 10.0 } else { 14.0 };
    text_mono(cr, mono, tx, y + pad + if compact { 0.0 } else { 1.0 }, &format!("{}@{}", info.user, info.host), if compact { 12.5 } else { 14.0 }, 700, chrome.fetch_header, 1.0, "left");
    // session badge
    let badge_text = info.session.clone();
    let bs = if compact { 10.0 } else { 11.0 };
    let bw = mono_width(cr, mono, &badge_text, bs, 500) + 22.0;
    let by = y + pad + if compact { 20.0 } else { 24.0 };
    fill_round(cr, tx, by, bw, 18.0, 9.0, chrome.fetch_dot, 0.12);
    stroke_round(cr, tx + 0.5, by + 0.5, bw - 1.0, 17.0, 9.0, chrome.fetch_dot, 0.28, 1.0);
    let (dr, dg, db) = chrome.fetch_dot.f();
    cr.set_source_rgba(dr, dg, db, 1.0);
    cr.arc(tx + 9.0, by + 9.0, 2.4, 0.0, std::f64::consts::TAU);
    let _ = cr.fill(); cr.new_path();
    text_mono_vcenter(cr, mono, tx + 16.0, by + 9.0, &badge_text, bs, 500, chrome.fetch_value, 0.95, "left");
    // scheme pill (top-right)
    let pill = info.scheme.clone();
    let ps = if compact { 9.5 } else { 10.5 };
    let pw = mono_width(cr, mono, &pill, ps, 500) + 18.0;
    let px = x + card_w - pad - pw;
    fill_round(cr, px, y + pad, pw, 20.0, 7.0, scheme.accent, 0.14);
    stroke_round(cr, px + 0.5, y + pad + 0.5, pw - 1.0, 19.0, 7.0, scheme.accent, 0.26, 1.0);
    text_mono_vcenter(cr, mono, px + pw * 0.5, y + pad + 10.0, &pill, ps, 500, chrome.fetch_scheme, 1.0, "center");
    // rows in two columns
    let mut left_rows: Vec<(&str, String)> = vec![
        ("OS", info.os.clone()),
        ("Session", if info.session.contains("wayland") { "finn-comp · Wayland".into() } else { info.session.clone() }),
        ("Shell", info.shell.clone()),
        ("UI Kit", info.ui_kit.clone()),
    ];
    let mut right_rows: Vec<(&str, String)> = vec![
        ("Display", info.display.clone()),
        ("Boot", info.boot.clone()),
        ("Dir", info.dir.clone()),
        ("Host", info.host.clone()),
    ];
    if show_sysinfo {
        left_rows.push(("CPU", info.cpu.clone()));
        left_rows.push(("Memory", info.memory.clone()));
        left_rows.push(("Disk", info.disk.clone()));
        right_rows.push(("GPU", info.gpu.clone()));
        right_rows.push(("Load", info.load.clone()));
        right_rows.push(("Clock", info.refreshed.clone()));
    }
    let row_start = y + pad + if compact { 42.0 } else { 54.0 };
    let gap = if compact { 14.0 } else { 26.0 };
    let col_w = (card_w - 2.0 * pad - gap) * 0.5;
    let key_w = if compact { 54.0 } else { 68.0 };
    let fs = if compact { 10.5 } else { 11.5 };
    for (col_idx, rows) in [left_rows, right_rows].into_iter().enumerate() {
        let cx = x + pad + col_idx as f64 * (col_w + gap);
        for (i, (k, v)) in rows.iter().enumerate() {
            let yy = row_start + i as f64 * row_h;
            text_mono(cr, mono, cx, yy, k, fs, 400, chrome.fetch_key, 1.0, "left");
            let value = truncate_mono(cr, mono, v, fs, 400, (col_w - key_w).max(24.0));
            text_mono(cr, mono, cx + key_w, yy, &value, fs, 400, chrome.fetch_value, 1.0, "left");
        }
    }
    // footer
    let fy = y + card_h - if compact { 23.0 } else { 30.0 };
    set_rgb(cr, chrome.fetch_rule, 0.75);
    cr.rectangle(x + pad, fy, card_w - 2.0 * pad, 1.0);
    let _ = cr.fill(); cr.new_path();
    let mut dx = x + pad;
    let dash_w = if compact { 13.0 } else { 18.0 };
    let dash_gap = if compact { 3.0 } else { 5.0 };
    for col in scheme.palette.iter() {
        fill_round(cr, dx, fy + if compact { 8.0 } else { 10.0 }, dash_w, 4.0, 2.0, *col, 1.0);
        dx += dash_w + dash_gap;
    }
    if !compact {
        text_mono(cr, mono, dx + 8.0, fy + 6.0, &info.scheme, 10.5, 400, chrome.fetch_scheme, 1.0, "left");
    }
    let hint = if compact { "F5" } else { "F5 · Fetch Extended" };
    text_mono(cr, mono, x + card_w - pad, fy + if compact { 6.0 } else { 7.0 }, hint, if compact { 9.0 } else { 10.0 }, 400, chrome.fetch_scheme, 0.9, "right");
    cr.restore().ok();
    card_h * scale
}

fn is_custom_cell(ch: char) -> bool {
    let cp = ch as u32;
    (0x2580..=0x259F).contains(&cp) || (0x2800..=0x28FF).contains(&cp)
}

#[allow(clippy::too_many_arguments)]
fn draw_text_span(
    cr: &cairo::Context, st: &RenderState, row: &[crate::vt::Cell],
    i0: usize, i1: usize, row_top: f64, px: f64, _py: f64,
    fg: Rgb, fg_alpha: f64, cell: &crate::vt::Cell,
) {
    let m = st.metrics;
    let mut run = String::with_capacity(i1 - i0);
    for c in &row[i0..i1] {
        let cp = c.ch as u32;
        if c.wide { continue; }
        if (0x2800..=0x28FF).contains(&cp) || c.ch == '\0' {
            run.push(' ');
        } else if c.text.is_empty() {
            run.push(' ');
        } else {
            run.push_str(&c.text);
        }
    }
    if run.trim().is_empty() && !(cell.style.underline || cell.style.strike || cell.hyperlink) { return; }
    let weight = if cell.style.bold { 700 } else { 400 };
    cr.select_font_face(st.font_family, if cell.style.italic { cairo::FontSlant::Italic } else { cairo::FontSlant::Normal }, if weight >= 600 { cairo::FontWeight::Bold } else { cairo::FontWeight::Normal });
    cr.set_font_size(st.font_px);
    let x = px + i0 as f64 * m.cw;
    let ascent = cr.font_extents().map(|e| e.ascent()).unwrap_or(m.ascent);
    let baseline = row_top + (m.ch - st.font_px) * 0.5 + ascent;
    if st.scheme.is_hacker() {
        set_rgb(cr, fg, fg_alpha * 0.20);
        cr.move_to(x - 0.7, baseline); let _ = cr.show_text(&run);
        cr.move_to(x + 0.7, baseline); let _ = cr.show_text(&run);
    }
    set_rgb(cr, fg, fg_alpha);
    cr.move_to(x, baseline);
    let _ = cr.show_text(&run);
    if cell.style.underline || cell.hyperlink {
        cr.rectangle(x, row_top + m.ch - 3.0, (i1 - i0) as f64 * m.cw, 1.0); let _ = cr.fill(); cr.new_path();
    }
    if cell.style.strike {
        cr.rectangle(x, row_top + m.ch * 0.52, (i1 - i0) as f64 * m.cw, 1.0); let _ = cr.fill(); cr.new_path();
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_custom_cell(cr: &cairo::Context, st: &RenderState, ch: char, col: usize, row_top: f64, px: f64, _py: f64, fg: Rgb, fg_alpha: f64) {
    let m = st.metrics;
    let left = px + col as f64 * m.cw;
    let cp = ch as u32;
    if (0x2800..=0x28FF).contains(&cp) {
        let bits = cp - 0x2800;
        if bits == 0 { return; }
        set_rgb(cr, fg, fg_alpha);
        const DOT: [u8; 8] = [1, 2, 4, 8, 16, 32, 64, 128];
        for (d, bit) in DOT.iter().enumerate() {
            if bits & u32::from(*bit) == 0 { continue; }
            let (cc, rr) = match d { 0 => (0.0, 0.0), 1 => (0.0, 1.0), 2 => (0.0, 2.0), 3 => (1.0, 0.0), 4 => (1.0, 1.0), 5 => (1.0, 2.0), 6 => (0.0, 3.0), _ => (1.0, 3.0) };
            cr.rectangle(left + cc * m.cw * 0.5, row_top + rr * m.ch * 0.25, m.cw * 0.5, m.ch * 0.25);
        }
        let _ = cr.fill(); cr.new_path();
        return;
    }
    let fill_part = |x0: f64, y0: f64, w: f64, h: f64, a: f64| {
        set_rgb(cr, fg, fg_alpha * a);
        cr.rectangle(left + x0 * m.cw, row_top + y0 * m.ch, w * m.cw, h * m.ch);
        let _ = cr.fill(); cr.new_path();
    };
    match cp {
        0x2580 => fill_part(0.0, 0.0, 1.0, 0.5, 1.0),
        0x2581..=0x2587 => { let f = (cp - 0x2580) as f64 / 8.0; fill_part(0.0, 1.0 - f, 1.0, f, 1.0); }
        0x2588 => fill_part(0.0, 0.0, 1.0, 1.0, 1.0),
        0x258C => fill_part(0.0, 0.0, 0.5, 1.0, 1.0),
        0x2590 => fill_part(0.5, 0.0, 0.5, 1.0, 1.0),
        0x2591 => fill_part(0.0, 0.0, 1.0, 1.0, 0.25),
        0x2592 => fill_part(0.0, 0.0, 1.0, 1.0, 0.5),
        0x2593 => fill_part(0.0, 0.0, 1.0, 1.0, 0.75),
        0x2594 => fill_part(0.0, 0.0, 1.0, 0.125, 1.0),
        0x2595 => fill_part(0.875, 0.0, 0.125, 1.0, 1.0),
        0x2596 => fill_part(0.0, 0.5, 0.5, 0.5, 1.0),
        0x2597 => fill_part(0.5, 0.5, 0.5, 0.5, 1.0),
        0x2598 => fill_part(0.0, 0.0, 0.5, 0.5, 1.0),
        0x2599 => { fill_part(0.0, 0.0, 0.5, 0.5, 1.0); fill_part(0.0, 0.5, 0.5, 0.5, 1.0); fill_part(0.5, 0.5, 0.5, 0.5, 1.0); }
        0x259A => { fill_part(0.0, 0.0, 0.5, 0.5, 1.0); fill_part(0.5, 0.5, 0.5, 0.5, 1.0); }
        0x259B => { fill_part(0.0, 0.0, 0.5, 0.5, 1.0); fill_part(0.0, 0.5, 0.5, 0.5, 1.0); fill_part(0.5, 0.5, 0.5, 0.5, 1.0); fill_part(0.5, 0.0, 0.5, 0.5, 1.0); }
        0x259C => { fill_part(0.0, 0.0, 0.5, 0.5, 1.0); fill_part(0.5, 0.0, 0.5, 0.5, 1.0); fill_part(0.0, 0.5, 0.5, 0.5, 1.0); fill_part(0.5, 0.5, 0.5, 0.5, 1.0); }
        0x259D => fill_part(0.5, 0.0, 0.5, 0.5, 1.0),
        0x259E => { fill_part(0.5, 0.0, 0.5, 0.5, 1.0); fill_part(0.0, 0.5, 0.5, 0.5, 1.0); }
        0x259F => { fill_part(0.5, 0.0, 0.5, 0.5, 1.0); fill_part(0.0, 0.5, 0.5, 0.5, 1.0); fill_part(0.5, 0.5, 0.5, 0.5, 1.0); }
        _ => {}
    }
}

fn hash3(a: i64, b: i64, c: i64) -> i64 {
    let mut h = (a as u32).wrapping_mul(374761393)
        .wrapping_add((b as u32).wrapping_mul(668265263))
        .wrapping_add((c as u32).wrapping_mul(2246822519));
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    ((h >> 8) & 0x7fff_ffff) as i64
}

fn draw_side_rain(cr: &cairo::Context, width: f64, height: f64, st: &RenderState) {
    let scheme = st.scheme;
    let cfg = st.config;
    let default_glyphs: Vec<char> = "01<>[]{}#$%&*+=/\\;:_.^~abcdefghijklmnopqrstuvwxyz".chars().collect();
    let configured: Vec<char> = cfg.rain_glyphs.chars().collect();
    let glyphs = if configured.is_empty() { &default_glyphs } else { &configured };
    let gn = glyphs.len() as i64;
    let tick = (st.rain_tick as f64 * cfg.rain_speed.clamp(0.1, 6.0)) as i64;
    let fs = cfg.rain_font_size.clamp(6.0, 32.0);
    let row_h = (fs * 1.72).max(10.0);
    let rows = ((height - 60.0) / row_h) as i64;
    let rain_family = if cfg.rain_font.trim().is_empty() { st.font_family } else { cfg.rain_font.trim() };
    cr.select_font_face(rain_family, cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(fs);
    let trail_col = Rgb::from_str(&cfg.rain_color).unwrap_or(scheme.accent);
    let head_col = Rgb::from_str(&cfg.rain_head_color).unwrap_or(scheme.bright[2]);
    let base_op = cfg.rain_opacity.clamp(0.05, 1.0);
    let density = cfg.rain_density.clamp(1, 12) as i64;
    let area_w = (width * 0.30).clamp(80.0, 260.0);
    let step = (area_w / density as f64).max(8.0);
    for side in 0..2 {
        for col in 0..density {
            let x = if side == 0 { 16.0 + col as f64 * step } else { width - 16.0 - area_w + col as f64 * step };
            let speed = 1 + (hash3(col + side * 11, 5, 0) % 2);
            let head = ((hash3(col + side * 17, 3, 0) + tick * speed) % (rows + 9)) - 4;
            for i in 0..9 {
                let r = head - i;
                if r < 0 || r >= rows { continue; }
                if hash3(col + side * 23, r, 29) % 3 == 0 { continue; }
                let gi = (hash3(col * 131 + r + side * 97, tick / 4, 17).rem_euclid(gn)) as usize;
                let alpha = if i == 0 { base_op } else { (base_op * (1.0 - i as f64 / 11.0) * 0.62).max(0.025) };
                set_rgb(cr, if i == 0 { head_col } else { trail_col }, alpha);
                cr.move_to(x, 52.0 + r as f64 * row_h);
                let mut b = [0u8; 4];
                let _ = cr.show_text(glyphs[gi].encode_utf8(&mut b));
            }
        }
    }
}

pub fn draw_fetch_extended(cr: &cairo::Context, x: f64, y: f64, width: f64, scheme: &Scheme, info: &FetchInfo, mono: &str, tab_count: usize, key_count: usize) {
    let chrome = &scheme.chrome;
    let text = chrome.fetch_value;
    let key = chrome.fetch_key;
    let head = chrome.fetch_header;
    text_mono(cr, mono, x, y, &format!("{}@{}", info.user, info.host), 13.0, 700, head, 1.0, "left");
    set_rgb(cr, chrome.fetch_rule, 1.0);
    cr.rectangle(x + 118.0, y + 11.0, 490.0, 1.0); let _ = cr.fill(); cr.new_path();
    let (r, g, b) = chrome.fetch_dot.f();
    cr.set_source_rgba(r, g, b, 1.0);
    cr.arc(x + 628.0 + 3.0, y + 8.0 + 3.0, 3.0, 0.0, std::f64::consts::TAU); let _ = cr.fill(); cr.new_path();
    text_mono(cr, mono, x + 639.0, y, &info.session, 11.5, 400, text, 1.0, "left");
    text_mono(cr, mono, x + 922.0, y, &format!("refreshed {}", info.refreshed), 11.0, 400, key, 1.0, "left");
    text_mono(cr, mono, x, y + 20.0, "Fetch Extended", 12.0, 700, head, 1.0, "left");
    text_mono(cr, mono, x + 130.0, y + 21.0, &format!("{} · {} x86_64 · {}", info.host, info.os, info.kernel), 11.5, 400, key, 1.0, "left");
    text_mono(cr, mono, x + width - 76.0, y + 21.0, "F5 refresh", 11.0, 400, key, 1.0, "left");
    set_rgb(cr, chrome.fetch_rule, 1.0);
    cr.rectangle(x, y + 42.0, width, 1.0); let _ = cr.fill(); cr.new_path();

    let col2 = x + 540.0;
    let rule = scheme.line;
    let section = |sx: f64, sy: f64, title: &str, rule_w: f64| {
        text_mono(cr, mono, sx, sy, title, 11.5, 700, head, 1.0, "left");
        set_rgb(cr, rule, 0.75);
        let tw = mono_width(cr, mono, title, 11.5, 700) + 10.0;
        cr.rectangle(sx + tw, sy + 8.0, rule_w, 1.0); let _ = cr.fill(); cr.new_path();
    };
    let row = |sx: f64, sy: f64, k: &str, v: &str| {
        text_mono(cr, mono, sx, sy, k, 11.5, 400, key, 1.0, "left");
        text_mono(cr, mono, sx + (if sx > col2 { 92.0 } else { 92.0 }), sy, v, 11.5, 400, text, 1.0, "left");
    };
    section(x, y + 62.0, "System", 428.0);
    row(x, y + 84.0, "Host", &info.host);
    row(x, y + 101.0, "OS", &format!("{} x86_64", info.os));
    row(x, y + 118.0, "Kernel", &format!("Linux {}", info.kernel));
    row(x, y + 135.0, "Uptime", &info.uptime);
    row(x, y + 152.0, "Shell", &info.shell);
    row(x, y + 169.0, "UI", "Rust · finn-ui");
    section(x, y + 198.0, "Drivers", 421.0);
    row(x, y + 220.0, "GPU", &info.gpu);
    row(x, y + 237.0, "Session", &format!("{} · finn-comp", info.session));
    row(x, y + 254.0, "Audio", "PipeWire");
    row(x, y + 271.0, "Bluetooth", "Not set");
    row(x, y + 288.0, "Brightness", "Not set");
    section(x, y + 317.0, "Storage", 421.0);
    let (_du, dt, dp) = crate::system::disk_info();
    let (filled, empty) = crate::fetch::bar(dp, 16);
    text_mono(cr, mono, x, y + 339.0, "root", 11.5, 400, key, 1.0, "left");
    let bar_color = if dp >= 85.0 { chrome.status_bad } else { chrome.status_accent };
    text_mono(cr, mono, x + 92.0, y + 339.0, &format!("{filled}{empty}"), 11.5, 400, bar_color, 1.0, "left");
    text_mono(cr, mono, x + 212.0, y + 339.0, &format!("{:.0} % of {:.0} GB · {:.1} GB used", dp, dt, _du), 11.5, 400, text, 1.0, "left");
    let (hu, ht) = info.home_disk;
    let home_pct = if ht > 0.0 { hu / ht * 100.0 } else { 0.0 };
    let (hfilled, hempty) = crate::fetch::bar(home_pct, 16);
    text_mono(cr, mono, x, y + 356.0, "home", 11.5, 400, key, 1.0, "left");
    if ht > 0.0 {
        text_mono(cr, mono, x + 92.0, y + 356.0, &format!("{hfilled}{hempty}"), 11.5, 400, chrome.status_accent, 1.0, "left");
        text_mono(cr, mono, x + 212.0, y + 356.0, &format!("{:.0} % of {:.0} GB · {:.1} GB used", home_pct, ht, hu), 11.5, 400, text, 1.0, "left");
    } else {
        text_mono(cr, mono, x + 212.0, y + 356.0, "Not available", 11.5, 400, text, 1.0, "left");
    }
    text_mono(cr, mono, x, y + 373.0, "swap", 11.5, 400, key, 1.0, "left");
    text_mono(cr, mono, x + 92.0, y + 373.0, "░░░░░░░░░░░░░░░░", 11.5, 400, rule, 1.0, "left");
    text_mono(cr, mono, x + 212.0, y + 373.0, &info.swap, 11.5, 400, text, 1.0, "left");

    section(col2, y + 62.0, "Network", 421.0);
    row(col2, y + 84.0, "Interface", &info.net_iface);
    row(col2, y + 101.0, "IPv4", &info.net_ipv4);
    row(col2, y + 118.0, "Traffic", &info.net_traffic);
    row(col2, y + 135.0, "DNS", &info.net_dns);
    row(col2, y + 152.0, "Signal", &info.net_signal);
    section(col2, y + 181.0, "Services", 414.0);
    row(col2, y + 203.0, "System", "running · 14 units");
    row(col2, y + 220.0, "Terminal", &format!("active · {} tabs", tab_count.max(1)));
    row(col2, y + 237.0, "Fetch", "banner + extended");
    row(col2, y + 254.0, "Agents", &format!("{} configured · {} key saved", 2 + key_count, key_count));
    row(col2, y + 271.0, "Running", "none");
    section(col2, y + 300.0, "API keys", 414.0);
    row(col2, y + 322.0, "Store", "~/.config/finn/agents.env");
    row(col2, y + 339.0, "Access", "0600 · owner only");
    row(col2, y + 356.0, "Providers", "Anthropic · OpenAI");
    row(col2, y + 373.0, "Saved", &format!("{} of 2", key_count));
    row(col2, y + 390.0, "Upload", "never · local only");

    set_rgb(cr, chrome.fetch_rule, 1.0);
    cr.rectangle(x, y + 421.0, width, 1.0); let _ = cr.fill(); cr.new_path();
    text_mono(cr, mono, x, y + 431.0, "Report generated by finn-fetch · refreshes with F5 · follows the active colour scheme", 11.0, 400, key, 1.0, "left");
}
