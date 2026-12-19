//! Each notebook page owns its address draft and one persistent content view.
use crate::{
    icons,
    url::{self, PinnedLink, ABOUT_BLANK},
};
use finn_ui::{
    glass::GlassWindow,
    gtk::{self, prelude::*, Align, Box, Button, Entry, Label, Orientation::*, Stack},
    style,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
#[cfg(feature = "browser")]
use webkit2gtk::{LoadEvent, NetworkError, WebView, WebViewExt};

pub fn build_window() -> GlassWindow {
    crate::tabs::window().0
}

pub(crate) fn icon_button(name: &str, hint: &str, id: &'static str, svg: &'static [u8]) -> Button {
    let button = Button::new();
    style(&button, "nav");
    style(&button, "fl-tool");
    button.set_valign(Align::Center);
    button.set_relief(gtk::ReliefStyle::None);
    button.set_focus_on_click(false);
    button.set_tooltip_text(Some(hint));
    if let Some(accessible) = button.accessible() {
        accessible.set_name(name);
    }
    button.add(&icons::theme_icon(id, svg, 16));
    button
}

pub(crate) struct Page {
    pub root: Box,
    pub header: gtk::EventBox,
    pub close: Button,
    pub back: Button,
    pub forward: Button,
    #[cfg(feature = "browser")]
    reload: Button,
    pub address: Entry,
    title: Label,
    symbol: Stack,
    location: RefCell<String>,
    editing: Cell<bool>,
    indicator: Stack,
    status: Label,
    #[cfg(feature = "browser")]
    view: WebView,
    #[cfg(feature = "browser")]
    stage: Stack,
    #[cfg(feature = "browser")]
    links: Box,
    #[cfg(feature = "browser")]
    progress: gtk::ProgressBar,
    #[cfg(feature = "browser")]
    spinner: gtk::Spinner,
    #[cfg(not(feature = "browser"))]
    target: Label,
}

impl Page {
    pub fn new() -> Rc<Self> {
        let header = gtk::EventBox::new();
        header.set_visible_window(false);
        header.add_events(gtk::gdk::EventMask::BUTTON_PRESS_MASK);
        let tab = Box::new(Horizontal, 7);
        let symbol = Stack::new();
        if let Some(tile) = finn_ui::app_icon_at("flourish.svg", 24) {
            symbol.add_named(&tile, "new");
        }
        symbol.add_named(&icons::theme_icon("fl-globe", icons::GLOBE_SVG, 15), "site");
        #[cfg(feature = "browser")]
        let spinner = {
            let spinner = gtk::Spinner::new();
            spinner.set_halign(Align::Center);
            spinner.set_valign(Align::Center);
            symbol.add_named(&spinner, "loading");
            spinner
        };
        tab.add(&symbol);
        let title = finn_ui::label("New Tab");
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_single_line_mode(true);
        title.set_width_chars(1);
        title.set_max_width_chars(1);
        tab.pack_start(&title, true, true, 0);
        let close = icon_button("Close tab", "Close tab", "fl-close", icons::CLOSE_SVG);
        style(&close, "fl-close");
        tab.add(&close);
        header.add(&tab);

        let root = Box::new(Vertical, 0);
        let toolbar = Box::new(Horizontal, 3);
        style(&toolbar, "fl-toolbar");
        let back = icon_button("Back", "Back (Alt+Left)", "fl-back", icons::BACK_SVG);
        let forward = icon_button(
            "Forward",
            "Forward (Alt+Right)",
            "fl-fwd",
            icons::FORWARD_SVG,
        );
        let reload = icon_button("Reload", "Reload (Ctrl+R)", "fl-reload", icons::RELOAD_SVG);
        for button in [&back, &forward, &reload] {
            button.set_sensitive(false);
            toolbar.add(button);
        }

        let field = Box::new(Horizontal, 7);
        style(&field, "fl-field");
        let indicator = Stack::new();
        indicator.add_named(
            &icons::theme_icon("fl-globe", icons::GLOBE_SVG, 15),
            "globe",
        );
        #[cfg(feature = "browser")]
        let lock = icons::tinted_icon("fl-lock", icons::LOCK_SVG, 15, (22, 163, 74, 240));
        #[cfg(not(feature = "browser"))]
        let lock = icons::theme_icon("fl-lock", icons::LOCK_SVG, 15);
        indicator.add_named(&lock, "lock");
        field.add(&indicator);
        let address = Entry::new();
        address.set_has_frame(false);
        address.set_input_purpose(gtk::InputPurpose::Url);
        address.set_max_length(8192);
        address.set_width_chars(6);
        address.set_placeholder_text(Some("Enter a web address"));
        address.set_tooltip_text(Some("Address (Ctrl+L)"));
        if let Some(accessible) = address.accessible() {
            accessible.set_name("Address");
        }
        field.pack_start(&address, true, true, 0);
        toolbar.pack_start(&field, true, true, 5);
        let pins = icon_button("Pinned pages", "Pinned pages", "fl-pin", icons::PIN_SVG);
        toolbar.add(&pins);
        root.add(&toolbar);

        let status = finn_ui::label("");
        status.set_no_show_all(true);
        status.set_line_wrap(true);
        status.set_line_wrap_mode(gtk::pango::WrapMode::WordChar);
        status.set_selectable(true);
        style(&status, "fl-status");
        root.add(&status);

        #[cfg(feature = "browser")]
        let (view, progress, stage, links) = {
            let progress = gtk::ProgressBar::new();
            style(&progress, "fl-load");
            root.add(&progress);
            let view = WebView::new();
            let stage = Stack::new();
            stage.set_homogeneous(false);
            let start = Box::new(Vertical, 10);
            start.set_valign(Align::Center);
            start.set_halign(Align::Center);
            if let Some(tile) = finn_ui::tile_icon("flourish.svg", 64) {
                start.add(&tile);
            }
            let brand = Label::new(Some("Flourish"));
            style(&brand, "fl-brand");
            start.add(&brand);
            let links = Box::new(Vertical, 4);
            style(&links, "fl-links");
            start.add(&links);
            stage.add_named(&start, "start");
            stage.add_named(&view, "web");
            // WebKit's minimum height can be a single pixel before the first load.
            root.pack_start(&stage, true, true, 0);
            (view, progress, stage, links)
        };
        #[cfg(not(feature = "browser"))]
        let target = disabled_engine(&root);
        let page = Rc::new(Self {
            root,
            header,
            close,
            back,
            forward,
            #[cfg(feature = "browser")]
            reload,
            address,
            title,
            indicator,
            status,
            symbol,
            location: RefCell::new(ABOUT_BLANK.to_owned()),
            editing: Cell::new(false),
            #[cfg(feature = "browser")]
            view,
            #[cfg(feature = "browser")]
            stage,
            #[cfg(feature = "browser")]
            links,
            #[cfg(feature = "browser")]
            progress,
            #[cfg(feature = "browser")]
            spinner,
            #[cfg(not(feature = "browser"))]
            target,
        });

        let weak = Rc::downgrade(&page);
        page.address.connect_activate(move |entry| {
            if let Some(page) = weak.upgrade() {
                match url::normalize_url(&entry.text()) {
                    Ok(valid) => page.navigate(&valid),
                    Err(err) => page.error(&err.to_string()),
                }
            }
        });
        let weak = Rc::downgrade(&page);
        page.address.connect_changed(move |_| {
            if let Some(page) = weak.upgrade() {
                page.editing.set(true);
                page.indicator.set_visible_child_name("globe");
                page.status.hide();
            }
        });
        let field = field.downgrade();
        page.address.connect_has_focus_notify(move |entry| {
            let Some(field) = field.upgrade() else { return };
            if entry.has_focus() {
                style(&field, "focused");
            } else {
                field.style_context().remove_class("focused");
            }
        });
        let weak = Rc::downgrade(&page);
        let panel = gtk::Popover::new(Some(&pins));
        style(&panel, "flourish-pins");
        pins.connect_clicked(move |_| {
            if let Some(page) = weak.upgrade() {
                page.show_pins(&panel);
            }
        });
        #[cfg(feature = "browser")]
        page.connect_browser();
        page
    }

    pub fn focus_address(&self) {
        self.address.grab_focus();
        self.address.select_region(0, -1);
    }

    pub fn selected(self: &Rc<Self>) {
        #[cfg(feature = "browser")]
        if self.stage.visible_child_name().as_deref() == Some("start") {
            self.refresh_links();
        }
        if self.editing.get() || *self.location.borrow() == ABOUT_BLANK {
            self.address.grab_focus();
        } else {
            #[cfg(feature = "browser")]
            self.view.grab_focus();
        }
    }

    pub fn revert(&self) {
        let url = self.location.borrow().clone();
        let shown = if url == ABOUT_BLANK { "" } else { &url };
        if self.address.text().as_str() != shown {
            self.address.set_text(shown);
            self.address.set_position(0);
        }
        self.editing.set(false);
        self.status.hide();
        self.update_indicator();
    }

    fn error(&self, message: &str) {
        self.status.set_text(message);
        self.status.show();
    }

    fn set_title(&self, title: &str) {
        self.title.set_text(title);
        self.header.set_tooltip_text(Some(title));
        if let Some(a) = self.header.accessible() {
            a.set_name(title);
        }
    }

    fn navigate(&self, url: &str) {
        self.location.replace(url.to_owned());
        self.symbol.set_visible_child_name("site");
        self.revert();
        self.set_title(&url::display_host(url));
        // WebKit can synchronously notify this page before load_uri returns.
        #[cfg(feature = "browser")]
        {
            self.stage.set_visible_child(&self.view);
            self.view.load_uri(url);
            self.view.grab_focus();
        }
        #[cfg(not(feature = "browser"))]
        self.target.set_text(url);
    }

    pub fn reload(&self) {
        #[cfg(feature = "browser")]
        if self.reload.is_sensitive() {
            self.view.reload();
        }
    }

    pub fn loading(&self) -> bool {
        #[cfg(feature = "browser")]
        {
            self.view.is_loading()
        }
        #[cfg(not(feature = "browser"))]
        false
    }

    pub fn stop(&self) {
        #[cfg(feature = "browser")]
        if self.view.is_loading() {
            self.view.stop_loading();
        }
    }

    fn update_indicator(&self) {
        let secure = !self.editing.get() && url::is_secure(&self.location.borrow());
        #[cfg(feature = "browser")]
        let secure = secure
            && !self.view.is_loading()
            && self.view.uri().as_deref() == Some(self.location.borrow().as_str())
            && self
                .view
                .tls_info()
                .is_some_and(|(_, errors)| errors.is_empty());
        self.indicator
            .set_visible_child_name(if secure { "lock" } else { "globe" });
        #[cfg(not(feature = "browser"))]
        self.indicator
            .set_tooltip_text(secure.then_some("HTTPS address. No connection has been made."));
    }

    #[cfg(feature = "browser")]
    fn refresh_links(self: &Rc<Self>) {
        for child in self.links.children() {
            self.links.remove(&child);
        }
        for pin in url::load_pins().into_iter().flatten() {
            let item = Button::new();
            style(&item, "nav");
            let label = Label::new(Some(&pin.label));
            label.set_max_width_chars(30);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            item.set_tooltip_text(Some(&pin.url));
            item.add(&label);
            let weak = Rc::downgrade(self);
            item.connect_clicked(move |_| {
                if let Some(page) = weak.upgrade() {
                    page.navigate(&pin.url);
                }
            });
            self.links.add(&item);
        }
        self.links.show_all();
    }

    #[cfg(feature = "browser")]
    fn update_title(&self) {
        if let Some(title) = self.view.title().filter(|t| !t.trim().is_empty()) {
            self.set_title(title.trim());
        } else {
            self.set_title(&url::display_host(&self.location.borrow()));
        }
    }

    #[cfg(feature = "browser")]
    fn connect_browser(self: &Rc<Self>) {
        let view = self.view.downgrade();
        self.back.connect_clicked(move |_| {
            if let Some(view) = view.upgrade() {
                view.go_back();
            }
        });
        let view = self.view.downgrade();
        self.forward.connect_clicked(move |_| {
            if let Some(view) = view.upgrade() {
                view.go_forward();
            }
        });
        let view = self.view.downgrade();
        self.reload.connect_clicked(move |_| {
            if let Some(view) = view.upgrade() {
                if view.is_loading() {
                    view.stop_loading();
                } else {
                    view.reload();
                }
            }
        });

        let weak = Rc::downgrade(self);
        self.view.connect_uri_notify(move |view| {
            if let (Some(page), Some(uri)) = (weak.upgrade(), view.uri()) {
                page.location.replace(uri.to_string());
                if !page.editing.get() {
                    page.revert();
                }
                // Fragment changes can keep the same title without a second notification.
                page.update_title();
            }
        });
        let weak = Rc::downgrade(self);
        self.view.connect_title_notify(move |_| {
            if let Some(page) = weak.upgrade() {
                page.update_title();
            }
        });
        let weak = Rc::downgrade(self);
        self.view.connect_load_changed(move |_, event| {
            if let Some(page) = weak.upgrade() {
                if event == LoadEvent::Started {
                    page.status.hide();
                }
                page.update_indicator();
                page.update_navigation();
            }
        });
        let weak = Rc::downgrade(self);
        self.view.connect_is_loading_notify(move |_| {
            if let Some(page) = weak.upgrade() {
                if page.loading() {
                    page.spinner.start();
                    page.symbol.set_visible_child_name("loading");
                } else {
                    page.spinner.stop();
                    page.symbol.set_visible_child_name("site");
                }
                page.update_indicator();
                page.update_navigation();
            }
        });
        let weak = Rc::downgrade(self);
        self.view
            .connect_estimated_load_progress_notify(move |view| {
                if let Some(page) = weak.upgrade() {
                    if view.is_loading() {
                        page.progress.set_fraction(view.estimated_load_progress());
                    }
                }
            });
        let weak = Rc::downgrade(self);
        self.view.connect_load_failed(move |_, _, _, err| {
            if !err.matches(NetworkError::Cancelled) {
                if let Some(page) = weak.upgrade() {
                    page.error(err.message());
                }
            }
            false
        });
    }

    #[cfg(feature = "browser")]
    fn update_navigation(&self) {
        let loading = self.view.is_loading();
        self.back.set_sensitive(self.view.can_go_back());
        self.forward.set_sensitive(self.view.can_go_forward());
        self.reload
            .set_sensitive(loading || *self.location.borrow() != ABOUT_BLANK);
        if !loading {
            self.progress.set_fraction(0.0);
        }
        let (name, hint, icon, svg) = if loading {
            ("Stop", "Stop loading", "fl-stop", icons::STOP_SVG)
        } else {
            ("Reload", "Reload (Ctrl+R)", "fl-reload", icons::RELOAD_SVG)
        };
        if self.reload.tooltip_text().as_deref() != Some(hint) {
            if let Some(old) = self.reload.child() {
                self.reload.remove(&old);
            }
            self.reload.add(&icons::theme_icon(icon, svg, 16));
            self.reload.set_tooltip_text(Some(hint));
            if let Some(a) = self.reload.accessible() {
                a.set_name(name);
            }
            self.reload.show_all();
        }
    }

    fn show_pins(self: &Rc<Self>, popover: &gtk::Popover) {
        // Rebuild on open so other tabs' pin changes appear here. Keeping
        // the popover attached lets GTK finish releasing its input grab.
        if let Some(old) = popover.child() {
            popover.remove(&old);
        }
        let list = Box::new(Vertical, 5);
        list.set_margin(10);
        list.set_width_request(232);
        let title = finn_ui::label("Pinned pages");
        style(&title, "heading");
        list.add(&title);
        for (index, pin) in url::load_pins().into_iter().enumerate() {
            let row = Box::new(Horizontal, 4);
            let number = finn_ui::label(&(index + 1).to_string());
            style(&number, "caption");
            number.set_width_chars(2);
            number.set_xalign(0.5);
            row.add(&number);
            let open = Button::new();
            style(&open, "nav");
            let label = finn_ui::label(
                pin.as_ref()
                    .map(|p| p.label.as_str())
                    .unwrap_or("Pin current page"),
            );
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_max_width_chars(25);
            open.add(&label);
            let weak = Rc::downgrade(self);
            let panel = popover.downgrade();
            if let Some(pin) = pin {
                open.set_tooltip_text(Some(&pin.url));
                open.connect_clicked(move |_| {
                    if let Some(panel) = panel.upgrade() {
                        panel.popdown();
                    }
                    if let Some(page) = weak.upgrade() {
                        page.navigate(&pin.url);
                    }
                });
                let remove = icon_button("Unpin", "Unpin this page", "fl-close", icons::CLOSE_SVG);
                self.bind_pin(&remove, popover, index, None);
                row.pack_end(&remove, false, false, 0);
            } else {
                let current = self.location.borrow().clone();
                let pin = url::normalize_url(&current)
                    .ok()
                    .filter(|u| u != ABOUT_BLANK)
                    .map(|url| PinnedLink {
                        label: url::display_host(&url),
                        url,
                    });
                open.set_sensitive(pin.is_some());
                self.bind_pin(&open, popover, index, pin);
            }
            row.pack_start(&open, true, true, 0);
            list.add(&row);
        }
        list.show_all();
        popover.add(&list);
        popover.popup();
    }

    fn bind_pin(
        self: &Rc<Self>,
        button: &Button,
        popover: &gtk::Popover,
        index: usize,
        pin: Option<PinnedLink>,
    ) {
        let weak = Rc::downgrade(self);
        let panel = popover.downgrade();
        button.connect_clicked(move |_| {
            let mut pins = url::load_pins();
            pins[index] = pin.clone();
            if let Err(err) = url::save_pins(&pins) {
                if let Some(page) = weak.upgrade() {
                    page.error(&format!("Could not save pinned pages. {err}"));
                }
            } else {
                #[cfg(feature = "browser")]
                if let Some(page) = weak.upgrade() {
                    if page.stage.visible_child_name().as_deref() == Some("start") {
                        page.refresh_links();
                    }
                }
            }
            if let Some(panel) = panel.upgrade() {
                panel.popdown();
            }
        });
    }
}

#[cfg(not(feature = "browser"))]
fn disabled_engine(root: &Box) -> Label {
    let card = finn_ui::glass::GlassCard::with_radius(16.0);
    card.widget().set_halign(Align::Center);
    card.widget().set_valign(Align::Center);
    let body = Box::new(Vertical, 10);
    body.set_margin(24);
    if let Some(icon) = finn_ui::tile_icon("flourish.svg", 64) {
        body.add(&icon);
    }
    let title = finn_ui::label("WebKitGTK 4.1 is disabled");
    style(&title, "heading");
    let detail = finn_ui::label("Tabs and pinned pages work in this build. To load websites, build Flourish with the browser feature.");
    detail.set_line_wrap(true);
    detail.set_max_width_chars(46);
    let cmd = finn_ui::label("cargo build -p finn-flourish --features browser");
    cmd.set_selectable(true);
    cmd.set_line_wrap(true);
    style(&cmd, "caption");
    let target = finn_ui::label(ABOUT_BLANK);
    target.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    target.set_max_width_chars(42);
    target.set_selectable(true);
    for label in [&title, &detail, &cmd, &target] {
        label.set_xalign(0.5);
        label.set_justify(gtk::Justification::Center);
        body.add(label);
    }
    card.add(&body);
    root.pack_start(card.widget(), true, true, 0);
    target
}

#[cfg(all(test, feature = "browser"))]
#[test]
#[ignore = "requires a GTK display and WebKit web process"]
fn navigation_allows_synchronous_webkit_callbacks() {
    use std::time::{Duration, Instant};

    gtk::init().unwrap();
    finn_ui::theme();
    let (window, tabs) = crate::tabs::window();
    let ui = tabs.active().unwrap();
    window.show_all();
    let view = ui.view.clone();
    let started = Rc::new(std::cell::Cell::new(false));
    let observed = started.clone();
    view.connect_is_loading_notify(move |view| {
        if view.is_loading() {
            observed.set(true);
        }
    });
    ui.address.set_text(ABOUT_BLANK);
    ui.address.emit_activate();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !started.get() || view.is_loading() {
        assert!(
            Instant::now() < deadline,
            "WebKit did not finish navigation"
        );
        gtk::glib::MainContext::default().iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(view.uri().as_deref(), Some(ABOUT_BLANK));
    assert!(ui.progress.fraction() == 0.0);
    assert!(view.allocated_height() > window.window().allocated_height() / 2);
    assert!(!ui.reload.child().unwrap().has_window());
    assert!(!ui.spinner.is_active());
    assert_eq!(ui.symbol.visible_child_name().as_deref(), Some("site"));
    ui.address.set_text("unfinished");
    tabs.open();
    let second = tabs.active().unwrap();
    assert_ne!(view, second.view);
    second.navigate(ABOUT_BLANK);
    second.close.emit_clicked();
    let released = Rc::downgrade(&second);
    drop(second);
    assert!(released.upgrade().is_none());
    assert!(Rc::ptr_eq(&ui, &tabs.active().unwrap()));
    assert_eq!(ui.address.text().as_str(), "unfinished");
    window.window().close();
}
