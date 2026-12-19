//! 1:1 Figma glass surfaces, interactive controls, notification cards, and blur IPC publisher.
//!
//! All custom surfaces subscribe to [`crate::preferences`] for live dark/light and
//! accent updates, rasterize icons in-process via [`crate::media`], and drive
//! tactile transitions on the GDK frame clock via [`crate::spring`].

use crate::{
    media, preferences,
    spring::{Spring, SpringController},
};
use gtk::{
    atk, cairo, gdk, gdk_pixbuf::Pixbuf, glib, prelude::*, Align, Box, DrawingArea, EventBox,
    Image, Label, Orientation, Overlay, Widget, Window, WindowType,
};
use std::{
    cell::{Cell, RefCell},
    f64::consts::FRAC_PI_2,
    fs,
    io::{self, Write},
    path::PathBuf,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const ICON_EXPAND_SVG: &[u8] = include_bytes!("../assets/Expand.svg");
const ICON_MINIMISE_SVG: &[u8] = include_bytes!("../assets/Minimise.svg");
const ICON_CLOSE_SVG: &[u8] = include_bytes!("../assets/X.svg");
const ICON_VOLUME_MIN_SVG: &[u8] = include_bytes!("../icons/volume-min.svg");
const ICON_VOLUME_MAX_SVG: &[u8] = include_bytes!("../icons/volume-max.svg");

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Traces a clamped rounded-rectangle path on `cr`.
pub fn rounded_rect_path(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, radius: f64) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let r = radius.clamp(0.0, (w.min(h) * 0.5).max(0.0));
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, std::f64::consts::PI);
    cr.arc(x + r, y + r, r, std::f64::consts::PI, 3.0 * FRAC_PI_2);
    cr.close_path();
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn rgba_lerp(
    a: (f64, f64, f64, f64),
    b: (f64, f64, f64, f64),
    t: f64,
) -> (f64, f64, f64, f64) {
    let k = t.clamp(0.0, 1.0);
    (
        lerp(a.0, b.0, k),
        lerp(a.1, b.1, k),
        lerp(a.2, b.2, k),
        lerp(a.3, b.3, k),
    )
}

fn apply_rgba_visual(win: &Window) {
    if let Some(screen) = gtk::prelude::GtkWindowExt::screen(win) {
        if let Some(visual) = screen.rgba_visual() {
            win.set_visual(Some(&visual));
        }
    }
}

fn glass_surface_colors(dark: bool, tint_alpha: f64) -> ((f64, f64, f64, f64), (f64, f64, f64, f64), (f64, f64, f64, f64)) {
    let a = tint_alpha.clamp(0.0, 1.0);
    if dark {
        (
            (17.0 / 255.0, 21.0 / 255.0, 30.0 / 255.0, a),
            (1.0, 1.0, 1.0, 0.12),
            (1.0, 1.0, 1.0, 0.13),
        )
    } else {
        (
            (1.0, 1.0, 1.0, a),
            (1.0, 1.0, 1.0, 0.52),
            (0.0, 0.0, 0.0, 0.06),
        )
    }
}

fn detect_resize_edge(win: &Window, x: f64, y: f64, border: f64) -> Option<gdk::WindowEdge> {
    let is_fullscreen = win
        .window()
        .is_some_and(|w| w.state().contains(gdk::WindowState::FULLSCREEN));
    if win.is_maximized() || is_fullscreen {
        return None;
    }
    let w = f64::from(win.allocated_width());
    let h = f64::from(win.allocated_height());
    let left = x < border;
    let right = x >= w - border;
    let top = y < border;
    let bottom = y >= h - border;
    match (top, bottom, left, right) {
        (true, _, true, _) => Some(gdk::WindowEdge::NorthWest),
        (true, _, _, true) => Some(gdk::WindowEdge::NorthEast),
        (_, true, true, _) => Some(gdk::WindowEdge::SouthWest),
        (_, true, _, true) => Some(gdk::WindowEdge::SouthEast),
        (true, _, _, _) => Some(gdk::WindowEdge::North),
        (_, true, _, _) => Some(gdk::WindowEdge::South),
        (_, _, true, _) => Some(gdk::WindowEdge::West),
        (_, _, _, true) => Some(gdk::WindowEdge::East),
        _ => None,
    }
}

fn cursor_name_for_edge(edge: Option<gdk::WindowEdge>) -> &'static str {
    match edge {
        Some(gdk::WindowEdge::NorthWest) => "nw-resize",
        Some(gdk::WindowEdge::NorthEast) => "ne-resize",
        Some(gdk::WindowEdge::SouthWest) => "sw-resize",
        Some(gdk::WindowEdge::SouthEast) => "se-resize",
        Some(gdk::WindowEdge::North) => "n-resize",
        Some(gdk::WindowEdge::South) => "s-resize",
        Some(gdk::WindowEdge::West) => "w-resize",
        Some(gdk::WindowEdge::East) => "e-resize",
        _ => "default",
    }
}

/// Frameless RGBA top-level window with clipped frosted surface, top bevel, hairline border,
/// edge resize, and live dark/light theme updates.
#[derive(Clone)]
pub struct GlassWindow {
    window: Window,
    content: Box,
    radius: Rc<Cell<f64>>,
    tint_alpha: Rc<Cell<f64>>,
    shadow_margin: Rc<Cell<i32>>,
}

