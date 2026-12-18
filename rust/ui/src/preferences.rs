use gtk::{gio, prelude::*};
use std::{cell::RefCell, io, path::PathBuf, rc::Rc};

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Preferences {
    pub dark: bool,
    pub reduced: bool,
    pub accent: Option<String>,
}

type Subscriber = Rc<dyn Fn(&Preferences)>;

struct LiveState {
    snapshot: Option<Preferences>,
    next_id: u64,
    subscribers: Vec<(u64, Subscriber)>,
}

impl Default for LiveState {
    fn default() -> Self {
        Self {
            snapshot: None,
            next_id: 1,
            subscribers: Vec::new(),
        }
    }
}

thread_local! {
    static LIVE: RefCell<LiveState> = RefCell::new(LiveState::default());
}

/// Returns the user override settings path (`~/.config/finn/settings`).
pub fn user_path() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    home.is_absolute()
        .then(|| home.join(env!("kUserSettingsRel")))
}

impl Preferences {
    fn merge(&mut self, text: &str) {
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let v = value.trim();
            let enabled = matches!(v, "1" | "true" | "on" | "yes");
            match key.trim() {
                "dark" => self.dark = enabled,
                "reduced_motion" => self.reduced = enabled,
                "accent"
                    if v.len() == 7
                        && v.starts_with('#')
                        && v[1..].bytes().all(|b| b.is_ascii_hexdigit()) =>
                {
                    self.accent = Some(v.into())
                }
                _ => {}
            }
        }
    }

    pub fn load() -> Self {
        let mut p = Self::default();
        for path in [Some(PathBuf::from(env!("kSettingsPath"))), user_path()]
            .into_iter()
            .flatten()
        {
            if let Ok(data) = std::fs::read_to_string(path) {
                p.merge(&data)
            }
        }
        p
    }
}

/// Updates the cached preference snapshot without firing subscribers (called at theme init).
pub(crate) fn set_snapshot(pref: &Preferences) {
    LIVE.with(|state| state.borrow_mut().snapshot = Some(pref.clone()));
}

/// Stores the latest snapshot and notifies every registered live-theme subscriber.
pub(crate) fn notify_changed(next: &Preferences) {
    let callbacks: Vec<Subscriber> = LIVE.with(|state| {
        let mut st = state.borrow_mut();
        st.snapshot = Some(next.clone());
        st.subscribers.iter().map(|(_, cb)| cb.clone()).collect()
    });
    for cb in callbacks {
        cb(next);
    }
}

/// Returns the active preferences snapshot, loading from disk on first access.
pub fn current() -> Preferences {
    LIVE.with(|state| {
        let mut st = state.borrow_mut();
        if let Some(ref p) = st.snapshot {
            p.clone()
        } else {
            let loaded = Preferences::load();
            st.snapshot = Some(loaded.clone());
            loaded
        }
    })
}

/// Returns whether dark appearance is currently active.
pub fn is_dark() -> bool {
    current().dark
}

/// Returns whether reduced motion is currently enabled.
pub fn reduced_motion() -> bool {
    current().reduced
}

/// Returns the active accent color as `#RRGGBB` (falling back to the design token default).
pub fn accent_hex() -> String {
    let p = current();
    p.accent.unwrap_or_else(|| {
        let key = if p.dark {
            "accent_dark"
        } else {
            "accent_light"
        };
        crate::token(key).to_owned()
    })
}

/// Parses a `#RRGGBB` color string into normalized `(r, g, b, a)` floats.
pub fn parse_hex_rgb(hex: &str) -> Option<(f64, f64, f64, f64)> {
    let raw = hex.strip_prefix('#')?;
    if raw.len() != 6 || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&raw[0..2], 16).ok()?;
    let g = u8::from_str_radix(&raw[2..4], 16).ok()?;
    let b = u8::from_str_radix(&raw[4..6], 16).ok()?;
    Some((
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
        1.0,
    ))
}

/// Returns the active accent color as normalized `(r, g, b, a)` floats.
pub fn accent_rgba() -> (f64, f64, f64, f64) {
    parse_hex_rgb(&accent_hex()).unwrap_or((0.0, 0x66 as f64 / 255.0, 0xDB as f64 / 255.0, 1.0))
}

