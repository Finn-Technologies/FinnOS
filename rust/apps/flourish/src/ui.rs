//! Arc-inspired vertical-tab frosted glass UI for Finn Flourish.
//! Compiles cleanly both with `--features browser` (real WebKitGTK 4.1) and without.

use crate::{
    icons,
    url::{self, PinnedLink, ABOUT_BLANK},
};
use finn_ui::{
    components,
    glass::{rounded_rect_path, GlassCard, GlassSidebar, GlassWindow, WindowControlsPill},
    gtk, preferences, style,
};
#[cfg(not(feature = "browser"))]
use finn_ui::glass::GlassHeroCard;
use gtk::{prelude::*, Align, Box, Button, Entry, Label, Orientation::*, ScrolledWindow, Stack};
use std::{cell::RefCell, rc::Rc};

#[cfg(feature = "browser")]
use webkit2gtk::{LoadEvent, NetworkError, WebView, WebViewExt};

#[derive(Clone)]
struct TabEntry {
    id: u64,
    title: String,
    url: String,
    #[cfg(feature = "browser")]
    loading: bool,
    error: Option<String>,
    #[cfg(feature = "browser")]
    view: WebView,
}

struct BrowserState {
    next_id: u64,
    tabs: Vec<TabEntry>,
    active_id: u64,
    pins: Vec<Option<PinnedLink>>,
    syncing_omnibox: bool,
}

impl BrowserState {
    fn active(&self) -> Option<&TabEntry> {
        self.tabs.iter().find(|t| t.id == self.active_id)
    }

    fn active_mut(&mut self) -> Option<&mut TabEntry> {
        let id = self.active_id;
        self.tabs.iter_mut().find(|t| t.id == id)
    }
}

#[derive(Clone)]
struct UiHandles {
    state: Rc<RefCell<BrowserState>>,
    stack: Stack,
    tab_list: Box,
    pins_grid: gtk::Grid,
    omnibox: Entry,
    security_slot: Box,
    back_btn: Button,
    forward_btn: Button,
    reload_btn: Button,
    header_title: Label,
    status_card: GlassCard,
    status_label: Label,
}

#[cfg(feature = "browser")]
impl UiHandles {
    // WebKit can emit load notifications before a navigation call returns.
    // Release the state borrow before those callbacks update the tab.
    fn active_view(&self) -> Option<WebView> {
        self.state.borrow().active().map(|tab| tab.view.clone())
    }
}

pub fn build_window() -> GlassWindow {
    make_window().0
}

