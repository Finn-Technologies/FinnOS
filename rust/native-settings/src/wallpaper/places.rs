//! Resolve the selected XDG place without executing user-dirs.dirs.
use super::{io, open, File, Mode, OFlags, Picture};
use rustix::fs::openat;
use std::ffi::OsStr;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Pictures,
    Downloads,
    Desktop,
    Home,
    Library,
}

pub(super) const PLACES: [Place; 5] = [
    Place::Pictures,
    Place::Downloads,
    Place::Desktop,
    Place::Home,
    Place::Library,
];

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
            Self::Home => "Home folder",
            Self::Library => "My Wallpapers",
        }
    }

    fn path(self, home: &Path, config: &str) -> io::Result<PathBuf> {
        let key = match self {
            Self::Pictures => "XDG_PICTURES_DIR",
            Self::Downloads => "XDG_DOWNLOAD_DIR",
            Self::Desktop => "XDG_DESKTOP_DIR",
            Self::Home => return Ok(home.to_owned()),
            Self::Library => return Picture::library_folder().ok_or_else(unavailable),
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

    fn resolve(self, home: &Path) -> io::Result<PathBuf> {
        if matches!(self, Self::Home | Self::Library) {
            return self.path(home, "");
        }
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(".config"));
        let data = read_dirs(&config.join("user-dirs.dirs"))?;
        self.path(home, &data)
    }
}

// Every level is a directory we opened, including the place itself.
// Never follow a replacement link when descending, paging or saving.
const DIR_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::DIRECTORY)
    .union(OFlags::NONBLOCK);

#[derive(Clone)]
pub(super) struct Folder {
    path: PathBuf,
    identity: (u64, u64),
    offset: usize,
}

impl Folder {
    fn inspect(path: PathBuf, file: &File) -> io::Result<Self> {
        let meta = file.metadata()?;
        Ok(Self {
            path,
            identity: (meta.dev(), meta.ino()),
            offset: 0,
        })
    }

    fn verify(&self, file: &File) -> io::Result<()> {
        let meta = file.metadata()?;
        if self.identity != (meta.dev(), meta.ino()) {
            return Err(unavailable());
        }
        Ok(())
    }

    // A re-scan can move a folder to a different tile or list a
    // different directory under the same name.
    pub(super) fn position(&self, folders: &[Self]) -> Option<usize> {
        folders
            .iter()
            .position(|f| f.path == self.path && f.identity == self.identity)
    }

    pub(super) fn name(&self) -> &str {
        self.path
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or_default()
    }
}

fn child(dir: &File, name: &OsStr) -> io::Result<File> {
    Ok(openat(dir, name, DIR_FLAGS, Mode::empty())?.into())
}

fn visible(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name.trim() == name
        && !name.chars().any(char::is_control)
}

#[derive(Clone)]
pub(super) struct Location {
    pub(super) place: Place,
    trail: Vec<Folder>,
    base: usize,
}

impl Location {
    pub(super) fn new(place: Place) -> Self {
        Self {
            place,
            trail: Vec::new(),
            base: 0,
        }
    }

    pub(super) fn at_root(&self) -> bool {
        self.trail.len() == self.base
    }

    pub(super) fn caption(&self, label: &str, frame: &super::Frame, width: f32) -> String {
        let mut path = label.to_owned();
        for level in self.trail.iter().skip(self.base) {
            path.push_str(" / ");
            path.push_str(level.name());
        }
        if !self.at_root() && frame.measure(&path, super::LABEL) > width {
            return format!("… / {}", self.trail.last().unwrap().name());
        }
        path
    }

    pub(super) fn current_folder(&self) -> Option<&Folder> {
        self.trail.last()
    }

    pub(super) fn can_go_up(&self) -> bool {
        self.trail.len() > 1 && !(self.place == Place::Library && self.at_root())
    }

