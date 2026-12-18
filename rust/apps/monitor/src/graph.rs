//! Smooth Cairo spline/area graph widget with subtle gradient fill, gridlines,
//! and spring-interpolated latest sample updates.

use finn_ui::{
    glass::rounded_rect_path,
    preferences,
    spring::{Spring, SpringController},
};
use gtk::{cairo, glib, prelude::*, DrawingArea};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone)]
pub struct SplineGraph {
    area: DrawingArea,
    samples: Rc<RefCell<Vec<f64>>>,
    auto_scale: bool,
    spring: SpringController,
}

impl SplineGraph {
    pub fn new(color: (f64, f64, f64), max_scale: f64, auto_scale: bool, min_h: i32) -> Self {
        let area = DrawingArea::new();
        area.set_size_request(180, min_h);
        area.set_hexpand(true);
        area.set_vexpand(true);

        let samples = Rc::new(RefCell::new(vec![0.0; 60]));
        let max_cell = Rc::new(RefCell::new(max_scale.max(1.0)));
        let interp = Rc::new(RefCell::new(0.0_f64));

        let s_draw = samples.clone();
        let m_draw = max_cell.clone();
        let i_draw = interp.clone();
        area.connect_draw(move |w, cr| {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            if width <= 4.0 || height <= 4.0 {
                return glib::Propagation::Proceed;
            }
            let dark = preferences::is_dark();

            rounded_rect_path(cr, 0.5, 0.5, width - 1.0, height - 1.0, 6.0);
            cr.save().ok();
            cr.clip();

            // Subtle horizontal gridlines.
            cr.set_line_width(0.6);
            if dark {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.08);
            } else {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.06);
            }
            for step in 1..4 {
                let y = height * (f64::from(step) / 4.0);
                cr.move_to(0.0, y);
                cr.line_to(width, y);
                let _ = cr.stroke();
            }

            let data = s_draw.borrow();
            let n = data.len();
            if n >= 2 {
                let peak = if auto_scale {
                    data.iter().copied().fold(10.0_f64, f64::max) * 1.15
                } else {
                    *m_draw.borrow()
                };
                let max_v = peak.max(1.0);
                let pad_top = 6.0;
                let usable_h = (height - pad_top).max(1.0);
                let step_x = width / (n - 1) as f64;

                let mut pts = Vec::with_capacity(n);
                for (idx, &raw) in data.iter().enumerate() {
                    let val = if idx == n - 1 {
                        *i_draw.borrow()
                    } else {
                        raw
                    };
                    let frac = (val / max_v).clamp(0.0, 1.0);
                    pts.push((idx as f64 * step_x, height - frac * usable_h));
                }

                // Cubic Catmull-Rom-ish smooth curve via midpoint Bézier control points.
                let build_curve = |cr: &cairo::Context| {
                    cr.move_to(pts[0].0, pts[0].1);
                    for i in 0..(pts.len() - 1) {
                        let (x0, y0) = pts[i];
                        let (x1, y1) = pts[i + 1];
                        let cx = (x0 + x1) * 0.5;
                        cr.curve_to(cx, y0, cx, y1, x1, y1);
                    }
                };

                // Area gradient fill.
                build_curve(cr);
                cr.line_to(width, height);
                cr.line_to(0.0, height);
                cr.close_path();
                let grad = cairo::LinearGradient::new(0.0, 0.0, 0.0, height);
                grad.add_color_stop_rgba(0.0, color.0, color.1, color.2, if dark { 0.34 } else { 0.24 });
                grad.add_color_stop_rgba(1.0, color.0, color.1, color.2, 0.02);
                let _ = cr.set_source(&grad);
                let _ = cr.fill();

                // Crisp spline stroke.
                build_curve(cr);
                cr.set_line_width(1.9);
                cr.set_source_rgba(color.0, color.1, color.2, 0.95);
                let _ = cr.stroke();
            }

            cr.restore().ok();
            glib::Propagation::Proceed
        });
        preferences::repaint_on_change(&area);

        let i_anim = interp.clone();
        let weak_a = area.downgrade();
        let spring = SpringController::new(&area, Spring::surface_open(0.0), move |v| {
            *i_anim.borrow_mut() = v;
            if let Some(a) = weak_a.upgrade() {
                a.queue_draw();
            }
        });

        Self {
            area,
            samples,
            auto_scale,
            spring,
        }
    }

    pub fn widget(&self) -> &DrawingArea {
        &self.area
    }

    pub fn set_samples(&self, data: &[f64]) {
        if let Some(&latest) = data.last() {
            *self.samples.borrow_mut() = data.to_vec();
            self.spring.set_target(latest);
            if !self.auto_scale {
                self.area.queue_draw();
            }
        }
    }
}