impl GlassWindow {
    /// Creates an undecorated RGBA glass window (`radius` defaults to `12.0` in Figma `20:98`).
    pub fn new(title: &str, width: i32, height: i32, radius: f64) -> Self {
        let window = Window::new(WindowType::Toplevel);
        window.set_title(title);
        window.set_default_size(width, height);
        window.set_decorated(false);
        window.set_app_paintable(true);
        apply_rgba_visual(&window);
        window.connect_screen_changed(|w, _| apply_rgba_visual(w));
        crate::style(&window, "glass-window");

        let radius_cell = Rc::new(Cell::new(radius.max(0.0)));
        let tint_alpha = Rc::new(Cell::new(0.70_f64)); // Figma #ffffffb2
        let shadow_margin = Rc::new(Cell::new(0));

        let content = Box::new(Orientation::Vertical, 0);
        window.add(&content);

        let r_draw = radius_cell.clone();
        let a_draw = tint_alpha.clone();
        let m_draw = shadow_margin.clone();
        window.connect_draw(move |win, cr| {
            let w = f64::from(win.allocated_width());
            let h = f64::from(win.allocated_height());
            if w <= 0.0 || h <= 0.0 {
                return glib::Propagation::Proceed;
            }
            let dark = preferences::is_dark();
            let rad = if win.is_maximized() { 0.0 } else { r_draw.get() };
            let m = if win.is_maximized() {
                0.0
            } else {
                f64::from(m_draw.get().max(0))
            };
            let (sx, sy, sw, sh) = (m, m, (w - 2.0 * m).max(0.0), (h - 2.0 * m).max(0.0));

            // Clear with Operator::Source so finn-comp sees transparent corners and enables backdrop blur.
            cr.save().ok();
            cr.set_operator(cairo::Operator::Source);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();

            if m > 0.5 && sw > 1.0 && sh > 1.0 {
                let rings = 6;
                for i in 0..rings {
                    let frac = (rings - i) as f64 / rings as f64;
                    let spread = m * frac;
                    let alpha = if dark { 0.028 } else { 0.012 } * (1.0 - frac * 0.65);
                    rounded_rect_path(
                        cr,
                        sx - spread,
                        sy - spread + (2.0 * frac),
                        sw + 2.0 * spread,
                        sh + 2.0 * spread,
                        rad + spread,
                    );
                    cr.set_source_rgba(0.0, 0.0, 0.0, alpha);
                    let _ = cr.fill();
                }
            }

            if sw <= 1.0 || sh <= 1.0 {
                return glib::Propagation::Proceed;
            }

            let alpha_base = if dark {
                (a_draw.get() + 0.02).min(0.96)
            } else {
                a_draw.get()
            };
            let (fill, bevel, border) = glass_surface_colors(dark, alpha_base);

            cr.save().ok();
            rounded_rect_path(cr, sx, sy, sw, sh, rad);
            cr.clip();

            // Translucent frosted glass base fill.
            cr.set_source_rgba(fill.0, fill.1, fill.2, fill.3);
            let _ = cr.paint();

            // Subtle top highlight bevel for crisp glass depth.
            let bevel_h = sh.min(28.0);
            let grad = cairo::LinearGradient::new(sx, sy, sx, sy + bevel_h);
            grad.add_color_stop_rgba(0.0, bevel.0, bevel.1, bevel.2, bevel.3 * 0.5);
            grad.add_color_stop_rgba(1.0, bevel.0, bevel.1, bevel.2, 0.0);
            let _ = cr.set_source(&grad);
            cr.rectangle(sx, sy, sw, bevel_h);
            let _ = cr.fill();
            cr.restore().ok();

            // Inner hairline glass border.
            rounded_rect_path(
                cr,
                sx + 0.5,
                sy + 0.5,
                (sw - 1.0).max(0.0),
                (sh - 1.0).max(0.0),
                (rad - 0.5).max(0.0),
            );
            cr.set_line_width(1.0);
            cr.set_source_rgba(border.0, border.1, border.2, border.3);
            let _ = cr.stroke();

            glib::Propagation::Proceed
        });

        // Edge-resize support directly on the frameless window.
        let m_resize = shadow_margin.clone();
        window.add_events(
            gdk::EventMask::POINTER_MOTION_MASK | gdk::EventMask::BUTTON_PRESS_MASK,
        );
        window.connect_motion_notify_event(move |win, ev| {
            let border = f64::from(m_resize.get().max(0)) + 6.0;
            let (x, y) = ev.position();
            let edge = detect_resize_edge(win, x, y, border);
            if let Some(gdk_win) = win.window() {
                let display = gdk_win.display();
                let cursor = gdk::Cursor::from_name(&display, cursor_name_for_edge(edge));
                gdk_win.set_cursor(cursor.as_ref());
            }
            glib::Propagation::Proceed
        });

        let m_press = shadow_margin.clone();
        window.connect_button_press_event(move |win, ev| {
            if ev.button() == 1 {
                let border = f64::from(m_press.get().max(0)) + 6.0;
                let (x, y) = ev.position();
                if let Some(edge) = detect_resize_edge(win, x, y, border) {
                    let (rx, ry) = ev.root();
                    win.begin_resize_drag(edge, 1, rx as i32, ry as i32, ev.time());
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });

        preferences::repaint_on_change(&window);

        Self {
            window,
            content,
            radius: radius_cell,
            tint_alpha,
            shadow_margin,
        }
    }

    /// Returns the underlying `gtk::Window`.
    pub fn window(&self) -> &Window {
        &self.window
    }

    /// Consumes the wrapper and returns the underlying `gtk::Window`.
    pub fn into_window(self) -> Window {
        self.window
    }

    /// Returns the inner vertical content box.
    pub fn content_area(&self) -> &Box {
        &self.content
    }

    /// Replaces the content area's children with `child`.
    pub fn set_child(&self, child: &impl IsA<Widget>) {
        for existing in self.content.children() {
            self.content.remove(&existing);
        }
        self.content.pack_start(child, true, true, 0);
    }

    /// Updates the clipped corner radius and redraws.
    pub fn set_radius(&self, radius: f64) {
        self.radius.set(radius.max(0.0));
        self.window.queue_draw();
    }

    /// Updates the glass surface tint opacity (`0.0..=1.0`).
    pub fn set_tint_alpha(&self, alpha: f64) {
        self.tint_alpha.set(alpha.clamp(0.0, 1.0));
        self.window.queue_draw();
    }

    /// Sets an optional transparent outer margin for a soft drop shadow (default `0`).
    pub fn set_shadow_margin(&self, margin: i32) {
        let clamped = margin.max(0);
        self.shadow_margin.set(clamped);
        self.content.set_margin_top(clamped);
        self.content.set_margin_bottom(clamped);
        self.content.set_margin_start(clamped);
        self.content.set_margin_end(clamped);
        self.window.queue_draw();
    }

    /// Displays the window and all child widgets (RGBA visual is already installed).
    pub fn show_all(&self) {
        apply_rgba_visual(&self.window);
        self.window.show_all();
    }

    /// Makes any widget draggable to move `win`, with double-click maximize/restore.
    pub fn attach_drag_handle(win: &Window, handle: &impl IsA<Widget>) {
        handle.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
        let weak = win.downgrade();
        handle.connect_button_press_event(move |_, ev| {
            if ev.button() != 1 {
                return glib::Propagation::Proceed;
            }
            let Some(w) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if ev.event_type() == gdk::EventType::DoubleButtonPress {
                if w.is_maximized() {
                    w.unmaximize();
                } else {
                    w.maximize();
                }
                return glib::Propagation::Stop;
            }
            let (rx, ry) = ev.root();
            w.begin_move_drag(1, rx as i32, ry as i32, ev.time());
            glib::Propagation::Proceed
        });
    }
}

/// 1:1 Figma `20:106` window controls pill containing Expand, Minimise, and Close SVGs
/// with spring-animated hover/press wash.
#[derive(Clone)]
pub struct WindowControlsPill {
    root: Box,
}

impl WindowControlsPill {
    /// Creates the `88x28` translucent control pill bound to `win`.
    pub fn new(win: &Window) -> Self {
        let root = Box::new(Orientation::Horizontal, 0);
        root.set_size_request(88, 28);
        root.set_halign(Align::End);
        root.set_valign(Align::Center);
        root.set_app_paintable(true);
        crate::style(&root, "glass-window-controls");

        root.connect_draw(|w, cr| {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            if width <= 0.0 || height <= 0.0 {
                return glib::Propagation::Proceed;
            }
            let dark = preferences::is_dark();
            let (bg, border) = if dark {
                ((34.0 / 255.0, 39.0 / 255.0, 51.0 / 255.0, 0.85), (1.0, 1.0, 1.0, 0.095))
            } else {
                ((1.0, 1.0, 1.0, 0.92), (0.0, 0.0, 0.0, 0.051))
            };
            rounded_rect_path(cr, 0.5, 0.5, width - 1.0, height - 1.0, 6.0);
            cr.set_source_rgba(bg.0, bg.1, bg.2, bg.3);
            let _ = cr.fill_preserve();
            cr.set_line_width(0.5);
            cr.set_source_rgba(border.0, border.1, border.2, border.3);
            let _ = cr.stroke();
            glib::Propagation::Proceed
        });
        preferences::repaint_on_change(&root);

        for (id, tooltip, svg) in [
            ("expand", "Maximize", ICON_EXPAND_SVG),
            ("minimise", "Minimize", ICON_MINIMISE_SVG),
            ("close", "Close", ICON_CLOSE_SVG),
        ] {
            let btn = DrawingArea::new();
            btn.set_size_request(28, 26);
            btn.set_margin_top(1);
            btn.set_margin_bottom(1);
            btn.set_can_focus(true);
            btn.set_tooltip_text(Some(tooltip));
            if let Some(acc) = btn.accessible() {
                acc.set_role(atk::Role::PushButton);
                acc.set_name(tooltip);
            }
            btn.add_events(
                gdk::EventMask::ENTER_NOTIFY_MASK
                    | gdk::EventMask::LEAVE_NOTIFY_MASK
                    | gdk::EventMask::BUTTON_PRESS_MASK
                    | gdk::EventMask::BUTTON_RELEASE_MASK,
            );

            let wash = Rc::new(Cell::new(0.0f64));
            let hovered = Rc::new(Cell::new(false));
            let wash_draw = wash.clone();
            btn.connect_draw(move |w, cr| {
                let width = f64::from(w.allocated_width());
                let height = f64::from(w.allocated_height());
                let dark = preferences::is_dark();
                let t = wash_draw.get().clamp(0.0, 1.5);
                if t > 0.002 {
                    rounded_rect_path(cr, 2.0, 2.0, (width - 4.0).max(0.0), (height - 4.0).max(0.0), 4.5);
                    if id == "close" {
                        cr.set_source_rgba(220.0 / 255.0, 38.0 / 255.0, 38.0 / 255.0, 0.14 * t);
                    } else if dark {
                        cr.set_source_rgba(1.0, 1.0, 1.0, 0.12 * t);
                    } else {
                        cr.set_source_rgba(0.0, 0.0, 0.0, 0.065 * t);
                    }
                    let _ = cr.fill();
                }
                let scale = w.scale_factor().max(1);
                let icon_px = 14u32;
                let tint = if dark { (245, 247, 250, 255) } else { (0, 0, 0, 255) };
                if let Some(pb) = media::render_svg_bytes_tinted_cached(id, svg, icon_px, icon_px, scale, tint) {
                    let ox = (width - f64::from(icon_px)) * 0.5;
                    let oy = (height - f64::from(icon_px)) * 0.5;
                    cr.save().ok();
                    cr.translate(ox, oy);
                    cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
                    cr.set_source_pixbuf(&pb, 0.0, 0.0);
                    let _ = cr.paint();
                    cr.restore().ok();
                }
                glib::Propagation::Proceed
            });

            let wash_anim = wash.clone();
            let weak_btn = btn.downgrade();
            let spring = SpringController::new(&btn, Spring::hover(0.0), move |val| {
                wash_anim.set(val);
                if let Some(b) = weak_btn.upgrade() {
                    b.queue_draw();
                }
            });

            let s_enter = spring.clone();
            let h_enter = hovered.clone();
            btn.connect_enter_notify_event(move |_, _| {
                h_enter.set(true);
                s_enter.set_target(1.0);
                glib::Propagation::Proceed
            });

            let s_leave = spring.clone();
            let h_leave = hovered.clone();
            btn.connect_leave_notify_event(move |_, _| {
                h_leave.set(false);
                s_leave.set_target(0.0);
                glib::Propagation::Proceed
            });

            let s_press = spring.clone();
            btn.connect_button_press_event(move |_, ev| {
                if ev.button() == 1 {
                    s_press.set_target(1.45);
                }
                glib::Propagation::Stop
            });

            let weak_win = win.downgrade();
            let s_rel = spring.clone();
            let h_rel = hovered.clone();
            btn.connect_button_release_event(move |w, ev| {
                s_rel.set_target(if h_rel.get() { 1.0 } else { 0.0 });
                let (x, y) = ev.position();
                let inside = x >= 0.0
                    && y >= 0.0
                    && x <= f64::from(w.allocated_width())
                    && y <= f64::from(w.allocated_height());
                if ev.button() == 1 && inside {
                    if let Some(target_win) = weak_win.upgrade() {
                        trigger_window_action(&target_win, id);
                    }
                }
                glib::Propagation::Stop
            });

            let weak_key_win = win.downgrade();
            btn.connect_key_press_event(move |_, ev| {
                if matches!(
                    ev.keyval(),
                    gdk::keys::constants::space
                        | gdk::keys::constants::Return
                        | gdk::keys::constants::KP_Enter
                ) {
                    if let Some(target_win) = weak_key_win.upgrade() {
                        trigger_window_action(&target_win, id);
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });

            preferences::repaint_on_change(&btn);
            root.pack_start(&btn, true, true, 0);
        }

        root.set_margin_start(2);
        root.set_margin_end(2);
        Self { root }
    }

    /// Returns the pill container widget.
    pub fn widget(&self) -> &Box {
        &self.root
    }
}

fn trigger_window_action(win: &Window, action: &str) {
    match action {
        "close" => win.close(),
        "minimise" => win.iconify(),
        _ if win.is_maximized() => win.unmaximize(),
        _ => win.maximize(),
    }
}

/// Frosted translucent sidebar matching Figma `21:131` (default `250px` wide) with a `1px` right divider.
#[derive(Clone)]
pub struct GlassSidebar {
    root: Box,
}

impl GlassSidebar {
    /// Creates a glass sidebar of fixed requested width (e.g. `250` for Settings, `220` for Files).
    pub fn new(width: i32) -> Self {
        let root = Box::new(Orientation::Vertical, 0);
        root.set_width_request(width.max(120));
        root.set_app_paintable(true);
        crate::style(&root, "glass-sidebar");

        root.connect_draw(|w, cr| {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            if width <= 0.0 || height <= 0.0 {
                return glib::Propagation::Proceed;
            }
            let dark = preferences::is_dark();
            if dark {
                cr.set_source_rgba(11.0 / 255.0, 13.0 / 255.0, 18.0 / 255.0, 0.34);
            } else {
                cr.set_source_rgba(251.0 / 255.0, 251.0 / 255.0, 253.0 / 255.0, 0.36);
            }
            cr.rectangle(0.0, 0.0, width, height);
            let _ = cr.fill();

            if dark {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.10);
            } else {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.08);
            }
            cr.set_line_width(1.0);
            cr.move_to(width - 0.5, 0.0);
            cr.line_to(width - 0.5, height);
            let _ = cr.stroke();
            glib::Propagation::Proceed
        });
        preferences::repaint_on_change(&root);
        Self { root }
    }

    /// Convenience constructor using the Figma Settings width (`250px`).
    pub fn settings() -> Self {
        Self::new(250)
    }

    /// Returns the sidebar container widget.
    pub fn widget(&self) -> &Box {
        &self.root
    }

    /// Adds a widget to the top of the sidebar.
    pub fn add(&self, child: &impl IsA<Widget>) {
        self.root.pack_start(child, false, false, 0);
    }

    /// Adjusts the sidebar width request.
    pub fn set_width(&self, width: i32) {
        self.root.set_width_request(width.max(120));
    }
}

/// Rounded surface card matching Figma `25:136` (`radius: 6px`, `0.5px` hairline border).
#[derive(Clone)]
pub struct GlassCard {
    root: Box,
    radius: Rc<Cell<f64>>,
}

impl Default for GlassCard {
    fn default() -> Self {
        Self::new()
    }
}

impl GlassCard {
    /// Creates a glass card with default `6px` radius.
    pub fn new() -> Self {
        Self::with_radius(6.0)
    }

    /// Creates a glass card with a custom corner radius.
    pub fn with_radius(radius: f64) -> Self {
        let root = Box::new(Orientation::Vertical, 6);
        root.set_app_paintable(true);
        root.set_margin_top(0);
        root.set_margin_bottom(0);
        crate::style(&root, "glass-card");
        let rad = Rc::new(Cell::new(radius.max(0.0)));
        let rad_draw = rad.clone();
        root.connect_draw(move |w, cr| {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            if width <= 0.0 || height <= 0.0 {
                return glib::Propagation::Proceed;
            }
            let dark = preferences::is_dark();
            let (fill, border) = if dark {
                ((23.0 / 255.0, 27.0 / 255.0, 36.0 / 255.0, 0.94), (1.0, 1.0, 1.0, 0.095))
            } else {
                ((1.0, 1.0, 1.0, 0.96), (0.0, 0.0, 0.0, 0.051))
            };
            rounded_rect_path(cr, 0.5, 0.5, width - 1.0, height - 1.0, rad_draw.get());
            cr.set_source_rgba(fill.0, fill.1, fill.2, fill.3);
            let _ = cr.fill_preserve();
            cr.set_line_width(0.5);
            cr.set_source_rgba(border.0, border.1, border.2, border.3);
            let _ = cr.stroke();
            glib::Propagation::Proceed
        });
        preferences::repaint_on_change(&root);
        Self { root, radius: rad }
    }

    /// Returns the card container widget.
    pub fn widget(&self) -> &Box {
        &self.root
    }

    /// Updates the card corner radius.
    pub fn set_radius(&self, radius: f64) {
        self.radius.set(radius.max(0.0));
        self.root.queue_draw();
    }

    /// Adds a child widget inside the card.
    pub fn add(&self, child: &impl IsA<Widget>) {
        self.root.add(child);
    }
}

/// 1:1 Figma `20:98` (`25:145`) hero gradient card (`#FFFFFF -> #EBFFDF` light, `#171B24 -> #15221B` dark).
#[derive(Clone)]
pub struct GlassHeroCard {
    root: Box,
    radius: Rc<Cell<f64>>,
}

impl Default for GlassHeroCard {
    fn default() -> Self {
        Self::new()
    }
}

impl GlassHeroCard {
    /// Creates the hero card with Figma's `6px` radius and gradient.
    pub fn new() -> Self {
        let root = Box::new(Orientation::Vertical, 8);
        root.set_app_paintable(true);
        crate::style(&root, "glass-hero-card");
        let radius = Rc::new(Cell::new(6.0));
        let rad_draw = radius.clone();
        root.connect_draw(move |w, cr| {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            if width <= 0.0 || height <= 0.0 {
                return glib::Propagation::Proceed;
            }
            let dark = preferences::is_dark();
            let grad = cairo::LinearGradient::new(0.0, 0.0, 0.0, height);
            if dark {
                grad.add_color_stop_rgba(0.0, 0x17 as f64 / 255.0, 0x1B as f64 / 255.0, 0x24 as f64 / 255.0, 0.96);
                grad.add_color_stop_rgba(1.0, 0x15 as f64 / 255.0, 0x22 as f64 / 255.0, 0x1B as f64 / 255.0, 0.96);
            } else {
                grad.add_color_stop_rgba(0.0, 1.0, 1.0, 1.0, 0.98);
                grad.add_color_stop_rgba(1.0, 0xEB as f64 / 255.0, 1.0, 0xDF as f64 / 255.0, 0.98);
            }
            rounded_rect_path(cr, 0.5, 0.5, width - 1.0, height - 1.0, rad_draw.get());
            let _ = cr.set_source(&grad);
            let _ = cr.fill_preserve();
            cr.set_line_width(0.5);
            if dark {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.095);
            } else {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.051);
            }
            let _ = cr.stroke();
            glib::Propagation::Proceed
        });
        preferences::repaint_on_change(&root);
        Self { root, radius }
    }

