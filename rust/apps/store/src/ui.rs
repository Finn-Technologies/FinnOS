//! 1:1 FinnOS glass UI for Finn Store.

use crate::{
    catalog::{
        self, Category, FlatpakStatus, ItemAction, StoreItem,
    },
    icons,
};
use finn_ui::{
    components,
    glass::{rounded_rect_path, GlassCard, GlassHeroCard, GlassSidebar, GlassWindow, WindowControlsPill},
    gtk, preferences,
    spring::{Spring, SpringController},
    style,
};
use gtk::{prelude::*, Align, Box, Button, EventBox, FlowBox, Label, Orientation::*, ScrolledWindow, SearchEntry};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::mpsc, time::Duration};

fn spawn_task<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    let mut cb = Some(done);
    gtk::glib::timeout_add_local(Duration::from_millis(40), move || match rx.try_recv() {
        Ok(value) => {
            if let Some(f) = cb.take() {
                f(value);
            }
            gtk::glib::ControlFlow::Break
        }
        Err(mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
        Err(_) => gtk::glib::ControlFlow::Break,
    });
}

#[derive(Clone)]
struct AppState {
    category: Category,
    query: String,
    source_label: String,
    items: Vec<StoreItem>,
    remote_items: Option<Vec<StoreItem>>,
    flatpak: FlatpakStatus,
    warning: Option<String>,
    selected: Option<StoreItem>,
    busy: bool,
    status_line: String,
}

impl AppState {
    fn new() -> Self {
        Self {
            category: Category::Discover,
            query: String::new(),
            source_label: "Loading…".into(),
            items: Vec::new(),
            remote_items: None,
            flatpak: FlatpakStatus {
                available: false,
                remotes: Vec::new(),
                detail: "Checking Flatpak…".into(),
            },
            warning: None,
            selected: None,
            busy: false,
            status_line: "Loading catalogue…".into(),
        }
    }
}

#[derive(Clone)]
struct UiHandles {
    window: GlassWindow,
    state: Rc<RefCell<AppState>>,
    nav_buttons: Rc<RefCell<Vec<(Category, Button)>>>,
    flatpak_badge: Label,
    page_title: Label,
    page_subtitle: Label,
    status_label: Label,
    hero_slot: Box,
    warning_slot: Box,
    grid: FlowBox,
    empty_slot: Box,
    drawer_outer: Box,
    search_entry: SearchEntry,
}

