//! Per-user mouse and touchpad preferences. A saved setting does not
//! imply a device is attached or that the current seat can apply it.
use super::{io, location, read, setting_part, settings, system, update, Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Speed {
    Mouse,
    Trackpad,
    Wheel,
    Fingers,
}

impl Speed {
    pub const ALL: [Self; 4] = [Self::Mouse, Self::Trackpad, Self::Wheel, Self::Fingers];
    pub const MIN: u16 = 25;
    pub const MAX: u16 = 300;

    fn key(self) -> &'static str {
        match self {
            Self::Mouse => "pointer_speed",
            Self::Trackpad => "trackpad_speed",
            Self::Wheel => "scroll_speed",
            Self::Fingers => "finger_speed",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Change {
    Speed(Speed, u16),
    Tap(bool),
    Natural(bool),
}

impl Change {
    fn pair(self) -> io::Result<(&'static str, String)> {
        Ok(match self {
            Self::Speed(speed, percent @ Speed::MIN..=Speed::MAX) => (
                speed.key(),
                format!("{}.{:02}", percent / 100, percent % 100),
            ),
            Self::Speed(..) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Speed out of range",
                ))
            }
            Self::Tap(on) => ("tap_to_click", u8::from(on).to_string()),
            Self::Natural(on) => ("natural_scroll", u8::from(on).to_string()),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    speeds: [f64; 4],
    cursor_size: u16,
    pub tap: bool,
    pub natural: bool,
}

impl Pointer {
    pub fn load() -> io::Result<Self> {
        Ok(Self::parse(&settings()?))
    }

    fn parse(text: &str) -> Self {
        // SettingsData defaults from src/system/sys_files.hpp.
        let mut settings = Self {
            speeds: [1., 0.85, 1., 1.],
            cursor_size: Self::DEFAULT_CURSOR,
            tap: true,
            natural: true,
        };
        for (key, value) in text.lines().filter_map(|s| s.split_once('=')) {
            let value = setting_part(value);
            let enabled = matches!(value, "true" | "TRUE" | "1" | "yes");
            match setting_part(key) {
                "cursor_size" => {
                    // strtol also skips leading vertical tabs and form
                    // feeds. The desktop rejects trailing characters.
                    let value =
                        value.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '\x0b');
                    if let Ok(n @ Self::MIN_CURSOR..=Self::MAX_CURSOR) = value.parse::<u16>() {
                        settings.cursor_size = n;
                    }
                }
                "tap_to_click" => settings.tap = enabled,
                "natural_scroll" => settings.natural = enabled,
                key => {
                    if let Some(speed) = Speed::ALL.into_iter().find(|s| s.key() == key) {
                        if let Ok(v) = value.parse::<f64>() {
                            if (0.25..=3.).contains(&v) {
                                settings.speeds[speed as usize] = v;
                            }
                        }
                    }
                }
            }
        }
        settings
    }

    pub fn percent(self, speed: Speed) -> u16 {
        (self.speeds[speed as usize] * 100.).round() as u16
    }

    pub fn save(self, change: Change) -> io::Result<Self> {
        self.write_to(&location()?, system(), change)
    }

    /// Logical pixels, before the compositor applies the desktop scale.
    pub const MIN_CURSOR: u16 = 16;
    pub const DEFAULT_CURSOR: u16 = 28;
    pub const MAX_CURSOR: u16 = 96;

    pub fn cursor_size(self) -> u16 {
        self.cursor_size
    }

    /// Update only cursor_size. Existing Change variants describe speeds
    /// and switches and remain exhaustive for SDK consumers.
    pub fn save_cursor_size(self, size: u16) -> io::Result<Self> {
        self.write_cursor(&location()?, system(), size)
    }

    fn write_cursor(self, path: &Path, fallback: &Path, size: u16) -> io::Result<Self> {
        if !(Self::MIN_CURSOR..=Self::MAX_CURSOR).contains(&size) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Pointer size out of range",
            ));
        }
        Self::write_checked(
            path,
            fallback,
            ("cursor_size", size.to_string()),
            |now| now.cursor_size == self.cursor_size,
            |saved| saved.cursor_size == size,
        )
    }

    fn write_to(self, path: &Path, fallback: &Path, change: Change) -> io::Result<Self> {
        Self::write_checked(
            path,
            fallback,
            change.pair()?,
            |now| match change {
                Change::Speed(s, _) => self.speeds[s as usize] == now.speeds[s as usize],
                Change::Tap(_) => self.tap == now.tap,
                Change::Natural(_) => self.natural == now.natural,
            },
            |saved| match change {
                Change::Speed(s, value) => saved.percent(s) == value,
                Change::Tap(value) => saved.tap == value,
                Change::Natural(value) => saved.natural == value,
            },
        )
    }

    fn write_checked(
        path: &Path,
        fallback: &Path,
        pair: (&'static str, String),
        unchanged: impl FnOnce(Self) -> bool,
        confirmed: impl FnOnce(Self) -> bool,
    ) -> io::Result<Self> {
        update(path, Some(fallback), |source| {
            // Compare only the edited field under the directory lock.
            if !unchanged(Self::parse(source)) {
                return Err(io::Error::other(
                    "Pointer setting changed. Refresh and try again.",
                ));
            }
            Ok(vec![pair])
        })?;
        let after = read(path)?.ok_or_else(|| io::Error::other("Missing pointer settings"))?;
        let current = Self::parse(&after);
        if !confirmed(current) {
            return Err(io::Error::other("Pointer setting changed during save"));
        }
        Ok(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn cursor_size_uses_the_last_valid_integer_in_logical_pixels() {
        for (text, expected) in [
            ("", 28),
            ("cursor_size=16", 16),
            ("cursor_size=96", 96),
            ("cursor_size=15", 28),
            ("cursor_size=96\n cursor_size = 48 \r\ncursor_size=97", 48),
            ("cursor_size=32px", 28),
            ("cursor_size=+36", 36),
            ("cursor_size=024", 24),
            ("cursor_size=32.0", 28),
            (
                "cursor_size=34\ncursor_size=35\u{a0}\ncursor_size\u{a0}=46",
                34,
            ),
            ("\u{a0}cursor_size=35", 28),
            ("cursor_size=\u{a0}35", 28),
            ("cursor_size=\x0b 38", 38),
            ("cursor_size=\x0c+38", 38),
            ("cursor_size=38\x0b", 28),
            ("cursor_size=38\0px", 28),
            ("scale=1.25\ncursor_size=34", 34),
            ("scale=0.75\ncursor_size=16", 16),
            ("cursor_size=96\ncursor_size=-16\ncursor_size=65585", 96),
            ("scale=2.5", 28),
            (
                "# cursor_size=100\ncursor_size=29\n \t cursor_size= 32x",
                29,
            ),
        ] {
            assert_eq!(Pointer::parse(text).cursor_size(), expected, "{text:?}");
        }
    }

    #[test]
    fn cursor_edit_preserves_speeds_and_rejects_an_outdated_size() {
        let dir = std::env::temp_dir().join(format!("pointer-size-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("user");
        let fallback = dir.join("defaults");
        let raw =
            "cursor_size=35\n# keep\nscale=1.5\ncursor_size=48\ncursor_size\u{a0}=46\nwheel=other";
        fs::write(&fallback, raw).unwrap();
        let old = Pointer::parse(raw);
        for invalid in [0, 15, 97, u16::MAX] {
            assert_eq!(
                old.write_cursor(&path, &fallback, invalid)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput
            );
        }
        assert!(!path.exists());
        let sized = old.write_cursor(&path, &fallback, 36).unwrap();
        assert_eq!(sized.cursor_size(), 36);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# keep\nscale=1.5\n"));
        assert!(text.contains("wheel=other"));
        assert!(text.contains("cursor_size\u{a0}=46\n"));
        assert_eq!(text.matches("cursor_size=").count(), 1);
        assert!(old.write_cursor(&path, &fallback, 20).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        let faster = old
            .write_to(&path, &fallback, Change::Speed(Speed::Mouse, 155))
            .unwrap();
        assert_eq!(faster.cursor_size(), 36);
        let smaller = sized.write_cursor(&path, &fallback, 16).unwrap();
        assert_eq!(smaller.percent(Speed::Mouse), 155);
        assert_eq!(smaller.cursor_size(), 16);
        assert_eq!(fs::read_to_string(fallback).unwrap(), raw);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_device_specific_values_and_rejects_out_of_range_adjustments() {
        let defaults = Pointer::parse("");
        assert_eq!(Speed::ALL.map(|s| defaults.percent(s)), [100, 85, 100, 100]);
        assert!(defaults.tap && defaults.natural);
        let prefs = Pointer::parse("pointer_speed=0.25\npointer_speed=NaN\ntrackpad_speed=0.853\nscroll_speed=3\nfinger_speed=1.25\nfinger_speed=3.1\ntap_to_click=0\n natural_scroll = TRUE\n");
        assert_eq!(Speed::ALL.map(|s| prefs.percent(s)), [25, 85, 300, 125]);
        assert!(!prefs.tap && prefs.natural);
        assert!(Change::Speed(Speed::Wheel, 301).pair().is_err());
        assert!(Change::Speed(Speed::Mouse, 24).pair().is_err());
    }

    #[test]
    fn first_edit_preserves_defaults_and_conflicts_never_overwrite_the_same_field() {
        let dir = std::env::temp_dir().join(format!("pointer-prefs-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("user");
        let fallback = dir.join("system");
        let raw = "accent=#778899\n# note\npointer_speed=0.3\npointer_speed=0.5\nother=keep";
        fs::write(&fallback, raw).unwrap();
        let initial = Pointer::parse(raw);
        let save = |p: Pointer, c| p.write_to(&path, &fallback, c);
        let changed = save(initial, Change::Speed(Speed::Mouse, 105)).unwrap();
        assert_eq!(changed.percent(Speed::Mouse), 105);
        assert_eq!(fs::read_to_string(&fallback).unwrap(), raw);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "accent=#778899\n# note\nother=keep\npointer_speed=1.05\n"
        );
        assert!(save(initial, Change::Speed(Speed::Mouse, 95)).is_err());
        let other = save(initial, Change::Tap(false)).unwrap();
        assert!(!other.tap);
        assert_eq!(other.percent(Speed::Mouse), 105);
        assert!(!save(other, Change::Natural(false)).unwrap().natural);
        fs::remove_dir_all(dir).unwrap();
    }
}
