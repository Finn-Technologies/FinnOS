//! Native global menu export over com.canonical.dbusmenu.
//!
//! The viewer never renders its own menu bar. It publishes a menu tree on the
//! session bus and lets the desktop shell show it only when the shell owns a
//! global menu surface. Without a session bus, or with FINN_GLOBAL_MENU=0,
//! nothing is exported and the in-app overflow menu remains the only menu.

use gtk::gio::{self, prelude::*};
use gtk::glib;
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    Open,
    CloseTab,
    Save,
    Print,
    Find,
    Tools,
    Edit,
    Info,
    Undo,
    Redo,
    Fullscreen,
    Slideshow,
    Present,
    Fit,
    Actual,
    RotateLeft,
    RotateRight,
    TwoPage,
    Sidebar,
    About,
    Quit,
}

impl MenuAction {
    fn from_command(command: &str) -> Option<Self> {
        Some(match command {
            "open" => Self::Open,
            "closetab" => Self::CloseTab,
            "save" => Self::Save,
            "print" => Self::Print,
            "find" => Self::Find,
            "tools" => Self::Tools,
            "edit" => Self::Edit,
            "info" => Self::Info,
            "undo" => Self::Undo,
            "redo" => Self::Redo,
            "fullscreen" => Self::Fullscreen,
            "slideshow" => Self::Slideshow,
            "present" => Self::Present,
            "fit" => Self::Fit,
            "actual" => Self::Actual,
            "rotate-left" => Self::RotateLeft,
            "rotate-right" => Self::RotateRight,
            "two-page" => Self::TwoPage,
            "sidebar" => Self::Sidebar,
            "about" => Self::About,
            "quit" => Self::Quit,
            _ => return None,
        })
    }
}

struct MenuNode {
    id: i32,
    label: &'static str,
    command: &'static str,
    children: Vec<MenuNode>,
}

fn menu_tree() -> Vec<MenuNode> {
    fn item(id: i32, label: &'static str, command: &'static str) -> MenuNode {
        MenuNode { id, label, command, children: Vec::new() }
    }
    vec![
        MenuNode {
            id: 1,
            label: "File",
            command: "",
            children: vec![
                item(11, "Open…", "open"),
                item(12, "Close tab", "closetab"),
                item(13, "Save copy / Export…", "save"),
                item(14, "Print…", "print"),
                item(15, "Quit", "quit"),
            ],
        },
        MenuNode {
            id: 2,
            label: "Edit",
            command: "",
            children: vec![
                item(21, "Undo", "undo"),
                item(22, "Redo", "redo"),
                item(23, "Search…", "find"),
                item(24, "Tools", "tools"),
                item(25, "Image editing", "edit"),
            ],
        },
        MenuNode {
            id: 3,
            label: "View",
            command: "",
            children: vec![
                item(31, "Fit", "fit"),
                item(32, "Actual size", "actual"),
                item(33, "Rotate left", "rotate-left"),
                item(34, "Rotate right", "rotate-right"),
                item(35, "Two-page spread", "two-page"),
                item(36, "Sidebar", "sidebar"),
                item(37, "Slideshow", "slideshow"),
                item(40, "Present slides", "present"),
                item(38, "Fullscreen", "fullscreen"),
                item(39, "Information", "info"),
            ],
        },
        MenuNode {
            id: 4,
            label: "Help",
            command: "",
            children: vec![item(41, "About Viewer", "about")],
        },
    ]
}

fn find_node(nodes: &[MenuNode], id: i32) -> Option<&MenuNode> {
    for node in nodes {
        if node.id == id {
            return Some(node);
        }
        if let Some(found) = find_node(&node.children, id) {
            return Some(found);
        }
    }
    None
}

fn properties(node: Option<&MenuNode>, names: &[String]) -> HashMap<String, glib::Variant> {
    let mut map: HashMap<String, glib::Variant> = HashMap::new();
    let wanted = |name: &str| names.is_empty() || names.iter().any(|item| item == name);
    if let Some(node) = node {
        if wanted("label") {
            map.insert("label".into(), node.label.to_variant());
        }
        if !node.children.is_empty() {
            if wanted("children-display") {
                map.insert("children-display".into(), "submenu".to_variant());
            }
            if wanted("submenu") {
                map.insert("submenu".into(), true.to_variant());
            }
        } else if wanted("enabled") {
            map.insert("enabled".into(), true.to_variant());
        }
        if wanted("visible") {
            map.insert("visible".into(), true.to_variant());
        }
    } else if names.is_empty() || names.iter().any(|name| name == "children-display") {
        map.insert("children-display".into(), "submenu".to_variant());
    }
    map
}

