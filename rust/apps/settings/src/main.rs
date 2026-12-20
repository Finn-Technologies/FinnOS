//! Standalone FinnOS Settings app matching Figma `20:64` (About) and `71:54` (Sound).

mod icons;
mod pages;
mod system_info;

use finn_ui::{
    glass::{rounded_rect_path, GlassSidebar, GlassWindow, WindowControlsPill},
    media, preferences,
};
use gtk::{glib, prelude::*, Align, Box, DrawingArea, Entry, EventBox, Label, Orientation, Stack};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy)]
struct NavItem {
    id: &'static str,
    label: &'static str,
    heading: &'static str,
    badge_rgb: (u8, u8, u8),
    icon_svg: &'static [u8],
    group: u8,
}

const NAV_ITEMS: &[NavItem] = &[
    NavItem { id: "wifi", label: "Wi-Fi", heading: "Wi-Fi", badge_rgb: (0x00, 0x7B, 0xFF), icon_svg: icons::WIFI, group: 0 },
    NavItem { id: "bluetooth", label: "Bluetooth", heading: "Bluetooth", badge_rgb: (0x00, 0x7B, 0xFF), icon_svg: icons::BLUETOOTH, group: 0 },
    NavItem { id: "network", label: "Network", heading: "Network", badge_rgb: (0x00, 0x7B, 0xFF), icon_svg: icons::GLOBE, group: 0 },
    NavItem { id: "handshake", label: "Handshake", heading: "Handshake", badge_rgb: (0x00, 0x66, 0xDB), icon_svg: icons::HANDSHAKE, group: 0 },
    NavItem { id: "general", label: "General", heading: "General", badge_rgb: (0xAE, 0xAE, 0xAE), icon_svg: icons::COG, group: 1 },
    NavItem { id: "appearance", label: "Appearance", heading: "Appearance", badge_rgb: (0x00, 0x00, 0x00), icon_svg: icons::SWATCH, group: 1 },
    NavItem { id: "display", label: "Display", heading: "Display", badge_rgb: (0x00, 0x7B, 0xFF), icon_svg: icons::SUN, group: 1 },
    NavItem { id: "sound", label: "Sound", heading: "Sound", badge_rgb: (0xFF, 0x00, 0x00), icon_svg: icons::VOLUME, group: 1 },
    NavItem { id: "about", label: "About", heading: "About this device", badge_rgb: (0x00, 0x7B, 0xFF), icon_svg: icons::INFO, group: 2 },
];