    pub(super) fn up(&self) -> Option<(Self, usize)> {
        if !self.can_go_up() {
            return None;
        }
        let mut next = self.clone();
        next.trail.pop();
        if next.trail.len() < next.base {
            next.place = Place::Home;
            next.base = 1;
        }
        let offset = next.trail.last()?.offset;
        Some((next, offset))
    }

    pub(super) fn down(&self, folder: &Folder, offset: usize) -> Option<Self> {
        let mut next = self.clone();
        let last = next.trail.last_mut()?;
        if folder.path.parent() != Some(last.path.as_path()) {
            return None;
        }
        last.offset = offset;
        next.trail.push(folder.clone());
        Some(next)
    }

    fn start(&mut self, home: &Path, path: &Path) -> io::Result<File> {
        let relative = path.strip_prefix(home).map_err(|_| unavailable())?;
        let mut file = File::from(open(home, DIR_FLAGS, Mode::empty())?);
        let mut current = home.to_owned();
        let mut trail = vec![Folder::inspect(current.clone(), &file)?];
        for part in relative.components() {
            let Component::Normal(name) = part else {
                return Err(unavailable());
            };
            if self.place != Place::Library && !visible(name.to_str().ok_or_else(unavailable)?) {
                return Err(unavailable());
            }
            file = child(&file, name)?;
            current.push(name);
            trail.push(Folder::inspect(current.clone(), &file)?);
        }
        self.base = trail.len();
        self.trail = trail;
        Ok(file)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn dropped(path: &Path) -> io::Result<(Self, Picture)> {
        let home = home_dir()?;
        let library = Picture::library_folder();
        Self::dropped_in(&home, library.as_deref(), path)
    }

    #[cfg(target_os = "linux")]
    fn dropped_in(home: &Path, library: Option<&Path>, path: &Path) -> io::Result<(Self, Picture)> {
        let parent = path.parent().ok_or_else(unavailable)?;
        let name = path
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(unavailable)?;
        if !visible(name) || path.as_os_str().len() >= 4096 {
            return Err(unavailable());
        }
        let place = if Some(parent) == library {
            Place::Library
        } else {
            Place::Home
        };
        let mut location = Self::new(place);
        let dir = location.start(home, parent)?;
        if place == Place::Home {
            location.base = 1;
        }
        Ok((location, Picture::from_open_folder(&dir, path)?))
    }

    pub(super) fn library() -> io::Result<Self> {
        let home = home_dir()?;
        let mut root = Self::new(Place::Library);
        root.start(&home, &Place::Library.resolve(&home)?)?;
        Ok(root)
    }

    pub(super) fn private_library(&self, uid: u32) -> bool {
        self.place == Place::Library
            && self.at_root()
            && !self.trail.is_empty()
            && self.trail.iter().all(|folder| {
                folder.path.symlink_metadata().is_ok_and(|m| {
                    m.is_dir()
                        && (m.dev(), m.ino()) == folder.identity
                        && m.uid() == uid
                        && m.mode() & 0o022 == 0
                })
            })
    }

    fn reopen(&self) -> io::Result<File> {
        let (home, rest) = self.trail.split_first().ok_or_else(unavailable)?;
        let mut file = File::from(open(&home.path, DIR_FLAGS, Mode::empty())?);
        home.verify(&file)?;
        for folder in rest {
            file = child(&file, folder.path.file_name().ok_or_else(unavailable)?)?;
            folder.verify(&file)?;
        }
        Ok(file)
    }

    pub(super) fn open_picture(&self, picture: &Picture, flags: OFlags) -> io::Result<File> {
        let parent = self.trail.last().ok_or_else(unavailable)?;
        let path = picture.path();
        if path.parent() != Some(parent.path.as_path()) {
            return Err(unavailable());
        }
        let dir = self.reopen()?;
        Ok(openat(
            dir,
            path.file_name().ok_or_else(unavailable)?,
            flags,
            Mode::empty(),
        )?
        .into())
    }

    pub(super) fn list(&mut self) -> io::Result<(Vec<Folder>, Vec<Picture>)> {
        let file = if self.trail.is_empty() {
            let home = home_dir()?;
            let path = self.place.resolve(&home)?;
            self.start(&home, &path)?
        } else {
            self.reopen()?
        };
        let path = &self.trail.last().ok_or_else(unavailable)?.path;
        let mut folders = Vec::new();
        for entry in rustix::fs::Dir::read_from(&file)?.take(1024).flatten() {
            use rustix::fs::FileType;
            if !matches!(entry.file_type(), FileType::Directory | FileType::Unknown) {
                continue;
            }
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            if !visible(name) {
                continue;
            }
            let Ok(next) = child(&file, OsStr::new(name)) else {
                continue;
            };
            folders.push(Folder::inspect(path.join(name), &next)?);
        }
        folders.sort_by(|a, b| a.path.cmp(&b.path));
        folders.truncate(64);
        Ok((folders, pictures(&file, path)?))
    }
}

fn pictures(file: &File, path: &Path) -> io::Result<Vec<Picture>> {
    #[cfg(target_os = "linux")]
    return Picture::in_open_folder(file, path);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = file;
        Picture::in_folder(path)
    }
}

