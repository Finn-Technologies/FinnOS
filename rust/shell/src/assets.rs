//! Pure-Rust embedded shell artwork, icon rasterization, and reusable Cairo drawing helpers.
//! All SVGs and PNG crops decode in-process via `finn_ui::media` (zero subprocesses).

use finn_ui::{
    glass::rounded_rect_path,
    media, preferences,
};
use gtk::{cairo, gdk_pixbuf::Pixbuf, prelude::*, Widget};
use std::path::Path;

pub const APPS_BACKDROP_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/apps.png"));
pub const DESKTOP_LIGHT_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/desktop.png"));
pub const DESKTOP_DARK_PNG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/desktop-dark.png"));

pub const SVG_HOME: &[u8] = include_bytes!("../../../assets/icons/shell/home-filled.svg");
pub const SVG_SEARCH: &[u8] = include_bytes!("../../../assets/icons/shell/search-01.svg");
pub const SVG_WINDOWS: &[u8] = include_bytes!("../../../assets/icons/shell/view-open-windows.svg");
pub const SVG_WIFI: &[u8] = include_bytes!("../../../assets/icons/shell/wifi.svg");
pub const SVG_WIFI_OFF: &[u8] = include_bytes!("../../../assets/icons/shell/wifi-off.svg");
pub const SVG_BLUETOOTH: &[u8] = include_bytes!("../../../assets/icons/shell/bluetooth.svg");
pub const SVG_BLUETOOTH_OFF: &[u8] = include_bytes!("../../../assets/icons/shell/bluetooth-off.svg");
pub const SVG_VOLUME: &[u8] = include_bytes!("../../../assets/icons/shell/volume-02.svg");
pub const SVG_VOLUME_MUTE: &[u8] = include_bytes!("../../../assets/icons/shell/volume-mute.svg");
pub const SVG_SUN_DIM: &[u8] = include_bytes!("../../../assets/icons/shell/sun-dim.svg");
pub const SVG_PLAY: &[u8] = include_bytes!("../../../assets/icons/shell/play.svg");
pub const SVG_PAUSE: &[u8] = include_bytes!("../../../assets/icons/shell/pause.svg");
pub const SVG_FORWARD: &[u8] = include_bytes!("../../../assets/icons/shell/forward.svg");
pub const SVG_BACKWARD: &[u8] = include_bytes!("../../../assets/icons/shell/backward.svg");
pub const SVG_EDIT: &[u8] = include_bytes!("../../../assets/icons/shell/edit-01.svg");
pub const SVG_SETTINGS: &[u8] = include_bytes!("../../../assets/icons/shell/settings-03.svg");
pub const SVG_HANDSHAKE: &[u8] = include_bytes!("../../../assets/icons/shell/finnshare.svg");
pub const SVG_FOLDER_PLUS: &[u8] = include_bytes!("../../../assets/icons/shell/folder-plus.svg");
pub const SVG_GRID: &[u8] = include_bytes!("../../../assets/icons/shell/grid.svg");
pub const SVG_KEYBOARD: &[u8] = include_bytes!("../../../assets/icons/shell/keyboard.svg");
pub const SVG_MOON: &[u8] = include_bytes!("../../../assets/icons/shell/moon.svg");
pub const SVG_RESTART: &[u8] = include_bytes!("../../../assets/icons/shell/restart.svg");
pub const SVG_POWER: &[u8] = include_bytes!("../../../assets/icons/shell/power.svg");
pub const SVG_ARROW_RIGHT: &[u8] = include_bytes!("../../../assets/icons/shell/arrow-right.svg");
pub const SVG_CHEVRON_RIGHT: &[u8] = include_bytes!("../../../assets/icons/shell/chevron-right.svg");
pub const SVG_GLOBE: &[u8] = include_bytes!("../../../assets/icons/shell/globe.svg");
pub const SVG_LANGUAGE: &[u8] = include_bytes!("../../../assets/icons/shell/language-skill.svg");
pub const SVG_OOBE_HI: &[u8] = include_bytes!("../../../assets/icons/shell/oobe-hi.svg");
pub const SVG_FINN_MARK_LIGHT: &[u8] = include_bytes!("../../../assets/icons/shell/finn-logo-light.svg");
pub const SVG_FINN_MARK_DARK: &[u8] = include_bytes!("../../../assets/icons/shell/finn-logo-dark.svg");

pub fn load_embedded_png(bytes: &[u8]) -> Option<Pixbuf> {
    media::load_image_bytes(bytes).ok()
}

/// Paints a pixbuf centered using aspect-fill (`cover`) scaling.
pub fn paint_cover(cr: &cairo::Context, pb: &Pixbuf, width: f64, height: f64, alpha: f64) {
    let iw = f64::from(pb.width()).max(1.0);
    let ih = f64::from(pb.height()).max(1.0);
    let scale = (width / iw).max(height / ih);
    let ox = (width - iw * scale) * 0.5;
    let oy = (height - ih * scale) * 0.5;
    cr.save().ok();
    cr.translate(ox, oy);
    cr.scale(scale, scale);
    cr.set_source_pixbuf(pb, 0.0, 0.0);
    cr.source().set_extend(cairo::Extend::Pad);
    let _ = cr.paint_with_alpha(alpha.clamp(0.0, 1.0));
    cr.restore().ok();
}

