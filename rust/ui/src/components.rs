//! Native FinnOS SDK components for GTK 3 applications.
//!
//! Initialize GTK and call [crate::theme] once on the main thread. Each
//! constructor returns a GTK widget, so applications can connect signals,
//! attach accessibility information and update controls without rebuilding.
//! See `examples/hello.rs` for a complete application.
use crate::{label, style};
use gtk::{
    prelude::*, Box, Button, Entry, Orientation::*, SearchEntry, Stack, StackSidebar, Switch,
    Widget, Window,
};

fn gap(key: &str) -> i32 {
    crate::token(key).parse().expect("Invalid spacing token")
}

/// Create a resizable top-level window with FinnUI chrome. The caller owns
/// presentation and shutdown, including attaching a GTK application if needed.
pub fn window(title: &str, width: i32, height: i32, content: &impl IsA<Widget>) -> Window {
    let win = Window::builder()
        .title(title)
        .default_width(width)
        .default_height(height)
        .build();
    let bar = header(&win);
    win.set_titlebar(Some(&bar));
    let panel = Box::new(Vertical, gap("sp_3"));
    style(&panel, "application");
    style(content, "app-body");
    style(&panel, "panel");
    panel.pack_start(content, true, true, 0);
    win.add(&panel);
    win
}

/// Create a draggable title bar that follows the window title and uses
/// the shared maximize, minimize and close controls.
pub fn header(win: &Window) -> gtk::EventBox {
    let bar = crate::window_bar(win);
    let row = bar
        .child()
        .and_then(|w| w.downcast::<Box>().ok())
        .expect("FinnUI window bar layout");
    let title = label("");
    style(&title, "heading");
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    win.bind_property("title", &title, "label")
        .sync_create()
        .build();
    row.pack_start(&title, true, true, 0);
    bar
}

/// Create the page container for [sidebar]. Add pages with `add_titled`.
/// GTK honors the theme's live reduced-motion setting.
pub fn pages() -> Stack {
    let stack = Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::Crossfade);
    stack.set_transition_duration(crate::motion());
    stack
}

/// A navigation list synchronized with a stack, including later additions.
pub fn sidebar(stack: &Stack) -> StackSidebar {
    let side = StackSidebar::new();
    side.set_stack(stack);
    style(&side, "sidebar");
    side
}

/// Search input with a clear action. Subscribe to `connect_search_changed`
/// for delayed filtering or `connect_activate` for explicit searches.
pub fn search(prompt: &str) -> SearchEntry {
    let field = SearchEntry::new();
    field.set_placeholder_text(Some(prompt));
    field.set_tooltip_text(Some(prompt));
    field
}

/// A vertical surface for related controls. Pack rows with `add`.
pub fn card() -> Box {
    let surface = Box::new(Vertical, gap("sp_2"));
    style(&surface, "card");
    surface
}

/// Labeled form row. The optional description wraps and the title is
/// associated with the control for keyboard and assistive navigation.
pub fn row(title: &str, description: Option<&str>, control: &impl IsA<Widget>) -> Box {
    let line = Box::new(Horizontal, gap("sp_3"));
    let text = Box::new(Vertical, gap("sp_half"));
    text.set_valign(gtk::Align::Center);
    let caption = label(title);
    caption.set_mnemonic_widget(Some(control));
    caption.set_line_wrap(true);
    text.add(&caption);
    if let Some(detail) = description {
        let hint = label(detail);
        style(&hint, "caption");
        hint.set_line_wrap(true);
        text.add(&hint);
    }
    line.pack_start(&text, true, true, 0);
    control.set_valign(gtk::Align::Center);
    line.pack_end(control, false, false, 0);
    line
}

/// Visual emphasis for an action. Destructive actions still require the
/// application to handle any appropriate confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emphasis {
    /// Ordinary action.
    Normal,
    /// Suggested next action.
    Primary,
    /// Potentially irreversible action.
    Destructive,
}

/// Create a push button. Connect application behavior with `connect_clicked`.
pub fn button(text: &str, emphasis: Emphasis) -> Button {
    let b = Button::with_label(text);
    match emphasis {
        Emphasis::Normal => (),
        Emphasis::Primary => style(&b, "suggested-action"),
        Emphasis::Destructive => style(&b, "destructive-action"),
    }
    b
}

/// Single-line text input initialized with an actual value and a separate hint.
pub fn field(value: &str, hint: &str) -> Entry {
    let entry = Entry::new();
    entry.set_text(value);
    entry.set_placeholder_text(Some(hint));
    entry
}

/// Boolean control initialized from the application's current state.
pub fn toggle(active: bool) -> Switch {
    Switch::builder().active(active).build()
}

fn message(title: &str, detail: &str) -> Box {
    let body = card();
    let heading = label(title);
    style(&heading, "heading");
    let description = label(detail);
    description.set_line_wrap(true);
    description.set_selectable(true);
    body.add(&heading);
    body.add(&description);
    body
}

/// Present an empty collection. Append an optional action using `add`.
pub fn empty_state(title: &str, detail: &str) -> Box {
    message(title, detail)
}

/// Present a failure with a selectable explanation and explicit error text.
/// Pass a user-facing error without credentials or other sensitive details.
pub fn error_state(title: &str, detail: &str) -> Box {
    let body = message(&format!("Error — {title}"), detail);
    style(&body, "error");
    body
}
