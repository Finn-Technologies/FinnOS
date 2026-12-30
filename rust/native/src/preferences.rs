//! Typed changes for the user's settings and locale files.
pub mod display;
pub mod language;
pub mod pointer;
pub mod security;
pub mod sounds;
pub mod wallpaper;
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
    HighContrast(bool),
    Accent([u8; 3]),
}

pub(super) fn user_path() -> Option<PathBuf> {
    home_file(env!("kUserSettingsRel"))
}

fn home_file(name: &str) -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join(name))
}

fn read(path: &Path) -> io::Result<Option<String>> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => fs::read_to_string(path).map(Some),
        Ok(_) => Err(io::Error::other("Expected a regular settings file")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn location() -> io::Result<PathBuf> {
    user_path().ok_or_else(|| io::Error::other("Home directory unavailable"))
}

fn system() -> &'static Path {
    Path::new(env!("kSettingsPath"))
}

// The installed compositor reads the whole user file if present. On the
// first save, retain the system values it would otherwise stop reading.
fn effective(user: Option<String>, fallback: Option<&Path>) -> io::Result<String> {
    match (user, fallback) {
        (Some(text), _) => Ok(text),
        (None, Some(path)) => Ok(read(path)?.unwrap_or_default()),
        (None, None) => Ok(String::new()),
    }
}

fn settings() -> io::Result<String> {
    effective(read(&location()?)?, Some(system()))
}

pub(super) fn save_avatar(id: &'static str) -> io::Result<()> {
    update(&location()?, Some(system()), |_| {
        Ok(vec![("avatar_color", id.to_owned())])
    })
}

impl Preference {
    pub fn save(self) -> io::Result<()> {
        self.write_to(&location()?)
    }

    fn write_to(self, path: &Path) -> io::Result<()> {
        update(path, Some(system()), |_| {
            Ok(match self {
                // Keep the start and end times for the next scheduled switch.
                Self::Dark(on) => vec![
                    ("dark", u8::from(on).to_string()),
                    ("dark_schedule", "0".into()),
                ],
                Self::ReducedMotion(on) => vec![("reduced_motion", u8::from(on).to_string())],
                Self::HighContrast(on) => vec![("high_contrast", u8::from(on).to_string())],
                Self::Accent([r, g, b]) => vec![("accent", format!("#{r:02X}{g:02X}{b:02X}"))],
            })
        })
    }
}

// sys_files.cpp trims a fixed set of separators. A non-breaking space
// in a key is part of its name and must survive a save to a different key.
fn setting_part(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\r', '\n'])
}

// SettingsData separates a key and its value at the first '='. Do not
// trim Unicode spaces from identifiers, paths, or preference values.
pub(super) fn assignments(text: &str) -> impl DoubleEndedIterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| {
        let (key, value) = line.split_once('=')?;
        Some((setting_part(key), setting_part(value)))
    })
}

fn update(
    path: &Path,
    fallback: Option<&Path>,
    edit: impl FnOnce(&str) -> io::Result<Vec<(&'static str, String)>>,
) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("Invalid preference path"))?;
    fs::create_dir_all(dir)?;
    // A directory lock survives atomic replacement of the settings inode.
    let directory = File::open(dir)?;
    directory.try_lock().map_err(io::Error::from)?;
    let before = read(path)?;
    let first = before.is_none();
    let source = effective(before, fallback)?;
    let changes = edit(&source)?;
    let mut next = String::new();
    for line in source.split_inclusive('\n') {
        let replaced = line.split_once('=').is_some_and(|(k, _)| {
            let name = setting_part(k);
            changes.iter().any(|(key, _)| name == *key)
        });
        if !replaced {
            next.push_str(line);
        }
    }
    if !next.is_empty() && !next.ends_with('\n') {
        next.push('\n');
    }
    for (key, value) in changes {
        if value.contains(['\n', '\r', '\0']) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "Invalid preference",
            ));
        }
        next.push_str(&format!("{key}={value}\n"));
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
        let current = read(path)?;
        if current.is_none() != first || effective(current, fallback)? != source {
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
        for on in [true, false] {
            Preference::HighContrast(on).write_to(&path).unwrap();
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                format!("{saved}high_contrast={}\n", u8::from(on))
            );
        }
        let saved = fs::read_to_string(&path).unwrap();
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