fn make_search_pill() -> (Box, Entry) {
    let pill = Box::new(Orientation::Horizontal, 6);
    pill.set_size_request(-1, 30);
    pill.set_app_paintable(true);
    pill.connect_draw(|w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        if width <= 1.0 || height <= 1.0 {
            return glib::Propagation::Proceed;
        }
        let dark = preferences::is_dark();
        let (bg, border) = if dark {
            ((1.0, 1.0, 1.0, 0.08), (1.0, 1.0, 1.0, 0.14))
        } else {
            ((1.0, 1.0, 1.0, 0.72), (0.0, 0.0, 0.0, 0.10))
        };
        rounded_rect_path(cr, 0.5, 0.5, width - 1.0, height - 1.0, height * 0.5);
        cr.set_source_rgba(bg.0, bg.1, bg.2, bg.3);
        let _ = cr.fill_preserve();
        cr.set_line_width(0.5);
        cr.set_source_rgba(border.0, border.1, border.2, border.3);
        let _ = cr.stroke();
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&pill);

    let icon = DrawingArea::new();
    icon.set_size_request(16, 16);
    icon.set_valign(Align::Center);
    icon.set_margin_start(10);
    icon.connect_draw(|w, cr| {
        let scale = w.scale_factor().max(1);
        let tint = if preferences::is_dark() {
            (255, 255, 255, 200)
        } else {
            (0, 0, 0, 210)
        };
        if let Some(pb) =
            media::render_svg_bytes_tinted_cached("settings-search", icons::SEARCH, 16, 16, scale, tint)
        {
            cr.save().ok();
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&icon);

    let entry = Entry::new();
    entry.set_has_frame(false);
    entry.set_placeholder_text(Some("Search anything"));
    entry.set_hexpand(true);
    entry.set_margin_end(8);
    finn_ui::style(&entry, "glass-search");

    let css = gtk::CssProvider::new();
    let _ = css.load_from_data(b"entry.glass-search { background: transparent; border: none; box-shadow: none; padding: 0; font-size: 12px; }");
    entry
        .style_context()
        .add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);

    pill.pack_start(&icon, false, false, 0);
    pill.pack_start(&entry, true, true, 0);
    (pill, entry)
}

fn make_sidebar_row(item: NavItem, selected: Rc<RefCell<&'static str>>) -> EventBox {
    let eb = EventBox::new();
    eb.set_visible_window(false);
    let row = Box::new(Orientation::Horizontal, 10);
    row.set_size_request(-1, 36);
    row.set_app_paintable(true);

    let sel_draw = selected.clone();
    row.connect_draw(move |w, cr| {
        if *sel_draw.borrow() == item.id {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            rounded_rect_path(cr, 0.0, 0.0, width, height, 5.0);
            if preferences::is_dark() {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.12);
            } else {
                cr.set_source_rgba(0x50 as f64 / 255.0, 0x50 as f64 / 255.0, 0x50 as f64 / 255.0, 0x1A as f64 / 255.0);
            }
            let _ = cr.fill();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&row);

    let badge = DrawingArea::new();
    badge.set_size_request(26, 26);
    badge.set_valign(Align::Center);
    badge.set_margin_start(6);
    badge.connect_draw(move |w, cr| {
        let (r, g, b) = if item.id == "appearance" && preferences::is_dark() {
            (0x2F, 0x34, 0x40)
        } else {
            item.badge_rgb
        };
        cr.arc(13.0, 13.0, 13.0, 0.0, std::f64::consts::TAU);
        cr.set_source_rgba(f64::from(r) / 255.0, f64::from(g) / 255.0, f64::from(b) / 255.0, 1.0);
        let _ = cr.fill();

        let scale = w.scale_factor().max(1);
        if let Some(pb) = media::render_svg_bytes_tinted_cached(
            item.id,
            item.icon_svg,
            17,
            17,
            scale,
            (255, 255, 255, 255),
        ) {
            cr.save().ok();
            cr.translate(4.5, 4.5);
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&badge);

    let text = Label::new(Some(item.label));
    text.set_xalign(0.0);
    text.set_valign(Align::Center);

    row.pack_start(&badge, false, false, 0);
    row.pack_start(&text, true, true, 0);
    eb.add(&row);
    eb
}

fn build_ui(app: &gtk::Application, initial_page: &str) {
    finn_ui::theme();

    let glass_win = GlassWindow::new("Settings", 800, 500, 12.0);
    glass_win.set_tint_alpha(0.70);
    glass_win.window().set_application(Some(app));

    let shell = Box::new(Orientation::Horizontal, 0);
    let sidebar = GlassSidebar::new(250);
    sidebar.widget().set_margin_top(0);

    // Sidebar heading + drag handle.
    let side_hdr = EventBox::new();
    side_hdr.set_visible_window(false);
    let side_title = Label::new(Some("Settings"));
    side_title.set_xalign(0.0);
    side_title.set_margin_start(14);
    side_title.set_margin_top(16);
    side_title.set_margin_bottom(10);
    side_title.set_markup("<span size='large'>Settings</span>");
    side_hdr.add(&side_title);
    GlassWindow::attach_drag_handle(glass_win.window(), &side_hdr);
    sidebar.add(&side_hdr);

    // Search pill.
    let (search_pill, search_entry) = make_search_pill();
    search_pill.set_margin_start(12);
    search_pill.set_margin_end(12);
    search_pill.set_margin_bottom(12);
    sidebar.add(&search_pill);

    let default_id = NAV_ITEMS
        .iter()
        .find(|i| i.id.eq_ignore_ascii_case(initial_page))
        .map(|i| i.id)
        .unwrap_or("about");
    let selected = Rc::new(RefCell::new(default_id));

    let stack = Stack::new();
    stack.set_hhomogeneous(false);
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(finn_ui::motion());

    stack.add_named(&pages::wifi_page(), "wifi");
    stack.add_named(&pages::bluetooth_page(), "bluetooth");
    stack.add_named(&pages::network_page(), "network");
    stack.add_named(&pages::handshake_page(), "handshake");
    stack.add_named(&pages::general_page(), "general");
    stack.add_named(&pages::appearance_page(), "appearance");
    stack.add_named(&pages::display_page(), "display");
    stack.add_named(&pages::sound_page(), "sound");
    stack.add_named(&pages::about_page(), "about");
    stack.set_visible_child_name(default_id);

    // Content pane on the right (550px).
    let content = Box::new(Orientation::Vertical, 0);
    let content_hdr = EventBox::new();
    content_hdr.set_visible_window(false);
    let hdr_row = Box::new(Orientation::Horizontal, 8);
    hdr_row.set_margin_start(16);
    hdr_row.set_margin_end(10);
    hdr_row.set_margin_top(10);
    hdr_row.set_margin_bottom(8);

    let page_icon = DrawingArea::new();
    page_icon.set_size_request(22, 22);
    page_icon.set_valign(Align::Center);
    page_icon.connect_draw(|w, cr| {
        let scale = w.scale_factor().max(1);
        let a = preferences::accent_rgba();
        if let Some(pb) = media::render_svg_bytes_tinted_cached(
            "settings-handshake-header",
            icons::HANDSHAKE,
            22,
            22,
            scale,
            (
                (a.0 * 255.0).round().clamp(0.0, 255.0) as u8,
                (a.1 * 255.0).round().clamp(0.0, 255.0) as u8,
                (a.2 * 255.0).round().clamp(0.0, 255.0) as u8,
                255,
            ),
        ) {
            cr.save().ok();
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&page_icon);
    page_icon.set_visible(default_id == "handshake");

    let page_title = Label::new(None);
    page_title.set_xalign(0.0);
    let init_heading = NAV_ITEMS
        .iter()
        .find(|i| i.id == default_id)
        .map(|i| i.heading)
        .unwrap_or("About this device");
    page_title.set_markup(&format!("<span size='large'>{init_heading}</span>"));
    let controls = WindowControlsPill::new(glass_win.window());
    hdr_row.pack_start(&page_icon, false, false, 0);
    hdr_row.pack_start(&page_title, true, true, 0);
    hdr_row.pack_end(controls.widget(), false, false, 0);
    content_hdr.add(&hdr_row);
    GlassWindow::attach_drag_handle(glass_win.window(), &content_hdr);

    stack.set_margin_start(12);
    stack.set_margin_end(12);
    stack.set_margin_bottom(12);

    content.pack_start(&content_hdr, false, false, 0);
    content.pack_start(&stack, true, true, 0);

    // Sidebar rows with group spacing matching Figma screenshot.
    let mut prev_group = 0u8;
    let mut nav_rows: Vec<(NavItem, EventBox)> = Vec::new();
    let row_widgets: Rc<RefCell<Vec<Box>>> = Rc::new(RefCell::new(Vec::new()));

    for &item in NAV_ITEMS {
        if item.group != prev_group {
            let spacer = DrawingArea::new();
            spacer.set_size_request(-1, 16);
            spacer.set_margin_start(16);
            spacer.set_margin_end(16);
            spacer.connect_draw(|w, cr| {
                let width = f64::from(w.allocated_width());
                cr.set_line_width(0.5);
                if preferences::is_dark() {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.08);
                } else {
                    cr.set_source_rgba(0.0, 0.0, 0.0, 0.06);
                }
                cr.move_to(0.0, 8.0);
                cr.line_to(width, 8.0);
                let _ = cr.stroke();
                glib::Propagation::Proceed
            });
            preferences::repaint_on_change(&spacer);
            sidebar.add(&spacer);
            prev_group = item.group;
        }
        let eb = make_sidebar_row(item, selected.clone());
        eb.set_margin_start(12);
        eb.set_margin_end(12);
        eb.set_margin_bottom(3);
        if let Some(child) = eb.child().and_then(|c| c.downcast::<Box>().ok()) {
            row_widgets.borrow_mut().push(child);
        }
        sidebar.add(&eb);
        nav_rows.push((item, eb));
    }

    for (item, eb) in &nav_rows {
        let item = *item;
        let sel = selected.clone();
        let st = stack.clone();
        let ttl = page_title.clone();
        let icon = page_icon.clone();
        let all = row_widgets.clone();
        eb.connect_button_release_event(move |_, ev| {
            if ev.button() == 1 {
                *sel.borrow_mut() = item.id;
                st.set_visible_child_name(item.id);
                ttl.set_markup(&format!("<span size='large'>{}</span>", item.heading));
                icon.set_visible(item.id == "handshake");
                icon.queue_draw();
                for r in all.borrow().iter() {
                    r.queue_draw();
                }
            }
            glib::Propagation::Stop
        });
    }

    let filter_rows: Vec<(NavItem, EventBox)> = nav_rows;
    search_entry.connect_changed(move |entry| {
        let q = entry.text().to_lowercase();
        let q = q.trim();
        for (item, eb) in &filter_rows {
            let show = q.is_empty()
                || item.label.to_lowercase().contains(q)
                || item.heading.to_lowercase().contains(q)
                || item.id.contains(q);
            eb.set_visible(show);
        }
    });

    shell.pack_start(sidebar.widget(), false, false, 0);
    shell.pack_start(&content, true, true, 0);
    glass_win.set_child(&shell);
    glass_win.show_all();
    // Apply initial page after show_all so GtkStack does not fall back to child 0 (Wi-Fi).
    let prev_tr = stack.transition_type();
    stack.set_transition_type(gtk::StackTransitionType::None);
    stack.set_visible_child_name(default_id);
    stack.set_transition_type(prev_tr);
    glass_win.window().resize(800, 500);
}

fn main() {
    let initial = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "about".to_owned());
    let app = gtk::Application::builder()
        .application_id("org.finnos.Settings")
        .build();
    app.connect_activate(move |a| build_ui(a, &initial));
    // Strip custom page arg before GTK parses flags.
    app.run_with_args::<&str>(&[]);
}
