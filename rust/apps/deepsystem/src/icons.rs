//! Monochrome inline SVG icons rendered in-process via `finn_ui::media`.

use finn_ui::{gtk, media, preferences};
use gtk::{prelude::*, DrawingArea};

pub const PLUS_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.6" stroke-linecap="round"><path d="M8 3v10M3 8h10"/></svg>"##;
pub const SEND_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8 13V3.2M4 7.2L8 3.2l4 4"/></svg>"##;
pub const STOP_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5"><rect x="4" y="4" width="8" height="8" rx="1.6"/></svg>"##;
pub const TRASH_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2.6 4.2h10.8M6 4.2V2.8h4v1.4M4.2 4.2l.7 9.1h6.2l.7-9.1"/></svg>"##;
pub const COPY_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="5" y="5" width="8.5" height="8.5" rx="1.6"/><path d="M10.8 5V3.6A1.1 1.1 0 0 0 9.7 2.5H3.6a1.1 1.1 0 0 0-1.1 1.1v6.1a1.1 1.1 0 0 0 1.1 1.1H5"/></svg>"##;
pub const SPARK_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M8 1.8l1.6 4.6L14.2 8l-4.6 1.6L8 14.2l-1.6-4.6L1.8 8l4.6-1.6z"/></svg>"##;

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