    /// Returns the hero card container widget.
    pub fn widget(&self) -> &Box {
        &self.root
    }

    /// Updates the corner radius.
    pub fn set_radius(&self, radius: f64) {
        self.radius.set(radius.max(0.0));
        self.root.queue_draw();
    }

    /// Appends a child widget to the hero card.
    pub fn add(&self, child: &impl IsA<Widget>) {
        self.root.add(child);
    }
}

/// Hairline-separated grouped row surface matching Figma `71:54` (`Settings - Sound`).
#[derive(Clone)]
pub struct GlassRowGroup {
    root: Box,
    radius: Rc<Cell<f64>>,
}

impl Default for GlassRowGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl GlassRowGroup {
    /// Creates a row group with Figma's `6px` corner radius.
    pub fn new() -> Self {
        Self::with_radius(6.0)
    }

    /// Creates a row group with a custom corner radius (e.g. `6.0` or `8.0`).
    pub fn with_radius(radius: f64) -> Self {
        let root = Box::new(Orientation::Vertical, 0);
        root.set_app_paintable(true);
        crate::style(&root, "glass-row-group");
        let rad = Rc::new(Cell::new(radius.max(0.0)));
        let rad_draw = rad.clone();
        root.connect_draw(move |w, cr| {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            if width <= 0.0 || height <= 0.0 {
                return glib::Propagation::Proceed;
            }
            let dark = preferences::is_dark();
            let (fill, border, sep) = if dark {
                (
                    (23.0 / 255.0, 27.0 / 255.0, 36.0 / 255.0, 0.94),
                    (1.0, 1.0, 1.0, 0.095),
                    (1.0, 1.0, 1.0, 0.08),
                )
            } else {
                (
                    (1.0, 1.0, 1.0, 0.98),
                    (0.0, 0.0, 0.0, 0.051),
                    (0.0, 0.0, 0.0, 0.06),
                )
            };
            rounded_rect_path(cr, 0.5, 0.5, width - 1.0, height - 1.0, rad_draw.get());
            cr.set_source_rgba(fill.0, fill.1, fill.2, fill.3);
            let _ = cr.fill_preserve();
            cr.set_line_width(0.5);
            cr.set_source_rgba(border.0, border.1, border.2, border.3);
            let _ = cr.stroke();

            if let Ok(container) = w.clone().downcast::<Box>() {
                let children: Vec<_> = container
                    .children()
                    .into_iter()
                    .filter(|c| c.is_visible())
                    .collect();
                cr.set_line_width(0.5);
                cr.set_source_rgba(sep.0, sep.1, sep.2, sep.3);
                for child in children.iter().skip(1) {
                    let y = f64::from(child.allocation().y()) - 0.25;
                    if y > 1.0 && y < height - 1.0 {
                        cr.move_to(10.0, y);
                        cr.line_to((width - 10.0).max(10.0), y);
                        let _ = cr.stroke();
                    }
                }
            }
            glib::Propagation::Proceed
        });
        preferences::repaint_on_change(&root);
        Self { root, radius: rad }
    }