pub fn build_window() -> GlassWindow {
    let gw = GlassWindow::new("Store", 920, 580, 12.0);
    let state = Rc::new(RefCell::new(AppState::new()));

    let root = Box::new(Horizontal, 0);

    // 220px frosted glass sidebar.
    let sidebar = GlassSidebar::new(220);
    let side_inner = Box::new(Vertical, 10);
    side_inner.set_margin_start(14);
    side_inner.set_margin_end(14);
    side_inner.set_margin_top(16);
    side_inner.set_margin_bottom(14);

    let brand_row = Box::new(Horizontal, 8);
    if let Some(img) = finn_ui::tile_icon("store.svg", 28) {
        brand_row.add(&img);
    }
    let brand_label = finn_ui::label("Store");
    style(&brand_label, "heading");
    brand_row.add(&brand_label);
    GlassWindow::attach_drag_handle(gw.window(), &brand_row);
    side_inner.add(&brand_row);

    let nav_list = Box::new(Vertical, 4);
    nav_list.set_margin_top(8);
    let nav_buttons: Rc<RefCell<Vec<(Category, Button)>>> = Rc::new(RefCell::new(Vec::new()));
    for (cat, icon_id, icon_svg) in [
        (Category::Discover, "store-cat-discover", icons::DISCOVER_SVG),
        (Category::Installed, "store-cat-installed", icons::INSTALLED_SVG),
        (Category::System, "store-cat-system", icons::SYSTEM_SVG),
        (Category::Productivity, "store-cat-prod", icons::PRODUCTIVITY_SVG),
        (Category::Developer, "store-cat-dev", icons::DEVELOPER_SVG),
        (Category::Media, "store-cat-media", icons::MEDIA_SVG),
    ] {
        let btn = Button::new();
        btn.set_relief(gtk::ReliefStyle::None);
        style(&btn, "nav");
        let row = Box::new(Horizontal, 8);
        row.set_margin_start(4);
        row.set_margin_end(4);
        row.set_margin_top(2);
        row.set_margin_bottom(2);
        row.add(&icons::theme_icon(icon_id, icon_svg, 15));
        let lbl = finn_ui::label(cat.label());
        row.add(&lbl);
        btn.add(&row);
        nav_list.add(&btn);
        nav_buttons.borrow_mut().push((cat, btn));
    }
    side_inner.pack_start(&nav_list, true, true, 0);

    // Honest Flatpak availability card at bottom of sidebar.
    let fp_card = GlassCard::with_radius(8.0);
    let fp_pad = Box::new(Vertical, 3);
    fp_pad.set_margin_start(10);
    fp_pad.set_margin_end(10);
    fp_pad.set_margin_top(8);
    fp_pad.set_margin_bottom(8);
    let fp_title = finn_ui::label("Flatpak");
    style(&fp_title, "caption");
    let flatpak_badge = finn_ui::label("Checking…");
    flatpak_badge.set_line_wrap(true);
    style(&flatpak_badge, "caption");
    fp_pad.add(&fp_title);
    fp_pad.add(&flatpak_badge);
    fp_card.add(&fp_pad);
    side_inner.pack_end(fp_card.widget(), false, false, 0);

    sidebar.widget().pack_start(&side_inner, true, true, 0);

    // Main content column.
    let main_col = Box::new(Vertical, 10);
    main_col.set_margin_start(18);
    main_col.set_margin_end(14);
    main_col.set_margin_top(12);
    main_col.set_margin_bottom(14);

    // Header bar with search pill, Flatpak query action, refresh, and WindowControlsPill.
    let header = Box::new(Horizontal, 8);
    let search_entry = components::search("Search apps or Flatpak");
    style(&search_entry, "glass-search");
    search_entry.set_width_request(250);
    search_entry.set_valign(Align::Center);

    let flatpak_btn = components::button("Search Flatpak", components::Emphasis::Normal);
    flatpak_btn.set_valign(Align::Center);

    let refresh_btn = Button::new();
    refresh_btn.set_tooltip_text(Some("Refresh catalogue"));
    refresh_btn.set_valign(Align::Center);
    refresh_btn.set_relief(gtk::ReliefStyle::None);
    refresh_btn.add(&icons::theme_icon("store-refresh", icons::REFRESH_SVG, 16));

    let controls = WindowControlsPill::new(gw.window());

    header.pack_start(&search_entry, true, true, 0);
    header.pack_start(&flatpak_btn, false, false, 0);
    header.pack_start(&refresh_btn, false, false, 0);
    header.pack_end(controls.widget(), false, false, 0);
    GlassWindow::attach_drag_handle(gw.window(), &header);

    // Title & status row.
    let title_row = Box::new(Horizontal, 8);
    let title_stack = Box::new(Vertical, 1);
    let page_title = finn_ui::label("Discover");
    style(&page_title, "heading");
    let page_subtitle = finn_ui::label("FinnOS applications and Flatpak search");
    style(&page_subtitle, "caption");
    title_stack.add(&page_title);
    title_stack.add(&page_subtitle);
    let status_label = finn_ui::label("Loading catalogue…");
    style(&status_label, "caption");
    status_label.set_valign(Align::End);
    status_label.set_halign(Align::End);
    title_row.pack_start(&title_stack, true, true, 0);
    title_row.pack_end(&status_label, false, false, 0);

    // Body split: scrollable stage + slide-in detail drawer.
    let body_split = Box::new(Horizontal, 12);
    let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let stage = Box::new(Vertical, 12);
    stage.set_margin_end(4);

    let warning_slot = Box::new(Vertical, 6);
    let hero_slot = Box::new(Vertical, 0);

    let grid = FlowBox::new();
    grid.set_selection_mode(gtk::SelectionMode::None);
    grid.set_column_spacing(10);
    grid.set_row_spacing(10);
    grid.set_homogeneous(true);
    grid.set_min_children_per_line(2);
    grid.set_max_children_per_line(3);
    grid.set_valign(Align::Start);

    let empty_slot = Box::new(Vertical, 6);

    stage.add(&warning_slot);
    stage.add(&hero_slot);
    stage.add(&grid);
    stage.add(&empty_slot);
    scroll.add(&stage);

    let drawer_outer = Box::new(Vertical, 0);
    drawer_outer.set_width_request(248);
    drawer_outer.set_no_show_all(true);

    body_split.pack_start(&scroll, true, true, 0);
    body_split.pack_end(&drawer_outer, false, false, 0);

    main_col.pack_start(&header, false, false, 0);
    main_col.pack_start(&title_row, false, false, 0);
    main_col.pack_start(&body_split, true, true, 0);

    root.pack_start(sidebar.widget(), false, false, 0);
    root.pack_start(&main_col, true, true, 0);
    gw.set_child(&root);

    let ui = UiHandles {
        window: gw.clone(),
        state,
        nav_buttons,
        flatpak_badge,
        page_title,
        page_subtitle,
        status_label,
        hero_slot,
        warning_slot,
        grid,
        empty_slot,
        drawer_outer,
        search_entry: search_entry.clone(),
    };

    // Wire category buttons.
    for (cat, btn) in ui.nav_buttons.borrow().iter() {
        let cat = *cat;
        let ui_nav = ui.clone();
        btn.connect_clicked(move |_| {
            {
                let mut st = ui_nav.state.borrow_mut();
                st.category = cat;
                st.remote_items = None;
            }
            render(&ui_nav);
        });
    }

    // Wire search filtering.
    {
        let ui_s = ui.clone();
        search_entry.connect_search_changed(move |entry| {
            {
                let mut st = ui_s.state.borrow_mut();
                st.query = entry.text().to_string();
                if st.query.trim().is_empty() {
                    st.remote_items = None;
                }
            }
            render(&ui_s);
        });
    }

    // Wire Flatpak remote search button.
    {
        let ui_fp = ui.clone();
        let fp_btn_weak = flatpak_btn.downgrade();
        flatpak_btn.connect_clicked(move |_| {
            let query = ui_fp.search_entry.text().to_string();
            {
                let mut st = ui_fp.state.borrow_mut();
                st.query = query.clone();
                st.busy = true;
                st.status_line = "Searching Flatpak remotes…".into();
            }
            render(&ui_fp);
            if let Some(b) = fp_btn_weak.upgrade() {
                b.set_sensitive(false);
            }
            let ui_done = ui_fp.clone();
            let fp_btn_done = fp_btn_weak.clone();
            spawn_task(
                move || catalog::search_flatpak(&query),
                move |res| {
                    if let Some(b) = fp_btn_done.upgrade() {
                        b.set_sensitive(true);
                    }
                    {
                        let mut st = ui_done.state.borrow_mut();
                        st.busy = false;
                        match res {
                            Ok(rows) => {
                                st.status_line = format!("Flatpak · {} results", rows.len());
                                st.remote_items = Some(rows);
                                st.category = Category::Discover;
                                st.warning = None;
                            }
                            Err(err) => {
                                st.remote_items = Some(Vec::new());
                                st.status_line = "Flatpak unavailable".into();
                                st.warning = Some(err);
                            }
                        }
                    }
                    render(&ui_done);
                },
            );
        });
    }

    // Refresh catalogue button.
    {
        let ui_ref = ui.clone();
        refresh_btn.connect_clicked(move |_| reload_catalogue(&ui_ref));
    }

    // Initial load.
    reload_catalogue(&ui);
    gw
}