/// Registers a callback invoked whenever live preferences change; returns an unsubscribe ID.
pub fn subscribe(cb: impl Fn(&Preferences) + 'static) -> u64 {
    LIVE.with(|state| {
        let mut st = state.borrow_mut();
        let id = st.next_id;
        st.next_id = st.next_id.saturating_add(1);
        st.subscribers.push((id, Rc::new(cb)));
        id
    })
}

/// Removes a previously registered preference subscriber.
pub fn unsubscribe(id: u64) {
    LIVE.with(|state| {
        state.borrow_mut().subscribers.retain(|(entry, _)| *entry != id);
    });
}

/// Subscribes a GTK widget to live preference changes and unsubscribes automatically on destroy.
pub fn subscribe_widget<W: IsA<gtk::Widget>>(widget: &W, cb: impl Fn(&W, &Preferences) + 'static) {
    let weak = widget.downgrade();
    let id = subscribe(move |pref| {
        if let Some(w) = weak.upgrade() {
            cb(&w, pref);
        }
    });
    widget.connect_destroy(move |_| unsubscribe(id));
}

/// Queues a redraw on `widget` whenever dark/light, accent, or reduced motion changes.
pub fn repaint_on_change<W: IsA<gtk::Widget>>(widget: &W) {
    subscribe_widget(widget, |w, _| w.queue_draw());
}

pub fn change(key: &str, enabled: bool) -> io::Result<()> {
    if !matches!(key, "dark" | "reduced_motion") {
        return Err(io::Error::other("Unsupported preference"));
    }
    let path = user_path().ok_or_else(|| io::Error::other("Home directory unavailable"))?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    let file = gio::File::for_path(&path);
    let setting = format!("{key}={}\n", u8::from(enabled));
    if !path.try_exists()? {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        return std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?
            .write_all(setting.as_bytes());
    }
    if !path.symlink_metadata()?.is_file() {
        return Err(io::Error::other("Expected a regular settings file"));
    }
    let (bytes, etag) = file
        .load_contents(gio::Cancellable::NONE)
        .map_err(io::Error::other)?;
    let etag = etag.ok_or_else(|| io::Error::other("Cannot verify settings version"))?;
    let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
    let mut next = String::new();
    for line in text.lines() {
        if !line.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            next.push_str(line);
            next.push('\n');
        }
    }
    next.push_str(&setting);
    file.replace_contents(
        next.as_bytes(),
        Some(&etag),
        false,
        gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
        gio::Cancellable::NONE,
    )
    .map_err(io::Error::other)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn user_overrides_and_css_input() {
        let mut p = Preferences::default();
        p.merge("dark=1\naccent=#Ffab12");
        p.merge("dark = 0\n reduced_motion = true\naccent=#AAAAAA;}");
        assert!(!p.dark && p.reduced);
        assert_eq!(p.accent.as_deref(), Some("#Ffab12"));
    }

    #[test]
    fn parse_hex_rgb_handles_valid_and_invalid_values() {
        let (r, g, b, a) = parse_hex_rgb("#0066DB").unwrap();
        assert_eq!(r, 0.0);
        assert!((g - 102.0 / 255.0).abs() < 1e-6);
        assert!((b - 219.0 / 255.0).abs() < 1e-6);
        assert_eq!(a, 1.0);
        assert!(parse_hex_rgb("0066DB").is_none());
        assert!(parse_hex_rgb("#GGGGGG").is_none());
        assert!(parse_hex_rgb("#123").is_none());
    }

    #[test]
    fn subscribers_receive_notifications_and_unsubscribe() {
        let seen = Rc::new(Cell::new(false));
        let seen_cb = seen.clone();
        let id = subscribe(move |p| seen_cb.set(p.dark));
        notify_changed(&Preferences {
            dark: true,
            reduced: true,
            accent: Some("#112233".into()),
        });
        assert!(seen.get());
        assert!(is_dark());
        assert!(reduced_motion());
        assert_eq!(accent_hex(), "#112233");

        unsubscribe(id);
        notify_changed(&Preferences {
            dark: false,
            reduced: false,
            accent: None,
        });
        assert!(seen.get());
        assert!(!is_dark());
    }
}
