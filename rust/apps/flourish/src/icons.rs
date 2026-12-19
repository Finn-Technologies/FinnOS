//! Monochrome inline SVG icons rendered in-process via `finn_ui::media`.

use finn_ui::{gtk, media, preferences};
use gtk::{prelude::*, DrawingArea};

pub const PLUS_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round"><path d="M8 3v10M3 8h10"/></svg>"##;
pub const CLOSE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round"><path d="M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6"/></svg>"##;
pub const BACK_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M10 3.2L5.2 8l4.8 4.8"/></svg>"##;
pub const FORWARD_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M6 3.2L10.8 8 6 12.8"/></svg>"##;
pub const RELOAD_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M13 8a5 5 0 1 1-1.5-3.6L13 6"/><path d="M13 2.5V6H9.5"/></svg>"##;
#[cfg(feature = "browser")]
pub const STOP_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round"><path d="M4.5 4.5l7 7M11.5 4.5l-7 7"/></svg>"##;
pub const LOCK_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="7.2" width="9" height="6.2" rx="1.6"/><path d="M5.5 7.2V5.3a2.5 2.5 0 0 1 5 0v1.9"/></svg>"##;
pub const GLOBE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="5.5"/><path d="M2.8 8h10.4M8 2.5c1.8 1.6 1.8 9.4 0 11M8 2.5c-1.8 1.6-1.8 9.4 0 11"/></svg>"##;
pub const PIN_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M9.8 2.5l3.7 3.7-1.6 1.6-1-.3-2.9 2.9.3 1.2-1.4 1.4-2.5-2.5-2.3 2.3M5.5 10.5L3 8l1.4-1.4 1.2.3 2.9-2.9-.3-1z"/></svg>"##;

pub fn theme_icon(id: &'static str, svg: &'static [u8], size: i32) -> DrawingArea {
    let area = DrawingArea::new();
    // A replacement icon with its own GDK window can intercept clicks in
    // the middle of an already mapped button, especially Reload and Stop.
    area.set_has_window(false);
    area.set_size_request(size, size);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    area.connect_draw(move |w, cr| {
        let scale = w.scale_factor().max(1);
        let dark = preferences::is_dark();
        let tint = if dark {
            (236, 240, 246, 225)
        } else {
            (24, 28, 36, 210)
        };
        if let Some(pb) =
            media::render_svg_bytes_tinted_cached(id, svg, size as u32, size as u32, scale, tint)
        {
            let ox = (f64::from(w.allocated_width()) - f64::from(size)) * 0.5;
            let oy = (f64::from(w.allocated_height()) - f64::from(size)) * 0.5;
            cr.save().ok();
            cr.translate(ox, oy);
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        gtk::glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&area);
    area
}

#[cfg(feature = "browser")]
pub fn tinted_icon(
    id: &'static str,
    svg: &'static [u8],
    size: i32,
    rgba: (u8, u8, u8, u8),
) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_has_window(false);
    area.set_size_request(size, size);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    area.connect_draw(move |w, cr| {
        let scale = w.scale_factor().max(1);
        if let Some(pb) =
            media::render_svg_bytes_tinted_cached(id, svg, size as u32, size as u32, scale, rgba)
        {
            let ox = (f64::from(w.allocated_width()) - f64::from(size)) * 0.5;
            let oy = (f64::from(w.allocated_height()) - f64::from(size)) * 0.5;
            cr.save().ok();
            cr.translate(ox, oy);
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        gtk::glib::Propagation::Proceed
    });
    area
}