fn reload_catalogue(ui: &UiHandles) {
    {
        let mut st = ui.state.borrow_mut();
        st.busy = true;
        st.remote_items = None;
        st.status_line = "Refreshing…".into();
    }
    render(ui);
    let ui_done = ui.clone();
    spawn_task(catalog::load_catalogue, move |snap| {
        {
            let mut st = ui_done.state.borrow_mut();
            st.busy = false;
            st.source_label = snap.source_label;
            let count = snap.items.len();
            st.status_line = format!("{} · {} apps", st.source_label, count);
            st.items = snap.items;
            st.flatpak = snap.flatpak;
            st.warning = snap.warning;
            if let Some(sel) = st.selected.clone() {
                st.selected = st.items.iter().find(|i| i.id == sel.id).cloned();
            }
        }
        render(&ui_done);
    });
}

fn clear_box(container: &impl IsA<gtk::Container>) {
    for child in container.children() {
        container.remove(&child);
    }
}

fn render(ui: &UiHandles) {
    let st = ui.state.borrow().clone();

    // Update active sidebar nav highlight.
    for (cat, btn) in ui.nav_buttons.borrow().iter() {
        let ctx = btn.style_context();
        if *cat == st.category {
            ctx.add_class("active");
        } else {
            ctx.remove_class("active");
        }
    }

    ui.flatpak_badge.set_text(&st.flatpak.detail);
    ui.page_title.set_text(st.category.label());
    ui.page_subtitle.set_text(if st.remote_items.is_some() {
        "Per-user Flatpak search results"
    } else {
        st.category.description()
    });
    ui.status_label.set_text(&st.status_line);

    // Warning / honest status card.
    clear_box(&ui.warning_slot);
    if let Some(warn) = &st.warning {
        let card = GlassCard::with_radius(8.0);
        let pad = Box::new(Vertical, 4);
        pad.set_margin_start(12);
        pad.set_margin_end(12);
        pad.set_margin_top(10);
        pad.set_margin_bottom(10);
        let lbl = finn_ui::label(warn);
        lbl.set_line_wrap(true);
        lbl.set_selectable(true);
        style(&lbl, "caption");
        pad.add(&lbl);
        card.add(&pad);
        ui.warning_slot.add(card.widget());
    }
    ui.warning_slot.show_all();

    // Featured hero card on Discover when not actively searching.
    clear_box(&ui.hero_slot);
    let show_hero = st.category == Category::Discover
        && st.query.trim().is_empty()
        && st.remote_items.is_none()
        && !st.items.is_empty();
    if show_hero {
        let installed_count = catalog::installed_native_count(&st.items);
        let hero = GlassHeroCard::new();
        hero.set_radius(10.0);
        let row = Box::new(Horizontal, 16);
        row.set_margin_start(18);
        row.set_margin_end(18);
        row.set_margin_top(16);
        row.set_margin_bottom(16);

        let copy = Box::new(Vertical, 6);
        let kicker = finn_ui::label("FINNOS SUITE");
        style(&kicker, "caption");
        let headline = finn_ui::label(&format!(
            "{installed_count} native {} ready to launch",
            if installed_count == 1 { "app" } else { "apps" }
        ));
        style(&headline, "heading");
        let detail = finn_ui::label(&format!(
            "Loaded from {}. Select any app for details, launch, or per-user Flatpak actions.",
            st.source_label
        ));
        detail.set_line_wrap(true);
        style(&detail, "caption");

        let cta = components::button("View Installed", components::Emphasis::Primary);
        cta.set_halign(Align::Start);
        let ui_cta = ui.clone();
        cta.connect_clicked(move |_| {
            {
                let mut s = ui_cta.state.borrow_mut();
                s.category = Category::Installed;
                s.remote_items = None;
            }
            render(&ui_cta);
        });

        copy.add(&kicker);
        copy.add(&headline);
        copy.add(&detail);
        copy.add(&cta);

        let icon_cluster = Box::new(Horizontal, 6);
        icon_cluster.set_valign(Align::Center);
        for icon_name in ["settings-app.svg", "files.svg", "notes.svg", "terminal.svg"] {
            if let Some(img) = finn_ui::tile_icon(icon_name, 38) {
                icon_cluster.add(&img);
            }
        }

        row.pack_start(&copy, true, true, 0);
        row.pack_end(&icon_cluster, false, false, 0);
        hero.add(&row);
        ui.hero_slot.add(hero.widget());
    }
    ui.hero_slot.show_all();

    // App grid.
    clear_box(&ui.grid);
    clear_box(&ui.empty_slot);
    let visible = if let Some(ref remote) = st.remote_items {
        remote.clone()
    } else {
        catalog::filter_items(&st.items, st.category, &st.query)
    };

    if visible.is_empty() && !st.busy {
        let empty = GlassCard::with_radius(10.0);
        let pad = Box::new(Vertical, 6);
        pad.set_margin_start(18);
        pad.set_margin_end(18);
        pad.set_margin_top(18);
        pad.set_margin_bottom(18);
        let title = finn_ui::label(if st.remote_items.is_some() {
            "No Flatpak results"
        } else {
            "No matching applications"
        });
        style(&title, "heading");
        let body = finn_ui::label(if st.remote_items.is_some() {
            "No per-user Flatpak packages matched this query or remotes are not configured."
        } else {
            "Try another category or search term."
        });
        body.set_line_wrap(true);
        style(&body, "caption");
        pad.add(&title);
        pad.add(&body);
        empty.add(&pad);
        ui.empty_slot.add(empty.widget());
    } else {
        for item in visible {
            let selected = st
                .selected
                .as_ref()
                .is_some_and(|s| s.id == item.id && s.source == item.source);
            let card = build_app_card(item, selected, ui.clone());
            ui.grid.add(&card);
        }
    }
    ui.grid.show_all();
    ui.empty_slot.show_all();

    // Detail drawer.
    render_drawer(ui, st.selected.as_ref());
}

