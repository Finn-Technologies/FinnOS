//! 1:1 FinnOS glass AI chat interface for DeepSystem.

use crate::{
    client::{self, ConnectionState, DEFAULT_PORT},
    icons,
    store::{ChatStore, Role},
};
use finn_ui::{
    components,
    glass::{rounded_rect_path, GlassCard, GlassHeroCard, GlassSidebar, GlassWindow, WindowControlsPill},
    gtk, preferences, style,
};
use gtk::{gdk, prelude::*, Align, Box, Button, Entry, Label, Orientation::*, Overlay, ScrolledWindow, TextView};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};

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

struct AppState {
    store: ChatStore,
    port: u16,
    model: String,
    connection: ConnectionState,
    pending_cancel: Option<Arc<AtomicBool>>,
}

#[derive(Clone)]
struct UiHandles {
    state: Rc<RefCell<AppState>>,
    convo_list: Box,
    chat_title: Label,
    endpoint_pill: Label,
    status_badge: Label,
    messages_box: Box,
    scroll: ScrolledWindow,
    model_entry: Entry,
    send_btn: Button,
    cancel_btn: Button,
    input_view: TextView,
}

pub fn build_window() -> GlassWindow {
    let gw = GlassWindow::new("FinnIntelligence", 880, 560, 12.0);
    let state = Rc::new(RefCell::new(AppState {
        store: ChatStore::new(),
        port: DEFAULT_PORT,
        model: String::new(),
        connection: ConnectionState::Unchecked,
        pending_cancel: None,
    }));

    let root = Box::new(Horizontal, 0);
    let root_overlay = Overlay::new();
    root_overlay.add(&root);

    // 230px frosted glass sidebar.
    let sidebar = GlassSidebar::new(230);
    let side_inner = Box::new(Vertical, 10);
    side_inner.set_margin_start(12);
    side_inner.set_margin_end(12);
    side_inner.set_margin_top(16);
    side_inner.set_margin_bottom(12);

    let brand = Box::new(Horizontal, 8);
    if let Some(img) = finn_ui::tile_icon("deepsystem.svg", 26) {
        brand.add(&img);
    } else {
        brand.add(&icons::theme_icon("ds-spark", icons::SPARK_SVG, 18));
    }
    let brand_lbl = finn_ui::label("FinnIntelligence");
    style(&brand_lbl, "heading");
    brand.add(&brand_lbl);
    GlassWindow::attach_drag_handle(gw.window(), &brand);
    side_inner.add(&brand);

    let new_chat_btn = Button::new();
    let new_row = Box::new(Horizontal, 6);
    new_row.set_halign(Align::Center);
    new_row.add(&icons::theme_icon("ds-plus", icons::PLUS_SVG, 14));
    new_row.add(&finn_ui::label("New Chat"));
    new_chat_btn.add(&new_row);
    style(&new_chat_btn, "suggested-action");
    side_inner.add(&new_chat_btn);

    let convo_scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    convo_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let convo_list = Box::new(Vertical, 4);
    convo_scroll.add(&convo_list);
    side_inner.pack_start(&convo_scroll, true, true, 0);

    // Local loopback endpoint card.
    let ep_card = GlassCard::with_radius(8.0);
    let ep_pad = Box::new(Vertical, 6);
    ep_pad.set_margin_start(10);
    ep_pad.set_margin_end(10);
    ep_pad.set_margin_top(9);
    ep_pad.set_margin_bottom(9);

    let ep_hdr = Box::new(Horizontal, 4);
    let ep_title = finn_ui::label("Local Endpoint");
    style(&ep_title, "caption");
    let status_badge = finn_ui::label("Not checked");
    style(&status_badge, "caption");
    ep_hdr.pack_start(&ep_title, true, true, 0);
    ep_hdr.pack_end(&status_badge, false, false, 0);

    let port_row = Box::new(Horizontal, 4);
    let host_lbl = finn_ui::label("127.0.0.1:");
    style(&host_lbl, "caption");
    let port_entry = Entry::new();
    port_entry.set_text(&DEFAULT_PORT.to_string());
    port_entry.set_width_chars(6);
    port_entry.set_placeholder_text(Some("8080"));
    let check_btn = components::button("Check", components::Emphasis::Normal);
    port_row.add(&host_lbl);
    port_row.pack_start(&port_entry, true, true, 0);
    port_row.add(&check_btn);

    let model_entry = Entry::new();
    model_entry.set_placeholder_text(Some("Model ID (opt-in)"));

    ep_pad.add(&ep_hdr);
    ep_pad.add(&port_row);
    ep_pad.add(&model_entry);
    ep_card.add(&ep_pad);
    side_inner.pack_end(ep_card.widget(), false, false, 0);

    sidebar.widget().pack_start(&side_inner, true, true, 0);

    // Main chat column.
    let main_col = Box::new(Vertical, 10);
    main_col.set_margin_start(18);
    main_col.set_margin_end(14);
    main_col.set_margin_top(12);
    main_col.set_margin_bottom(14);

    let header = Box::new(Horizontal, 8);
    let chat_title = finn_ui::label("New Chat");
    style(&chat_title, "heading");
    chat_title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let endpoint_pill = finn_ui::label("http://127.0.0.1:8080");
    style(&endpoint_pill, "caption");
    let controls = WindowControlsPill::new(gw.window());

    header.pack_start(&chat_title, true, true, 0);
    header.pack_start(&endpoint_pill, false, false, 8);
    header.pack_end(controls.widget(), false, false, 0);
    GlassWindow::attach_drag_handle(gw.window(), &header);

    let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let messages_box = Box::new(Vertical, 10);
    messages_box.set_margin_end(6);
    messages_box.set_margin_top(4);
    messages_box.set_margin_bottom(4);
    scroll.add(&messages_box);

    // Multiline input bar.
    let composer = GlassCard::with_radius(12.0);
    let comp_row = Box::new(Horizontal, 8);
    comp_row.set_margin_start(10);
    comp_row.set_margin_end(8);
    comp_row.set_margin_top(8);
    comp_row.set_margin_bottom(8);

    let input_scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    input_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    input_scroll.set_min_content_height(38);
    input_scroll.set_max_content_height(104);
    let input_view = TextView::new();
    input_view.set_wrap_mode(gtk::WrapMode::WordChar);
    input_view.set_tooltip_text(Some("Message local model (Ctrl+Enter to send)"));
    input_scroll.add(&input_view);

    // Right-click writing tools on the composer text (Proofread, Rewrite,
    // tones, Summary/Key Points/Table/List, Translate, Ask, custom change).
    let writing = finn_ui::intelligence::WritingTools::new(&input_view, &root_overlay);
    {
        let writing_menu = writing.clone();
        let overlay_ref = root_overlay.clone();
        input_view.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
        input_view.connect_button_press_event(move |view, ev| {
            if ev.button() == 3 {
                let (lx, ly) = (ev.position().0 as i32, ev.position().1 as i32);
                let (x, y) = view
                    .translate_coordinates(&overlay_ref, lx, ly)
                    .unwrap_or((lx, ly));
                writing_menu.show_for_point(x, y);
                return gtk::glib::Propagation::Stop;
            }
            gtk::glib::Propagation::Proceed
        });
    }

    let btn_col = Box::new(Horizontal, 6);
    btn_col.set_valign(Align::End);

    let cancel_btn = Button::new();
    let cancel_inner = Box::new(Horizontal, 4);
    cancel_inner.add(&icons::theme_icon("ds-stop", icons::STOP_SVG, 13));
    cancel_inner.add(&finn_ui::label("Cancel"));
    cancel_btn.add(&cancel_inner);
    cancel_btn.set_sensitive(false);

    let send_btn = Button::new();
    let send_inner = Box::new(Horizontal, 4);
    send_inner.add(&icons::theme_icon("ds-send", icons::SEND_SVG, 13));
    send_inner.add(&finn_ui::label("Send"));
    send_btn.add(&send_inner);
    style(&send_btn, "suggested-action");

    btn_col.add(&cancel_btn);
    btn_col.add(&send_btn);

    comp_row.pack_start(&input_scroll, true, true, 0);
    comp_row.pack_end(&btn_col, false, false, 0);
    composer.add(&comp_row);

    main_col.pack_start(&header, false, false, 0);
    main_col.pack_start(&scroll, true, true, 0);
    main_col.pack_start(composer.widget(), false, false, 0);

    root.pack_start(sidebar.widget(), false, false, 0);
    root.pack_start(&main_col, true, true, 0);
    gw.set_child(&root_overlay);

    let ui = UiHandles {
        state,
        convo_list,
        chat_title,
        endpoint_pill,
        status_badge,
        messages_box,
        scroll,
        model_entry,
        send_btn,
        cancel_btn,
        input_view,
    };

    // New chat action.
    {
        let ui_new = ui.clone();
        new_chat_btn.connect_clicked(move |_| {
            cancel_inflight(&ui_new);
            ui_new.state.borrow_mut().store.new_conversation();
            render(&ui_new);
        });
    }

    // Port input sync.
    {
        let ui_p = ui.clone();
        port_entry.connect_changed(move |entry| {
            let text = entry.text();
            let mut st = ui_p.state.borrow_mut();
            match client::validate_loopback_port(&text) {
                Ok(p) => {
                    st.port = p;
                    st.connection = ConnectionState::Unchecked;
                    drop(st);
                    ui_p.endpoint_pill.set_text(&client::endpoint_url(p));
                    ui_p.status_badge.set_text("Not checked");
                }
                Err(_) => {
                    drop(st);
                    ui_p.endpoint_pill.set_text("Invalid port");
                    ui_p.status_badge.set_text("Invalid");
                }
            }
        });
    }

    // Model input sync.
    {
        let ui_m = ui.clone();
        ui.model_entry.connect_changed(move |entry| {
            ui_m.state.borrow_mut().model = entry.text().trim().to_owned();
        });
    }

    // Explicit opt-in Check connection button.
    {
        let ui_chk = ui.clone();
        let port_entry = port_entry.clone();
        check_btn.connect_clicked(move |btn| {
            let port = match client::validate_loopback_port(&port_entry.text()) {
                Ok(p) => p,
                Err(err) => {
                    ui_chk.state.borrow_mut().connection = ConnectionState::Offline(err);
                    render(&ui_chk);
                    return;
                }
            };
            {
                let mut st = ui_chk.state.borrow_mut();
                st.port = port;
                st.connection = ConnectionState::Checking;
            }
            btn.set_sensitive(false);
            render(&ui_chk);
            let btn_done = btn.clone();
            let ui_done = ui_chk.clone();
            spawn_task(
                move || client::check_connection(port),
                move |res| {
                    btn_done.set_sensitive(true);
                    let mut st = ui_done.state.borrow_mut();
                    if let ConnectionState::Online { ref models } = res {
                        if st.model.is_empty() {
                            if let Some(first) = models.first() {
                                st.model = first.clone();
                                ui_done.model_entry.set_text(first);
                            }
                        }
                    }
                    st.connection = res;
                    drop(st);
                    render(&ui_done);
                },
            );
        });
    }

    // Cancel button.
    {
        let ui_cancel = ui.clone();
        cancel_btn_connect(&ui_cancel);
    }

    // Send button and Ctrl+Enter shortcut.
    {
        let ui_send = ui.clone();
        ui.send_btn.connect_clicked(move |_| send_prompt(&ui_send));
    }
    {
        let ui_key = ui.clone();
        ui.input_view.connect_key_press_event(move |_, ev| {
            let ctrl = ev.state().contains(gdk::ModifierType::CONTROL_MASK);
            if ctrl && matches!(ev.keyval(), gdk::keys::constants::Return | gdk::keys::constants::KP_Enter) {
                send_prompt(&ui_key);
                return gtk::glib::Propagation::Stop;
            }
            gtk::glib::Propagation::Proceed
        });
    }

    render(&ui);
    gw
}

