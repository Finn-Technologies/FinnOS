use finn_ui::{label, preferences, style};
use gtk::{gio, glib, prelude::*, Box, Button, Label, Orientation::*, ScrolledWindow};
pub fn preference(key: &'static str, title: &str) -> Box {
    let panel = Box::new(Vertical, 8);
    let row = Box::new(Horizontal, 10);
    style(&row, "card");
    row.pack_start(&label(title), true, true, 0);
    let status = Label::new(None);
    status.set_line_wrap(true);
    let toggle = gtk::Switch::new();
    toggle.set_valign(gtk::Align::Center);
    let read = move || {
        let p = preferences::Preferences::load();
        if key == "dark" {
            p.dark
        } else {
            p.reduced
        }
    };
    toggle.set_active(read());
    let message = status.clone();
    toggle.connect_state_set(move |_, active| {
        if active != read() {
            if let Err(e) = preferences::change(key, active) {
                message.set_text(&e.to_string());
                return glib::Propagation::Stop;
            }
            message.set_text("");
        }
        glib::Propagation::Proceed
    });
    let weak = toggle.downgrade();
    glib::timeout_add_seconds_local(1, move || {
        let Some(toggle) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        toggle.set_active(read());
        glib::ControlFlow::Continue
    });
    row.add(&toggle);
    panel.add(&row);
    panel.add(&status);
    panel
}
pub fn probe(program: &'static str, args: &'static [&'static str]) -> Box {
    let panel = Box::new(Vertical, 10);
    let refresh = Button::with_label("Refresh");
    refresh.set_halign(gtk::Align::End);
    let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    style(&scroll, "card");
    let output = label("");
    output.set_yalign(0.);
    output.set_selectable(true);
    scroll.add(&output);
    panel.pack_start(&scroll, true, true, 0);
    panel.add(&refresh);
    refresh.connect_clicked(move |b| {
        if !b.is_sensitive() {
            return;
        }
        b.set_sensitive(false);
        output.set_text("Checking…");
        let text = output.clone();
        let b = b.clone();
        glib::MainContext::default().spawn_local(async move {
            let result = gio::spawn_blocking(move || {
                std::process::Command::new(program).args(args).output()
            })
            .await;
            let info = match result {
                Ok(Ok(out)) if out.status.success() => {
                    String::from_utf8_lossy(&out.stdout).trim().to_owned()
                }
                Ok(Ok(out)) => format!(
                    "{program} failed — {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
                Ok(Err(e)) => format!("{program} unavailable — {e}"),
                Err(_) => format!("{program} failed"),
            };
            text.set_text(if info.is_empty() {
                "No devices reported"
            } else {
                &info
            });
            b.set_sensitive(true);
        });
    });
    panel.connect_map(move |_| refresh.emit_clicked());
    panel
}