fn build_app_card(item: StoreItem, selected: bool, ui: UiHandles) -> EventBox {
    let eb = EventBox::new();
    eb.set_visible_window(false);
    eb.add_events(
        gtk::gdk::EventMask::ENTER_NOTIFY_MASK
            | gtk::gdk::EventMask::LEAVE_NOTIFY_MASK
            | gtk::gdk::EventMask::BUTTON_PRESS_MASK,
    );

    let card = GlassCard::with_radius(10.0);
    let hover = Rc::new(Cell::new(0.0_f64));
    let hover_draw = hover.clone();
    card.widget().connect_draw(move |w, cr| {
        let t = hover_draw.get().clamp(0.0, 1.0);
        if t > 0.005 || selected {
            let width = f64::from(w.allocated_width());
            let height = f64::from(w.allocated_height());
            let (ar, ag, ab, _) = preferences::accent_rgba();
            rounded_rect_path(cr, 1.0, 1.0, (width - 2.0).max(0.0), (height - 2.0).max(0.0), 10.0);
            if selected {
                cr.set_source_rgba(ar, ag, ab, 0.14);
                let _ = cr.fill_preserve();
                cr.set_source_rgba(ar, ag, ab, 0.65);
                cr.set_line_width(1.25);
                let _ = cr.stroke();
            } else {
                cr.set_source_rgba(ar, ag, ab, 0.06 * t);
                let _ = cr.fill();
            }
        }
        gtk::glib::Propagation::Proceed
    });

    let inner = Box::new(Vertical, 8);
    inner.set_margin_start(12);
    inner.set_margin_end(12);
    inner.set_margin_top(12);
    inner.set_margin_bottom(12);

    let top = Box::new(Horizontal, 10);
    if let Some(img) = item
        .icon
        .as_deref()
        .and_then(|name| finn_ui::app_icon_at(name, 40))
    {
        top.add(&img);
    } else {
        top.add(&icons::theme_icon("store-pkg-fallback", icons::PRODUCTIVITY_SVG, 28));
    }

    let meta = Box::new(Vertical, 2);
    let name = finn_ui::label(&item.name);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let badge_text = if item.installed {
        format!("{} · Installed", item.source)
    } else {
        item.source.clone()
    };
    let badge = finn_ui::label(&badge_text);
    style(&badge, "caption");
    badge.set_ellipsize(gtk::pango::EllipsizeMode::End);
    meta.add(&name);
    meta.add(&badge);
    top.pack_start(&meta, true, true, 0);

    let note = finn_ui::label(&item.note);
    note.set_line_wrap(true);
    note.set_lines(2);
    note.set_ellipsize(gtk::pango::EllipsizeMode::End);
    style(&note, "caption");

    inner.add(&top);
    inner.add(&note);
    card.add(&inner);
    eb.add(card.widget());

    let hover_anim = hover.clone();
    let weak_card = card.widget().downgrade();
    let spring = SpringController::new(card.widget(), Spring::hover(0.0), move |v| {
        hover_anim.set(v);
        if let Some(c) = weak_card.upgrade() {
            c.queue_draw();
        }
    });
    let s_in = spring.clone();
    eb.connect_enter_notify_event(move |_, _| {
        s_in.set_target(1.0);
        gtk::glib::Propagation::Proceed
    });
    let s_out = spring;
    eb.connect_leave_notify_event(move |_, _| {
        s_out.set_target(0.0);
        gtk::glib::Propagation::Proceed
    });

    eb.connect_button_press_event(move |_, ev| {
        if ev.button() == 1 {
            ui.state.borrow_mut().selected = Some(item.clone());
            render(&ui);
            return gtk::glib::Propagation::Stop;
        }
        gtk::glib::Propagation::Proceed
    });

    eb
}

