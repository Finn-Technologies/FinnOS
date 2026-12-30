//! Desktop and lock wallpaper preferences share the installed theme format.
//! Only an explicit import copies an image. Neither operation moves or
//! removes the original.
mod import;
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
    extension: &'static str,
    default: bool,
    modified: SystemTime,
    identity: (u64, u64, u64),
}

impl Picture {
    fn inspect(path: PathBuf, default: bool) -> Option<Self> {
        let info = path.symlink_metadata().ok()?;
        let name = path.to_str()?;
        let suffix = path.extension()?;
        let extension = ["webp", "png", "jpg", "jpeg", "bmp"]
            .into_iter()
            .find(|ext| suffix.eq_ignore_ascii_case(ext))?;
        if !info.is_file()
            || !(1..=32 * 1024 * 1024).contains(&info.len())
            || !path.is_absolute()
            || name.trim() != name
            || name.chars().any(char::is_control)
        {
            return None;
        }
        Some(Self {
            path,
            extension,
            default,
            modified: info.modified().ok()?,
            identity: (info.dev(), info.ino(), info.len()),
        })
    }

    /// Normalized suffix for the library copy. The preview decoder must
    /// separately check the file contents before enabling selection.
    pub fn extension(&self) -> &'static str {
        self.extension
    }

    fn scan(dir: &Path, bundled: bool) -> io::Result<Vec<Self>> {
        let entries = match fs::read_dir(dir) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            result => result?,
        };
        let mut pictures: Vec<_> = entries
            .take(1024)
            .flatten()
            .filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b"."))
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

    /// Where the signed-in user's imports live. Querying this location
    /// never creates the library.
    pub fn library_folder() -> Option<PathBuf> {
        home_file(env!("kUserWallpapersRel"))
    }

    pub fn available() -> io::Result<Vec<Self>> {
        let mut pictures = Self::scan(Path::new(env!("kWallpaperDir")), true)?;
        if let Some(dir) = Self::library_folder() {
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

    /// Check an already opened handle against the gallery entry. A replacement
    /// between enumeration and opening must not provide the preview.
    pub fn matches_file(&self, file: &fs::File) -> bool {
        file.metadata().is_ok_and(|info| {
            info.is_file()
                && self.identity == (info.dev(), info.ino(), info.len())
                && info.modified().ok() == Some(self.modified)
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wallpaper {
    desktop: String,
    lock: String,
    pub dim: bool,
}

enum Selection {
    Unchanged,
    Reset,
    Choose(Picture),
}

impl Wallpaper {
    pub fn load() -> io::Result<Self> {
        Ok(Self::parse(&settings()?))
    }

    pub(super) fn parse(text: &str) -> Self {
        let mut value = Self {
            desktop: String::new(),
            lock: String::new(),
            dim: true,
        };
        for (key, v) in super::assignments(text) {
            match key {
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

    /// A stored path remains an override even if the file is missing
    /// or happens to be the same as the current default.
    pub fn has_overrides(&self) -> bool {
        !self.desktop.is_empty() || !self.follows_desktop()
    }

    pub fn uses_default(&self, target: Target) -> bool {
        self.path(target) == Path::new(env!("kDefaultWallpaperPath"))
    }

    /// Keep both configured pictures reachable even when a library is
    /// full or an active image lives outside it. Inspect only these two
    /// paths, without browsing the rest of either parent directory.
    pub fn pictures(&self) -> io::Result<Vec<Picture>> {
        let mut pictures = Picture::available()?;
        self.include_active(&mut pictures);
        Ok(pictures)
    }

    fn include_active(&self, pictures: &mut Vec<Picture>) {
        for target in [Target::Desktop, Target::Lock] {
            let path = self.path(target);
            if !path.is_absolute() || pictures.iter().any(|item| item.path() == path) {
                continue;
            }
            if let Some(picture) = Picture::inspect(path.to_owned(), self.uses_default(target)) {
                pictures.push(picture);
            }
        }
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

    /// Serialize library operations with the native preference writer.
    /// Only run the action against the reviewed settings, without creating
    /// or rewriting a preferences file. Other clients need not take our lock.
    pub fn with_unused_picture(
        &self,
        picture: &Picture,
        action: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        self.guard_unused(&location()?, system(), picture, action)
    }

    fn guard_unused(
        &self,
        path: &Path,
        fallback: &Path,
        picture: &Picture,
        action: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        let dir = path
            .parent()
            .ok_or_else(|| io::Error::other("Invalid preference path"))?;
        fs::create_dir_all(dir)?;
        let lock = fs::File::open(dir)?;
        lock.try_lock().map_err(io::Error::from)?;
        let text = super::effective(read(path)?, Some(fallback))?;
        if Self::parse(&text) != *self || self.uses(picture) {
            return Err(io::Error::other(
                "Wallpaper changed. Refresh and try again.",
            ));
        }
        if !picture.unchanged() {
            return Err(io::Error::other("Picture changed. Refresh and try again."));
        }
        action()
    }

    /// Check both effective paths and aliases on a background thread.
    /// Unknown metadata does not establish that an active file is safe to move.
    pub fn uses(&self, picture: &Picture) -> bool {
        [Target::Desktop, Target::Lock].into_iter().any(|target| {
            let path = self.path(target);
            path == picture.path()
                || match path.metadata() {
                    Ok(meta) => {
                        (meta.dev(), meta.ino()) == (picture.identity.0, picture.identity.1)
                    }
                    Err(error) => error.kind() != io::ErrorKind::NotFound,
                }
        })
    }

    /// Preview the minimum reset needed before moving an active library
    /// photo. Match only literal overrides. An alias or unreadable path
    /// left in use must still block removal. Run on the preview worker.
    pub fn removal_reset(&self, picture: &Picture) -> Option<(Target, Self)> {
        if picture.is_default() {
            return None;
        }
        let path = picture.path().to_str()?;
        let mut after = self.clone();
        let target = match (self.desktop == path, self.lock == path) {
            (true, true) => Target::Both,
            (true, false) => Target::Desktop,
            (false, true) => Target::Lock,
            (false, false) => return None,
        };
        if target != Target::Lock {
            after.desktop.clear();
        }
        if target != Target::Desktop {
            after.lock.clear();
        }
        (!after.uses(picture)).then_some((target, after))
    }

    /// Clear only the reviewed assignments, without moving the file.
    /// Revalidate the plan and the caller's library checks under the
    /// preference lock. A later move still needs with_unused_picture.
    pub fn reset_picture(
        &self,
        picture: &Picture,
        target: Target,
        verify: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        self.write_selection(&location()?, system(), target, self.dim, || {
            if !picture.unchanged() || self.removal_reset(picture).map(|(t, _)| t) != Some(target) {
                return Err(io::Error::other(
                    "Wallpaper changed. Refresh and try again.",
                ));
            }
            verify()?;
            Ok(Selection::Reset)
        })
    }

    pub fn save(&self, target: Target, picture: Option<&Picture>, dim: bool) -> io::Result<()> {
        self.write_to(&location()?, system(), target, picture, dim)
    }

    /// Clear a desktop override, resume following the desktop on the
    /// lock screen, or restore both defaults. No image files are needed.
    pub fn reset(&self, target: Target) -> io::Result<()> {
        self.write_selection(&location()?, system(), target, self.dim, || {
            Ok(Selection::Reset)
        })
    }

    fn write_to(
        &self,
        path: &Path,
        fallback: &Path,
        target: Target,
        picture: Option<&Picture>,
        dim: bool,
    ) -> io::Result<()> {
        self.write_selection(path, fallback, target, dim, || {
            Ok(picture
                .cloned()
                .map_or(Selection::Unchanged, Selection::Choose))
        })
    }

    fn write_selection(
        &self,
        path: &Path,
        fallback: &Path,
        target: Target,
        dim: bool,
        select: impl FnOnce() -> io::Result<Selection>,
    ) -> io::Result<()> {
        let mut next = self.clone();
        update(path, Some(fallback), |source| {
            if Self::parse(source) != *self {
                return Err(io::Error::other(
                    "Wallpaper changed. Refresh and try again.",
                ));
            }
            let mut pairs = Vec::new();
            let choice = select()?;
            let paths = match &choice {
                Selection::Unchanged => None,
                Selection::Reset => Some(("", "")),
                Selection::Choose(picture) => {
                    if !picture.unchanged() {
                        return Err(io::Error::other("Picture changed. Refresh and try again."));
                    }
                    let name = picture
                        .path
                        .to_str()
                        .ok_or_else(|| io::Error::other("Invalid picture path"))?;
                    Some((if picture.default { "" } else { name }, name))
                }
            };
            if let Some((desktop, lock)) = paths {
                if target != Target::Lock {
                    next.desktop = desktop.to_owned();
                    pairs.push(("wallpaper", next.desktop.clone()));
                }
                if target != Target::Desktop {
                    // An empty lock path follows the desktop, including later changes.
                    next.lock = if target == Target::Both {
                        String::new()
                    } else {
                        lock.to_owned()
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
    fn desktop_separators_keep_unicode_in_picture_names_and_unrelated_keys() {
        let picture = Wallpaper::parse(
            " \twallpaper = landscape\u{a0}\t\r\n\u{3000}wallpaper=wrong\n\
             lock_wallpaper\u{a0}=wrong\ndim_wallpaper_in_dark_mode=1\u{202f}\n",
        );
        assert_eq!(picture.desktop, "landscape\u{a0}");
        assert!(picture.follows_desktop());
        assert!(!picture.dim);
    }

    #[test]
    fn removal_resets_only_literal_assignments_and_preserves_independent_choices() {
        let dir = std::env::temp_dir().join(format!("picture-plan-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("photo.webp");
        fs::write(&path, [1]).unwrap();
        let photo = Picture::inspect(path.clone(), false).unwrap();
        let file = path.to_str().unwrap();
        let other = dir.join("other.webp");
        fs::write(&other, [2]).unwrap();
        let second = other.to_str().unwrap();
        let settings = |desktop: &str, lock: &str| Wallpaper {
            desktop: desktop.into(),
            lock: lock.into(),
            dim: false,
        };
        for (desktop, lock, target, after) in [
            (file, second, Target::Desktop, settings("", second)),
            (second, file, Target::Lock, settings(second, "")),
            (file, file, Target::Both, settings("", "")),
            (file, "", Target::Desktop, settings("", "")),
            ("", file, Target::Lock, settings("", "")),
        ] {
            let before = settings(desktop, lock);
            assert!(before.uses(&photo));
            assert_eq!(before.removal_reset(&photo), Some((target, after.clone())));
            assert!(!after.uses(&photo));
        }
        let alias = dir.join("alias.webp");
        symlink(&path, &alias).unwrap();
        let link = alias.to_str().unwrap();
        for state in [
            settings(second, ""),
            settings(link, ""),
            settings(file, link),
            settings(link, file),
        ] {
            assert_eq!(state.removal_reset(&photo), None);
        }
        let stock = Picture::inspect(path.clone(), true).unwrap();
        assert_eq!(settings(file, "").removal_reset(&stock), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn resetting_paths_preserves_dimming_and_guards_the_pair() {
        let root = std::env::temp_dir().join(format!("wallpaper-reset-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("settings");
        let fallback = root.join("system");
        let original = "# retained\nwallpaper=/old\nlock_wallpaper=/gone\nother=unchanged\n\
                        wallpaper=/missing\nlock_wallpaper=/missing\n\
                        dim_wallpaper_in_dark_mode=0\n";
        fs::write(&fallback, original).unwrap();
        let initial = Wallpaper::parse(original);
        let reset = |state: &Wallpaper, target| {
            state.write_selection(&path, &fallback, target, state.dim, || Ok(Selection::Reset))
        };
        let read_back = || Wallpaper::parse(&fs::read_to_string(&path).unwrap());
        assert!(initial.has_overrides());
        assert!(!initial.follows_desktop());
        reset(&initial, Target::Lock).unwrap();
        let linked = read_back();
        assert!(linked.follows_desktop());
        assert!(linked.has_overrides());
        assert_eq!(linked.path(Target::Lock), Path::new("/missing"));
        assert!(reset(&initial, Target::Both).is_err());
        assert_eq!(read_back(), linked);
        fs::write(&path, original).unwrap();
        reset(&initial, Target::Desktop).unwrap();
        let separate = read_back();
        assert!(separate.uses_default(Target::Desktop));
        assert!(!separate.uses_default(Target::Lock));
        assert_eq!(separate.path(Target::Lock), Path::new("/missing"));
        assert_eq!(
            separate.path(Target::Desktop),
            Path::new(env!("kDefaultWallpaperPath"))
        );
        assert!(separate.has_overrides());
        reset(&separate, Target::Both).unwrap();
        let defaults = read_back();
        assert!(!defaults.has_overrides());
        assert!(defaults.uses_default(Target::Lock));
        assert!(!defaults.dim);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("# retained\nother=unchanged\ndim_wallpaper_in_dark_mode=0\n"));
        assert_eq!(text.matches("wallpaper=").count(), 2);
        assert_eq!(fs::read_to_string(&fallback).unwrap(), original);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn library_operation_guards_the_active_pair_and_never_edits_preferences() {
        let root = std::env::temp_dir().join(format!("wallpaper-guard-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("settings");
        let fallback = root.join("system");
        let source = root.join("image.png");
        fs::write(&source, b"untouched").unwrap();
        let photo = Picture::inspect(source.clone(), false).unwrap();
        let alias = root.join("active");
        symlink(&source, &alias).unwrap();
        let unused = Wallpaper::parse("");
        for key in ["wallpaper", "lock_wallpaper"] {
            for target in [&alias, &source] {
                let active = format!("{key}={}\n", target.display());
                fs::write(&fallback, &active).unwrap();
                let loaded = Wallpaper::parse(&active);
                assert!(loaded.uses(&photo));
                for state in [&unused, &loaded] {
                    assert!(state
                        .guard_unused(&path, &fallback, &photo, || panic!("in use"))
                        .is_err());
                }
            }
        }
        assert!(!path.exists());
        fs::write(&path, "custom=kept\n").unwrap();
        unused
            .guard_unused(&path, &fallback, &photo, || {
                assert!(fs::File::open(&root).unwrap().try_lock().is_err());
                Ok(())
            })
            .unwrap();
        fs::write(&source, b"replaced").unwrap();
        assert!(unused
            .guard_unused(&path, &fallback, &photo, || panic!("stale"))
            .is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "custom=kept\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn active_pictures_survive_scan_limits_without_importing_siblings_or_links() {
        let dir = std::env::temp_dir().join(format!("wallpaper-active-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let library = dir.join("wallpapers");
        fs::create_dir(&library).unwrap();
        for i in 0..65 {
            fs::write(library.join(format!("{i:02}.webp")), [1]).unwrap();
        }
        let mut files = Picture::scan(&library, false).unwrap();
        assert_eq!(files.len(), 64);
        let other = (0..65)
            .map(|n| library.join(format!("{n:02}.webp")))
            .find(|path| !files.iter().any(|image| image.path() == path))
            .unwrap();
        let lock = dir.join("lock.webp");
        let link = dir.join("link.webp");
        fs::write(&lock, b"first").unwrap();
        fs::write(dir.join("sibling.webp"), b"unlisted").unwrap();
        symlink(&lock, &link).unwrap();
        let mut prefs = Wallpaper::parse(&format!(
            "wallpaper={}\nlock_wallpaper={}\n",
            other.display(),
            lock.display()
        ));
        prefs.include_active(&mut files);
        prefs.include_active(&mut files);
        assert_eq!(files.len(), 66);
        assert_eq!(files[64].path(), other);
        assert_eq!(files[65].path(), lock);
        let checked = fs::File::open(&lock).unwrap();
        assert!(files[65].matches_file(&checked));
        let replacement = dir.join("new.webp");
        fs::write(&replacement, b"other").unwrap();
        fs::rename(&replacement, &lock).unwrap();
        assert!(!files[65].unchanged());
        assert!(files[65].matches_file(&checked));
        assert!(!files[65].matches_file(&fs::File::open(&lock).unwrap()));
        prefs.lock = link.to_string_lossy().into_owned();
        let mut fresh = Vec::new();
        prefs.include_active(&mut fresh);
        assert_eq!(fresh, vec![files[64].clone()]);
        prefs.lock.clear();
        prefs.include_active(&mut fresh);
        assert_eq!(fresh.len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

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