fn cancel_btn_connect(ui: &UiHandles) {
    let ui_c = ui.clone();
    ui.cancel_btn.connect_clicked(move |_| {
        cancel_inflight(&ui_c);
        render(&ui_c);
    });
}

fn cancel_inflight(ui: &UiHandles) {
    if let Some(flag) = ui.state.borrow_mut().pending_cancel.take() {
        flag.store(true, Ordering::Relaxed);
    }
}

fn send_prompt(ui: &UiHandles) {
    let Some(buffer) = ui.input_view.buffer() else {
        return;
    };
    let start = buffer.start_iter();
    let end = buffer.end_iter();
    let prompt = buffer.text(&start, &end, false).unwrap_or_default().trim().to_owned();
    if prompt.is_empty() {
        return;
    }

    let (port, model, history, target_convo_id, cancel_flag) = {
        let mut st = ui.state.borrow_mut();
        if st.pending_cancel.is_some() {
            return;
        }
        if st.model.trim().is_empty() {
            if let Some(c) = st.store.active_mut() {
                c.push_message(
                    Role::Error,
                    "Enter a model ID in the Local Endpoint panel (or click Check to discover models from 127.0.0.1).",
                );
            }
            drop(st);
            render(ui);
            return;
        }
        let target_id = st.store.active_id;
        let history = {
            let c = st.store.active_mut().expect("active conversation");
            c.push_message(Role::User, prompt);
            c.messages.clone()
        };
        let cancel = Arc::new(AtomicBool::new(false));
        st.pending_cancel = Some(cancel.clone());
        (st.port, st.model.clone(), history, target_id, cancel)
    };

    buffer.set_text("");
    render(ui);

    let ui_done = ui.clone();
    let cancel_worker = cancel_flag.clone();
    spawn_task(
        move || client::send_chat_completion(port, &model, &history, cancel_worker),
        move |res| {
            let mut st = ui_done.state.borrow_mut();
            let was_active = st
                .pending_cancel
                .as_ref()
                .is_some_and(|f| Arc::ptr_eq(f, &cancel_flag));
            if was_active {
                st.pending_cancel = None;
            }
            let cancelled = cancel_flag.load(Ordering::Relaxed);
            if !cancelled {
                if let Some(convo) = st
                    .store
                    .conversations
                    .iter_mut()
                    .find(|c| c.id == target_convo_id)
                {
                    match res {
                        Ok(reply) => convo.push_message(Role::Assistant, reply),
                        Err(err) => convo.push_message(Role::Error, err),
                    }
                }
            } else if let Some(convo) = st
                .store
                .conversations
                .iter_mut()
                .find(|c| c.id == target_convo_id)
            {
                convo.push_message(Role::Error, "Request cancelled.");
            }
            drop(st);
            render(&ui_done);
        },
    );
}