    /// Appends a row widget inside the group with balanced vertical padding.
    pub fn add_row(&self, child: &impl IsA<Widget>) {
        child.set_margin_start(12);
        child.set_margin_end(12);
        child.set_margin_top(6);
        child.set_margin_bottom(6);
        self.root.pack_start(child, false, false, 0);
        self.root.queue_draw();
    }

    /// Returns the group container widget.
    pub fn widget(&self) -> &Box {
        &self.root
    }

    /// Updates the outer corner radius.
    pub fn set_radius(&self, radius: f64) {
        self.radius.set(radius.max(0.0));
        self.root.queue_draw();
    }
}

/// Custom Cairo-drawn animated pill toggle matching Figma `71:350` (`30x18`).
#[derive(Clone)]
pub struct GlassSwitch {
    area: DrawingArea,
    active: Rc<Cell<bool>>,
    progress: Rc<Cell<f64>>,
    spring: SpringController,
    on_changed: Rc<RefCell<Option<Rc<dyn Fn(bool)>>>>,
}

impl GlassSwitch {
    /// Creates a spring-animated switch initialized to `initial`.
    pub fn new(initial: bool) -> Self {
        let area = DrawingArea::new();
        area.set_size_request(30, 18);
        area.set_halign(Align::Center);
        area.set_valign(Align::Center);
        area.set_can_focus(true);
        if let Some(acc) = area.accessible() {
            acc.set_role(atk::Role::ToggleButton);
            acc.set_name("Toggle switch");
        }
        area.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);

        let active = Rc::new(Cell::new(initial));
        let progress = Rc::new(Cell::new(if initial { 1.0_f64 } else { 0.0_f64 }));
        let pressed = Rc::new(Cell::new(false));
        let on_changed: Rc<RefCell<Option<Rc<dyn Fn(bool)>>>> = Rc::new(RefCell::new(None));

