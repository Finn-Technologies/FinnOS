//! Monochrome inline SVG icons rendered in-process via `finn_ui::media`.

use finn_ui::{gtk, media, preferences};
use gtk::{prelude::*, DrawingArea};

pub const CAMERA_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.2 5.2h2.1l1-1.7h5.4l1 1.7h2.1a1.2 1.2 0 0 1 1.2 1.2v5.8a1.2 1.2 0 0 1-1.2 1.2H2.2A1.2 1.2 0 0 1 1 12.2V6.4a1.2 1.2 0 0 1 1.2-1.2z"/><circle cx="8" cy="9.1" r="2.5"/></svg>"##;
pub const SAVE_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8 2.2v7.6M5 7l3 3 3-3M2.5 11.2v1.6a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-1.6"/></svg>"##;
pub const COPY_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="5" width="8.5" height="8.5" rx="1.6"/><path d="M10.8 5V3.6A1.1 1.1 0 0 0 9.7 2.5H3.6a1.1 1.1 0 0 0-1.1 1.1v6.1a1.1 1.1 0 0 0 1.1 1.1H5"/></svg>"##;
pub const VIEWER_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M9.5 2.5h4v4M13.5 2.5L7.5 8.5"/><path d="M13.2 9.4v3.1a1.3 1.3 0 0 1-1.3 1.3H3.5a1.3 1.3 0 0 1-1.3-1.3V4.1a1.3 1.3 0 0 1 1.3-1.3h3.1"/></svg>"##;
pub const TRASH_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.6 4.2h10.8M6 4.2V2.8h4v1.4M4.2 4.2l.7 9.1h6.2l.7-9.1"/></svg>"##;

pub fn theme_icon(id: &'static str, svg: &'static [u8], size: i32) -> DrawingArea {
    let area = DrawingArea::new();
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
        if let Some(pb) = media::render_svg_bytes_tinted_cached(id, svg, size as u32, size as u32, scale, tint) {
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
