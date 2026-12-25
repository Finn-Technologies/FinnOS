//! Desktop and lock wallpaper preferences share the installed theme format.
//! Saving a selection never copies, moves or removes the source image.
use super::{fs, home_file, io, location, read, settings, system, update, Path, PathBuf};
use std::{os::unix::fs::MetadataExt, time::SystemTime};

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Target {
    Desktop,
    Lock,
    Both,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    path: PathBuf,
    default: bool,
    modified: SystemTime,
    identity: (u64, u64, u64),
}

impl Picture {
    fn inspect(path: PathBuf, default: bool) -> Option<Self> {
        let info = path.symlink_metadata().ok()?;
        let name = path.to_str()?;
        if !info.is_file()
            || !(1..=32 * 1024 * 1024).contains(&info.len())
            || !path.is_absolute()
            || name.trim() != name
            || name.chars().any(char::is_control)
            || !path.extension()?.eq_ignore_ascii_case("webp")
        {
            return None;
        }
        Some(Self {
            path,
            default,
            modified: info.modified().ok()?,
            identity: (info.dev(), info.ino(), info.len()),
        })
    }

    fn scan(dir: &Path, bundled: bool) -> io::Result<Vec<Self>> {
        let entries = match fs::read_dir(dir) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            result => result?,
        };
        let mut pictures: Vec<_> = entries
            .take(1024)
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let default = bundled && path == Path::new(env!("kDefaultWallpaperPath"));
                Self::inspect(path, default)
            })
            .collect();
        if bundled {
            pictures.sort_by(|a, b| b.default.cmp(&a.default).then(a.path.cmp(&b.path)));
        } else {
            pictures.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.path.cmp(&b.path)));
        }
        pictures.truncate(64);
        Ok(pictures)
    }

    pub fn available() -> io::Result<Vec<Self>> {
        let mut pictures = Self::scan(Path::new(env!("kWallpaperDir")), true)?;
        if let Some(dir) = home_file(env!("kUserWallpapersRel")) {
            pictures.extend(Self::scan(&dir, false)?);
        }
        Ok(pictures)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_default(&self) -> bool {
        self.default
    }

    pub fn unchanged(&self) -> bool {
        Self::inspect(self.path.clone(), self.default).as_ref() == Some(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wallpaper {
    desktop: String,
    lock: String,
    pub dim: bool,
}

impl Wallpaper {
    pub fn load() -> io::Result<Self> {
        Ok(Self::parse(&settings()?))
    }

    fn parse(text: &str) -> Self {
        let mut value = Self {
            desktop: String::new(),
            lock: String::new(),
            dim: true,
        };
        for (key, v) in text.lines().filter_map(|s| s.split_once('=')) {
            let v = v.trim();
            match key.trim() {
                "wallpaper" => value.desktop = v.into(),
                "lock_wallpaper" => value.lock = v.into(),
                "dim_wallpaper_in_dark_mode" => {
                    value.dim = matches!(v, "true" | "TRUE" | "1" | "yes")
                }
                _ => {}
            }
        }
        value
    }

    pub fn follows_desktop(&self) -> bool {
        self.lock.is_empty()
    }

    pub fn path(&self, target: Target) -> &Path {
        if target == Target::Lock && !self.follows_desktop() {
            Path::new(&self.lock)
        } else if self.desktop.is_empty() {
            Path::new(env!("kDefaultWallpaperPath"))
        } else {
            Path::new(&self.desktop)
        }
    }

    pub fn save(&self, target: Target, picture: Option<&Picture>, dim: bool) -> io::Result<()> {
        self.write_to(&location()?, system(), target, picture, dim)
    }

    fn write_to(
        &self,
        path: &Path,
        fallback: &Path,
        target: Target,
        picture: Option<&Picture>,
        dim: bool,
    ) -> io::Result<()> {
        let mut next = self.clone();
        update(path, Some(fallback), |source| {
            if Self::parse(source) != *self {
                return Err(io::Error::other(
                    "Wallpaper changed. Refresh and try again.",
                ));
            }
            let mut pairs = Vec::new();
            if let Some(picture) = picture {
                if !picture.unchanged() {
                    return Err(io::Error::other("Picture changed. Refresh and try again."));
                }
                let name = picture
                    .path
                    .to_str()
                    .ok_or_else(|| io::Error::other("Invalid picture path"))?;
                if target != Target::Lock {
                    next.desktop = if picture.default {
                        String::new()
                    } else {
                        name.to_owned()
                    };
                    pairs.push(("wallpaper", next.desktop.clone()));
                }
                if target != Target::Desktop {
                    // An empty lock path follows the desktop, including later changes.
                    next.lock = if target == Target::Both {
                        String::new()
                    } else {
                        name.to_owned()
                    };
                    pairs.push(("lock_wallpaper", next.lock.clone()));
                }
            }
            if dim != self.dim {
                next.dim = dim;
                pairs.push(("dim_wallpaper_in_dark_mode", u8::from(dim).to_string()));
            }
            if pairs.is_empty() {
                return Err(io::Error::other("No wallpaper changes"));
            }
            Ok(pairs)
        })?;
        let after = read(path)?.ok_or_else(|| io::Error::other("Missing wallpaper preferences"))?;
        if Self::parse(&after) != next {
            return Err(io::Error::other("Wallpaper changed during save"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn respects_independent_lock_wallpaper_and_user_selection() {
        let dir = std::env::temp_dir().join(format!("wallpaper-selection-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("user");
        let fallback = dir.join("system");
        let raw = "wallpaper=/saved\nlock_wallpaper=/previous\n# keep\nother=1\n";
        fs::write(&fallback, raw).unwrap();
        let source = dir.join("look = 1.WEBP");
        fs::write(&source, b"fixture").unwrap();
        symlink(&source, dir.join("linked.webp")).unwrap();
        fs::write(dir.join("line\nbreak.webp"), b"bad").unwrap();
        fs::write(dir.join("empty.webp"), b"").unwrap();
        let pictures = Picture::scan(&dir, false).unwrap();
        assert_eq!(pictures.len(), 1);
        let picture = &pictures[0];
        assert_eq!(picture.path(), source);
        let read_back = || Wallpaper::parse(&fs::read_to_string(&path).unwrap());
        let initial = Wallpaper::parse(raw);
        assert!(initial.dim);
        initial
            .write_to(&path, &fallback, Target::Desktop, Some(picture), false)
            .unwrap();
        let changed = read_back();
        assert_eq!(changed.path(Target::Desktop), source);
        assert_eq!(changed.path(Target::Lock), Path::new("/previous"));
        assert!(!changed.dim);
        assert!(initial
            .write_to(&path, &fallback, Target::Lock, Some(picture), true)
            .is_err());
        assert_eq!(read_back(), changed);
        let default = Picture {
            default: true,
            ..picture.clone()
        };
        changed
            .write_to(&path, &fallback, Target::Lock, Some(&default), false)
            .unwrap();
        assert_eq!(read_back().path(Target::Lock), source);
        assert!(!read_back().follows_desktop());
        read_back()
            .write_to(&path, &fallback, Target::Both, Some(&default), false)
            .unwrap();
        let synced = read_back();
        assert!(synced.follows_desktop());
        assert_eq!(
            synced.path(Target::Lock),
            Path::new(env!("kDefaultWallpaperPath"))
        );
        let before = fs::read_to_string(&path).unwrap();
        assert!(before.contains("# keep\nother=1\n"));
        fs::write(&source, b"replacement").unwrap();
        assert!(synced
            .write_to(&path, &fallback, Target::Desktop, Some(picture), true)
            .is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        synced
            .write_to(&path, &fallback, Target::Desktop, None, true)
            .unwrap();
        assert!(read_back().dim);
        assert_eq!(fs::read_to_string(&fallback).unwrap(), raw);
        fs::remove_dir_all(dir).unwrap();
    }
}