        let prog_draw = progress.clone();
        let press_draw = pressed.clone();
        area.connect_draw(move |w, cr| {
            let width = f64::from(w.allocated_width()).max(30.0);
            let height = f64::from(w.allocated_height()).max(18.0);
            let pill_h = 18.0f64.min(height);
            let pill_w = 30.0f64.min(width);
            let ox = (width - pill_w) * 0.5;
            let oy = (height - pill_h) * 0.5;
            let r = pill_h * 0.5;
            let t = prog_draw.get().clamp(0.0, 1.0);

            let inactive = (128.0 / 255.0, 128.0 / 255.0, 128.0 / 255.0, 0x40 as f64 / 255.0);
            let active_col = preferences::accent_rgba();
            let track = rgba_lerp(inactive, active_col, t);

            rounded_rect_path(cr, ox, oy, pill_w, pill_h, r);
            cr.set_source_rgba(track.0, track.1, track.2, track.3);
            let _ = cr.fill();

            // Thumb geometry: 14x14 inside 30x18 with 2px inset, gentle stretch on press.
            let pad = 2.0;
            let thumb_d = (pill_h - 2.0 * pad).max(4.0);
            let stretch = if press_draw.get() { 2.5 } else { 0.0 };
            let thumb_w = thumb_d + stretch;
            let travel = (pill_w - 2.0 * pad - thumb_w).max(0.0);
            let tx = ox + pad + travel * t;
            let ty = oy + pad;

            rounded_rect_path(cr, tx, ty + 0.75, thumb_w, thumb_d, thumb_d * 0.5);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.16);
            let _ = cr.fill();

            rounded_rect_path(cr, tx, ty, thumb_w, thumb_d, thumb_d * 0.5);
            cr.set_source_rgba(0xFC as f64 / 255.0, 0xFC as f64 / 255.0, 0xFC as f64 / 255.0, 1.0);
            let _ = cr.fill();

            if w.has_focus() {
                rounded_rect_path(cr, ox - 2.0, oy - 2.0, pill_w + 4.0, pill_h + 4.0, r + 2.0);
                cr.set_line_width(1.5);
                cr.set_source_rgba(active_col.0, active_col.1, active_col.2, 0.45);
                let _ = cr.stroke();
            }

            glib::Propagation::Proceed
        });

        let prog_anim = progress.clone();
        let weak_area = area.downgrade();
        let spring = SpringController::new(
            &area,
            Spring::control(if initial { 1.0 } else { 0.0 }),
            move |val| {
                prog_anim.set(val);
                if let Some(a) = weak_area.upgrade() {
                    a.queue_draw();
                }
            },
        );

        let sw = Self {
            area: area.clone(),
            active,
            progress,
            spring,
            on_changed,
        };

        let p_down = pressed.clone();
        area.connect_button_press_event(move |w, ev| {
            if ev.button() == 1 {
                p_down.set(true);
                w.grab_focus();
                w.queue_draw();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });

        let sw_rel = sw.clone();
        let p_up = pressed.clone();
        area.connect_button_release_event(move |w, ev| {
            if ev.button() == 1 {
                p_up.set(false);
                let (x, y) = ev.position();
                let inside = x >= 0.0
                    && y >= 0.0
                    && x <= f64::from(w.allocated_width())
                    && y <= f64::from(w.allocated_height());
                if inside {
                    sw_rel.toggle();
                } else {
                    w.queue_draw();
                }
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });

        let sw_key = sw.clone();
        area.connect_key_press_event(move |_, ev| {
            if matches!(
                ev.keyval(),
                gdk::keys::constants::space
                    | gdk::keys::constants::Return
                    | gdk::keys::constants::KP_Enter
            ) {
                sw_key.toggle();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });

        preferences::repaint_on_change(&area);
        sw
    }

    fn toggle(&self) {
        let next = !self.active.get();
        self.active.set(next);
        self.spring.set_target(if next { 1.0 } else { 0.0 });
        self.emit_changed(next);
    }

    fn emit_changed(&self, value: bool) {
        let cb = self.on_changed.borrow().clone();
        if let Some(f) = cb {
            f(value);
        }
    }

    /// Returns the switch drawing area widget.
    pub fn widget(&self) -> &DrawingArea {
        &self.area
    }

    /// Returns the logical active state.
    pub fn is_active(&self) -> bool {
        self.active.get()
    }

    /// Updates state immediately without firing `on_changed`.
    pub fn set_active(&self, active: bool) {
        self.active.set(active);
        let target = if active { 1.0 } else { 0.0 };
        self.progress.set(target);
        self.spring.snap_to(target);
    }

    /// Animates state transition without firing `on_changed`.
    pub fn set_active_animated(&self, active: bool) {
        self.active.set(active);
        self.spring.set_target(if active { 1.0 } else { 0.0 });
    }

    /// Registers a callback invoked when toggled by the user.
    pub fn on_changed(&self, cb: impl Fn(bool) + 'static) {
        *self.on_changed.borrow_mut() = Some(Rc::new(cb));
    }
}

/// Pill slider matching either Figma `11:19` Control Center (`new_pill`) or
/// Figma `71:54` Settings Sound alert slider (`new_volume`).
#[derive(Clone)]
pub struct GlassSlider {
    root: Widget,
    track: DrawingArea,
    min: Rc<Cell<f64>>,
    max: Rc<Cell<f64>>,
    value: Rc<Cell<f64>>,
    visual_frac: Rc<Cell<f64>>,
    spring: SpringController,
    on_changed: Rc<RefCell<Option<Rc<dyn Fn(f64)>>>>,
}

impl GlassSlider {
    /// 1:1 Figma `11:19` Control Center full-height pill slider with embedded left SVG icon.
    pub fn new_pill(icon_svg: &'static [u8], min: f64, max: f64, initial: f64) -> Self {
        Self::build_internal(Some(icon_svg), false, min, max, initial)
    }

    /// 1:1 Figma `11:19` variant accepting owned/borrowed runtime SVG bytes for the embedded icon.
    pub fn new_pill_with_svg(icon_svg: &[u8], min: f64, max: f64, initial: f64) -> Self {
        Self::build_internal_owned(Some(icon_svg.to_vec()), false, min, max, initial)
    }

    /// 1:1 Figma `71:54` Sound alert slider flanked by min/max speaker icons.
    pub fn new_volume(min: f64, max: f64, initial: f64) -> Self {
        Self::build_internal_owned(None, true, min, max, initial)
    }

    fn build_internal(
        icon_svg: Option<&'static [u8]>,
        volume_style: bool,
        min: f64,
        max: f64,
        initial: f64,
    ) -> Self {
        Self::build_internal_owned(icon_svg.map(|b| b.to_vec()), volume_style, min, max, initial)
    }

    fn build_internal_owned(
        icon_svg: Option<Vec<u8>>,
        volume_style: bool,
        min: f64,
        max: f64,
        initial: f64,
    ) -> Self {
        let (lo, hi) = if max > min { (min, max) } else { (min, min + 1.0) };
        let clamped = initial.clamp(lo, hi);
        let init_frac = ((clamped - lo) / (hi - lo)).clamp(0.0, 1.0);

        let track = DrawingArea::new();
        if volume_style {
            track.set_size_request(150, 18);
            track.set_hexpand(false);
        } else {
            track.set_size_request(180, 36);
            track.set_hexpand(true);
        }
        track.set_valign(Align::Center);
        track.set_can_focus(true);
        if let Some(acc) = track.accessible() {
            acc.set_role(atk::Role::Slider);
            acc.set_name(if volume_style { "Volume slider" } else { "Slider" });
        }
        track.add_events(
            gdk::EventMask::BUTTON_PRESS_MASK
                | gdk::EventMask::BUTTON_RELEASE_MASK
                | gdk::EventMask::POINTER_MOTION_MASK
                | gdk::EventMask::BUTTON1_MOTION_MASK,
        );

        let min_cell = Rc::new(Cell::new(lo));
        let max_cell = Rc::new(Cell::new(hi));
        let val_cell = Rc::new(Cell::new(clamped));
        let vis_frac = Rc::new(Cell::new(init_frac));
        let dragging = Rc::new(Cell::new(false));
        let on_changed: Rc<RefCell<Option<Rc<dyn Fn(f64)>>>> = Rc::new(RefCell::new(None));
        let icon_bytes = Rc::new(icon_svg);
        let icon_cache_id = format!("slider-icon-{}", TMP_SEQ.fetch_add(1, Ordering::Relaxed));

        let vf_draw = vis_frac.clone();
        let icon_draw = icon_bytes.clone();
        let icon_id_draw = icon_cache_id.clone();
        track.connect_draw(move |w, cr| {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            if width <= 0.0 || height <= 0.0 {
                return glib::Propagation::Proceed;
            }
            let dark = preferences::is_dark();
            let bar_h = if volume_style {
                18.0f64.min(height)
            } else {
                36.0f64.min(height)
            };
            let oy = (height - bar_h) * 0.5;
            let r = bar_h * 0.5;
            let f = vf_draw.get().clamp(0.0, 1.0);
            let fill_w = (width * f).clamp(0.0, width);

            // Track background matching Figma 17:24 (#00000080) and 71:341 (#00000033).
            cr.save().ok();
            rounded_rect_path(cr, 0.0, oy, width, bar_h, r);
            cr.clip();
            if volume_style {
                if dark {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
                } else {
                    cr.set_source_rgba(0.0, 0.0, 0.0, 0.20);
                }
            } else if dark {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.42);
            } else {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.50);
            }
            let _ = cr.paint();

            // Solid white fill bar clipped inside pill track.
            if fill_w > 0.5 {
                if volume_style {
                    rounded_rect_path(cr, 0.0, oy, fill_w.max(bar_h.min(width)), bar_h, r);
                    cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
                    let _ = cr.fill();
                } else {
                    cr.rectangle(0.0, oy, fill_w, bar_h);
                    cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
                    let _ = cr.fill();
                }
            }

            // Embedded left icon with dual-pass contrast clipping over fill vs track.
            if let Some(ref svg) = *icon_draw {
                let scale = w.scale_factor().max(1);
                let icon_px = 20u32;
                let ix = 9.0;
                let iy = oy + (bar_h - f64::from(icon_px)) * 0.5;
                if let Some(dark_pb) = media::render_svg_bytes_tinted_cached(
                    &icon_id_draw,
                    svg,
                    icon_px,
                    icon_px,
                    scale,
                    (15, 20, 26, 255),
                ) {
                    cr.save().ok();
                    cr.rectangle(0.0, oy, fill_w, bar_h);
                    cr.clip();
                    cr.translate(ix, iy);
                    cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
                    cr.set_source_pixbuf(&dark_pb, 0.0, 0.0);
                    let _ = cr.paint();
                    cr.restore().ok();
                }
                if let Some(light_pb) = media::render_svg_bytes_tinted_cached(
                    &icon_id_draw,
                    svg,
                    icon_px,
                    icon_px,
                    scale,
                    (255, 255, 255, 240),
                ) {
                    cr.save().ok();
                    cr.rectangle(fill_w, oy, (width - fill_w).max(0.0), bar_h);
                    cr.clip();
                    cr.translate(ix, iy);
                    cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
                    cr.set_source_pixbuf(&light_pb, 0.0, 0.0);
                    let _ = cr.paint();
                    cr.restore().ok();
                }
            }
            cr.restore().ok();

            if volume_style {
                rounded_rect_path(cr, 0.25, oy + 0.25, width - 0.5, bar_h - 0.5, r);
                cr.set_line_width(0.5);
                if dark {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.10);
                } else {
                    cr.set_source_rgba(0.0, 0.0, 0.0, 0.051);
                }
                let _ = cr.stroke();
            }

            if w.has_focus() {
                let accent = preferences::accent_rgba();
                rounded_rect_path(cr, -1.5, oy - 1.5, width + 3.0, bar_h + 3.0, r + 1.5);
                cr.set_line_width(1.5);
                cr.set_source_rgba(accent.0, accent.1, accent.2, 0.45);
                let _ = cr.stroke();
            }

            glib::Propagation::Proceed
        });

        let vf_anim = vis_frac.clone();
        let weak_track = track.downgrade();
        let spring = SpringController::new(&track, Spring::control(init_frac), move |val| {
            vf_anim.set(val);
            if let Some(t) = weak_track.upgrade() {
                t.queue_draw();
            }
        });

        let root: Widget = if volume_style {
            let row = Box::new(Orientation::Horizontal, 10);
            row.set_valign(Align::Center);
            let min_btn = speaker_button("vol-min", ICON_VOLUME_MIN_SVG, "Mute");
            let max_btn = speaker_button("vol-max", ICON_VOLUME_MAX_SVG, "Maximum volume");
            row.pack_start(&min_btn, false, false, 0);
            row.pack_start(&track, true, true, 0);
            row.pack_start(&max_btn, false, false, 0);

            let slider_min = Self {
                root: row.clone().upcast(),
                track: track.clone(),
                min: min_cell.clone(),
                max: max_cell.clone(),
                value: val_cell.clone(),
                visual_frac: vis_frac.clone(),
                spring: spring.clone(),
                on_changed: on_changed.clone(),
            };
            let slider_max = slider_min.clone();
            min_btn.connect_button_release_event(move |_, ev| {
                if ev.button() == 1 {
                    slider_min.set_value_and_emit(slider_min.min.get());
                }
                glib::Propagation::Stop
            });
            max_btn.connect_button_release_event(move |_, ev| {
                if ev.button() == 1 {
                    slider_max.set_value_and_emit(slider_max.max.get());
                }
                glib::Propagation::Stop
            });
            row.upcast()
        } else {
            track.clone().upcast()
        };

        let slider = Self {
            root,
            track: track.clone(),
            min: min_cell,
            max: max_cell,
            value: val_cell,
            visual_frac: vis_frac,
            spring,
            on_changed,
        };

        let s_press = slider.clone();
        let d_press = dragging.clone();
        track.connect_button_press_event(move |w, ev| {
            if ev.button() == 1 {
                w.grab_focus();
                d_press.set(true);
                let frac = (ev.position().0 / f64::from(w.allocated_width().max(1))).clamp(0.0, 1.0);
                s_press.set_frac_animated(frac, true);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });

        let s_move = slider.clone();
        let d_move = dragging.clone();
        track.connect_motion_notify_event(move |w, ev| {
            if d_move.get() {
                let frac = (ev.position().0 / f64::from(w.allocated_width().max(1))).clamp(0.0, 1.0);
                s_move.set_frac_direct(frac, true);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });

        let d_rel = dragging.clone();
        track.connect_button_release_event(move |_, ev| {
            if ev.button() == 1 {
                d_rel.set(false);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });

        let s_key = slider.clone();
        track.connect_key_press_event(move |_, ev| {
            let step = 0.05;
            let cur = s_key.current_frac();
            let next = match ev.keyval() {
                gdk::keys::constants::Left | gdk::keys::constants::Down => Some((cur - step).clamp(0.0, 1.0)),
                gdk::keys::constants::Right | gdk::keys::constants::Up => Some((cur + step).clamp(0.0, 1.0)),
                gdk::keys::constants::Home => Some(0.0),
                gdk::keys::constants::End => Some(1.0),
                _ => None,
            };
            if let Some(f) = next {
                s_key.set_frac_animated(f, true);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });

        preferences::repaint_on_change(&track);
        slider
    }

    fn current_frac(&self) -> f64 {
        let span = self.max.get() - self.min.get();
        if span <= 0.0 {
            0.0
        } else {
            ((self.value.get() - self.min.get()) / span).clamp(0.0, 1.0)
        }
    }

    fn set_frac_animated(&self, frac: f64, emit: bool) {
        let f = frac.clamp(0.0, 1.0);
        let val = self.min.get() + f * (self.max.get() - self.min.get());
        self.value.set(val);
        self.spring.set_target(f);
        if emit {
            self.emit_changed(val);
        }
    }

    fn set_frac_direct(&self, frac: f64, emit: bool) {
        let f = frac.clamp(0.0, 1.0);
        let val = self.min.get() + f * (self.max.get() - self.min.get());
        self.value.set(val);
        self.visual_frac.set(f);
        self.spring.snap_to(f);
        if emit {
            self.emit_changed(val);
        }
    }

    fn set_value_and_emit(&self, value: f64) {
        let val = value.clamp(self.min.get(), self.max.get());
        let span = self.max.get() - self.min.get();
        let frac = if span > 0.0 {
            (val - self.min.get()) / span
        } else {
            0.0
        };
        self.value.set(val);
        self.spring.set_target(frac);
        self.emit_changed(val);
    }

    fn emit_changed(&self, value: f64) {
        let cb = self.on_changed.borrow().clone();
        if let Some(f) = cb {
            f(value);
        }
    }

    /// Returns the root widget (`DrawingArea` for pill, horizontal `Box` for volume).
    pub fn widget(&self) -> &Widget {
        &self.root
    }

    /// Returns the interactive track drawing area.
    pub fn track(&self) -> &DrawingArea {
        &self.track
    }

    /// Returns the current slider value.
    pub fn value(&self) -> f64 {
        self.value.get()
    }

    /// Sets the value smoothly with spring interpolation without emitting `on_changed`.
    pub fn set_value(&self, value: f64) {
        let val = value.clamp(self.min.get(), self.max.get());
        let span = self.max.get() - self.min.get();
        let frac = if span > 0.0 {
            (val - self.min.get()) / span
        } else {
            0.0
        };
        self.value.set(val);
        self.spring.set_target(frac);
    }

    /// Updates the slider range and clamps the current value.
    pub fn set_range(&self, min: f64, max: f64) {
        let (lo, hi) = if max > min { (min, max) } else { (min, min + 1.0) };
        self.min.set(lo);
        self.max.set(hi);
        let val = self.value.get().clamp(lo, hi);
        self.value.set(val);
        self.spring.snap_to(((val - lo) / (hi - lo)).clamp(0.0, 1.0));
    }

    /// Registers a callback invoked on user interaction.
    pub fn on_changed(&self, cb: impl Fn(f64) + 'static) {
        *self.on_changed.borrow_mut() = Some(Rc::new(cb));
    }
}

fn speaker_button(id: &'static str, svg: &'static [u8], tooltip: &str) -> EventBox {
    let eb = EventBox::new();
    eb.set_visible_window(false);
    eb.set_tooltip_text(Some(tooltip));
    eb.set_size_request(18, 18);
    let area = DrawingArea::new();
    area.set_size_request(18, 18);
    area.connect_draw(move |w, cr| {
        let scale = w.scale_factor().max(1);
        let tint = if preferences::is_dark() {
            (255, 255, 255, 165)
        } else {
            (0, 0, 0, 128)
        };
        if let Some(pb) = media::render_svg_bytes_tinted_cached(id, svg, 18, 18, scale, tint) {
            cr.save().ok();
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&area);
    eb.add(&area);
    eb
}

/// One backdrop-blur rectangle serialized to `/run/finn/state/blur-rects.tsv`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlurRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub radius: i32,
    pub opacity: f32,
}

impl BlurRect {
    /// Creates a blur rectangle with clamped opacity in `[0, 1]`.
    pub fn new(x: i32, y: i32, w: i32, h: i32, radius: i32, opacity: f32) -> Self {
        Self {
            x,
            y,
            w,
            h,
            radius: radius.max(0),
            opacity: if opacity.is_finite() {
                opacity.clamp(0.0, 1.0)
            } else {
                1.0
            },
        }
    }
}

/// Atomic, deduplicated publisher for `/run/finn/state/blur-rects.tsv` and `window-cmd`.
pub struct BlurPublisher {
    state_dir: PathBuf,
    last_blur: RefCell<Option<String>>,
}

impl BlurPublisher {
    /// Creates a publisher targeting `state_dir`.
    pub fn new(state_dir: impl Into<PathBuf>) -> Self {
        Self {
            state_dir: state_dir.into(),
            last_blur: RefCell::new(None),
        }
    }

    /// Creates a publisher targeting the system compositor state directory (`crate::STATE_DIR`).
    pub fn system() -> Self {
        Self::new(crate::STATE_DIR)
    }

    /// Formats blur rectangles into the compositor's TSV schema (`x\ty\tw\th\tr\topacity`).
    pub fn format_rects(rects: &[BlurRect]) -> String {
        let mut out = String::new();
        for r in rects {
            if r.w <= 1 || r.h <= 1 {
                continue;
            }
            let op = if r.opacity.is_finite() {
                r.opacity.clamp(0.0, 1.0)
            } else {
                1.0
            };
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{op:.3}\n",
                r.x,
                r.y,
                r.w,
                r.h,
                r.radius.max(0)
            ));
        }
        out
    }

    /// Atomically publishes blur rects if changed since the last write.
    /// Returns `Ok(true)` when a write occurred, `Ok(false)` when deduplicated.
    pub fn publish_rects(&self, rects: &[BlurRect]) -> io::Result<bool> {
        let payload = Self::format_rects(rects);
        if self.last_blur.borrow().as_deref() == Some(payload.as_str()) {
            return Ok(false);
        }
        self.publish_raw(crate::BLUR_RECTS, &payload)?;
        *self.last_blur.borrow_mut() = Some(payload);
        Ok(true)
    }

    /// Clears published blur rectangles (deduplicated).
    pub fn clear(&self) -> io::Result<bool> {
        self.publish_rects(&[])
    }

    /// Resets the deduplication cache so the next `publish_rects` always writes.
    pub fn reset_cache(&self) {
        self.last_blur.borrow_mut().take();
    }

    /// Atomically writes a command line to `window-cmd`.
    pub fn send_command(&self, cmd: &str) -> io::Result<()> {
        let mut payload = cmd.to_owned();
        if !payload.ends_with('\n') {
            payload.push('\n');
        }
        self.publish_raw(crate::WINDOW_COMMAND, &payload)
    }

    /// Convenience helper sending a command to the system compositor state directory.
    pub fn window_command(cmd: &str) -> io::Result<()> {
        Self::system().send_command(cmd)
    }

    /// Atomically writes `data` to `filename` inside `state_dir`. Rejects traversal segments.
    pub fn publish_raw(&self, filename: &str, data: &str) -> io::Result<()> {
        if filename.is_empty()
            || filename.contains('/')
            || filename.contains('\\')
            || filename == "."
            || filename == ".."
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid state filename",
            ));
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .state_dir
            .join(format!(".{filename}.{}.{nanos}.{seq}", std::process::id()));
        let mut file = fs::File::create_new(&tmp)?;
        let res = file
            .write_all(data.as_bytes())
            .and_then(|_| file.flush())
            .and_then(|_| fs::rename(&tmp, self.state_dir.join(filename)));
        if res.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        res
    }
}