pub(super) enum Picker {
    Folder(Location),
    Photos(Vec<Location>),
}

impl Picker {
    pub(super) fn folder(&self) -> Option<&Location> {
        match self {
            Self::Folder(location) => Some(location),
            Self::Photos(_) => None,
        }
    }

    pub(super) fn list(&mut self) -> io::Result<(Vec<Folder>, Vec<Picture>)> {
        let sources = match self {
            Self::Folder(location) => return location.list(),
            Self::Photos(sources) => sources,
        };
        let home = home_dir()?;
        let downloads = Place::Downloads.resolve(&home).ok();
        let photos = Place::Pictures.resolve(&home).ok();
        let wallpapers = photos.as_ref().map(|path| path.join("Wallpapers"));
        let roots = [
            (Place::Library, Picture::library_folder()),
            (Place::Downloads, downloads),
            (Place::Pictures, photos),
            (Place::Pictures, wallpapers),
        ];
        Ok((Vec::new(), collect(&home, sources, roots)))
    }

    // Never let a missing association fall back to opening an unchecked path.
    pub(super) fn source(&self, picture: &Picture) -> Option<&Location> {
        match self {
            Self::Folder(location) => Some(location),
            Self::Photos(sources) => sources.iter().find(|source| {
                source
                    .trail
                    .last()
                    .is_some_and(|dir| picture.path().parent() == Some(&dir.path))
            }),
        }
    }
}

// Match Settings' source order, without opening subdirectories of a
// download or requiring every place to exist. A shared XDG folder
// belongs to its first source. Keep its verified trail for Apply.
fn collect(
    home: &Path,
    sources: &mut Vec<Location>,
    roots: impl IntoIterator<Item = (Place, Option<PathBuf>)>,
) -> Vec<Picture> {
    sources.clear();
    let mut photos = Vec::new();
    for (place, root) in roots {
        let Some(root) = root else { continue };
        if sources
            .iter()
            .any(|s| s.trail.last().is_some_and(|dir| dir.path == root))
        {
            continue;
        }
        let mut location = Location::new(place);
        let Ok(file) = location.start(home, &root) else {
            continue;
        };
        let Ok(batch) = pictures(&file, &root) else {
            continue;
        };
        let limit = if place == Place::Library { 64 } else { 32 };
        photos.extend(batch.into_iter().take(limit));
        sources.push(location);
    }
    photos
}

