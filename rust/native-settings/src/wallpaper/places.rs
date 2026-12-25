//! Resolve the selected XDG place without executing user-dirs.dirs.
use super::{io, open, File, Mode, OFlags, Picture};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Pictures,
    Downloads,
    Desktop,
}

pub(super) const PLACES: [Place; 3] = [Place::Pictures, Place::Downloads, Place::Desktop];

fn unavailable() -> io::Error {
    io::Error::other("Cannot read photo folder.")
}

fn read_dirs(path: &Path) -> io::Result<String> {
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let file = match open(path, flags, Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(rustix::io::Errno::NOENT) => return Ok(String::new()),
        Err(_) => return Err(unavailable()),
    };
    if !file.metadata()?.is_file() {
        return Err(unavailable());
    }
    let mut data = String::new();
    file.take(65537).read_to_string(&mut data)?;
    if data.len() > 65536 {
        return Err(unavailable());
    }
    Ok(data)
}

impl Place {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Pictures => "Pictures",
            Self::Downloads => "Downloads",
            Self::Desktop => "Desktop",
        }
    }

    fn path(self, home: &Path, config: &str) -> io::Result<PathBuf> {
        let key = match self {
            Self::Pictures => "XDG_PICTURES_DIR",
            Self::Downloads => "XDG_DOWNLOAD_DIR",
            Self::Desktop => "XDG_DESKTOP_DIR",
        };
        let value = config
            .lines()
            .rev()
            .filter_map(|line| line.split_once('='))
            .find(|(k, _)| k.trim() == key);
        let mut path = home.to_owned();
        let relative = match value {
            None => Path::new(self.label()),
            Some((_, v)) => {
                let raw = v
                    .trim()
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .ok_or_else(unavailable)?;
                if raw.chars().any(char::is_control) || raw.contains(['\\', '"', '\x60']) {
                    return Err(unavailable());
                }
                let suffix = raw
                    .strip_prefix("$HOME/")
                    .map(Path::new)
                    .or_else(|| Path::new(raw).strip_prefix(home).ok())
                    .ok_or_else(unavailable)?;
                if suffix.to_string_lossy().contains('$') {
                    return Err(unavailable());
                }
                suffix
            }
        };
        // An XDG directory set to HOME itself is disabled. Don't silently
        // substitute the home directory, a parent or a symlink target.
        if relative.as_os_str().is_empty() {
            return Err(unavailable());
        }
        for part in relative.components() {
            let Component::Normal(name) = part else {
                return Err(unavailable());
            };
            if name.as_encoded_bytes().starts_with(b".") {
                return Err(unavailable());
            }
            path.push(name);
            match path.symlink_metadata() {
                Ok(info) if info.is_dir() => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                _ => return Err(unavailable()),
            }
        }
        Ok(path)
    }

    pub(super) fn photos(self) -> io::Result<Vec<Picture>> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(unavailable)?;
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"));
        let data = read_dirs(&config.join("user-dirs.dirs"))?;
        Picture::in_folder(&self.path(&home, &data)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn places_honor_localized_names_and_reject_disabled_or_redirected_locations() {
        let home = std::env::temp_dir().join(format!("native-places-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        let config = format!(
            r#"
            XDG_PICTURES_DIR="$HOME/Bilder"
            XDG_DOWNLOAD_DIR="{}/İndirilenler"
            XDG_PICTURES_DIR="$HOME/Meine Bilder/Urlaub"
        "#,
            home.display()
        );
        assert_eq!(
            Place::Desktop.path(&home, &config).unwrap(),
            home.join("Desktop")
        );
        assert_eq!(
            Place::Downloads.path(&home, &config).unwrap(),
            home.join("İndirilenler")
        );
        assert_eq!(
            Place::Pictures.path(&home, &config).unwrap(),
            home.join("Meine Bilder/Urlaub")
        );
        symlink(&home, home.join("alias")).unwrap();
        for bad in [
            "$HOME",
            "$HOME/",
            "$HOME/../photos",
            "$HOME/alias/more",
            "/",
            "$HOME/.hidden",
            "$HOME/$(echo bad)",
            "$HOME//etc",
            "$HOME/\u{7}",
        ] {
            let line = format!("XDG_PICTURES_DIR=\"{bad}\"");
            assert!(Place::Pictures.path(&home, &line).is_err(), "{bad}");
        }
        let file = home.join("user-dirs.dirs");
        assert_eq!(read_dirs(&file).unwrap(), "");
        fs::write(&file, &config).unwrap();
        assert_eq!(read_dirs(&file).unwrap(), config);
        fs::write(&file, [b'1'; 65537]).unwrap();
        assert!(read_dirs(&file).is_err());
        fs::remove_dir_all(home).unwrap();
    }
}
