use gtk::{glib, prelude::*, Box, Button, Entry, Label, Orientation::*};
use std::{process::Command, sync::mpsc, time::Duration};

fn worker<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
    done: impl FnOnce(Result<T, String>) + 'static,
) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    let mut callback = Some(done);
    glib::timeout_add_local(Duration::from_millis(75), move || {
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
            Err(_) => Err("Store task interrupted".into()),
        };
        if let Some(done) = callback.take() {
            done(result)
        }
        glib::ControlFlow::Break
    });
}

fn flatpak(args: &[&str]) -> Result<String, String> {
    let out = Command::new("flatpak")
        .args(args)
        .output()
        .map_err(|e| format!("Cannot run Flatpak: {e}"))?;
    if !out.status.success() {
        let error = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Flatpak failed ({}): {}", out.status, error.trim()));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

#[derive(Debug, Clone)]
enum Action {
    Launch(String),
    Install {
        remote: String,
        id: String,
        branch: String,
    },
    Unavailable,
}
struct Item {
    name: String,
    detail: String,
    icon: Option<String>,
    action: Action,
}

fn identifier(value: &str) -> bool {
    value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn results(text: &str) -> Vec<Item> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let [id, branch, remotes, name] = fields.as_slice() else {
            continue;
        };
        if !identifier(id) || id.split('.').count() < 3 || !identifier(branch) {
            continue;
        }
        for remote in remotes.split(',').map(str::trim).filter(|s| identifier(s)) {
            rows.push(Item {
                name: name.to_string(),
                detail: format!("{id} · {branch} · {remote}"),
                icon: None,
                action: Action::Install {
                    remote: remote.into(),
                    id: id.to_string(),
                    branch: branch.to_string(),
                },
            });
        }
    }
    rows
}

fn search(query: String, online: bool) -> Result<(String, Vec<Item>), String> {
    let q = query.trim();
    if online {
        if q.is_empty() {
            return Err("Enter a Flatpak search term".into());
        }
        if flatpak(&["remotes", "--user", "--columns=name"])?
            .trim()
            .is_empty()
        {
            return Err("No Flatpak remotes configured for this user".into());
        }
        let text = flatpak(&[
            "search",
            "--user",
            "--columns=application,branch,remotes,name",
            "--",
            q,
        ])?;
        return Ok(("Flatpak".into(), results(&text)));
    }
    let q = q.to_lowercase();
    let (source, mut items) = match finn_session_client::list() {
        Ok(apps) => (
            "Session".into(),
            apps.into_iter()
                .map(|app| Item {
                    name: app.name,
                    icon: Some(app.icon),
                    detail: format!("{} · {}", app.id, app.note),
                    action: if app.installed {
                        Action::Launch(app.id)
                    } else {
                        Action::Unavailable
                    },
                })
                .collect::<Vec<_>>(),
        ),
        Err(e) => {
            let entries =
                finn_session_client::catalog(include_str!("../../../assets/apps.registry"))
                    .map_err(|e| e.to_string())?;
            (
                format!("Session unavailable ({e}) · Bundled catalogue"),
                entries
                    .into_iter()
                    .map(|app| Item {
                        name: app.name.into(),
                        icon: Some(app.icon.into()),
                        detail: format!("{} · {}", app.id, app.note),
                        action: Action::Unavailable,
                    })
                    .collect(),
            )
        }
    };
    items.retain(|i| i.name.to_lowercase().contains(&q) || i.detail.to_lowercase().contains(&q));
    Ok((source, items))
}

fn row(item: Item) -> Box {
    let row = Box::new(Horizontal, 12);
    finn_ui::style(&row, "catalogue-row");
    if let Some(image) = item
        .icon
        .as_deref()
        .and_then(|name| finn_ui::app_icon_at(name, 40))
    {
        row.add(&image);
    } else {
        // Keep catalogue text aligned even when a package has no artwork.
        let space = gtk::Image::new();
        space.set_size_request(40, 40);
        row.add(&space);
    }
    let info = Box::new(Vertical, 2);
    let name = finn_ui::label(&item.name);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let details = finn_ui::label(&item.detail);
    details.set_line_wrap(true);
    finn_ui::style(&details, "caption");
    info.add(&name);
    info.add(&details);
    row.pack_start(&info, true, true, 0);
    let title = match item.action {
        Action::Launch(_) => "Open",
        Action::Install { .. } => "Install",
        Action::Unavailable => return row,
    };
    let button = Button::with_label(title);
    button.set_valign(gtk::Align::Center);
    row.add(&button);
    button.connect_clicked(move |b| {
        let command = item.action.clone();
        let install = matches!(command, Action::Install { .. });
        match &command {
            Action::Install { remote, id, branch } => {
                let parent = b.toplevel().and_then(|w| w.downcast::<gtk::Window>().ok());
                let text = format!(
                    "Install {id} ({branch}) from {remote} and its dependencies for your account?"
                );
                let dialog = gtk::MessageDialog::new(
                    parent.as_ref(),
                    gtk::DialogFlags::MODAL,
                    gtk::MessageType::Question,
                    gtk::ButtonsType::Cancel,
                    &text,
                );
                dialog.add_button("Install", gtk::ResponseType::Accept);
                dialog.set_default_response(gtk::ResponseType::Cancel);
                let response = dialog.run();
                dialog.close();
                if response != gtk::ResponseType::Accept {
                    return;
                }
            }
            Action::Launch(_) => {}
            Action::Unavailable => return,
        };
        let button = b.clone();
        let label = details.clone();
        let description = item.detail.clone();
        b.set_sensitive(false);
        b.set_label(if install {
            "Installing…"
        } else {
            "Opening…"
        });
        worker(
            move || match command {
                Action::Install { remote, id, branch } => flatpak(&[
                    "install",
                    "--user",
                    "--app",
                    "--noninteractive",
                    "--assumeyes",
                    &remote,
                    &format!("{id}//{branch}"),
                ])
                .map(|_| ()),
                Action::Launch(id) => {
                    finn_session_client::launch(&id, None).map_err(|e| e.to_string())
                }
                Action::Unavailable => Err("Unavailable".into()),
            },
            move |result| {
                button.set_label(title);
                button.set_sensitive(true);
                match result {
                    Err(e) => label.set_text(&format!("{description}\n{e}")),
                    Ok(()) if install => {
                        button.set_label("Installed");
                        button.set_sensitive(false)
                    }
                    Ok(()) => label.set_text(&description),
                }
            },
        );
    });
    row
}

pub fn page() -> Box {
    let page = Box::new(Vertical, 10);
    let bar = Box::new(Horizontal, 8);
    let entry = Entry::new();
    entry.set_placeholder_text(Some("Search apps"));
    bar.pack_start(&entry, true, true, 0);
    let catalog = Button::with_label("Catalogue");
    let remote = Button::with_label("Search Flatpak");
    bar.add(&catalog);
    bar.add(&remote);
    page.add(&bar);
    let status = Label::new(None);
    status.set_xalign(0.);
    status.set_line_wrap(true);
    page.add(&status);
    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    let rows = Box::new(Vertical, 0);
    scroll.add(&rows);
    page.pack_start(&scroll, true, true, 0);
    for (button, online) in [(&catalog, false), (&remote, true)] {
        let weak = bar.downgrade();
        let rows = rows.clone();
        let status = status.clone();
        let input = entry.clone();
        button.connect_clicked(move |_| {
            let Some(bar) = weak.upgrade() else { return };
            let query = input.text().to_string();
            bar.set_sensitive(false);
            for child in rows.children() {
                rows.remove(&child)
            }
            status.set_text("Searching…");
            let rows = rows.clone();
            let status = status.clone();
            worker(
                move || search(query, online),
                move |result| {
                    bar.set_sensitive(true);
                    match result {
                        Err(e) => status.set_text(&e),
                        Ok((source, items)) => {
                            status.set_text(&format!("{source} · {} results", items.len()));
                            for item in items {
                                rows.add(&row(item))
                            }
                            rows.show_all();
                        }
                    }
                },
            );
        });
    }
    let weak = catalog.downgrade();
    entry.connect_activate(move |_| {
        if let Some(b) = weak.upgrade() {
            b.emit_clicked()
        }
    });
    catalog.emit_clicked();
    page
}

#[cfg(test)]
mod tests {
    #[test]
    fn flatpak_results() {
        let rows=super::results("org.example.Test\tstable\tmain, beta\tTest\n--help\tstable\tmain\tBad\norg.example.Other\t../x\tmain\tOther\norg.example.Other\tstable\t--help\tOther");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].detail, "org.example.Test · stable · beta");
    }
}