fn clear_box(container: &impl IsA<gtk::Container>) {
    for child in container.children() {
        container.remove(&child);
    }
}

fn render(ui: &UiHandles) {
    let (active_id, active_title, active_messages, convos, port, connection, busy) = {
        let st = ui.state.borrow();
        let active = st.store.active().cloned();
        (
            st.store.active_id,
            active.as_ref().map(|c| c.title.clone()).unwrap_or_default(),
            active.map(|c| c.messages).unwrap_or_default(),
            st.store
                .conversations
                .iter()
                .map(|c| (c.id, c.title.clone()))
                .collect::<Vec<_>>(),
            st.port,
            st.connection.clone(),
            st.pending_cancel.is_some(),
        )
    };

    ui.chat_title.set_text(&active_title);
    ui.endpoint_pill.set_text(&client::endpoint_url(port));
    ui.send_btn.set_sensitive(!busy);
    ui.cancel_btn.set_sensitive(busy);

    match connection {
        ConnectionState::Unchecked => ui.status_badge.set_text("Not checked"),
        ConnectionState::Checking => ui.status_badge.set_text("Checking…"),
        ConnectionState::Online { ref models } => {
            ui.status_badge.set_text(&format!("Online ({})", models.len()));
        }
        ConnectionState::Offline(_) => ui.status_badge.set_text("Offline"),
    }

    // Sidebar conversation rows.
    clear_box(&ui.convo_list);
    for (id, title) in convos {
        let row = Box::new(Horizontal, 2);
        let select_btn = Button::new();
        select_btn.set_relief(gtk::ReliefStyle::None);
        style(&select_btn, "nav");
        if id == active_id {
            style(&select_btn, "active");
        }
        let lbl = finn_ui::label(&title);
        lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
        select_btn.add(&lbl);
        let ui_sel = ui.clone();
        select_btn.connect_clicked(move |_| {
            ui_sel.state.borrow_mut().store.active_id = id;
            render(&ui_sel);
        });

        let del_btn = Button::new();
        del_btn.set_relief(gtk::ReliefStyle::None);
        del_btn.set_tooltip_text(Some("Delete conversation"));
        del_btn.add(&icons::theme_icon("ds-del-chat", icons::TRASH_SVG, 12));
        let ui_del = ui.clone();
        del_btn.connect_clicked(move |_| {
            ui_del.state.borrow_mut().store.delete_conversation(id);
            render(&ui_del);
        });

        row.pack_start(&select_btn, true, true, 0);
        row.pack_end(&del_btn, false, false, 0);
        ui.convo_list.add(&row);
    }
    ui.convo_list.show_all();

    // Messages stage.
    clear_box(&ui.messages_box);
    if active_messages.is_empty() {
        let hero = GlassHeroCard::new();
        hero.set_radius(10.0);
        let pad = Box::new(Vertical, 8);
        pad.set_margin_start(20);
        pad.set_margin_end(20);
        pad.set_margin_top(20);
        pad.set_margin_bottom(20);
        let kicker = finn_ui::label("OPT-IN LOCAL AI");
        style(&kicker, "caption");
        let headline = finn_ui::label("Connect to your own loopback server");
        style(&headline, "heading");
        let detail = finn_ui::label(
            "FinnIntelligence ships no model weights and never starts inference automatically. Start an OpenAI-compatible server on http://127.0.0.1:<port>, click Check in the sidebar, and send a prompt.",
        );
        detail.set_line_wrap(true);
        style(&detail, "caption");
        pad.add(&kicker);
        pad.add(&headline);
        pad.add(&detail);

        if let ConnectionState::Offline(reason) = connection {
            let err_lbl = finn_ui::label(&format!("Last check: {reason}"));
            err_lbl.set_line_wrap(true);
            err_lbl.set_selectable(true);
            style(&err_lbl, "caption");
            pad.add(&err_lbl);
        }

        hero.add(&pad);
        ui.messages_box.add(hero.widget());
    } else {
        for msg in active_messages {
            let line = Box::new(Horizontal, 0);
            match msg.role {
                Role::User => {
                    let bubble = Box::new(Vertical, 4);
                    bubble.set_app_paintable(true);
                    bubble.set_halign(Align::End);
                    bubble.connect_draw(|w, cr| {
                        let width = f64::from(w.allocated_width());
                        let height = f64::from(w.allocated_height());
                        let (ar, ag, ab, _) = preferences::accent_rgba();
                        rounded_rect_path(cr, 0.5, 0.5, (width - 1.0).max(0.0), (height - 1.0).max(0.0), 14.0);
                        cr.set_source_rgba(ar, ag, ab, 0.18);
                        let _ = cr.fill_preserve();
                        cr.set_source_rgba(ar, ag, ab, 0.35);
                        cr.set_line_width(0.8);
                        let _ = cr.stroke();
                        gtk::glib::Propagation::Proceed
                    });
                    preferences::repaint_on_change(&bubble);
                    let text = finn_ui::label(&msg.content);
                    text.set_line_wrap(true);
                    text.set_max_width_chars(56);
                    text.set_selectable(true);
                    text.set_margin_start(14);
                    text.set_margin_end(14);
                    text.set_margin_top(9);
                    text.set_margin_bottom(9);
                    bubble.add(&text);
                    line.pack_end(&bubble, false, false, 0);
                }
                Role::Assistant | Role::Error => {
                    let card = GlassCard::with_radius(12.0);
                    let pad = Box::new(Vertical, 6);
                    pad.set_margin_start(14);
                    pad.set_margin_end(14);
                    pad.set_margin_top(10);
                    pad.set_margin_bottom(10);
                    let hdr = Box::new(Horizontal, 6);
                    let tag = finn_ui::label(if msg.role == Role::Error {
                        "Error"
                    } else {
                        "Assistant"
                    });
                    style(&tag, "caption");
                    hdr.pack_start(&tag, true, true, 0);
                    if msg.role == Role::Assistant {
                        let copy_btn = Button::new();
                        copy_btn.set_relief(gtk::ReliefStyle::None);
                        copy_btn.set_tooltip_text(Some("Copy response"));
                        copy_btn.add(&icons::theme_icon("ds-copy", icons::COPY_SVG, 12));
                        let copy_text = msg.content.clone();
                        copy_btn.connect_clicked(move |b| {
                            b.clipboard(&gdk::SELECTION_CLIPBOARD).set_text(&copy_text);
                        });
                        hdr.pack_end(&copy_btn, false, false, 0);
                    }
                    let body = finn_ui::label(&msg.content);
                    body.set_line_wrap(true);
                    body.set_max_width_chars(62);
                    body.set_selectable(true);
                    pad.add(&hdr);
                    pad.add(&body);
                    card.add(&pad);
                    line.pack_start(card.widget(), false, false, 0);
                }
            }
            ui.messages_box.add(&line);
        }
        if busy {
            let waiting = GlassCard::with_radius(12.0);
            let lbl = finn_ui::label("Waiting for local server response on 127.0.0.1…");
            lbl.set_margin_start(14);
            lbl.set_margin_end(14);
            lbl.set_margin_top(10);
            lbl.set_margin_bottom(10);
            style(&lbl, "caption");
            waiting.add(&lbl);
            ui.messages_box.add(waiting.widget());
        }
    }
    ui.messages_box.show_all();

    let scroll = ui.scroll.clone();
    gtk::glib::idle_add_local_once(move || {
        let adj = scroll.vadjustment();
        adj.set_value((adj.upper() - adj.page_size()).max(0.0));
    });
}
