//! Per-user mouse and touchpad preferences. A saved setting does not
//! imply a device is attached or that the current seat can apply it.
use super::{effective, io, location, read, system, update, Path};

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
    pub tap: bool,
    pub natural: bool,
}

impl Pointer {
    pub fn load() -> io::Result<Self> {
        Ok(Self::parse(&effective(read(&location()?)?, system())?))
    }

    fn parse(text: &str) -> Self {
        // SettingsData defaults from src/system/sys_files.hpp.
        let mut settings = Self {
            speeds: [1., 0.85, 1., 1.],
            tap: true,
            natural: true,
        };
        for (key, value) in text.lines().filter_map(|s| s.split_once('=')) {
            let value = value.trim();
            let enabled = matches!(value, "true" | "TRUE" | "1" | "yes");
            match key.trim() {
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

    fn write_to(self, path: &Path, fallback: &Path, change: Change) -> io::Result<Self> {
        let pair = change.pair()?;
        update(path, fallback, |source| {
            let latest = Self::parse(source);
            // Leave unrelated edits intact. A concurrent change to this
            // control needs a refresh before a relative adjustment.
            let stale = match change {
                Change::Speed(s, _) => self.speeds[s as usize] != latest.speeds[s as usize],
                Change::Tap(_) => self.tap != latest.tap,
                Change::Natural(_) => self.natural != latest.natural,
            };
            if stale {
                return Err(io::Error::other(
                    "Pointer setting changed. Refresh and try again.",
                ));
            }
            Ok(vec![pair])
        })?;
        let after = read(path)?.ok_or_else(|| io::Error::other("Missing pointer settings"))?;
        let current = Self::parse(&after);
        let confirmed = match change {
            Change::Speed(s, value) => current.percent(s) == value,
            Change::Tap(value) => current.tap == value,
            Change::Natural(value) => current.natural == value,
        };
        if !confirmed {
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