fn make_window() -> (GlassWindow, UiHandles) {
    let gw = GlassWindow::new("Flourish", 1020, 660, 12.0);
    let state = Rc::new(RefCell::new(BrowserState {
        next_id: 1,
        tabs: Vec::new(),
        active_id: 0,
        pins: url::load_pins(),
        syncing_omnibox: false,
    }));

    let root = Box::new(Horizontal, 0);

    // 220px Arc-inspired frosted vertical tab sidebar.
    let sidebar = GlassSidebar::new(220);
    let side_inner = Box::new(Vertical, 10);
    side_inner.set_margin_start(10);
    side_inner.set_margin_end(10);
    side_inner.set_margin_top(14);
    side_inner.set_margin_bottom(12);

    // Brand + Back/Forward/Reload pill bar.
    let brand_row = Box::new(Horizontal, 8);
    if let Some(img) = finn_ui::tile_icon("flourish.svg", 24) {
        brand_row.add(&img);
    }
    let brand_lbl = finn_ui::label("Flourish");
    style(&brand_lbl, "heading");
    brand_row.add(&brand_lbl);
    GlassWindow::attach_drag_handle(gw.window(), &brand_row);

    let nav_pills = GlassCard::with_radius(8.0);
    let nav_row = Box::new(Horizontal, 2);
    nav_row.set_margin_start(4);
    nav_row.set_margin_end(4);
    nav_row.set_margin_top(3);
    nav_row.set_margin_bottom(3);
    let back_btn = small_icon_btn("Back", "fl-back", icons::BACK_SVG);
    let forward_btn = small_icon_btn("Forward", "fl-fwd", icons::FORWARD_SVG);
    let reload_btn = small_icon_btn("Reload", "fl-reload", icons::RELOAD_SVG);
    back_btn.set_sensitive(false);
    forward_btn.set_sensitive(false);
    reload_btn.set_sensitive(false);
    nav_row.pack_start(&back_btn, true, true, 0);
    nav_row.pack_start(&forward_btn, true, true, 0);
    nav_row.pack_start(&reload_btn, true, true, 0);
    nav_pills.add(&nav_row);

    // Pill URL/omnibox with HTTPS lock indicator.
    let omni_card = GlassCard::with_radius(16.0);
    let omni_row = Box::new(Horizontal, 6);
    omni_row.set_margin_start(10);
    omni_row.set_margin_end(6);
    omni_row.set_margin_top(3);
    omni_row.set_margin_bottom(3);
    let security_slot = Box::new(Horizontal, 0);
    security_slot.set_valign(Align::Center);
    let omnibox = Entry::new();
    omnibox.set_has_frame(false);
    omnibox.set_input_purpose(gtk::InputPurpose::Url);
    omnibox.set_max_length(8192);
    omnibox.set_placeholder_text(Some("Search or enter URL"));
    omnibox.set_tooltip_text(Some("Press Enter to open an http:// or https:// address"));
    omni_row.add(&security_slot);
    omni_row.pack_start(&omnibox, true, true, 0);
    omni_card.add(&omni_row);

    // 2x2 pinned quick-link slots.
    let pins_label = finn_ui::label("Pinned");
    style(&pins_label, "caption");
    let pins_grid = gtk::Grid::new();
    pins_grid.set_column_spacing(6);
    pins_grid.set_row_spacing(6);
    pins_grid.set_column_homogeneous(true);

    // + New Tab pill button.
    let new_tab_btn = Button::new();
    let new_tab_row = Box::new(Horizontal, 6);
    new_tab_row.set_halign(Align::Center);
    new_tab_row.add(&icons::theme_icon("fl-new", icons::PLUS_SVG, 13));
    new_tab_row.add(&finn_ui::label("New Tab"));
    new_tab_btn.add(&new_tab_row);
    style(&new_tab_btn, "suggested-action");

    // Vertical tab list.
    let tab_scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    tab_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let tab_list = Box::new(Vertical, 5);
    tab_scroll.add(&tab_list);

    side_inner.add(&brand_row);
    side_inner.add(nav_pills.widget());
    side_inner.add(omni_card.widget());
    side_inner.add(&pins_label);
    side_inner.add(&pins_grid);
    side_inner.add(&new_tab_btn);
    side_inner.pack_start(&tab_scroll, true, true, 0);
    sidebar.widget().pack_start(&side_inner, true, true, 0);

    // Main content column.
    let main_col = Box::new(Vertical, 8);
    main_col.set_margin_start(12);
    main_col.set_margin_end(12);
    main_col.set_margin_top(10);
    main_col.set_margin_bottom(12);

    let header = Box::new(Horizontal, 8);
    let header_title = finn_ui::label("New Tab");
    style(&header_title, "heading");
    header_title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let controls = WindowControlsPill::new(gw.window());
    header.pack_start(&header_title, true, true, 0);
    header.pack_end(controls.widget(), false, false, 0);
    GlassWindow::attach_drag_handle(gw.window(), &header);

    let status_card = GlassCard::with_radius(8.0);
    let status_label = finn_ui::label("");
    status_label.set_margin_start(12);
    status_label.set_margin_end(12);
    status_label.set_margin_top(6);
    status_label.set_margin_bottom(6);
    status_label.set_line_wrap(true);
    status_label.set_selectable(true);
    style(&status_label, "caption");
    status_card.add(&status_label);
    status_card.widget().set_no_show_all(true);

    let stack = Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(finn_ui::motion());

    main_col.pack_start(&header, false, false, 0);
    main_col.pack_start(status_card.widget(), false, false, 0);
    main_col.pack_start(&stack, true, true, 0);

    root.pack_start(sidebar.widget(), false, false, 0);
    root.pack_start(&main_col, true, true, 0);
    gw.set_child(&root);

    let ui = UiHandles {
        state,
        stack,
        tab_list,
        pins_grid,
        omnibox: omnibox.clone(),
        security_slot,
        back_btn: back_btn.clone(),
        forward_btn: forward_btn.clone(),
        reload_btn: reload_btn.clone(),
        header_title,
        status_card,
        status_label,
    };

    // Wire + New Tab.
    {
        let ui_new = ui.clone();
        new_tab_btn.connect_clicked(move |_| {
            create_tab(&ui_new, ABOUT_BLANK);
            ui_new.omnibox.grab_focus();
        });
    }

    // Wire Omnibox URL activation.
    {
        let ui_go = ui.clone();
        omnibox.connect_activate(move |entry| {
            if ui_go.state.borrow().syncing_omnibox {
                return;
            }
            match url::normalize_url(&entry.text()) {
                Ok(valid) => navigate_active(&ui_go, &valid),
                Err(err) => {
                    let mut st = ui_go.state.borrow_mut();
                    if let Some(tab) = st.active_mut() {
                        tab.error = Some(err.to_string());
                    }
                    drop(st);
                    render(&ui_go);
                }
            }
        });
    }

    // Wire Back / Forward / Reload buttons.
    #[cfg(feature = "browser")]
    {
        let ui_b = ui.clone();
        back_btn.connect_clicked(move |_| {
            if let Some(view) = ui_b.active_view() {
                view.go_back();
            }
        });
        let ui_f = ui.clone();
        forward_btn.connect_clicked(move |_| {
            if let Some(view) = ui_f.active_view() {
                view.go_forward();
            }
        });
        let ui_r = ui.clone();
        reload_btn.connect_clicked(move |_| {
            if let Some(view) = ui_r.active_view() {
                if view.is_loading() {
                    view.stop_loading();
                } else {
                    view.reload();
                }
            }
        });
    }

    // Open initial tab.
    create_tab(&ui, ABOUT_BLANK);
    (gw, ui)
}