/// 1:1 Figma `2:168`/`2:170`/`2:178`/`2:255` notification card (`340x80` single,
/// `340x101` stacked depth peek, `radius: 20px`, `#ffffffb2` light / `#414141b2` dark).
#[derive(Clone)]
pub struct NotificationCard {
    overlay: Overlay,
    stack_count: Rc<Cell<usize>>,
}

impl NotificationCard {
    /// Creates a notification card. `stack_count >= 2` renders up to two depth-peek cards beneath.
    pub fn new(
        title: &str,
        body: &str,
        timestamp: &str,
        app_icon: Option<&Pixbuf>,
        thumbnail: Option<&Pixbuf>,
        stack_count: usize,
    ) -> Self {
        let count = stack_count.max(1);
        let stack_cell = Rc::new(Cell::new(count));
        let overlay = Overlay::new();
        overlay.set_size_request(340, if count > 1 { 101 } else { 80 });
        overlay.set_halign(Align::Center);
        overlay.set_valign(Align::Start);

        let bg = DrawingArea::new();
        bg.set_size_request(340, if count > 1 { 101 } else { 80 });
        let count_draw = stack_cell.clone();
        bg.connect_draw(move |w, cr| {
            let width = f64::from(w.allocated_width()).max(340.0);
            let dark = preferences::is_dark();
            let (fill, border) = if dark {
                ((0x41 as f64 / 255.0, 0x41 as f64 / 255.0, 0x41 as f64 / 255.0, 0xB2 as f64 / 255.0), (1.0, 1.0, 1.0, 0.14))
            } else {
                ((1.0, 1.0, 1.0, 0xB2 as f64 / 255.0), (0.0, 0.0, 0.0, 0.06))
            };
            let n = count_draw.get();
            if n >= 3 {
                draw_notif_layer(cr, width, 275.4, 64.8, 101.0 - 64.8, 16.2, fill, border, 0.72);
            }
            if n >= 2 {
                draw_notif_layer(cr, width, 306.0, 72.0, 90.5 - 72.0, 18.0, fill, border, 0.86);
            }
            draw_notif_layer(cr, width, 340.0f64.min(width), 80.0, 0.0, 20.0, fill, border, 1.0);
            glib::Propagation::Proceed
        });
        overlay.add(&bg);

        // Foreground layout anchored inside the top 340x80 card (margins sit inside 340px).
        let row = Box::new(Orientation::Horizontal, 12);
        row.set_size_request(-1, 52);
        row.set_halign(Align::Fill);
        row.set_valign(Align::Start);
        row.set_margin_start(16);
        row.set_margin_end(16);
        row.set_margin_top(14);
        row.set_margin_bottom(14);

        if let Some(pb) = app_icon {
            let scaled = pb
                .scale_simple(40, 40, gtk::gdk_pixbuf::InterpType::Bilinear)
                .unwrap_or_else(|| pb.clone());
            let clipped = media::clip_rounded_pixbuf(&scaled, 10.0).unwrap_or(scaled);
            let img = Image::from_pixbuf(Some(&clipped));
            img.set_size_request(40, 40);
            img.set_valign(Align::Center);
            row.pack_start(&img, false, false, 0);
        }

        let text_col = Box::new(Orientation::Vertical, 4);
        text_col.set_valign(Align::Center);
        let title_lbl = Label::new(Some(title));
        title_lbl.set_xalign(0.0);
        title_lbl.set_max_width_chars(22);
        title_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
        crate::style(&title_lbl, "notif-title");

        let body_lbl = Label::new(Some(body));
        body_lbl.set_xalign(0.0);
        body_lbl.set_max_width_chars(28);
        body_lbl.set_line_wrap(true);
        body_lbl.set_lines(2);
        body_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
        crate::style(&body_lbl, "notif-body");

        text_col.pack_start(&title_lbl, false, false, 0);
        text_col.pack_start(&body_lbl, false, false, 0);
        row.pack_start(&text_col, true, true, 0);

        let right_col = Box::new(Orientation::Vertical, 6);
        right_col.set_valign(Align::Center);
        right_col.set_halign(Align::End);
        let time_lbl = Label::new(Some(timestamp));
        time_lbl.set_xalign(1.0);
        crate::style(&time_lbl, "notif-time");
        right_col.pack_start(&time_lbl, false, false, 0);
        if let Some(thumb) = thumbnail {
            let scaled = thumb
                .scale_simple(32, 32, gtk::gdk_pixbuf::InterpType::Bilinear)
                .unwrap_or_else(|| thumb.clone());
            let clipped = media::clip_rounded_pixbuf(&scaled, 8.0).unwrap_or(scaled);
            let img = Image::from_pixbuf(Some(&clipped));
            img.set_size_request(32, 32);
            img.set_halign(Align::End);
            right_col.pack_start(&img, false, false, 0);
        }
        row.pack_end(&right_col, false, false, 0);

        overlay.add_overlay(&row);
        overlay.set_overlay_pass_through(&row, true);
        preferences::repaint_on_change(&bg);

        Self {
            overlay,
            stack_count: stack_cell,
        }
    }

