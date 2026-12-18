//! 1:1 Figma Boot splash (`84:372`): `#000000`, centered white `50x50` FinnOS mark,
//! and smooth 60fps rounded progress bar (`150x5`, track `#6c6c6c66`, fill `#ffffff`).

use crate::assets;
use finn_ui::{preferences, spring::ease_out_cubic};
use gtk::{cairo, glib, prelude::*, Align, DrawingArea, Overlay};
use std::time::Instant;

pub fn build(stage: &Overlay) {
    let bg = DrawingArea::new();
    bg.connect_draw(|_, cr| {
        cr.set_source_rgb(0.0, 0.0, 0.0);
        let _ = cr.paint();
        glib::Propagation::Stop
    });
    stage.add(&bg);

    let logo = DrawingArea::new();
    logo.set_size_request(50, 50);
    logo.set_halign(Align::Center);
    logo.set_valign(Align::Center);
    logo.connect_draw(|w, cr| {
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            "boot-finn-mark",
            assets::SVG_FINN_MARK_LIGHT,
            0.0,
            0.0,
            50,
            (255, 255, 255, 255),
        );
        glib::Propagation::Proceed
    });
    stage.add_overlay(&logo);

    let bar = DrawingArea::new();
    bar.set_size_request(156, 8);
    bar.set_halign(Align::Center);
    bar.set_valign(Align::Center);
    bar.set_margin_top(250);

    let start = Instant::now();
    let duration_secs = 2.4_f64;
    bar.connect_draw(move |_, cr| {
        let raw_t = if preferences::reduced_motion() {
            1.0
        } else {
            (start.elapsed().as_secs_f64() / duration_secs).clamp(0.0, 1.0)
        };
        let t = ease_out_cubic(raw_t);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_width(5.0);

        // Background track (150px wide, #6c6c6c66)
        cr.set_source_rgba(0x6C as f64 / 255.0, 0x6C as f64 / 255.0, 0x6C as f64 / 255.0, 0.40);
        cr.move_to(3.0, 4.0);
        cr.line_to(153.0, 4.0);
        let _ = cr.stroke();

        // Foreground progress fill (15px -> 150px, #ffffff)
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.move_to(3.0, 4.0);
        cr.line_to(3.0 + 15.0 + 135.0 * t, 4.0);
        let _ = cr.stroke();
        glib::Propagation::Stop
    });
    bar.add_tick_callback(move |w, _| {
        w.queue_draw();
        if preferences::reduced_motion() || start.elapsed().as_secs_f64() >= duration_secs {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
    stage.add_overlay(&bar);
}