#[cfg(all(test, feature = "browser"))]
#[test]
#[ignore = "requires a GTK display and WebKit web process"]
fn navigation_allows_synchronous_webkit_callbacks() {
    use std::time::{Duration, Instant};

    gtk::init().unwrap();
    finn_ui::theme();
    let (window, ui) = make_window();
    window.show_all();
    let view = ui.active_view().unwrap();
    let started = Rc::new(std::cell::Cell::new(false));
    let observed = started.clone();
    view.connect_is_loading_notify(move |view| {
        if view.is_loading() {
            observed.set(true);
        }
    });
    ui.omnibox.set_text(ABOUT_BLANK);
    ui.omnibox.emit_activate();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !started.get() || view.is_loading() {
        assert!(Instant::now() < deadline, "WebKit did not finish navigation");
        gtk::glib::MainContext::default().iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(view.uri().as_deref(), Some(ABOUT_BLANK));
    assert!(!ui.state.borrow().active().unwrap().loading);
    assert!(view.allocated_height() > window.window().allocated_height() / 2);
    assert!(!ui.reload_btn.child().unwrap().has_window());
    window.window().close();
}

fn small_icon_btn(tooltip: &str, id: &'static str, svg: &'static [u8]) -> Button {
    let b = Button::new();
    b.set_relief(gtk::ReliefStyle::None);
    b.set_tooltip_text(Some(tooltip));
    b.add(&icons::theme_icon(id, svg, 14));
    b
}

fn clear_box(container: &impl IsA<gtk::Container>) {
    for child in container.children() {
        container.remove(&child);
    }
}

fn create_tab(ui: &UiHandles, initial_url: &str) {
    let id = {
        let mut st = ui.state.borrow_mut();
        let id = st.next_id;
        st.next_id += 1;
        id
    };
    let page_name = format!("tab-{id}");

    #[cfg(feature = "browser")]
    let view = {
        let wv = WebView::new();
        let ui_uri = ui.clone();
        wv.connect_uri_notify(move |v| {
            if let Some(uri) = v.uri() {
                let mut st = ui_uri.state.borrow_mut();
                if let Some(t) = st.tabs.iter_mut().find(|t| t.id == id) {
                    t.url = uri.to_string();
                    if t.title == "New Tab" || t.title.is_empty() {
                        t.title = url::display_host(&t.url);
                    }
                }
                drop(st);
                render(&ui_uri);
            }
        });
        let ui_title = ui.clone();
        wv.connect_title_notify(move |v| {
            if let Some(title) = v.title() {
                let s = title.trim().to_owned();
                if !s.is_empty() {
                    let mut st = ui_title.state.borrow_mut();
                    if let Some(t) = st.tabs.iter_mut().find(|t| t.id == id) {
                        t.title = s;
                    }
                    drop(st);
                    render(&ui_title);
                }
            }
        });
        let ui_load = ui.clone();
        wv.connect_is_loading_notify(move |v| {
            let mut st = ui_load.state.borrow_mut();
            if let Some(t) = st.tabs.iter_mut().find(|t| t.id == id) {
                t.loading = v.is_loading();
            }
            drop(st);
            render(&ui_load);
        });
        let ui_evt = ui.clone();
        wv.connect_load_changed(move |_, ev| {
            if ev == LoadEvent::Started {
                let mut st = ui_evt.state.borrow_mut();
                if let Some(t) = st.tabs.iter_mut().find(|t| t.id == id) {
                    t.error = None;
                }
                drop(st);
                render(&ui_evt);
            }
        });
        let ui_err = ui.clone();
        wv.connect_load_failed(move |_, _, _, error| {
            if !error.matches(NetworkError::Cancelled) {
                let mut st = ui_err.state.borrow_mut();
                if let Some(t) = st.tabs.iter_mut().find(|t| t.id == id) {
                    t.error = Some(format!("Could not load page: {}", error.message()));
                }
                drop(st);
                render(&ui_err);
            }
            false
        });

        let frame = GlassCard::with_radius(10.0);
        // WebKit's minimum height can be a single pixel before the first load.
        frame.widget().pack_start(&wv, true, true, 0);
        ui.stack.add_named(frame.widget(), &page_name);
        frame.widget().show_all();
        wv
    };

    #[cfg(not(feature = "browser"))]
    {
        let page = build_stub_stage(initial_url);
        ui.stack.add_named(&page, &page_name);
        page.show_all();
    }

    let entry = TabEntry {
        id,
        title: url::display_host(initial_url),
        url: initial_url.to_owned(),
        #[cfg(feature = "browser")]
        loading: false,
        error: None,
        #[cfg(feature = "browser")]
        view,
    };
    {
        let mut st = ui.state.borrow_mut();
        st.tabs.push(entry);
        st.active_id = id;
    }
    ui.stack.set_visible_child_name(&page_name);
    #[cfg(feature = "browser")]
    if initial_url != ABOUT_BLANK {
        if let Some(view) = ui.active_view() {
            view.load_uri(initial_url);
        }
    }
    render(ui);
}

#[cfg(not(feature = "browser"))]
fn build_stub_stage(current_url: &str) -> Box {
    let wrap = Box::new(Vertical, 12);
    wrap.set_valign(Align::Center);
    wrap.set_halign(Align::Center);

    let hero = GlassHeroCard::new();
    hero.set_radius(12.0);
    hero.widget().set_size_request(520, 220);

    let pad = Box::new(Vertical, 10);
    pad.set_margin_start(28);
    pad.set_margin_end(28);
    pad.set_margin_top(24);
    pad.set_margin_bottom(24);

    let top = Box::new(Horizontal, 10);
    if let Some(img) = finn_ui::tile_icon("flourish.svg", 36) {
        top.add(&img);
    }
    let title = finn_ui::label("WebKitGTK 4.1 Engine Not Enabled");
    style(&title, "heading");
    top.add(&title);

    let detail = finn_ui::label(
        "This build of Flourish was compiled without the optional `browser` feature (webkit2gtk-4.1). URL validation, vertical tabs, and pinned slots work normally, and no page content is faked.",
    );
    detail.set_line_wrap(true);
    style(&detail, "caption");

    let target_lbl = finn_ui::label(&format!("Active URL: {current_url}"));
    target_lbl.set_selectable(true);
    style(&target_lbl, "caption");

    let cmd = GlassCard::with_radius(8.0);
    let cmd_lbl = finn_ui::label("cargo build -p finn-flourish --features browser");
    cmd_lbl.set_selectable(true);
    cmd_lbl.set_margin_start(12);
    cmd_lbl.set_margin_end(12);
    cmd_lbl.set_margin_top(8);
    cmd_lbl.set_margin_bottom(8);
    cmd.add(&cmd_lbl);

    pad.add(&top);
    pad.add(&detail);
    pad.add(&target_lbl);
    pad.add(cmd.widget());
    hero.add(&pad);
    wrap.add(hero.widget());
    wrap
}

fn navigate_active(ui: &UiHandles, target: &str) {
    {
        let mut st = ui.state.borrow_mut();
        let Some(tab) = st.active_mut() else {
            return;
        };
        tab.url = target.to_owned();
        tab.title = url::display_host(target);
        tab.error = None;
    }

    #[cfg(feature = "browser")]
    if let Some(view) = ui.active_view() {
        view.load_uri(target);
    }
    #[cfg(not(feature = "browser"))]
    {
        let page_name = format!("tab-{}", ui.state.borrow().active_id);
        if let Some(old) = ui.stack.child_by_name(&page_name) {
            ui.stack.remove(&old);
        }
        let next = build_stub_stage(target);
        ui.stack.add_named(&next, &page_name);
        next.show_all();
        ui.stack.set_visible_child_name(&page_name);
    }
    render(ui);
}

fn close_tab(ui: &UiHandles, id: u64) {
    let page_name = format!("tab-{id}");
    if let Some(child) = ui.stack.child_by_name(&page_name) {
        ui.stack.remove(&child);
    }
    let need_new = {
        let mut st = ui.state.borrow_mut();
        st.tabs.retain(|t| t.id != id);
        if st.tabs.is_empty() {
            true
        } else {
            if st.active_id == id {
                st.active_id = st.tabs[0].id;
            }
            false
        }
    };
    if need_new {
        create_tab(ui, ABOUT_BLANK);
    } else {
        let active_name = format!("tab-{}", ui.state.borrow().active_id);
        ui.stack.set_visible_child_name(&active_name);
        render(ui);
    }
}

fn render(ui: &UiHandles) {
    let (active, tabs, pins) = {
        let st = ui.state.borrow();
        (st.active().cloned(), st.tabs.clone(), st.pins.clone())
    };

    if let Some(ref cur) = active {
        ui.header_title.set_text(&cur.title);
        ui.state.borrow_mut().syncing_omnibox = true;
        let shown = if cur.url == ABOUT_BLANK { "" } else { &cur.url };
        if ui.omnibox.text().as_str() != shown {
            ui.omnibox.set_text(shown);
            ui.omnibox.set_position(0);
        }
        ui.state.borrow_mut().syncing_omnibox = false;

        // Security lock indicator.
        clear_box(&ui.security_slot);
        let icon = if url::is_secure(&cur.url) {
            icons::tinted_icon("fl-lock", icons::LOCK_SVG, 13, (22, 163, 74, 240))
        } else {
            icons::theme_icon("fl-globe", icons::GLOBE_SVG, 13)
        };
        ui.security_slot.add(&icon);
        ui.security_slot.show_all();

        // Status / error bar.
        if let Some(ref err) = cur.error {
            ui.status_label.set_text(err);
            ui.status_card.widget().show_all();
        } else {
            ui.status_card.widget().hide();
        }

        // Navigation sensitivity.
        #[cfg(feature = "browser")]
        {
            ui.back_btn.set_sensitive(cur.view.can_go_back());
            ui.forward_btn.set_sensitive(cur.view.can_go_forward());
            ui.reload_btn.set_sensitive(cur.loading || cur.url != ABOUT_BLANK);
            clear_box(&ui.reload_btn);
            if cur.loading {
                ui.reload_btn
                    .add(&icons::theme_icon("fl-stop", icons::STOP_SVG, 14));
            } else {
                ui.reload_btn
                    .add(&icons::theme_icon("fl-reload", icons::RELOAD_SVG, 14));
            }
            ui.reload_btn.show_all();
        }
        #[cfg(not(feature = "browser"))]
        {
            ui.back_btn.set_sensitive(false);
            ui.forward_btn.set_sensitive(false);
            ui.reload_btn.set_sensitive(false);
        }

        ui.stack.set_visible_child_name(&format!("tab-{}", cur.id));
    }

    // Pinned quick-link 2x2 grid.
    clear_box(&ui.pins_grid);
    for idx in 0..url::MAX_PIN_SLOTS {
        let pin = pins.get(idx).cloned().flatten();
        let col = (idx % 2) as i32;
        let row = (idx / 2) as i32;
        let btn = Button::new();
        btn.set_relief(gtk::ReliefStyle::None);
        btn.set_size_request(-1, 34);
        let tile = GlassCard::with_radius(8.0);
        let inner = Box::new(Horizontal, 4);
        inner.set_margin_start(6);
        inner.set_margin_end(6);
        inner.set_margin_top(4);
        inner.set_margin_bottom(4);
        if let Some(ref p) = pin {
            inner.add(&icons::theme_icon("fl-pin-set", icons::GLOBE_SVG, 12));
            let lbl = finn_ui::label(&p.label);
            lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
            style(&lbl, "caption");
            inner.add(&lbl);
            btn.set_tooltip_text(Some(&p.url));
        } else {
            inner.set_halign(Align::Center);
            inner.add(&icons::theme_icon("fl-pin-add", icons::PIN_SVG, 12));
            let lbl = finn_ui::label("Pin");
            style(&lbl, "caption");
            inner.add(&lbl);
            btn.set_tooltip_text(Some("Pin current tab URL to this slot"));
        }
        tile.add(&inner);
        btn.add(tile.widget());

        let ui_pin = ui.clone();
        btn.connect_clicked(move |_| {
            if let Some(ref p) = pin {
                navigate_active(&ui_pin, &p.url);
            } else {
                let current_url = ui_pin
                    .state
                    .borrow()
                    .active()
                    .map(|t| t.url.clone())
                    .unwrap_or_default();
                if current_url != ABOUT_BLANK && !current_url.is_empty() {
                    let new_pin = PinnedLink {
                        label: url::display_host(&current_url),
                        url: current_url,
                    };
                    let mut st = ui_pin.state.borrow_mut();
                    if idx < st.pins.len() {
                        st.pins[idx] = Some(new_pin);
                        let _ = url::save_pins(&st.pins);
                    }
                    drop(st);
                    render(&ui_pin);
                } else {
                    let mut st = ui_pin.state.borrow_mut();
                    if let Some(tab) = st.active_mut() {
                        tab.error = Some("Open an http:// or https:// address before pinning it.".into());
                    }
                    drop(st);
                    render(&ui_pin);
                }
            }
        });
        ui.pins_grid.attach(&btn, col, row, 1, 1);
    }
    ui.pins_grid.show_all();

    // Vertical tab cards.
    clear_box(&ui.tab_list);
    let active_id = active.as_ref().map(|t| t.id).unwrap_or(0);
    for tab in tabs {
        let is_active = tab.id == active_id;
        let card = Box::new(Horizontal, 4);
        card.set_app_paintable(true);
        card.connect_draw(move |w, cr| {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            if is_active {
                let (ar, ag, ab, _) = preferences::accent_rgba();
                rounded_rect_path(cr, 0.5, 0.5, (width - 1.0).max(0.0), (height - 1.0).max(0.0), 8.0);
                cr.set_source_rgba(ar, ag, ab, 0.16);
                let _ = cr.fill_preserve();
                cr.set_source_rgba(ar, ag, ab, 0.42);
                cr.set_line_width(0.8);
                let _ = cr.stroke();
            }
            gtk::glib::Propagation::Proceed
        });
        preferences::repaint_on_change(&card);

        let select_btn = Button::new();
        select_btn.set_relief(gtk::ReliefStyle::None);
        let tab_label = finn_ui::label(&tab.title);
        tab_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        select_btn.add(&tab_label);
        let tid = tab.id;
        let ui_sel = ui.clone();
        select_btn.connect_clicked(move |_| {
            ui_sel.state.borrow_mut().active_id = tid;
            render(&ui_sel);
        });

        let close_btn = Button::new();
        close_btn.set_relief(gtk::ReliefStyle::None);
        close_btn.set_tooltip_text(Some("Close tab"));
        close_btn.add(&icons::theme_icon("fl-tab-close", icons::CLOSE_SVG, 11));
        let ui_cls = ui.clone();
        close_btn.connect_clicked(move |_| close_tab(&ui_cls, tid));

        card.pack_start(&select_btn, true, true, 0);
        card.pack_end(&close_btn, false, false, 0);
        ui.tab_list.add(&card);
    }
    ui.tab_list.show_all();
    let _ = components::Emphasis::Normal;
}
