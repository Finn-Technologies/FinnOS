//! Session-bus adapter for the Rust shell's private notification snapshot.
use gio::{glib, prelude::*};
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const NAME: &str = "org.freedesktop.Notifications";
const OBJECT: &str = "/org/freedesktop/Notifications";
const XML: &str = r#"<node><interface name="org.freedesktop.Notifications">
<method name="GetCapabilities"><arg type="as" direction="out"/></method>
<method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/></method>
<method name="Notify"><arg type="s"/><arg type="u"/><arg type="s"/><arg type="s"/><arg type="s"/><arg type="as"/><arg type="a{sv}"/><arg type="i"/><arg type="u" direction="out"/></method>
<method name="CloseNotification"><arg type="u"/></method>
<signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal>
</interface></node>"#;

#[derive(Clone)]
struct Entry {
    id: u32,
    fields: String,
    deadline: Option<Instant>,
}

fn text(value: &str, limit: usize) -> String {
    value
        .trim()
        .chars()
        .take(limit)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn private(dir: &Path) -> io::Result<()> {
    let m = fs::symlink_metadata(dir)?;
    if !dir.is_absolute()
        || !m.is_dir()
        || m.uid() != unsafe { libc::geteuid() }
        || m.mode() & 0o077 != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "private user runtime directory required",
        ));
    }
    Ok(())
}

struct Inbox {
    path: PathBuf,
    hidden: bool,
    entries: Vec<Entry>,
    next: u32,
}

impl Inbox {
    fn locked() -> bool {
        Path::new(env!("kSessionLockPath")).try_exists().unwrap_or(true)
    }

    fn publish(&self, entries: &[Entry]) -> io::Result<()> {
        let tmp = self
            .path
            .with_extension(format!("{}.tmp", std::process::id()));
        let mut f = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        let result = (|| {
            for entry in entries {
                writeln!(f, "{}\t{}", entry.id, entry.fields)?;
            }
            fs::rename(&tmp, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }

    fn update(
        &mut self,
        bus: &gio::DBusConnection,
        method: &str,
        args: &glib::Variant,
    ) -> io::Result<glib::Variant> {
        let mut entries = self.entries.clone();
        let mut closed = Vec::new();
        let now = Instant::now();
        let reply = match method {
            "Notify" => {
                let replace = args.child_get::<u32>(1);
                let id = if let Some(i) = entries.iter().position(|e| e.id == replace) {
                    entries.remove(i).id
                } else {
                    while self.next == 0 || entries.iter().any(|e| e.id == self.next) {
                        self.next = self.next.wrapping_add(1);
                    }
                    let id = self.next;
                    self.next = id.wrapping_add(1);
                    id
                };
                let app = text(&args.child_get::<String>(0), 64);
                let mut title = text(&args.child_get::<String>(3), 128);
                let mut body = text(&args.child_get::<String>(4), 512);
                if title.is_empty() {
                    title = text(&body, 128);
                    body.clear();
                }
                if title.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "empty notification",
                    ));
                }
                // The shell resolves this field as an asset name. Never forward a sender path.
                let icon = if app
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
                {
                    &app
                } else {
                    ""
                };
                let deadline = match args.child_get::<i32>(7) {
                    0 => None,
                    ms => Some(now + Duration::from_millis(if ms < 0 { 5000 } else { ms as u64 })),
                };
                entries.insert(
                    0,
                    Entry {
                        id,
                        fields: format!("{icon}\t{title}\t{body}\tnow"),
                        deadline,
                    },
                );
                if entries.len() > 64 {
                    closed.push((entries.pop().unwrap().id, 4u32));
                }
                (id,).to_variant()
            }
            "CloseNotification" => {
                let id = args.child_get::<u32>(0);
                entries.retain(|e| e.id != id);
                if entries.len() == self.entries.len() {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        "unknown notification",
                    ));
                }
                closed.push((id, 3));
                ().to_variant()
            }
            _ => {
                entries.retain(|e| {
                    if e.deadline.is_some_and(|d| d <= now) {
                        closed.push((e.id, 1));
                        false
                    } else {
                        true
                    }
                });
                if closed.is_empty() {
                    return Ok(().to_variant());
                }
                ().to_variant()
            }
        };
        let hidden = Self::locked();
        self.publish(if hidden { &[] } else { &entries })?;
        self.hidden = hidden;
        self.entries = entries;
        for event in closed {
            bus.emit_signal(
                None,
                OBJECT,
                NAME,
                "NotificationClosed",
                Some(&event.to_variant()),
            )
            .map_err(io::Error::other)?;
        }
        Ok(reply)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if unsafe { libc::geteuid() } == 0 {
        return Err("run as the signed-in user".into());
    }
    let root = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").ok_or("missing runtime directory")?);
    private(&root)?;
    let dir = root.join(env!("kSessionDirectory"));
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    private(&dir)?;
    let bus = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>)?;
    let node = gio::DBusNodeInfo::for_xml(XML)?;
    let inbox = Arc::new(Mutex::new(Inbox {
        path: dir.join("notifications.tsv"),
        hidden: Inbox::locked(),
        entries: Vec::new(),
        next: std::process::id(),
    }));
    let handler = inbox.clone();
    let _registration = bus.register_object(
        OBJECT,
        &node.lookup_interface(NAME).unwrap(),
        move |bus, _, _, _, method, args, call| {
            let result = match method {
                "GetCapabilities" => Ok((vec!["body"],).to_variant()),
                "GetServerInformation" => {
                    Ok(("FinnOS", "FinnOS", env!("CARGO_PKG_VERSION"), "1.2").to_variant())
                }
                _ => handler.lock().unwrap().update(&bus, method, &args),
            };
            match result {
                Ok(reply) => call.return_value(Some(&reply)),
                Err(e) => {
                    call.return_dbus_error("org.freedesktop.DBus.Error.Failed", &e.to_string())
                }
            }
        },
        |_, _, _, _, _| false.to_variant(),
        |_, _, _, _, _, _| false,
    )?;
    let reply = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&(NAME, 4u32).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        3000,
        None::<&gio::Cancellable>,
    )?;
    if reply.child_get::<u32>(0) != 1 {
        return Err("notification service already running".into());
    }
    inbox.lock().unwrap().publish(&[])?;
    let main = glib::MainLoop::new(None, false);
    for sig in [libc::SIGTERM, libc::SIGINT] {
        let main = main.clone();
        glib::unix_signal_add_local_once(sig, move || main.quit());
    }
    let timer = inbox.clone();
    glib::timeout_add_local(Duration::from_millis(100), move || {
        let mut state = timer.lock().unwrap();
        let hidden = Inbox::locked();
        if hidden != state.hidden {
            match state.publish(if hidden { &[] } else { &state.entries }) {
                Ok(()) => state.hidden = hidden,
                Err(e) => eprintln!("{e}"),
            }
        }
        if state
            .entries
            .iter()
            .any(|e| e.deadline.is_some_and(|d| d <= Instant::now()))
        {
            if let Err(e) = state.update(&bus, "expire", &().to_variant()) {
                eprintln!("{e}");
            }
        }
        glib::ControlFlow::Continue
    });
    main.run();
    inbox.lock().unwrap().publish(&[])?;
    Ok(())
}
