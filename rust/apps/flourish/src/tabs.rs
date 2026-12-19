//! The native notebook owns page order, selection, drag reordering and overflow.
use crate::{
    icons,
    ui::{icon_button, Page},
};
use finn_ui::{
    glass::{GlassWindow, WindowControlsPill},
    gtk::{self, gdk, glib, prelude::*, Box, Notebook, Orientation::Horizontal, PackType},
    preferences, style,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub(crate) struct Tabs {
    book: Notebook,
    pages: RefCell<HashMap<gtk::Widget, Rc<Page>>>,
}

pub(crate) fn window() -> (GlassWindow, Rc<Tabs>) {
    let glass = GlassWindow::new("Flourish", 1020, 660, 12.0);
    glass.set_tint_alpha(1.0);
    let win = glass.window();
    style(win, "flourish");
    install_style(win);

    let book = Notebook::new();
    book.set_scrollable(true);
    book.set_show_border(false);
    style(&book, "flourish-tabs");
    let tabs = Rc::new(Tabs {
        book,
        pages: RefCell::new(HashMap::new()),
    });

    let tools = Box::new(Horizontal, 6);
    let new_tab = icon_button("New tab", "New tab (Ctrl+T)", "fl-new", icons::PLUS_SVG);
    let weak = Rc::downgrade(&tabs);
    new_tab.connect_clicked(move |_| {
        if let Some(tabs) = weak.upgrade() {
            tabs.open();
        }
    });
    let handle = gtk::EventBox::new();
    handle.set_visible_window(false);
    handle.set_size_request(36, -1);
    GlassWindow::attach_drag_handle(win, &handle);
    tools.add(&new_tab);
    tools.add(&handle);
    tools.add(WindowControlsPill::new(win).widget());
    tools.show_all();
    tabs.book.set_action_widget(&tools, PackType::End);

    let weak = Rc::downgrade(&tabs);
    tabs.book.connect_size_allocate(move |_, _| {
        // GTK may discard a resize queued during the current allocation.
        let weak = weak.clone();
        glib::idle_add_local_once(move || {
            if let Some(tabs) = weak.upgrade() {
                tabs.size_headers();
            }
        });
    });
    let weak = Rc::downgrade(&tabs);
    tabs.book.connect_switch_page(move |_, child, _| {
        if let Some(tabs) = weak.upgrade() {
            let selected = tabs.pages.borrow().get(child).cloned();
            if let Some(tab) = selected {
                tab.selected();
            }
        }
    });

    // The window owns the controller. Signals on its descendants use weak
    // references so closing a page can release its web process and callbacks.
    let keys = tabs.clone();
    win.connect_key_press_event(move |_, event| keys.key(event));
    glass.set_child(&tabs.book);
    tabs.open();
    (glass, tabs)
}

fn install_style(window: &gtk::Window) {
    let provider = gtk::CssProvider::new();
    let screen = gtk::prelude::WidgetExt::screen(window).unwrap();
    // FinnOS ships generic notebook and entry rules in the user stylesheet.
    // Match that layer for this window's scoped controls to avoid a second
    // address border and preserve the tab width calculation.
    let priority = if window.style_context().lookup_color("finn_tile").is_some() {
        gtk::STYLE_PROVIDER_PRIORITY_USER
    } else {
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1
    };
    gtk::StyleContext::add_provider_for_screen(&screen, &provider, priority);
    let installed = provider.clone();
    window.connect_destroy(move |_| {
        gtk::StyleContext::remove_provider_for_screen(&screen, &installed);
    });
    let refresh = move |window: &gtk::Window| {
        // The generated user stylesheet can retain the previous palette
        // after the SDK has already switched the window and its icons.
        let dark = preferences::is_dark();
        let ctx = window.style_context();
        let (ink, paper) = match (ctx.lookup_color("finn_ink"), ctx.lookup_color("finn_tile")) {
            (Some(ink), Some(tile)) => palette(ink, tile, dark),
            _ => ("@theme_fg_color".into(), "@theme_base_color".into()),
        };
        let css = include_str!("tabs.css")
            .replace("$accent", &preferences::accent_hex())
            .replace("$raised", if dark { "alpha($ink, .10)" } else { "$paper" })
            .replace("$paper", &paper)
            .replace("$ink", &ink);
        provider
            .load_from_data(css.as_bytes())
            .expect("Invalid Flourish stylesheet");
    };
    refresh(window);
    preferences::subscribe_widget(window, move |win, _| refresh(win));
}

fn palette(ink: gdk::RGBA, tile: gdk::RGBA, dark: bool) -> (String, String) {
    let brightness = |c: &gdk::RGBA| c.red() * 0.2126 + c.green() * 0.7152 + c.blue() * 0.0722;
    if (brightness(&ink) > brightness(&tile)) == dark {
        (ink.to_string(), tile.to_string())
    } else {
        (tile.to_string(), ink.to_string())
    }
}

impl Tabs {
    fn size_headers(&self) {
        let Some(tools) = self.book.action_widget(PackType::End) else {
            return;
        };
        let pages = self.pages.borrow();
        let width = if self.book.is_realized() {
            tab_width(
                self.book.allocated_width() - tools.allocated_width(),
                pages.len() as u32,
            )
        } else {
            MAX_TAB
        };
        for page in pages.values() {
            if page.header.width_request() != width {
                page.header.set_width_request(width);
            }
        }
    }

    pub(crate) fn active(&self) -> Option<Rc<Page>> {
        let child = self.book.nth_page(self.book.current_page())?;
        self.pages.borrow().get(&child).cloned()
    }

    pub(crate) fn open(self: &Rc<Self>) {
        let page = Page::new();
        let child = page.root.clone().upcast::<gtk::Widget>();
        let weak = Rc::downgrade(self);
        let target = child.downgrade();
        let close = move || {
            if let (Some(tabs), Some(child)) = (weak.upgrade(), target.upgrade()) {
                tabs.close(&child);
            }
        };
        let middle = close.clone();
        page.header.connect_button_press_event(move |_, ev| {
            if ev.button() == 2 {
                middle();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        page.close.connect_clicked(move |_| close());
        child.show_all();
        page.header.show_all();
        self.pages.borrow_mut().insert(child.clone(), page.clone());
        self.size_headers();
        let pos = self.book.append_page(&child, Some(&page.header));
        self.book.set_tab_reorderable(&child, true);
        self.book.set_current_page(Some(pos));
        page.focus_address();
    }

    fn close(self: &Rc<Self>, child: &gtk::Widget) {
        let Some(index) = self.book.page_num(child) else {
            return;
        };
        let removed = self.pages.borrow_mut().remove(child);
        self.size_headers();
        self.book.remove_page(Some(index));
        if let Some(page) = removed {
            page.stop();
        }
        if self.book.n_pages() == 0 {
            self.open();
        }
    }

    fn key(self: &Rc<Self>, event: &gdk::EventKey) -> glib::Propagation {
        use gdk::{keys::constants as key, ModifierType as Mod};
        let flags = event.state() & gtk::accelerator_get_default_mod_mask();
        let ctrl = Mod::CONTROL_MASK;
        let shift = Mod::SHIFT_MASK;
        let letter = event.keyval().to_lower();
        let Some(page) = self.active() else {
            return glib::Propagation::Proceed;
        };
        let count = self.book.n_pages();
        let current = self.book.current_page().unwrap_or_default();
        if flags == ctrl && letter == key::t {
            self.open();
        } else if flags == ctrl && letter == key::w {
            self.close(page.root.upcast_ref());
        } else if flags == ctrl && letter == key::l {
            page.focus_address();
        } else if flags == ctrl && matches!(letter, key::Tab | key::Page_Down) {
            self.book.set_current_page(Some((current + 1) % count));
        } else if (flags == (ctrl | shift) && matches!(letter, key::Tab | key::ISO_Left_Tab))
            || (flags == ctrl && letter == key::Page_Up)
        {
            self.book
                .set_current_page(Some((current + count - 1) % count));
        } else if let Some(pos) = (flags == ctrl)
            .then(|| letter.to_unicode())
            .flatten()
            .and_then(|digit| number_target(digit, count))
        {
            self.book.set_current_page(Some(pos));
        } else if (flags == ctrl && letter == key::r) || (flags.is_empty() && letter == key::F5) {
            page.reload();
        } else if flags == Mod::MOD1_MASK && matches!(letter, key::Left | key::Right) {
            let button = if letter == key::Left {
                &page.back
            } else {
                &page.forward
            };
            if button.is_sensitive() {
                button.emit_clicked();
            }
        } else if flags.is_empty() && letter == key::Escape && page.address.has_focus() {
            page.revert();
        } else if flags.is_empty() && letter == key::Escape && page.loading() {
            page.stop();
        } else {
            return glib::Propagation::Proceed;
        }
        glib::Propagation::Stop
    }
}

const MAX_TAB: i32 = 212;

fn tab_width(available: i32, count: u32) -> i32 {
    // Match the header inset and each tab's margin, padding and border in
    // tabs.css. At the minimum width GTK scrolls, keeping the close target.
    // Keep a little space beside the add button even when all titles fill
    // their slots. GTK's focus border varies between desktop themes.
    const HEADER: i32 = 2 * 9 + 12;
    const EDGES: i32 = 2 * 2 + 10 + 3 + 2;
    ((available - HEADER) / count.max(1) as i32 - EDGES).clamp(110, MAX_TAB)
}

fn number_target(digit: char, count: u32) -> Option<u32> {
    let n = digit.to_digit(10)?;
    if n == 9 {
        count.checked_sub(1)
    } else {
        n.checked_sub(1).filter(|i| *i < count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_palette_tracks_the_window_when_gtk_still_has_the_previous_theme() {
        let ink = gdk::RGBA::BLACK;
        let tile = gdk::RGBA::WHITE;
        for (fg, bg) in [(ink, tile), (tile, ink)] {
            assert_eq!(palette(fg, bg, true), (tile.to_string(), ink.to_string()));
            assert_eq!(palette(fg, bg, false), (ink.to_string(), tile.to_string()));
        }
    }

    #[test]
    fn digit_shortcuts_follow_visible_order() {
        assert_eq!(number_target('1', 4), Some(0));
        assert_eq!(number_target('8', 12), Some(7));
        assert_eq!(number_target('9', 12), Some(11));
        assert_eq!(number_target('9', 0), None);
        assert_eq!(number_target('4', 3), None);
        assert_eq!(number_target('0', 3), None);
        assert_eq!(number_target('a', 3), None);
    }

    #[test]
    fn tab_width_stops_before_close_targets_collide() {
        assert_eq!(tab_width(1440, 1), 212);
        assert_eq!(tab_width(1440, 0), 212);
        assert!(tab_width(1020, 5) < tab_width(1020, 3));
        assert_eq!(tab_width(1020, 18), 110);
        assert_eq!(tab_width(420, 5), 110);
        for count in 4..=6 {
            assert!(count as i32 * (tab_width(854, count) + 19) + 18 <= 854);
        }
    }

    #[cfg(not(feature = "browser"))]
    #[test]
    #[ignore = "requires a GTK display"]
    fn notebook_retains_drafts_and_selects_neighbors_in_drag_order() {
        fn wait_for_layout(header: &gtk::EventBox) {
            use std::time::{Duration, Instant};
            let deadline = Instant::now() + Duration::from_secs(2);
            while header.allocated_width() != header.width_request() {
                assert!(
                    Instant::now() < deadline,
                    "Tab did not receive its requested width"
                );
                glib::MainContext::default().iteration(false);
                std::thread::sleep(Duration::from_millis(4));
            }
        }
        gtk::init().unwrap();
        finn_ui::theme();
        let (window, tabs) = window();
        window.show_all();
        let first = tabs.active().unwrap();
        wait_for_layout(&first.header);
        assert!(first.header.allocated_width() >= 110);
        first.address.set_text("https://one.example");
        first.address.emit_activate();
        first.address.set_text("an unfinished address");
        tabs.open();
        let second = tabs.active().unwrap();
        wait_for_layout(&second.header);
        assert_eq!(
            first.header.allocated_width(),
            second.header.allocated_width()
        );
        second.address.set_text("javascript:unsafe");
        second.address.emit_activate();
        tabs.open();
        let last = tabs.active().unwrap();
        tabs.book.reorder_child(&first.root, Some(1));
        tabs.book.set_current_page(Some(1));
        assert!(Rc::ptr_eq(&tabs.active().unwrap(), &first));
        assert_eq!(first.address.text().as_str(), "an unfinished address");
        first.revert();
        assert_eq!(first.address.text().as_str(), "https://one.example");
        first.close.emit_clicked();
        assert!(Rc::ptr_eq(&tabs.active().unwrap(), &last));
        let released = Rc::downgrade(&first);
        drop(first);
        assert!(released.upgrade().is_none());
        tabs.open();
        let active = tabs.active().unwrap();
        second.close.emit_clicked();
        assert!(Rc::ptr_eq(&tabs.active().unwrap(), &active));
        active.close.emit_clicked();
        assert!(Rc::ptr_eq(&tabs.active().unwrap(), &last));
        last.close.emit_clicked();
        assert_eq!(tabs.book.n_pages(), 1);
        assert_eq!(tabs.pages.borrow().len(), 1);
        assert!(tabs.active().unwrap().address.text().is_empty());
        window.window().close();
    }
}