fn children_variant(children: &[MenuNode], depth: i32, names: &[String]) -> glib::Variant {
    let items: Vec<glib::Variant> = if depth == 0 {
        Vec::new()
    } else {
        let next_depth = if depth < 0 { -1 } else { depth - 1 };
        children
            .iter()
            .map(|child| glib::Variant::from_variant(&layout_variant(child, next_depth, names)))
            .collect()
    };
    glib::Variant::array_from_iter::<glib::Variant>(items)
}

fn layout_variant(node: &MenuNode, depth: i32, names: &[String]) -> glib::Variant {
    let props = properties(Some(node), names).to_variant();
    let children = children_variant(&node.children, depth, names);
    glib::Variant::tuple_from_iter([node.id.to_variant(), props, children])
}

fn root_layout(depth: i32, names: &[String]) -> glib::Variant {
    let root_props = properties(None, names).to_variant();
    let tree = menu_tree();
    let children = children_variant(&tree, depth, names);
    glib::Variant::tuple_from_iter([0i32.to_variant(), root_props, children])
}

const INTROSPECT: &str = r#"<node>
  <interface name="com.canonical.dbusmenu">
    <property name="Version" type="u" access="read"/>
    <property name="Status" type="s" access="read"/>
    <property name="TextDirection" type="s" access="read"/>
    <property name="IconThemePath" type="as" access="read"/>
    <method name="GetLayout">
      <arg type="i" direction="in"/>
      <arg type="i" direction="in"/>
      <arg type="as" direction="in"/>
      <arg type="u" direction="out"/>
      <arg type="(ia{sv}av)" direction="out"/>
    </method>
    <method name="GetGroupProperties">
      <arg type="ai" direction="in"/>
      <arg type="as" direction="in"/>
      <arg type="a(ia{sv})" direction="out"/>
    </method>
    <method name="GetProperty">
      <arg type="i" direction="in"/>
      <arg type="s" direction="in"/>
      <arg type="v" direction="out"/>
    </method>
    <method name="Event">
      <arg type="i" direction="in"/>
      <arg type="s" direction="in"/>
      <arg type="v" direction="in"/>
      <arg type="u" direction="in"/>
      <arg type="b" direction="out"/>
    </method>
    <method name="EventGroup">
      <arg type="a(isvu)" direction="in"/>
    </method>
    <method name="AboutToShow">
      <arg type="i" direction="in"/>
      <arg type="b" direction="out"/>
    </method>
    <method name="AboutToShowGroup">
      <arg type="ai" direction="in"/>
      <arg type="a(ia{sv})" direction="out"/>
      <arg type="ai" direction="out"/>
    </method>
    <signal name="LayoutUpdated">
      <arg type="u"/>
      <arg type="i"/>
    </signal>
    <signal name="ItemsPropertiesUpdated">
      <arg type="a(ia{sv})"/>
      <arg type="a(ia{sv})"/>
    </signal>
    <signal name="ItemActivationRequested">
      <arg type="i"/>
      <arg type="u"/>
    </signal>
  </interface>
</node>"#;

pub struct MenuExport {
    _connection: gio::DBusConnection,
    _registration: gio::RegistrationId,
}

