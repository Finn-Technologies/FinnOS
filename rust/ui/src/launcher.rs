use finn_session_client::{launch, list, App, ICON_DIR};
use gtk::{glib, prelude::*, Box, Button, Entry, Grid, Image, Label, Orientation, ScrolledWindow};
use std::{io, path::Path};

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
fn bundled(name: &str) -> Option<Image> {
    crate::tile_icon(name, 64)
}
#[derive(Default)]
struct LaunchState {
    generation: std::cell::Cell<u64>,
    pending: std::cell::Cell<bool>,
}
fn tile(app: &App, status: &Label, state: std::rc::Rc<LaunchState>) -> Button {
    let button = Button::new();
    button.set_relief(gtk::ReliefStyle::None);
    let column = Box::new(Orientation::Vertical, 5);
    let path = Path::new(ICON_DIR).join(&app.icon);
    button.set_tooltip_text(Some(&app.name));
    let image = if let Some(icon) = bundled(&app.icon) {
        icon
    } else {
        match gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(path, 64, 64, true) {
            Ok(icon) => {
                button.set_tooltip_text(Some(&app.name));
                Image::from_pixbuf(Some(&icon))
            }
            Err(error) => {
                button.set_tooltip_text(Some(&format!("{} — {}", app.name, error)));
                Image::new()
            }
        }
    };
    image.set_size_request(64, 64);
    image.set_halign(gtk::Align::Center);
    column.set_valign(gtk::Align::Center);
    let title = Label::new(Some(&app.name));
    title.set_max_width_chars(9);
    crate::style(&button, "launch-tile");
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    column.add(&image);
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
    button
}

fn columns(width: i32) -> i32 {
    (width / 99).clamp(1, 9)
}

fn populate(grid: &Grid, status: &Label, apps: &[(App, Button)], query: &str, cols: i32) {
    for child in grid.children() {
        grid.remove(&child);
    }
    let q = query.trim().to_lowercase();
    let mut n = 0;
    for (_, button) in apps
        .iter()
        .filter(|(a, _)| a.name.to_lowercase().contains(&q) || a.id.to_lowercase().contains(&q))
    {
        grid.attach(button, n % cols, n / cols, 1, 1);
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
    let apps = Rc::new(RefCell::new(Vec::<(App, Button)>::new()));
    let cols = Rc::new(Cell::new(9));
    let redraw = {
        let (grid, status, apps, cols, search) = (
            grid.clone(),
            status.clone(),
            apps.clone(),
            cols.clone(),
            search.downgrade(),
        );
        Rc::new(move || {
            if let Some(field) = search.upgrade() {
                populate(&grid, &status, &apps.borrow(), &field.text(), cols.get());
            }
        })
    };
    scroll.connect_size_allocate({
        let draw = redraw.clone();
        move |_, rect| {
            let next = columns(rect.width());
            if cols.replace(next) != next {
                draw()
            }
        }
    });
    search.connect_changed({
        let draw = redraw.clone();
        move |_| draw()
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
                    draw();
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
                    if !data.is_empty() && apps.borrow().iter().map(|(a, _)| a).eq(data.iter()) {
                        return;
                    }
                    *apps.borrow_mut() = data
                        .into_iter()
                        .map(|a| {
                            let button = tile(&a, &status, latest.clone());
                            (a, button)
                        })
                        .collect();
                    draw();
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
