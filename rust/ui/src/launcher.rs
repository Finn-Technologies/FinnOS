use crate::spring::{Spring, SpringController, GRID_DELAY_MS, GRID_STAGGER_MS};
use finn_session_client::{launch, list, App, ICON_DIR};
use gtk::{
    gdk, gdk_pixbuf::Pixbuf, glib, prelude::*, Box, Button, DrawingArea, Entry, Grid, Label,
    Orientation, ScrolledWindow,
};
use std::{cell::Cell, io, path::Path, rc::Rc};

fn background<T: Send + 'static>(
    task: impl FnOnce() -> io::Result<T> + Send + 'static,
    done: impl FnOnce(io::Result<T>) + 'static,
) {
    glib::MainContext::default().spawn_local(async move {
        done(
            gtk::gio::spawn_blocking(task)
                .await
                .unwrap_or_else(|_| Err(io::Error::other("Session request interrupted"))),
        );
    });
}
fn bundled_pixbuf(name: &str) -> Option<Pixbuf> {
    crate::tile_icon(name, 64).and_then(|img| img.pixbuf())
}
#[derive(Default)]
struct LaunchState {
    generation: Cell<u64>,
    pending: Cell<bool>,
}
struct TileEntry {
    app: App,
    button: Button,
    entrance: SpringController,
}
fn tile(app: &App, status: &Label, state: Rc<LaunchState>) -> TileEntry {
    let button = Button::new();
    button.set_relief(gtk::ReliefStyle::None);
    button.add_events(
        gdk::EventMask::ENTER_NOTIFY_MASK
            | gdk::EventMask::LEAVE_NOTIFY_MASK
            | gdk::EventMask::BUTTON_PRESS_MASK
            | gdk::EventMask::BUTTON_RELEASE_MASK,
    );
    let column = Box::new(Orientation::Vertical, 5);
    let path = Path::new(ICON_DIR).join(&app.icon);
    button.set_tooltip_text(Some(&app.name));
    let pixbuf = if let Some(icon) = bundled_pixbuf(&app.icon) {
        Some(icon)
    } else {
        match crate::media::load_image_file_at_scale(&path, 64, 64, true) {
            Ok(icon) => Some(icon),
            Err(error) => {
                button.set_tooltip_text(Some(&format!("{} — {}", app.name, error)));
                None
            }
        }
    };

    // Fixed 72x72 canvas lets the 64x64 icon scale smoothly on hover/press without shifting tiles.
    let icon_area = DrawingArea::new();
    icon_area.set_size_request(72, 72);
    icon_area.set_halign(gtk::Align::Center);
    let hover_scale = Rc::new(Cell::new(1.0f64));
    let enter_prog = Rc::new(Cell::new(1.0f64));
    let hs_draw = hover_scale.clone();
    let ep_draw = enter_prog.clone();
    icon_area.connect_draw(move |w, cr| {
        let Some(ref pb) = pixbuf else {
            return glib::Propagation::Proceed;
        };
        let cw = f64::from(w.allocated_width()).max(72.0);
        let ch = f64::from(w.allocated_height()).max(72.0);
        let ep = ep_draw.get().clamp(0.0, 1.15);
        let enter_scale = 0.86 + 0.14 * ep;
        let alpha = ep.clamp(0.0, 1.0);
        let s = hs_draw.get() * enter_scale;
        let iw = f64::from(pb.width());
        let ih = f64::from(pb.height());
        let fit = (64.0 / iw.max(ih).max(1.0)).min(1.0);

        cr.save().ok();
        cr.translate(cw * 0.5, ch * 0.5);
        cr.scale(s * fit, s * fit);
        cr.translate(-iw * 0.5, -ih * 0.5);
        cr.set_source_pixbuf(pb, 0.0, 0.0);
        let _ = cr.paint_with_alpha(alpha);
        cr.restore().ok();
        glib::Propagation::Proceed
    });

    let hs_anim = hover_scale.clone();
    let weak_icon = icon_area.downgrade();
    let hover_spring = SpringController::new(&icon_area, Spring::hover(1.0), move |v| {
        hs_anim.set(v);
        if let Some(a) = weak_icon.upgrade() {
            a.queue_draw();
        }
    });

    let hovered = Rc::new(Cell::new(false));
    let hs_e = hover_spring.clone();
    let h_e = hovered.clone();
    button.connect_enter_notify_event(move |_, _| {
        h_e.set(true);
        hs_e.set_spring_params(650.0, 42.0, 1.0);
        hs_e.set_target(1.07);
        glib::Propagation::Proceed
    });
    let hs_l = hover_spring.clone();
    let h_l = hovered.clone();
    button.connect_leave_notify_event(move |_, _| {
        h_l.set(false);
        hs_l.set_spring_params(420.0, 34.0, 1.0);
        hs_l.set_target(1.0);
        glib::Propagation::Proceed
    });
    let hs_p = hover_spring.clone();
    button.connect_button_press_event(move |_, ev| {
        if ev.button() == 1 {
            hs_p.set_spring_params(900.0, 48.0, 1.0);
            hs_p.set_target(0.94);
        }
        glib::Propagation::Proceed
    });
    let hs_r = hover_spring;
    let h_r = hovered;
    button.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            hs_r.set_spring_params(520.0, 36.0, 1.0);
            hs_r.set_target(if h_r.get() { 1.07 } else { 1.0 });
        }
        glib::Propagation::Proceed
    });

    let ep_anim = enter_prog.clone();
    let weak_icon_ent = icon_area.downgrade();
    let weak_btn_ent = button.downgrade();
    let entrance = SpringController::new(&icon_area, Spring::grid_tile(1.0), move |v| {
        ep_anim.set(v);
        if let Some(a) = weak_icon_ent.upgrade() {
            a.queue_draw();
        }
        if let Some(b) = weak_btn_ent.upgrade() {
            b.set_opacity(v.clamp(0.0, 1.0));
        }
    });

    column.set_valign(gtk::Align::Center);
    let title = Label::new(Some(&app.name));
    title.set_max_width_chars(9);
    crate::style(&button, "launch-tile");
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    column.add(&icon_area);
    column.add(&title);
    button.add(&column);
    let id = app.id.clone();
    let status = status.clone();
    button.connect_clicked(move |button| {
        if state.pending.replace(true) {
            return;
        }
        let state = state.clone();
        let ticket = state.generation.get();
        button.set_sensitive(false);
        status.set_text("Opening…");
        let (button, status, id) = (button.clone(), status.clone(), id.clone());
        background(
            move || launch(&id, None),
            move |result| {
                button.set_sensitive(true);
                if state.generation.get() != ticket {
                    return;
                }
                state.pending.set(false);
                match result {
                    Ok(()) => {
                        status.set_text("");
                        if let Some(reveal) = status
                            .ancestor(gtk::Revealer::static_type())
                            .and_downcast::<gtk::Revealer>()
                        {
                            reveal.set_reveal_child(false);
                        } else if let Some(window) = status.toplevel().and_downcast::<gtk::Window>()
                        {
                            window.close();
                        }
                    }
                    Err(error) => status.set_text(&error.to_string()),
                }
            },
        );
    });
    TileEntry {
        app: app.clone(),
        button,
        entrance,
    }
}