pub fn start() -> (Option<MenuExport>, Receiver<MenuAction>) {
    let (sender, receiver) = mpsc::channel();
    if std::env::var("FINN_GLOBAL_MENU").map(|v| v == "0").unwrap_or(false) {
        return (None, receiver);
    }
    let connection = match gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) {
        Ok(connection) if !connection.is_closed() => connection,
        _ => return (None, receiver),
    };
    let node = match gio::DBusNodeInfo::for_xml(INTROSPECT) {
        Ok(node) => node,
        Err(_) => return (None, receiver),
    };
    let Some(interface) = node.lookup_interface("com.canonical.dbusmenu") else {
        return (None, receiver);
    };
    let callback_sender: Sender<MenuAction> = sender.clone();
    let registration = connection.register_object(
        "/MenuBar",
        &interface,
        move |_conn, _sender, _path, _iface, method, params, invocation| {
            let tree = menu_tree();
            let reply = match method {
                "GetLayout" => {
                    let parent = params.child_value(0).get::<i32>().unwrap_or(0);
                    let depth = params.child_value(1).get::<i32>().unwrap_or(-1);
                    let names = params
                        .child_value(2)
                        .get::<Vec<String>>()
                        .unwrap_or_default();
                    let layout = if parent == 0 {
                        root_layout(depth, &names)
                    } else if let Some(node) = find_node(&tree, parent) {
                        layout_variant(node, depth, &names)
                    } else {
                        (parent, HashMap::<String, glib::Variant>::new(), Vec::<glib::Variant>::new())
                            .to_variant()
                    };
                    Some(glib::Variant::tuple_from_iter([4u32.to_variant(), layout]))
                }
                "GetGroupProperties" => {
                    let ids = params.child_value(0).get::<Vec<i32>>().unwrap_or_default();
                    let names = params
                        .child_value(1)
                        .get::<Vec<String>>()
                        .unwrap_or_default();
                    let entries: Vec<(i32, HashMap<String, glib::Variant>)> = ids
                        .into_iter()
                        .map(|id| {
                            let node = if id == 0 { None } else { find_node(&tree, id) };
                            (id, properties(node, &names))
                        })
                        .collect();
                    Some(glib::Variant::tuple_from_iter([entries.to_variant()]))
                }
                "GetProperty" => {
                    let id = params.child_value(0).get::<i32>().unwrap_or(0);
                    let name = params
                        .child_value(1)
                        .get::<String>()
                        .unwrap_or_default();
                    let node = if id == 0 { None } else { find_node(&tree, id) };
                    let map = properties(node, std::slice::from_ref(&name));
                    let value = map.get(&name).cloned().unwrap_or_else(|| false.to_variant());
                    Some(glib::Variant::tuple_from_iter([value.to_variant()]))
                }
                "Event" => {
                    let id = params.child_value(0).get::<i32>().unwrap_or(0);
                    let event = params
                        .child_value(1)
                        .get::<String>()
                        .unwrap_or_default();
                    let mut handled = false;
                    if event == "clicked" {
                        if let Some(node) = find_node(&tree, id) {
                            if let Some(action) = MenuAction::from_command(node.command) {
                                let _ = callback_sender.send(action);
                                handled = true;
                            }
                        }
                    } else if id != 0 && find_node(&tree, id).is_some() {
                        handled = true;
                    }
                    Some(glib::Variant::tuple_from_iter([handled.to_variant()]))
                }
                "EventGroup" => {
                    let events = params
                        .child_value(0)
                        .get::<Vec<(i32, String, glib::Variant, u32)>>()
                        .unwrap_or_default();
                    for (id, event, _, _) in events {
                        if event == "clicked" {
                            if let Some(node) = find_node(&tree, id) {
                                if let Some(action) = MenuAction::from_command(node.command) {
                                    let _ = callback_sender.send(action);
                                }
                            }
                        }
                    }
                    None
                }
                "AboutToShow" => Some(glib::Variant::tuple_from_iter([true.to_variant()])),
                "AboutToShowGroup" => {
                    let ids = params.child_value(0).get::<Vec<i32>>().unwrap_or_default();
                    let errors: Vec<i32> = ids
                        .into_iter()
                        .filter(|id| *id != 0 && find_node(&tree, *id).is_none())
                        .collect();
                    let updates: Vec<(i32, HashMap<String, glib::Variant>)> = Vec::new();
                    Some((updates, errors).to_variant())
                }
                _ => {
                    invocation.return_dbus_error(
                        "com.canonical.dbusmenu.UnknownMethod",
                        &format!("unknown method {method}"),
                    );
                    return;
                }
            };
            invocation.return_value(reply.as_ref());
        },
        |_conn, _sender, _path, _iface, property| match property {
            "Version" => 4u32.to_variant(),
            "Status" => "normal".to_variant(),
            "TextDirection" => "ltr".to_variant(),
            "IconThemePath" => Vec::<String>::new().to_variant(),
            _ => false.to_variant(),
        },
        |_conn, _sender, _path, _iface, _property, _value| false,
    );
    let registration = match registration {
        Ok(registration) => registration,
        Err(_) => return (None, receiver),
    };
    let _ = connection.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&("org.finn.Viewer", 1u32).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        -1,
        None::<&gio::Cancellable>,
    );
    (
        Some(MenuExport {
            _connection: connection,
            _registration: registration,
        }),
        receiver,
    )
}
