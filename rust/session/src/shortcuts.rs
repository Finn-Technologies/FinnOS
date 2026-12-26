//! The compositor understands two intents. Only the user's session resolves
//! the registered application and its launch arguments.
use std::{env, io, os::unix::net::UnixStream, thread};
use wayland_client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::wl_registry,
    Connection, Dispatch, QueueHandle,
};

mod protocol {
    use wayland_client::{self, protocol::wl_surface};
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../../src/protocol/finn-shortcuts-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("../../src/protocol/finn-shortcuts-v1.xml");
}
use protocol::finn_shortcuts_v1::{Event, FinnShortcutsV1};

struct Listener;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Listener {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
impl Dispatch<FinnShortcutsV1, ()> for Listener {
    fn event(
        _: &mut Self,
        _: &FinnShortcutsV1,
        event: Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let arg = match event {
            Event::Search => None,
            Event::Voice => Some("--voice"),
        };
        if let Err(err) = finn_session_client::launch("deepsystem", arg) {
            eprintln!("Cannot launch DeepSystem: {err}");
        }
    }
}

fn listen() -> Result<(), Box<dyn std::error::Error>> {
    let conn = match env::var_os("FINN_WAYLAND_SOCK").filter(|p| !p.is_empty()) {
        Some(path) => Connection::from_socket(UnixStream::connect(path)?)?,
        None => Connection::connect_to_env()?,
    };
    let (globals, mut queue) = registry_queue_init::<Listener>(&conn)?;
    let _actions: FinnShortcutsV1 = globals.bind(&queue.handle(), 1..=1, ())?;
    let mut listener = Listener;
    loop {
        queue.blocking_dispatch(&mut listener)?;
    }
}

pub fn start(socket: &std::path::Path) -> io::Result<()> {
    if env::var_os("WAYLAND_DISPLAY").is_none() && env::var_os("FINN_WAYLAND_SOCK").is_none() {
        return Ok(());
    }
    // Before spawning threads, propagate the broker's explicit --socket to
    // session clients, including the shortcut listener and launched apps.
    env::set_var("FINN_SESSION_SOCK", socket);
    thread::Builder::new()
        .name("desktop-actions".into())
        .spawn(|| {
            if let Err(err) = listen() {
                eprintln!("Desktop shortcuts unavailable: {err}");
            }
        })?;
    Ok(())
}