    /// Updates how many stacked depth-peek layers render beneath the front card.
    pub fn set_stack_count(&self, count: usize) {
        let clamped = count.max(1);
        self.stack_count.set(clamped);
        let h = if clamped > 1 { 101 } else { 80 };
        self.overlay.set_size_request(340, h);
        if let Some(child) = self.overlay.child() {
            child.set_size_request(340, h);
        }
        self.overlay.queue_draw();
    }

    /// Returns the root notification card widget.
    pub fn widget(&self) -> &Overlay {
        &self.overlay
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_notif_layer(
    cr: &cairo::Context,
    canvas_w: f64,
    w: f64,
    h: f64,
    y: f64,
    radius: f64,
    fill: (f64, f64, f64, f64),
    border: (f64, f64, f64, f64),
    alpha_mul: f64,
) {
    let x = (canvas_w - w) * 0.5;
    rounded_rect_path(cr, x + 0.5, y + 0.5, w - 1.0, h - 1.0, radius);
    cr.set_source_rgba(fill.0, fill.1, fill.2, fill.3 * alpha_mul);
    let _ = cr.fill_preserve();
    cr.set_line_width(0.5);
    cr.set_source_rgba(border.0, border.1, border.2, border.3 * alpha_mul);
    let _ = cr.stroke();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_publisher_formats_and_deduplicates_atomically() {
        let dir = std::env::temp_dir().join(format!("finn-ui-blur-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let pub_ = BlurPublisher::new(&dir);
        let rects = [
            BlurRect::new(10, 20, 300, 44, 12, 1.0),
            BlurRect::new(0, 0, 1, 10, 4, 1.0), // filtered out (w <= 1)
            BlurRect::new(50, 60, 200, 36, -3, 0.75),
        ];
        let text = BlurPublisher::format_rects(&rects);
        assert_eq!(text, "10\t20\t300\t44\t12\t1.000\n50\t60\t200\t36\t0\t0.750\n");

        assert!(pub_.publish_rects(&rects).unwrap());
        assert!(!pub_.publish_rects(&rects).unwrap(), "second write must deduplicate");
        let saved = fs::read_to_string(dir.join(crate::BLUR_RECTS)).unwrap();
        assert_eq!(saved, text);

        assert!(pub_.clear().unwrap());
        assert!(!pub_.clear().unwrap());
        assert_eq!(fs::read_to_string(dir.join(crate::BLUR_RECTS)).unwrap(), "");

        pub_.send_command("focus 42").unwrap();
        assert_eq!(
            fs::read_to_string(dir.join(crate::WINDOW_COMMAND)).unwrap(),
            "focus 42\n"
        );

        assert!(pub_.publish_raw("../escape", "bad").is_err());
        assert!(pub_.publish_raw("a/b", "bad").is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