fn columns(width: i32) -> i32 {
    (width / 99).clamp(1, 9)
}

fn populate(
    grid: &Grid,
    status: &Label,
    apps: &[TileEntry],
    query: &str,
    cols: i32,
    animate_entrance: bool,
) {
    for child in grid.children() {
        grid.remove(&child);
    }
    let q = query.trim().to_lowercase();
    let mut n = 0;
    for entry in apps
        .iter()
        .filter(|e| e.app.name.to_lowercase().contains(&q) || e.app.id.to_lowercase().contains(&q))
    {
        grid.attach(&entry.button, n % cols, n / cols, 1, 1);
        if animate_entrance && !crate::preferences::reduced_motion() {
            let delay = GRID_DELAY_MS + (n.min(16) as u64) * GRID_STAGGER_MS;
            entry.entrance.snap_to(0.0);
            entry.entrance.set_target_after(1.0, delay);
        } else {
            entry.entrance.snap_to(1.0);
        }
        n += 1;
    }
    // Complete the last row so filtering leaves the first column anchored.
    for i in n..cols {
        let filler = Label::new(None);
        filler.set_width_request(99);
        grid.attach(&filler, i, 0, 1, 1);
    }
    status.set_text(if n == 0 {
        "No matching installed apps"
    } else {
        ""
    });
    grid.show_all();
}
fn power_bar(status: &Label) -> Box {
    let power = Box::new(gtk::Orientation::Horizontal, 15);
    crate::style(&power, "start-power");
    for (name, verb, asset) in [
        ("Sleep", "suspend", "start-moon-02"),
        ("Restart", "reboot", "start-restart"),
        ("Shut down", "poweroff", "start-power"),
    ] {
        let b = Button::new();
        b.add(&crate::symbol(asset));
        b.set_tooltip_text(Some(name));
        let status = status.clone();
        b.connect_clicked(move |button| {
            let parent = button.toplevel().and_downcast::<gtk::Window>();
            let dialog = gtk::MessageDialog::new(
                parent.as_ref(),
                gtk::DialogFlags::MODAL,
                gtk::MessageType::Question,
                gtk::ButtonsType::Cancel,
                &format!("{name} this computer?"),
            );
            dialog.add_button(name, gtk::ResponseType::Accept);
            dialog.set_default_response(gtk::ResponseType::Cancel);
            let accepted = dialog.run() == gtk::ResponseType::Accept;
            dialog.close();
            if accepted {
                let status = status.clone();
                background(
                    move || finn_session_client::power(verb),
                    move |r| {
                        if let Err(e) = r {
                            status.set_text(&e.to_string())
                        }
                    },
                );
            }
        });
        power.add(&b);
    }
    power
}

