//! Copy a selected photo only after the preference conflict check. Never
//! replace an existing file, even if it has the same name and size.
use super::{fs, home_file, io, location, system, Path, Picture, Selection, Target, Wallpaper};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek},
    os::unix::fs::OpenOptionsExt,
    sync::atomic::{AtomicU64, Ordering},
};

impl Picture {
    /// List via an already checked directory handle so a concurrent rename
    /// cannot redirect enumeration. Retain the ordinary path for preference
    /// storage and identity checks. The caller must reopen relative to the
    /// checked directory and verify the returned picture before using it.
    #[cfg(target_os = "linux")]
    pub fn in_open_folder(directory: &File, path: &Path) -> io::Result<Vec<Self>> {
        let directory = Self::checked_folder(directory, path)?;
        let mut pictures = Self::scan(&directory, false)?;
        for picture in &mut pictures {
            picture.path = path.join(picture.path.file_name().unwrap());
        }
        Ok(pictures)
    }

    /// Inspect only the dropped name, even in a directory with more
    /// entries than the picker displays. Reopen and verify as for a list.
    #[cfg(target_os = "linux")]
    pub fn from_open_folder(directory: &File, path: &Path) -> io::Result<Self> {
        let invalid = || io::Error::other("Cannot read photo.");
        let parent = path.parent().ok_or_else(invalid)?;
        let name = path.file_name().ok_or_else(invalid)?;
        if name.as_encoded_bytes().starts_with(b".")
            || path
                .to_str()
                .is_none_or(|s| s.chars().any(char::is_control))
        {
            return Err(invalid());
        }
        let checked = Self::checked_folder(directory, parent)?;
        let mut picture = Self::inspect(checked.join(name), false).ok_or_else(invalid)?;
        picture.path = path.to_owned();
        Ok(picture)
    }

    #[cfg(target_os = "linux")]
    fn checked_folder(directory: &File, path: &Path) -> io::Result<std::path::PathBuf> {
        use std::os::{fd::AsRawFd, unix::fs::MetadataExt};
        let opened = directory.metadata()?;
        let named = path.symlink_metadata()?;
        if !path.is_absolute()
            || !named.is_dir()
            || (named.dev(), named.ino()) != (opened.dev(), opened.ino())
        {
            return Err(io::Error::other("Cannot read photo folder."));
        }
        Ok(format!("/proc/self/fd/{}", directory.as_raw_fd()).into())
    }

    /// Non-recursive listing for an explicitly opened photo folder.
    pub fn in_folder(folder: &Path) -> io::Result<Vec<Self>> {
        match folder.symlink_metadata() {
            Ok(info) if info.is_dir() && folder.is_absolute() => Self::scan(folder, false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            _ => Err(io::Error::other("Cannot read photo folder.")),
        }
    }

    fn copy_into(&self, mut file: File, dir: &Path) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let changed = || io::Error::other("Picture changed. Refresh and try again.");
        if !self.matches_file(&file) || !self.unchanged() {
            return Err(changed());
        }
        if self.path.parent() == Some(dir) {
            return Ok(self.clone());
        }
        let directory = File::open(dir)?;
        let staging = dir.join(format!(
            ".photo.{}.{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut temp = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&staging)?;
        let result = (|| {
            file.rewind()?;
            let len = self.identity.2;
            if io::copy(&mut (&mut file).take(len + 1), &mut temp)? != len
                || !self.matches_file(&file)
                || !self.unchanged()
            {
                return Err(changed());
            }
            temp.sync_all()?;
            let stem = self
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.starts_with('.') && s.len() <= 240)
                .unwrap_or("wallpaper");
            let ext = self.extension();
            for n in 1..=1024 {
                let name = if n == 1 {
                    format!("{stem}.{ext}")
                } else {
                    format!("{stem}-{n}.{ext}")
                };
                let path = dir.join(name);
                match fs::hard_link(&staging, &path) {
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(e),
                    Ok(()) => {
                        return Self::inspect(path, false)
                            .filter(|added| added.matches_file(&temp))
                            .ok_or_else(changed);
                    }
                }
            }
            Err(io::Error::other("Wallpaper name unavailable."))
        })();
        let cleanup = fs::remove_file(&staging);
        let added = result?;
        cleanup?;
        directory.sync_all()?;
        Ok(added)
    }
}

fn library(home: &Path) -> io::Result<std::path::PathBuf> {
    let mut path = home.to_owned();
    for part in Path::new(env!("kUserWallpapersRel")) {
        path.push(part);
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && path.symlink_metadata()?.is_dir() => {}
            Err(e) => return Err(e),
        }
    }
    Ok(path)
}

