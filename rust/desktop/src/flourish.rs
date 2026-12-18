use gtk::{glib, prelude::*, Box, Button, Entry, Label, Orientation};
use webkit2gtk::{LoadEvent, NetworkError, WebView, WebViewExt};

fn address(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.contains(['\\', '\0']) || value.chars().any(char::is_whitespace) {
        return None;
    }
    let url = if value.contains("://") {
        value.to_owned()
    } else {
        format!("https://{value}")
    };
    let uri = glib::Uri::parse(&url, glib::UriFlags::NONE).ok()?;
    if !matches!(uri.scheme().as_str(), "http" | "https")
        || uri.host()?.is_empty()
        || uri.userinfo().is_some()
    {
        return None;
    }
    Some(url)
}

pub fn page() -> Box {
    let page = Box::new(Orientation::Vertical, 6);
    let controls = Box::new(Orientation::Horizontal, 6);
    let back = Button::with_label("Back");
    let forward = Button::with_label("Forward");
    let reload = Button::with_label("Reload");
    let entry = Entry::new();
    let go = Button::with_label("Go");
    finn_ui::style(&go, "suggested-action");
    let status = Label::new(None);
    status.set_xalign(0.);
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    status.set_no_show_all(true);
    let web = WebView::new();
    entry.set_placeholder_text(Some("Enter a web address"));
    entry.set_input_purpose(gtk::InputPurpose::Url);
    entry.set_max_length(8192);
    back.set_sensitive(false);
    forward.set_sensitive(false);
    reload.set_sensitive(false);
    for button in [&back, &forward, &reload] {
        controls.pack_start(button, false, false, 0);
    }
    controls.pack_start(&entry, true, true, 0);
    controls.pack_start(&go, false, false, 0);
    page.pack_start(&controls, false, false, 0);
    page.pack_start(&status, false, false, 0);
    page.pack_start(&web, true, true, 0);

    let view = web.clone();
    back.connect_clicked(move |_| view.go_back());
    let view = web.clone();
    forward.connect_clicked(move |_| view.go_forward());
    let view = web.clone();
    reload.connect_clicked(move |_| {
        if view.is_loading() {
            view.stop_loading();
        } else {
            view.reload();
        }
    });
    let field = entry.clone();
    go.connect_clicked(move |_| field.emit_activate());
    let view = web.clone();
    let message = status.clone();
    entry.connect_activate(move |entry| {
        if let Some(url) = address(&entry.text()) {
            message.hide();
            view.grab_focus();
            view.load_uri(&url);
        } else {
            message.set_text("Enter a valid HTTP or HTTPS address without credentials.");
            message.show();
        }
    });
    let field = entry.downgrade();
    let previous = back.downgrade();
    let next = forward.downgrade();
    web.connect_uri_notify(move |view| {
        if let Some(entry) = field.upgrade() {
            if let Some(url) = view.uri() {
                entry.set_text(&url);
                entry.set_position(0);
            }
        }
        if let Some(back) = previous.upgrade() {
            back.set_sensitive(view.can_go_back());
        }
        if let Some(forward) = next.upgrade() {
            forward.set_sensitive(view.can_go_forward());
        }
    });
    let refresh = reload.downgrade();
    let previous = back.downgrade();
    let next = forward.downgrade();
    web.connect_is_loading_notify(move |view| {
        if let Some(button) = refresh.upgrade() {
            button.set_sensitive(view.is_loading() || view.uri().is_some());
            button.set_label(if view.is_loading() { "Stop" } else { "Reload" });
        }
        if let Some(back) = previous.upgrade() {
            back.set_sensitive(view.can_go_back());
        }
        if let Some(forward) = next.upgrade() {
            forward.set_sensitive(view.can_go_forward());
        }
    });
    let message = status.clone();
    web.connect_load_changed(move |_, event| {
        if event == LoadEvent::Started {
            message.hide();
        }
    });
    web.connect_load_failed(move |_, _, _, error| {
        if !error.matches(NetworkError::Cancelled) {
            status.set_text(&format!("Could not load page — {}", error.message()));
            status.show();
        }
        false
    });
    entry.grab_focus();
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalize_web_addresses() {
        assert_eq!(
            address(" example.org/page?q=1 "),
            Some("https://example.org/page?q=1".into())
        );
        assert_eq!(
            address("http://[::1]:8080/"),
            Some("http://[::1]:8080/".into())
        );
        assert_eq!(
            address("localhost:9000"),
            Some("https://localhost:9000".into())
        );
    }
    #[test]
    fn reject_other_schemes_and_ambiguous_hosts() {
        for value in [
            "",
            "file:///tmp/test",
            "javascript:alert(1)",
            "https://",
            "https://user:pass@host",
            "example.org\n/path",
            "data:text/html,test",
            "https://host:99999",
        ] {
            assert!(address(value).is_none(), "{value}");
        }
    }
}