/// The app catalogue is supplied by the signed-in session. Each mapping refreshes it.
pub fn start_menu() -> (Box, Entry) {
    use gtk::{Align, Orientation::*};
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };
    let page = Box::new(Vertical, 0);
    crate::style(&page, "start-menu");
    let bar = Box::new(Horizontal, 25);
    bar.set_halign(Align::Center);
    bar.set_margin_start(26);
    bar.set_margin_top(100);
    let account = Box::new(Horizontal, 10);
    crate::style(&account, "start-profile");
    account.add(&crate::symbol("start-pfp"));
    let user = glib::user_name();
    let name = Label::new(user.to_str());
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_width_request(35);
    name.set_max_width_chars(4);
    name.set_tooltip_text(user.to_str());
    account.add(&name);
    bar.add(&account);
    let search = Entry::new();
    search.set_tooltip_text(Some("Search installed apps"));
    search.set_icon_from_pixbuf(
        gtk::EntryIconPosition::Primary,
        crate::symbol("start-search-01").pixbuf().as_ref(),
    );
    search.set_size_request(300, 44);
    let field = gtk::Overlay::new();
    field.add(&search);
    let hint = Label::new(Some("Search installed apps"));
    hint.set_halign(Align::Start);
    hint.set_margin_start(46);
    hint.set_opacity(0.75);
    field.add_overlay(&hint);
    field.set_overlay_pass_through(&hint, true);
    search.connect_changed(move |entry| hint.set_visible(entry.text().is_empty()));
    bar.add(&field);
    let status = Label::new(Some("Loading apps…"));
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    status.set_height_request(58);
    bar.add(&power_bar(&status));
    page.pack_start(&bar, false, false, 0);
    page.pack_start(&status, false, false, 0);
    let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(gtk::PolicyType::External, gtk::PolicyType::Automatic);
    scroll.set_margin_bottom(85);
    let grid = Grid::new();
    let state = Rc::new(LaunchState::default());
    let click = state.clone();
    let weak_page = page.downgrade();
    scroll.add_events(gtk::gdk::EventMask::BUTTON_PRESS_MASK);
    scroll.connect_button_press_event(move |_, event| {
        if !click.pending.get()
            && event.button() == 1
            && !gtk::event_widget(&mut (**event).clone()).is_some_and(|widget| {
                widget.is::<Button>()
                    || widget.ancestor(Button::static_type()).is_some()
                    || widget.is::<gtk::Scrollbar>()
            })
        {
            if let Some(panel) = weak_page
                .upgrade()
                .and_then(|p| p.ancestor(gtk::Revealer::static_type()))
                .and_downcast::<gtk::Revealer>()
            {
                panel.set_reveal_child(false);
            }
        }
        glib::Propagation::Proceed
    });
    grid.set_valign(Align::Start);
    grid.set_halign(Align::Center);
    grid.set_column_homogeneous(true);
    grid.set_row_spacing(10);
    scroll.add(&grid);
    page.pack_start(&scroll, true, true, 0);
    let apps = Rc::new(RefCell::new(Vec::<TileEntry>::new()));
    let cols = Rc::new(Cell::new(9));
    let redraw = {
        let (grid, status, apps, cols, search) = (
            grid.clone(),
            status.clone(),
            apps.clone(),
            cols.clone(),
            search.downgrade(),
        );
        Rc::new(move |animate: bool| {
            if let Some(field) = search.upgrade() {
                populate(
                    &grid,
                    &status,
                    &apps.borrow(),
                    &field.text(),
                    cols.get(),
                    animate,
                );
            }
        })
    };
    scroll.connect_size_allocate({
        let draw = redraw.clone();
        move |_, rect| {
            let next = columns(rect.width());
            if cols.replace(next) != next {
                draw(false)
            }
        }
    });
    search.connect_changed({
        let draw = redraw.clone();
        move |_| draw(false)
    });
    search.connect_activate(move |_| {
        if let Some(b) = grid.child_at(0, 0).and_downcast::<Button>() {
            if b.is_sensitive() {
                b.emit_clicked()
            }
        }
    });

    page.connect_map({
        let search = search.clone();
        move |_| {
            search.set_text("");
            search.grab_focus();
            let ticket = state.generation.get().wrapping_add(1);
            state.generation.set(ticket);
            state.pending.set(false);
            let latest = state.clone();
            if apps.borrow().is_empty() {
                status.set_text("Loading apps…");
            } else {
                status.set_text("");
            }
            let (apps, status, draw) = (apps.clone(), status.clone(), redraw.clone());
            background(list, move |result| match result {
                _ if latest.generation.get() != ticket => (),
                Err(e) => {
                    apps.borrow_mut().clear();
                    draw(false);
                    status.set_text(&format!("Cannot load apps — {e}"));
                }
                Ok(mut data) => {
                    data.retain(|a| a.installed);
                    let order = [
                        "phone",
                        "viewer",
                        "messages",
                        "notes",
                        "calendar",
                        "calculator",
                        "settings",
                        "store",
                        "files",
                        "terminal",
                    ];
                    data.sort_by_key(|a| {
                        (
                            order
                                .iter()
                                .position(|&id| id == a.id)
                                .unwrap_or(order.len()),
                            a.name.to_lowercase(),
                        )
                    });
                    if !data.is_empty() && apps.borrow().iter().map(|e| &e.app).eq(data.iter()) {
                        for (idx, entry) in apps.borrow().iter().enumerate() {
                            if !crate::preferences::reduced_motion() {
                                let delay =
                                    GRID_DELAY_MS + (idx.min(16) as u64) * GRID_STAGGER_MS;
                                entry.entrance.snap_to(0.0);
                                entry.entrance.set_target_after(1.0, delay);
                            } else {
                                entry.entrance.snap_to(1.0);
                            }
                        }
                        return;
                    }
                    *apps.borrow_mut() = data
                        .into_iter()
                        .map(|a| tile(&a, &status, latest.clone()))
                        .collect();
                    draw(true);
                }
            });
        }
    });
    page.connect_size_allocate(move |_, rect| {
        let compact = rect.width() < 620;
        account.set_visible(!compact);
        bar.set_margin_start(if compact { 0 } else { 26 });
        bar.set_margin_top((rect.height() * 100 / 832).clamp(22, 100));
    });
    (page, search)
}
pub fn page() -> Box {
    start_menu().0
}
#[test]
fn grid_breakpoints() {
    assert_eq!(columns(1280), 9);
    assert_eq!(columns(800), 8);
    assert_eq!(columns(60), 1);
}