fn home_dir() -> io::Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.parent().is_some())
        .ok_or_else(unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[cfg(target_os = "linux")]
    #[test]
    fn a_drop_opens_one_visible_file_and_keeps_its_checked_ancestors() {
        let home = std::env::temp_dir().join(format!("native-drop-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        let library = home.join(".private");
        let winter = home.join("Pictures/Winter");
        fs::create_dir_all(&winter).unwrap();
        fs::create_dir(&library).unwrap();
        let photo = winter.join("Göl #1.png");
        fs::write(&photo, [1, 2, 3]).unwrap();
        let load = |path: &Path| Location::dropped_in(&home, Some(&library), path);
        let (place, picture) = load(&photo).unwrap();
        assert_eq!(picture.path(), photo);
        assert!(place.can_go_up());
        assert!(super::super::open_picture(&picture, Some(&place)).is_ok());
        let copy = library.join("copy.bmp");
        fs::write(&copy, [1, 2, 3]).unwrap();
        let (root, _) = load(&copy).unwrap();
        assert!(root.place == Place::Library);
        assert!(!root.can_go_up());
        assert!(Location::dropped_in(&home, None, &copy).is_err());
        assert!(Location::dropped_in(&library, None, &photo).is_err());
        for bad in [".hidden.png", "text.txt", "line\nbreak.jpg"] {
            let path = winter.join(bad);
            fs::write(&path, [0]).unwrap();
            assert!(load(&path).is_err());
        }
        let link = winter.join("lake.jpg");
        symlink(&photo, &link).unwrap();
        assert!(load(&link).is_err());
        let moved = home.join("Snow");
        fs::rename(&winter, &moved).unwrap();
        symlink(&moved, &winter).unwrap();
        assert!(load(&photo).is_err());
        assert!(super::super::open_picture(&picture, Some(&place)).is_err());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn photo_sources_are_bounded_nonrecursive_and_keep_the_checked_parent() {
        let home = std::env::temp_dir().join(format!("native-sources-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        let library = home.join(".private");
        let downloads = home.join("İndirilenler");
        let pictures = home.join("Bilder");
        let wallpapers = pictures.join("Wallpapers");
        fs::create_dir_all(&wallpapers).unwrap();
        for dir in [&library, &downloads] {
            fs::create_dir(dir).unwrap();
            for i in 0..70 {
                let photo = dir.join(format!("{i:02}.webp"));
                let file = File::create(photo).unwrap();
                file.set_len(1).unwrap();
                file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(i))
                    .unwrap();
            }
        }
        let lake = wallpapers.join("Göl.jpg");
        fs::write(&lake, b"photo").unwrap();
        fs::write(pictures.join(".hidden.png"), b"private").unwrap();
        fs::write(pictures.join("Sky.webp"), b"sky").unwrap();
        symlink(&lake, pictures.join("link.jpg")).unwrap();
        symlink(&pictures, home.join("alias")).unwrap();
        let mut sources = Vec::new();
        let items = collect(
            &home,
            &mut sources,
            [
                (Place::Library, Some(library.clone())),
                (Place::Downloads, Some(downloads.clone())),
                (Place::Pictures, Some(downloads.clone())),
                (Place::Pictures, Some(home.join("missing"))),
                (Place::Pictures, None),
                (Place::Pictures, Some(home.join("alias"))),
                (Place::Pictures, Some(pictures.clone())),
                (Place::Pictures, Some(wallpapers)),
            ],
        );
        assert_eq!(sources.len(), 4);
        assert_eq!(items.len(), 64 + 32 + 2);
        assert_eq!(items[0].path(), library.join("69.webp"));
        assert_eq!(items[63].path(), library.join("06.webp"));
        assert_eq!(items[64].path(), downloads.join("69.webp"));
        assert_eq!(items[95].path(), downloads.join("38.webp"));
        assert_eq!(items[96].path(), pictures.join("Sky.webp"));
        let selected = &items[97];
        assert_eq!(selected.path(), lake);
        let picker = Picker::Photos(sources);
        assert!(picker.folder().is_none());
        assert!(picker.source(&items[64]).unwrap().place == Place::Downloads);
        let open = || super::super::open_picture(selected, picker.source(selected));
        assert!(open().is_ok());
        fs::rename(&pictures, home.join("moved")).unwrap();
        symlink(home.join("moved"), &pictures).unwrap();
        assert!(selected.unchanged() && open().is_err());
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn returning_to_a_parent_tracks_the_folder_across_insertions_only() {
        let folder = Folder {
            path: PathBuf::from("Pictures/Winter"),
            identity: (1, 10),
            offset: 0,
        };
        let changed = [
            Folder {
                identity: (1, 11),
                ..folder.clone()
            },
            Folder {
                identity: (2, 10),
                ..folder.clone()
            },
            Folder {
                path: PathBuf::from("Pictures/Snow"),
                ..folder.clone()
            },
        ];
        assert_eq!(folder.position(&changed), None);
        let mut reordered = changed.to_vec();
        reordered.push(Folder {
            offset: 3,
            ..folder.clone()
        });
        assert_eq!(folder.position(&reordered), Some(3));
    }

    #[test]
    fn folder_visits_keep_the_page_and_check_each_opened_parent() {
        let root = std::env::temp_dir().join(format!("native-trail-{}", std::process::id()));
        let pictures = root.join("Album/Bilder");
        let lake = pictures.join("Göl");
        for folder in [
            &lake,
            &pictures.join("Alps"),
            &pictures.join(".hidden"),
            &pictures.join("Bad\nname"),
        ] {
            fs::create_dir_all(folder).unwrap();
        }
        symlink(&lake, pictures.join("alias")).unwrap();
        fs::write(pictures.join("outside.jpg"), b"one").unwrap();
        fs::write(lake.join("see.webp"), b"two").unwrap();
        let mut place = Location::new(Place::Pictures);
        place.start(&root, &pictures).unwrap();
        let (folders, photos) = place.list().unwrap();
        assert_eq!(
            folders.iter().map(Folder::name).collect::<Vec<_>>(),
            ["Alps", "Göl"]
        );
        assert_eq!(photos.len(), 1);
        let mut inside = place.down(&folders[1], 3).unwrap();
        let (subdirs, images) = inside.list().unwrap();
        assert!(subdirs.is_empty());
        assert_eq!(images.len(), 1);
        assert!(inside.open_picture(&photos[0], OFlags::RDONLY).is_err());
        let photo = &images[0];
        let read = || inside.open_picture(photo, OFlags::RDONLY);
        assert!(photo.matches_file(&read().unwrap()));
        let (parent, offset) = inside.up().unwrap();
        assert_eq!(offset, 3);
        assert!(parent.at_root() && parent.place == Place::Pictures);
        let (album, _) = parent.up().unwrap();
        assert!(album.place == Place::Home && !album.at_root());
        let (home, _) = album.up().unwrap();
        assert!(home.at_root() && home.up().is_none());

        // Even a symlink back to the same image must not bypass the
        // directory check. A replacement directory must fail as well.
        let original = root.join("moved");
        fs::rename(root.join("Album"), &original).unwrap();
        symlink(&original, root.join("Album")).unwrap();
        assert!(photo.unchanged());
        assert!(read().is_err());
        fs::remove_file(root.join("Album")).unwrap();
        fs::create_dir_all(&lake).unwrap();
        fs::hard_link(original.join("Bilder/Göl/see.webp"), photo.path()).unwrap();
        assert!(photo.unchanged() && read().is_err());
        assert!(place.list().is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn library_does_not_expose_its_hidden_ancestors_and_listing_is_bounded() {
        let root = std::env::temp_dir().join(format!("native-shelf-{}", std::process::id()));
        let dir = root.join(".private/library");
        for i in 0..72 {
            fs::create_dir_all(dir.join(format!("{i:02}"))).unwrap();
        }
        let mut place = Location::new(Place::Library);
        place.start(&root, &dir).unwrap();
        assert!(place.up().is_none());
        let folders = place.list().unwrap().0;
        assert_eq!(folders.len(), 64);
        assert_eq!(folders.last().unwrap().name(), "63");
        let inner = place.down(&folders[0], 0).unwrap();
        assert!(inner.can_go_up() && !inner.up().unwrap().0.can_go_up());
        assert!(Location::new(Place::Home).start(&root, &dir).is_err());
        fs::remove_dir_all(root).unwrap();
    }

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
