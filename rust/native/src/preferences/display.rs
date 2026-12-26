//! Per-user display preferences consumed by the desktop theme manager.
use super::{location, read, settings, system, update};
pub use crate::schedule::Daily;
use crate::schedule::{local_minute, DARK, EYE};
use std::{io, path::Path};

/// The signed-in display helper uses XDG_CONFIG_HOME. Refuse a split
/// configuration where the helper and the desktop see different files.
pub fn mode_preferences_path() -> io::Result<std::path::PathBuf> {
    let path = location()?;
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
        if path.parent().and_then(Path::parent) != Some(Path::new(&config)) {
            return Err(io::Error::other("Display settings location differs"));
        }
    }
    // The helper updates an existing user file but does not copy system
    // defaults on first save. Avoid shadowing those with a mode-only file.
    if !path.try_exists()? && system().try_exists()? {
        return Err(io::Error::other(
            "Display settings still use system defaults",
        ));
    }
    Ok(path)
}

/// Stored desktop scale. Physical output modes and buffer density are
/// independent of this preference and are controlled by the compositor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale(f64);

impl Default for Scale {
    fn default() -> Self {
        // SettingsData::scale in src/system/sys_files.hpp.
        Self(1.)
    }
}

impl Scale {
    pub const PRESETS: [u16; 10] = [75, 100, 125, 150, 175, 200, 225, 250, 275, 300];

    pub fn load() -> io::Result<Self> {
        Self::parse(&settings()?)
    }

    fn parse(source: &str) -> io::Result<Self> {
        // Read the older SettingsData range as well. Offer only the ten
        // choices accepted by the current Settings UI.
        let Some((_, value)) = source
            .lines()
            .rev()
            .filter_map(|line| line.split_once('='))
            .find(|(key, _)| key.trim() == "scale")
        else {
            return Ok(Self::default());
        };
        value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| (0.5..=4.).contains(v))
            .map(Self)
            .ok_or_else(|| io::Error::other("Invalid display scale"))
    }

    pub fn percent(self) -> f64 {
        self.0 * 100.
    }

    pub fn selected(self, percent: u16) -> bool {
        (self.0 - f64::from(percent) / 100.).abs() < 0.001
    }

    pub fn save(self, percent: u16) -> io::Result<Self> {
        self.write_to(&location()?, system(), percent)
    }

    fn write_to(self, path: &Path, fallback: &Path, percent: u16) -> io::Result<Self> {
        if !Self::PRESETS.contains(&percent) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Unsupported scale",
            ));
        }
        update(path, Some(fallback), |source| {
            if Self::parse(source)? != self {
                return Err(io::Error::other("Scale changed. Refresh and try again."));
            }
            Ok(vec![(
                "scale",
                format!("{}.{:02}", percent / 100, percent % 100),
            )])
        })?;
        let saved =
            Self::parse(&read(path)?.ok_or_else(|| io::Error::other("Missing display settings"))?)?;
        if !saved.selected(percent) {
            return Err(io::Error::other("Scale changed during save."));
        }
        Ok(saved)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedules {
    pub eye: Daily,
    pub dark: Daily,
}

impl Schedules {
    fn parse(source: &str) -> Self {
        Self {
            eye: Daily::parse(source, EYE),
            dark: Daily::parse(source, DARK),
        }
    }

    pub fn load() -> io::Result<Self> {
        if local_minute().is_none() {
            return Err(io::Error::other("Local time is unavailable"));
        }
        Ok(Self::parse(&settings()?))
    }

    pub fn save(self, next: Self) -> io::Result<Self> {
        self.write_to(&location()?, system(), next)
    }

