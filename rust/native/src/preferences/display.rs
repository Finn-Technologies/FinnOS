//! Per-user schedules consumed by the desktop theme manager.
use super::{effective, location, read, system, update};
pub use crate::schedule::Daily;
use crate::schedule::{local_minute, DARK, EYE};
use std::{io, path::Path};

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
        Ok(Self::parse(&effective(read(&location()?)?, system())?))
    }

    pub fn save(self, next: Self) -> io::Result<Self> {
        self.write_to(&location()?, system(), next)
    }

    fn write_to(self, path: &Path, fallback: &Path, next: Self) -> io::Result<Self> {
        if self == next {
            return Ok(self);
        }
        update(path, fallback, |source| {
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
