//! Typed, per-user changes for the shared theme file.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Preference {
    Dark(bool),
    ReducedMotion(bool),
    Accent([u8; 3]),
}

pub(super) fn user_path() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(env!("kUserSettingsRel")))
}

fn read(path: &Path) -> io::Result<Option<String>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => fs::read_to_string(path).map(Some),
        Ok(_) => Err(io::Error::other("Expected a regular settings file")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl Preference {
    pub fn save(self) -> io::Result<()> {
        let path = user_path().ok_or_else(|| io::Error::other("Home directory unavailable"))?;
        self.write_to(&path)
    }

    fn write_to(self, path: &Path) -> io::Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let (key, value) = match self {
            Self::Dark(on) => ("dark", u8::from(on).to_string()),
            Self::ReducedMotion(on) => ("reduced_motion", u8::from(on).to_string()),
            Self::Accent([r, g, b]) => ("accent", format!("#{r:02X}{g:02X}{b:02X}")),
        };
        let dir = path
            .parent()
            .ok_or_else(|| io::Error::other("Invalid preference path"))?;
        fs::create_dir_all(dir)?;
        // A directory lock survives atomic replacement of the settings inode.
        let directory = File::open(dir)?;
        directory.try_lock().map_err(io::Error::from)?;
        let before = read(path)?;
        let mut next = String::new();
        // The installed theme manager treats a manual scheme choice as an
        // override of the daily schedule. Keep the start and end times.
        let manual = matches!(self, Self::Dark(_));
        for line in before.as_deref().unwrap_or_default().split_inclusive('\n') {
            if !line
                .split_once('=')
                .is_some_and(|(k, _)| k.trim() == key || (manual && k.trim() == "dark_schedule"))
            {
                next.push_str(line);
            }
        }
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(&format!("{key}={value}\n"));
        if manual {
            next.push_str("dark_schedule=0\n");
        }
        let tmp = dir.join(format!(
            ".theme.{}.{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        let result = (|| {
            file.write_all(next.as_bytes())?;
            file.sync_all()?;
            if read(path)? != before {
                return Err(io::Error::other("Settings changed during save"));
            }
            fs::rename(&tmp, path)?;
            directory.sync_all()
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn updates_preserve_unrelated_values_and_reject_links_or_corruption() {
        let dir = std::env::temp_dir().join(format!(
            "finn-theme-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("prefs");
        Preference::Dark(false).write_to(&path).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::write(&path, " dark = 0\n# comment\r\ndark=0\n dark_schedule = 1\ndark_start=1200\ndark_end=420\neye_schedule=1\ndark_schedule=true\nother=keep").unwrap();
        Preference::ReducedMotion(true).write_to(&path).unwrap();
        Preference::Accent([1, 202, 255]).write_to(&path).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("dark_schedule=true\n"));
        Preference::Dark(true).write_to(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert_eq!(
            saved,
            "# comment\r\ndark_start=1200\ndark_end=420\neye_schedule=1\nother=keep\nreduced_motion=1\naccent=#01CAFF\ndark=1\ndark_schedule=0\n"
        );
        let mut theme = crate::Theme::default();
        theme.merge(&saved);
        assert!(theme.dark && theme.reduced);
        assert_eq!(theme.accent, Some(0xff01caff));
        let link = dir.join("link");
        symlink(&path, &link).unwrap();
        assert!(Preference::Dark(false).write_to(&link).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), saved);
        fs::write(&path, [0xff]).unwrap();
        assert!(Preference::Dark(true).write_to(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), [0xff]);
        fs::remove_dir_all(dir).unwrap();
    }
}