    fn write_to(self, path: &Path, fallback: &Path, next: Self) -> io::Result<Self> {
        if self == next {
            return Ok(self);
        }
        update(path, Some(fallback), |source| {
            let latest = Self::parse(source);
            let mut values = Vec::new();
            for (old, new, now, keys) in [
                (self.eye, next.eye, latest.eye, EYE),
                (self.dark, next.dark, latest.dark, DARK),
            ] {
                if old == new {
                    continue;
                }
                // A schedule and its manual fallback form one choice. Do
                // not apply a partial edit to a different interval.
                if !new.valid() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "Enter two different times in 24-hour format.",
                    ));
                }
                if old != now {
                    return Err(io::Error::other("Schedule changed. Refresh and try again."));
                }
                values.extend([
                    (keys[0], u8::from(new.manual).to_string()),
                    (keys[1], u8::from(new.enabled).to_string()),
                    (keys[2], new.start.to_string()),
                    (keys[3], new.end.to_string()),
                ]);
            }
            Ok(values)
        })?;
        let saved = Self::parse(&read(path)?.ok_or_else(|| io::Error::other("Missing schedules"))?);
        if (next.eye != self.eye && next.eye != saved.eye)
            || (next.dark != self.dark && next.dark != saved.dark)
        {
            return Err(io::Error::other("Schedule changed during save."));
        }
        Ok(saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn scale_keeps_custom_values_distinct_from_presets_and_text_size() {
        assert!(Scale::parse("text_scale=1.5").unwrap().selected(100));
        let custom = Scale::parse("scale=2\n scale = 1.17\n").unwrap();
        assert!((custom.percent() - 117.).abs() < 0.001);
        assert!(!Scale::PRESETS.iter().any(|&p| custom.selected(p)));
        assert!(Scale::parse("scale=1.2501").unwrap().selected(125));
        for value in ["NaN", "", "inf", "-1", "0.25", "4.5", "100%", "1.5x"] {
            assert!(Scale::parse(&format!("scale={value}")).is_err());
        }
    }

    #[test]
    fn all_presets_roundtrip_without_overwriting_a_newer_preference() {
        let dir = std::env::temp_dir().join(format!("display-scale-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("user");
        let system = dir.join("system");
        let original = "# keep\ntext_scale=1.35\nresolution=1280x720\nscale=1\nscale=1.5\n";
        fs::write(&system, original).unwrap();
        let mut current = Scale::parse(original).unwrap();
        for p in Scale::PRESETS {
            current = current.write_to(&path, &system, p).unwrap();
            assert!(current.selected(p));
            let file = fs::read_to_string(&path).unwrap();
            assert!(file.starts_with("# keep\ntext_scale=1.35\nresolution=1280x720\n"));
            assert_eq!(file.lines().filter(|l| l.starts_with("scale=")).count(), 1);
        }
        assert_eq!(fs::read_to_string(&system).unwrap(), original);
        let newer = "scale=1.8\ncustom=x\n";
        fs::write(&path, newer).unwrap();
        assert!(current.write_to(&path, &system, 100).is_err());
        for p in [0, 80, 301, u16::MAX] {
            assert!(Scale::parse(newer)
                .unwrap()
                .write_to(&path, &system, p)
                .is_err());
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), newer);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_or_stale_intervals_do_not_partially_write_another_schedule() {
        let dir = std::env::temp_dir().join(format!("display-schedule-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("user");
        let system = dir.join("system");
        let text =
            "eye_care=1\neye_start=1380\ndark=1\ndark_schedule=1\ndark_end=400\n# keep\nextra=y\n";
        fs::write(&system, text).unwrap();
        let original = Schedules::parse(text);
        let save = |next| original.write_to(&path, &system, next);
        let mut next = original;
        assert!(next.eye.manual && !next.eye.enabled && next.dark.enabled);
        assert_eq!((next.eye.start, next.dark.end), (1380, 400));
        next.eye.enabled = true;
        next.dark.end = next.dark.start;
        assert!(save(next).is_err());
        next.dark.end = 1440;
        assert!(save(next).is_err());
        assert!(!path.exists());
        next.dark.end = 0;
        assert_eq!(save(next).unwrap(), next);
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("# keep\nextra=y\n"));
        next.eye.start = 360;
        assert!(save(next).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), saved);
        assert_eq!(fs::read_to_string(&system).unwrap(), text);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saving_just_eye_care_preserves_a_concurrent_dark_mode_change() {
        let dir = std::env::temp_dir().join(format!("eye-only-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("user");
        let initial = Schedules::parse("");
        let mut edit = initial;
        edit.eye.manual = true;
        fs::write(&path, "dark_start=1300\ndark_schedule=1\n").unwrap();
        let saved = initial.write_to(&path, &path, edit).unwrap();
        assert!(saved.eye.manual && saved.dark.enabled);
        assert_eq!(saved.dark.start, 1300);
        fs::remove_dir_all(dir).unwrap();
    }
}