fn render_drawer(ui: &UiHandles, selected: Option<&StoreItem>) {
    clear_box(&ui.drawer_outer);
    let Some(item) = selected.cloned() else {
        ui.drawer_outer.hide();
        return;
    };

    let drawer = GlassCard::with_radius(10.0);
    let pad = Box::new(Vertical, 10);
    pad.set_margin_start(14);
    pad.set_margin_end(14);
    pad.set_margin_top(12);
    pad.set_margin_bottom(14);

    let top_bar = Box::new(Horizontal, 6);
    let drawer_title = finn_ui::label("Details");
    style(&drawer_title, "caption");
    let close_btn = Button::new();
    close_btn.set_relief(gtk::ReliefStyle::None);
    close_btn.set_tooltip_text(Some("Close details"));
    close_btn.add(&icons::theme_icon("store-close", icons::CLOSE_SVG, 14));
    let ui_close = ui.clone();
    close_btn.connect_clicked(move |_| {
        ui_close.state.borrow_mut().selected = None;
        render(&ui_close);
    });
    top_bar.pack_start(&drawer_title, true, true, 0);
    top_bar.pack_end(&close_btn, false, false, 0);

    let icon_wrap = Box::new(Horizontal, 0);
    icon_wrap.set_halign(Align::Start);
    if let Some(img) = item
        .icon
        .as_deref()
        .and_then(|name| finn_ui::app_icon_at(name, 64))
    {
        icon_wrap.add(&img);
    } else {
        icon_wrap.add(&icons::theme_icon("store-detail-pkg", icons::PRODUCTIVITY_SVG, 40));
    }

    let name_lbl = finn_ui::label(&item.name);
    style(&name_lbl, "heading");
    name_lbl.set_line_wrap(true);

    let id_lbl = finn_ui::label(&item.id);
    style(&id_lbl, "caption");
    id_lbl.set_selectable(true);

    let meta_lbl = finn_ui::label(&format!(
        "Source: {}  ·  Category: {}\nStatus: {}",
        item.source,
        item.category.label(),
        if item.installed { "Installed" } else { "Not installed" }
    ));
    style(&meta_lbl, "caption");
    meta_lbl.set_line_wrap(true);

    let note_lbl = finn_ui::label(&item.note);
    note_lbl.set_line_wrap(true);
    note_lbl.set_selectable(true);

    let feedback = finn_ui::label("");
    style(&feedback, "caption");
    feedback.set_line_wrap(true);
    feedback.set_selectable(true);

    pad.add(&top_bar);
    pad.add(&icon_wrap);
    pad.add(&name_lbl);
    pad.add(&id_lbl);
    pad.add(&meta_lbl);
    pad.add(&note_lbl);

    match item.action.clone() {
        ItemAction::Launch(id) => {
            let launch_btn = components::button("Launch", components::Emphasis::Primary);
            let fb = feedback.clone();
            launch_btn.connect_clicked(move |b| {
                b.set_sensitive(false);
                fb.set_text("Launching…");
                let b = b.clone();
                let fb = fb.clone();
                let id = id.clone();
                spawn_task(
                    move || finn_session_client::launch(&id, None).map_err(|e| e.to_string()),
                    move |res| {
                        b.set_sensitive(true);
                        match res {
                            Ok(()) => fb.set_text("Launch requested."),
                            Err(e) => fb.set_text(&format!("Launch failed: {e}")),
                        }
                    },
                );
            });
            pad.add(&launch_btn);
        }
        ItemAction::InstallFlatpak { remote, id, branch } => {
            let install_btn = components::button("Install Flatpak", components::Emphasis::Primary);
            let win = ui.window.window().clone();
            let fb = feedback.clone();
            let ui_after = ui.clone();
            install_btn.connect_clicked(move |b| {
                let text = format!(
                    "Install {id} ({branch}) from remote '{remote}' for your user account?"
                );
                let dlg = gtk::MessageDialog::new(
                    Some(&win),
                    gtk::DialogFlags::MODAL,
                    gtk::MessageType::Question,
                    gtk::ButtonsType::Cancel,
                    &text,
                );
                dlg.add_button("Install", gtk::ResponseType::Accept);
                dlg.set_default_response(gtk::ResponseType::Cancel);
                let resp = dlg.run();
                dlg.close();
                if resp != gtk::ResponseType::Accept {
                    return;
                }
                b.set_sensitive(false);
                fb.set_text("Installing via flatpak…");
                let b = b.clone();
                let fb = fb.clone();
                let ui_after = ui_after.clone();
                let (remote, id, branch) = (remote.clone(), id.clone(), branch.clone());
                spawn_task(
                    move || catalog::install_flatpak(&remote, &id, &branch),
                    move |res| {
                        b.set_sensitive(true);
                        match res {
                            Ok(()) => {
                                fb.set_text("Installed for your account.");
                                reload_catalogue(&ui_after);
                            }
                            Err(e) => fb.set_text(&e),
                        }
                    },
                );
            });
            pad.add(&install_btn);
        }
        ItemAction::UninstallFlatpak { id, branch } => {
            let remove_btn = components::button("Uninstall Flatpak", components::Emphasis::Destructive);
            let win = ui.window.window().clone();
            let fb = feedback.clone();
            let ui_after = ui.clone();
            remove_btn.connect_clicked(move |b| {
                let text = format!("Uninstall {id} ({branch}) from your user account?");
                let dlg = gtk::MessageDialog::new(
                    Some(&win),
                    gtk::DialogFlags::MODAL,
                    gtk::MessageType::Warning,
                    gtk::ButtonsType::Cancel,
                    &text,
                );
                dlg.add_button("Uninstall", gtk::ResponseType::Accept);
                dlg.set_default_response(gtk::ResponseType::Cancel);
                let resp = dlg.run();
                dlg.close();
                if resp != gtk::ResponseType::Accept {
                    return;
                }
                b.set_sensitive(false);
                fb.set_text("Uninstalling via flatpak…");
                let b = b.clone();
                let fb = fb.clone();
                let ui_after = ui_after.clone();
                let (id, branch) = (id.clone(), branch.clone());
                spawn_task(
                    move || catalog::uninstall_flatpak(&id, &branch),
                    move |res| {
                        b.set_sensitive(true);
                        match res {
                            Ok(()) => {
                                fb.set_text("Uninstalled.");
                                reload_catalogue(&ui_after);
                            }
                            Err(e) => fb.set_text(&e),
                        }
                    },
                );
            });
            pad.add(&remove_btn);
        }
        ItemAction::Unavailable => {
            let hint = finn_ui::label("Launch unavailable while the session broker is offline or this package is not installed.");
            style(&hint, "caption");
            hint.set_line_wrap(true);
            pad.add(&hint);
        }
    }

    pad.add(&feedback);
    drawer.add(&pad);
    ui.drawer_outer.pack_start(drawer.widget(), true, true, 0);
    ui.drawer_outer.show_all();
    ui.drawer_outer.show();
}