impl Wallpaper {
    /// Apply a copy of the previewed photo. A later preferences failure
    /// may leave the completed photo in the library for the next attempt.
    pub fn import(
        &self,
        target: Target,
        picture: &Picture,
        file: File,
        dim: bool,
    ) -> io::Result<()> {
        let home = home_file("").ok_or_else(|| io::Error::other("Home directory unavailable"))?;
        self.write_selection(&location()?, system(), target, dim, || {
            let dir =
                library(&home).map_err(|_| io::Error::other("Cannot create wallpaper library."))?;
            picture.copy_into(file, &dir).map(Selection::Choose)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::path::PathBuf;

    fn sandbox(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("photo-{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        root
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn folder_descriptor_must_still_match_the_named_directory() {
        let root = sandbox("descriptor");
        let folder = root.join("photos");
        fs::create_dir(&folder).unwrap();
        let image = folder.join("portrait.jpg");
        fs::write(&image, [1, 2, 3]).unwrap();
        let handle = File::open(&folder).unwrap();
        let photos = Picture::in_open_folder(&handle, &folder).unwrap();
        assert_eq!(photos, Picture::in_folder(&folder).unwrap());
        assert_eq!(photos[0].path(), image);
        assert_eq!(
            Picture::from_open_folder(&handle, &image).unwrap(),
            photos[0]
        );
        assert!(Picture::from_open_folder(&handle, &root.join("portrait.jpg")).is_err());
        assert!(Picture::in_open_folder(&handle, &root).is_err());
        assert!(Picture::in_open_folder(&File::open(&image).unwrap(), &image).is_err());
        let moved = root.join("moved");
        fs::rename(&folder, &moved).unwrap();
        symlink(&moved, &folder).unwrap();
        assert!(Picture::in_open_folder(&handle, &folder).is_err());
        assert!(Picture::from_open_folder(&handle, &image).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preserve_each_photo_format_and_avoid_collisions_per_extension() {
        let root = sandbox("formats");
        let dir = root.join("library");
        fs::create_dir(&dir).unwrap();
        let suffixes = ["JpG", "JPEG", "pNg", "WebP", "BmP"];
        for suffix in suffixes {
            let source = root.join(format!("Göl.{suffix}"));
            fs::write(&source, suffix).unwrap();
            let picture = Picture::inspect(source.clone(), false).unwrap();
            let ext = suffix.to_ascii_lowercase();
            assert_eq!(picture.extension(), ext);
            for name in ["Göl", "Göl-2"] {
                let copy = picture
                    .copy_into(File::open(&source).unwrap(), &dir)
                    .unwrap();
                assert_eq!(copy.path(), dir.join(format!("{name}.{ext}")));
                assert_eq!(fs::read(copy.path()).unwrap(), suffix.as_bytes());
                assert_eq!(fs::read(&source).unwrap(), suffix.as_bytes());
            }
        }
        fs::write(root.join("unknown.png.txt"), b"ignore").unwrap();
        assert_eq!(Picture::in_folder(&root).unwrap().len(), suffixes.len());
        assert_eq!(Picture::in_folder(&dir).unwrap().len(), 2 * suffixes.len());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn import_does_not_replace_existing_files_links_or_the_original() {
        let root = sandbox("name");
        let folder = root.join("Pictures");
        fs::create_dir(&folder).unwrap();
        let src = folder.join("Bild 1.WEBP");
        fs::write(&src, b"first").unwrap();
        fs::write(folder.join(".hidden.webp"), b"hide").unwrap();
        fs::write(folder.join("other.txt"), b"other").unwrap();
        symlink(&src, folder.join("link.webp")).unwrap();
        fs::create_dir(folder.join("nested")).unwrap();
        fs::write(folder.join("nested/inside.webp"), [1]).unwrap();
        let mut shots = Picture::in_folder(&folder).unwrap();
        assert_eq!(shots.len(), 1);
        let picture = shots.pop().unwrap();
        let dir = library(&root).unwrap();
        fs::write(dir.join("Bild 1.webp"), b"again").unwrap();
        symlink(&src, dir.join("Bild 1-2.webp")).unwrap();
        let file = picture.copy_into(File::open(&src).unwrap(), &dir).unwrap();
        assert_eq!(file.path(), dir.join("Bild 1-3.webp"));
        assert_eq!(fs::read(file.path()).unwrap(), b"first");
        assert_eq!(
            fs::metadata(file.path()).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(fs::read(dir.join("Bild 1.webp")).unwrap(), b"again");
        assert!(dir.join("Bild 1-2.webp").is_symlink());
        assert!(picture.unchanged());
        assert_eq!(
            file.copy_into(File::open(file.path()).unwrap(), &dir)
                .unwrap(),
            file
        );
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        fs::write(src, b"changed").unwrap();
        assert_eq!(fs::read(file.path()).unwrap(), b"first");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reject_redirected_folders_replaced_handles_and_stale_preferences() {
        let root = sandbox("changed");
        let other = root.join("other");
        fs::create_dir(&other).unwrap();
        symlink(&other, root.join(".local")).unwrap();
        assert!(library(&root).is_err());
        assert!(Picture::in_folder(&root.join(".local")).is_err());
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);

        let src = root.join("photo.webp");
        fs::write(&src, b"first").unwrap();
        let picture = Picture::inspect(src.clone(), false).unwrap();
        let checked = File::open(&src).unwrap();
        let tmp = root.join("new.webp");
        fs::write(&tmp, b"other").unwrap();
        assert!(picture
            .copy_into(File::open(&tmp).unwrap(), &other)
            .is_err());
        fs::rename(tmp, &src).unwrap();
        assert!(picture.copy_into(checked, &other).is_err());
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
        let prefs = root.join("settings");
        fs::write(&prefs, "wallpaper=/updated.webp\n").unwrap();
        let saved = Wallpaper::parse("");
        let result = saved.write_selection(
            &prefs,
            &root.join("missing"),
            Target::Desktop,
            false,
            || panic!("A stale save must not copy a photo"),
        );
        assert!(result.is_err());
        assert_eq!(
            fs::read_to_string(prefs).unwrap(),
            "wallpaper=/updated.webp\n"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
