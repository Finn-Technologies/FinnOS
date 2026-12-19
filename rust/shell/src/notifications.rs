//! 1:1 Figma top-right Notification toast stack (`2:168`/`2:170`/`2:178`/`2:255`).
//! Uses `finn_ui::glass::NotificationCard` (`340x80` single, `340x101` stacked, `radius: 20px`)
//! and watches `$XDG_RUNTIME_DIR/finn/notifications.tsv` / `/run/finn/state/notifications.tsv`.

use crate::{assets, state::{self, NotificationEntry}};
use finn_ui::{
    glass::NotificationCard,
    media, preferences,
    spring::{Spring, SpringController},
};
use gtk::{gdk, glib, prelude::*, Align, Box, EventBox, Orientation, Widget};
use std::{
    cell::RefCell,
    collections::HashSet,
    path::Path,
    rc::Rc,
};

#[derive(Clone)]
pub struct NotificationsSurface {
    pub root: Box,
    dismissed: Rc<RefCell<HashSet<String>>>,
    last_snapshot: Rc<RefCell<Vec<NotificationEntry>>>,
    card_widgets: Rc<RefCell<Vec<Widget>>>,
    on_change: Rc<dyn Fn()>,
}

impl NotificationsSurface {
    /// Returns all currently visible notification card widgets for blur-rect & input-region export.
    pub fn active_widgets(&self) -> Vec<Widget> {
        self.card_widgets
            .borrow()
            .iter()
            .filter(|w| w.is_visible())
            .cloned()
            .collect()
    }

    pub fn poll_now(&self) {
        let mut entries = state::read_notifications();
        let dismissed = self.dismissed.borrow();
        entries.retain(|e| !dismissed.contains(&e.id));
        drop(dismissed);
        if *self.last_snapshot.borrow() == entries {
            return;
        }
        *self.last_snapshot.borrow_mut() = entries.clone();
        self.rebuild(&entries);
    }

    fn rebuild(&self, entries: &[NotificationEntry]) {
        for c in self.root.children() {
            self.root.remove(&c);
        }
        self.card_widgets.borrow_mut().clear();

        if entries.is_empty() {
            self.root.set_visible(false);
            (self.on_change)();
            return;
        }

        // Top toast displays depth-peek stack when 2+ notifications are active (Figma 2:255).
        let visible = &entries[..entries.len().min(3)];
        let stack_count = if visible.len() >= 2 { visible.len() } else { 1 };
        let front = &visible[0];

        let icon = front.icon_path.as_deref().and_then(|p| {
            media::load_image_file_at_scale(Path::new(p), 40, 40, true).ok()
        }).or_else(|| {
            if !front.app_id.is_empty() {
                assets::app_icon_pixbuf(&format!("{}.svg", front.app_id), 40)
                    .or_else(|| assets::app_icon_pixbuf(&format!("{}-app.svg", front.app_id), 40))
            } else {
                None
            }
        });

        let card = NotificationCard::new(
            &front.title,
            &front.body,
            &front.timestamp,
            icon.as_ref(),
            None,
            stack_count,
        );
        let wrapper = EventBox::new();
        wrapper.set_visible_window(false);
        wrapper.set_tooltip_text(Some("Click to dismiss notification"));
        wrapper.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
        wrapper.add(card.widget());

        let spring = SpringController::new(&wrapper, Spring::surface_open(0.0), {
            let weak_w = wrapper.downgrade();
            move |v| {
                let c = v.clamp(0.0, 1.0);
                if let Some(w) = weak_w.upgrade() {
                    w.set_opacity(c);
                    w.set_margin_top(((1.0 - c) * 10.0).round() as i32);
                }
            }
        });
        if preferences::reduced_motion() {
            wrapper.set_opacity(1.0);
        } else {
            wrapper.set_opacity(0.0);
            spring.set_target(1.0);
        }

        let id_to_dismiss = front.id.clone();
        let dismissed_ref = self.dismissed.clone();
        let self_clone = self.clone();
        wrapper.connect_button_press_event(|_, _| glib::Propagation::Stop);
        wrapper.connect_button_release_event(move |w, ev| {
            if ev.button() == 1 {
                dismissed_ref.borrow_mut().insert(id_to_dismiss.clone());
                let dismiss_sp = SpringController::new(w, Spring::surface_close(1.0), {
                    let weak_w = w.downgrade();
                    let surf = self_clone.clone();
                    move |v| {
                        let c = v.clamp(0.0, 1.0);
                        if let Some(widget) = weak_w.upgrade() {
                            widget.set_opacity(c);
                        }
                        if c <= 0.02 {
                            surf.poll_now();
                        }
                    }
                });
                dismiss_sp.set_target(0.0);
            }
            glib::Propagation::Stop
        });

        self.root.pack_start(&wrapper, false, false, 0);
        self.card_widgets.borrow_mut().push(wrapper.upcast());
        self.root.foreach(|c| c.show_all());
        self.root.show();
        (self.on_change)();
    }
}

pub fn build(on_change: impl Fn() + 'static) -> NotificationsSurface {
    let root = Box::new(Orientation::Vertical, 10);
    root.set_no_show_all(true);
    root.set_visible(false);
    root.set_halign(Align::End);
    root.set_valign(Align::Start);
    root.set_margin_top(18);
    root.set_margin_end(18);

    let surf = NotificationsSurface {
        root,
        dismissed: Rc::new(RefCell::new(HashSet::new())),
        last_snapshot: Rc::new(RefCell::new(Vec::new())),
        card_widgets: Rc::new(RefCell::new(Vec::new())),
        on_change: Rc::new(on_change),
    };
    surf.poll_now();

    let poll_ref = surf.clone();
    glib::timeout_add_local(std::time::Duration::from_millis(800), move || {
        poll_ref.poll_now();
        glib::ControlFlow::Continue
    });

    surf
}
