//! User choices read by the desktop's idle timer. This editor never
//! requests a session lock or changes the separate lock-on-sleep policy.
use super::{
    location, read, settings, system, update,
    wallpaper::{Target, Wallpaper},
};
use std::{io, path::Path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Security {
    minutes: u8,
    wallpaper: Wallpaper,
}

impl Security {
    pub const CHANGED: &'static str = "Auto-lock changed. Refresh and try again.";
    /// Matches the General page's inactivity picker. Keep other saved
    /// intervals readable without rounding them to one of the buttons.
    pub const PRESETS: [u8; 4] = [0, 2, 5, 15];

    fn parse(source: &str) -> Self {
        // SettingsData starts at five minutes and accepts the last
        // well-formed integer between 0 and 120. Zero means never.
        let minutes = source
            .lines()
            .rev()
            .find_map(|line| {
                let (key, value) = line.split_once('=')?;
                if key.trim_matches([' ', '\t', '\r']) != "auto_lock_minutes" {
                    return None;
                }
                let n = value.trim_matches([' ', '\t', '\r']).parse::<i32>().ok()?;
                (0..=120).contains(&n).then_some(n as u8)
            })
            .unwrap_or(5);
        Self {
            minutes,
            wallpaper: Wallpaper::parse(source),
        }
    }

    pub fn load() -> io::Result<Self> {
        Ok(Self::parse(&settings()?))
    }

    pub fn minutes(&self) -> u8 {
        self.minutes
    }

    /// No override means the lock screen follows the desktop.
    pub fn lock_wallpaper(&self) -> Option<&Path> {
        (!self.wallpaper.follows_desktop()).then(|| self.wallpaper.path(Target::Lock))
    }

    pub fn save(&self, minutes: u8) -> io::Result<Self> {
        self.write_to(&location()?, system(), minutes)
    }

    fn write_to(&self, path: &Path, fallback: &Path, minutes: u8) -> io::Result<Self> {
        if !Self::PRESETS.contains(&minutes) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Unsupported lock interval",
            ));
        }
        update(path, Some(fallback), |source| {
            if Self::parse(source).minutes != self.minutes {
                return Err(io::Error::other(Self::CHANGED));
            }
            Ok(vec![("auto_lock_minutes", minutes.to_string())])
        })?;
        let text = read(path)?.ok_or_else(|| io::Error::other("Missing settings"))?;
        let saved = Self::parse(&text);
        if saved.minutes != minutes {
            return Err(io::Error::other("Auto-lock changed during save."));
        }
        Ok(saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn reads_custom_intervals_and_skips_invalid_assignments_like_the_desktop() {
        for (line, expected) in [
            ("", 5),
            ("garbage", 5),
            ("-1", 5),
            ("121", 5),
            ("12.5", 5),
            ("+7", 7),
            ("-0", 0),
            ("120", 120),
        ] {
            let prefs = Security::parse(&format!(" auto_lock_minutes = {line}\r\n"));
            assert_eq!(prefs.minutes(), expected, "{line}");
            assert!(prefs.lock_wallpaper().is_none());
        }
        let p = Security::parse("auto_lock_minutes=2\nauto_lock_minutes=15\nauto_lock_minutes=bad\nauto_lock_minutes=121\nlock_wallpaper=/pics/夜.png\n");
        assert_eq!(p.minutes(), 15);
        assert_eq!(p.lock_wallpaper(), Some(Path::new("/pics/夜.png")));
    }

    #[test]
    fn writes_only_the_explicit_preset_and_checks_the_viewed_interval() {
        let root = std::env::temp_dir().join(format!("finn-lock-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("user");
        let system = root.join("system");
        let base = "# keep\r\nlock_on_sleep=1\nother=kept\n";
        let seed = format!("auto_lock_minutes=0\n{base} auto_lock_minutes = 7");
        fs::write(&system, &seed).unwrap();
        let p = Security::parse(&seed);
        assert!(p.write_to(&path, &system, 7).is_err());
        assert!(!path.exists());
        let mut next = p.write_to(&path, &system, 2).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{base}auto_lock_minutes=2\n")
        );
        assert!(p.write_to(&path, &system, 0).is_err());
        let edited = format!("{base}lock_wallpaper=/new.png\n");
        fs::write(&path, format!("{edited}auto_lock_minutes=2")).unwrap();
        for value in [15, 5, 0, 2] {
            next = next.write_to(&path, &system, value).unwrap();
            assert_eq!(next.minutes(), value);
            assert_eq!(next.lock_wallpaper(), Some(Path::new("/new.png")));
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("{edited}auto_lock_minutes={value}\n")
            );
        }
        assert_eq!(fs::read_to_string(&system).unwrap(), seed);
        fs::remove_dir_all(root).unwrap();
    }
}