/// Paints a tinted monochrome shell SVG centered inside `(x, y, size, size)`.
pub fn paint_svg_tinted(
    cr: &cairo::Context,
    widget: &Widget,
    id: &str,
    svg: &[u8],
    x: f64,
    y: f64,
    size: u32,
    rgba: (u8, u8, u8, u8),
) {
    let scale = widget.scale_factor().max(1);
    if let Some(pb) = media::render_svg_bytes_tinted_cached(id, svg, size, size, scale, rgba) {
        cr.save().ok();
        cr.translate(x, y);
        cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
        cr.set_source_pixbuf(&pb, 0.0, 0.0);
        let _ = cr.paint();
        cr.restore().ok();
    }
}

/// Loads an app icon cleanly via `finn_ui` bundled tile cache or pure-Rust `media` fallback.
pub fn app_icon_pixbuf(icon_file: &str, size: i32) -> Option<Pixbuf> {
    if let Some(img) = finn_ui::tile_icon(icon_file, size) {
        if let Some(pb) = img.pixbuf() {
            return Some(pb);
        }
    }
    let path = Path::new(finn_session_client::ICON_DIR).join(icon_file);
    media::load_image_file_at_scale(&path, size.max(1) as u32, size.max(1) as u32, true).ok()
}

/// Draws the 1:1 Figma frosted glass pill/card chrome matching dark (`125:97`) and light (`2:285`).
pub fn paint_glass_surface(
    cr: &cairo::Context,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    radius: f64,
    dark: bool,
    force_dark: bool,
    alpha_mul: f64,
) {
    if w <= 0.5 || h <= 0.5 || alpha_mul <= 0.002 {
        return;
    }
    let is_dark = dark || force_dark;
    let a = alpha_mul.clamp(0.0, 1.0);

    cr.save().ok();
    rounded_rect_path(cr, x, y, w, h, radius);
    cr.clip();

    if is_dark {
        // Figma 125:97 / 144:169: #68686859 (104, 104, 104, 0.35)
        cr.set_source_rgba(104.0 / 255.0, 104.0 / 255.0, 104.0 / 255.0, 0.42 * a);
        let _ = cr.paint();

        // Subtle inner top sheen for frosted depth.
        let grad = cairo::LinearGradient::new(x, y, x, y + h.min(18.0));
        grad.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.14 * a);
        grad.add_color_stop_rgba(1.0, 1.0, 1.0, 1.0, 0.0);
        let _ = cr.set_source(&grad);
        cr.rectangle(x, y, w, h.min(18.0));
        let _ = cr.fill();
    } else {
        // Figma 2:285 / 11:19 / 4:226: #ffffffb2 (0.70)
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.72 * a);
        let _ = cr.paint();

        let grad = cairo::LinearGradient::new(x, y, x, y + h.min(20.0));
        grad.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.28 * a);
        grad.add_color_stop_rgba(1.0, 1.0, 1.0, 1.0, 0.0);
        let _ = cr.set_source(&grad);
        cr.rectangle(x, y, w, h.min(20.0));
        let _ = cr.fill();
    }
    cr.restore().ok();

    if is_dark {
        rounded_rect_path(cr, x + 0.5, y + 0.5, (w - 1.0).max(0.0), (h - 1.0).max(0.0), (radius - 0.5).max(0.0));
        cr.set_line_width(1.0);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.18 * a);
        let _ = cr.stroke();
    } else {
        rounded_rect_path(cr, x + 0.25, y + 0.25, (w - 0.5).max(0.0), (h - 0.5).max(0.0), (radius - 0.25).max(0.0));
        cr.set_line_width(0.5);
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.08 * a);
        let _ = cr.stroke();
    }
}

/// Returns primary foreground tint tuple for `finn_ui::media`.
pub fn icon_tint(dark: bool, active: bool) -> (u8, u8, u8, u8) {
    let alpha = if active { 255 } else { 220 };
    if dark {
        (255, 255, 255, alpha)
    } else {
        (0, 0, 0, alpha)
    }
}

/// Draws the 1:1 Figma circular blue gradient avatar (`#006FFF -> #62A6FF`) with clipped white user silhouette.
pub fn paint_avatar(cr: &cairo::Context, cx: f64, cy: f64, diameter: f64) {
    let r = diameter * 0.5;
    cr.save().ok();
    cr.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
    cr.clip();

    let grad = cairo::LinearGradient::new(cx, cy - r, cx, cy + r);
    grad.add_color_stop_rgba(0.0, 0.0, 0x6F as f64 / 255.0, 1.0, 1.0);
    grad.add_color_stop_rgba(1.0, 0x62 as f64 / 255.0, 0xA6 as f64 / 255.0, 1.0, 1.0);
    let _ = cr.set_source(&grad);
    cr.rectangle(cx - r, cy - r, diameter, diameter);
    let _ = cr.fill();

    // Head circle.
    let head_r = r * 0.34;
    let head_cy = cy - r * 0.16;
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.96);
    cr.arc(cx, head_cy, head_r, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();

    // Shoulders arc clipped neatly to the circular avatar frame.
    let body_grad = cairo::LinearGradient::new(cx, cy + r * 0.15, cx, cy + r);
    body_grad.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.96);
    body_grad.add_color_stop_rgba(1.0, 1.0, 1.0, 1.0, 0.84);
    let _ = cr.set_source(&body_grad);
    cr.arc(cx, cy + r * 0.98, r * 0.72, 0.0, std::f64::consts::TAU);
    let _ = cr.fill();

    cr.restore().ok();
}

/// Returns active theme dark boolean with optional preference check.
pub fn is_dark() -> bool {
    preferences::is_dark()
}
