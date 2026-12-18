//! Monochrome inline SVG icons rendered in-process via `finn_ui::media` (zero subprocesses).

use finn_ui::{gtk, media, preferences};
use gtk::{gdk_pixbuf::Pixbuf, prelude::*, DrawingArea};

pub const DISCOVER_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8 1.7l1.8 3.9 4.2.5-3.1 2.9.8 4.2L8 11.2 4.3 13.2l.8-4.2L2 6.1l4.2-.5z"/></svg>"##;
pub const INSTALLED_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="2.5" width="11" height="11" rx="2.5"/><path d="M5.2 8.2l2 2 3.8-4"/></svg>"##;
pub const SYSTEM_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="8" r="2.2"/><path d="M8 2v1.6M8 12.4V14M2 8h1.6M12.4 8H14M3.8 3.8l1.1 1.1M11.1 11.1l1.1 1.1M12.2 3.8l-1.1 1.1M4.9 11.1l-1.1 1.1"/></svg>"##;
pub const PRODUCTIVITY_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="3" width="11" height="10" rx="2"/><path d="M5.5 6.5h5M5.5 9.5h3.5"/></svg>"##;
pub const DEVELOPER_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5.5 4.5L2.2 8l3.3 3.5M10.5 4.5L13.8 8l-3.3 3.5M9.2 3L6.8 13"/></svg>"##;
pub const MEDIA_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="3" width="12" height="10" rx="2"/><path d="M6.8 6l3.4 2-3.4 2z"/></svg>"##;
pub const REFRESH_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M13 8a5 5 0 1 1-1.5-3.6L13 6"/><path d="M13 2.5V6H9.5"/></svg>"##;
pub const CLOSE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round"><path d="M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6"/></svg>"##;

pub fn tinted_pixbuf(id: &str, svg: &[u8], px: u32, scale: i32, rgba: (u8, u8, u8, u8)) -> Option<Pixbuf> {
    media::render_svg_bytes_tinted_cached(id, svg, px, px, scale, rgba)
}

pub fn theme_icon(id: &'static str, svg: &'static [u8], size: i32) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_size_request(size, size);
    area.set_halign(gtk::Align::Center);
    area.set_valign(gtk::Align::Center);
    area.connect_draw(move |w, cr| {
        let scale = w.scale_factor().max(1);
        let dark = preferences::is_dark();
        let tint = if dark {
            (236, 240, 246, 220)
        } else {
            (26, 29, 36, 200)
        };
        if let Some(pb) = tinted_pixbuf(id, svg, size as u32, scale, tint) {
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
