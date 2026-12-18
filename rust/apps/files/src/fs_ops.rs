//! Pure-Rust filesystem operations, mount discovery, sizing, and entry metadata.

use crate::icons;
use std::{
    ffi::CString,
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
    time::UNIX_EPOCH,
};

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    pub modified_secs: Option<u64>,
}

impl FileEntry {
    pub fn icon_svg(&self) -> (&'static str, &'static [u8]) {
        if self.is_dir {
            return ("file-folder", icons::FOLDER);
        }
        let ext = self
            .path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase);
        match ext.as_deref() {
            Some("png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico") => {
                ("file-image", icons::FILE_IMAGE)
            }
            Some("mp4" | "mkv" | "webm" | "mov" | "mp3" | "flac" | "ogg" | "wav" | "m4a") => {
                ("file-media", icons::FILE_MEDIA)
            }
            Some("zip" | "tar" | "gz" | "xz" | "zst" | "bz2" | "7z" | "rar") => {
                ("file-archive", icons::FILE_ARCHIVE)
            }
            Some("rs" | "py" | "js" | "ts" | "c" | "cpp" | "h" | "hpp" | "go" | "sh" | "toml" | "json" | "yaml" | "yml" | "qml" | "css" | "html" | "xml") => {
                ("file-code", icons::FILE_CODE)
            }
            Some("txt" | "md" | "log" | "csv" | "pdf" | "ini" | "conf") => {
                ("file-text", icons::FILE_TEXT)
            }
            _ => ("file-generic", icons::FILE_GENERIC),
        }
    }
}

pub fn list_directory(dir: &Path, show_hidden: bool) -> io::Result<Vec<FileEntry>> {
    let mut entries = Vec::new();
    for item in fs::read_dir(dir)? {
        let Ok(de) = item else { continue };
        let name = de.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let path = de.path();
        let sym_meta = fs::symlink_metadata(&path).ok();
        let is_symlink = sym_meta
            .as_ref()
            .is_some_and(|m| m.file_type().is_symlink());
        let meta = fs::metadata(&path).ok().or(sym_meta);
        let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let modified_secs = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        entries.push(FileEntry {
            name,
            path,
            is_dir,
            is_symlink,
            size,
            modified_secs,
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut val = bytes as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx + 1 < UNITS.len() {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else if val >= 10.0 {
        format!("{val:.0} {}", UNITS[idx])
    } else {
        format!("{val:.1} {}", UNITS[idx])
    }
}

pub fn format_relative_age(modified_secs: Option<u64>) -> String {
    let Some(secs) = modified_secs else {
        return "—".into();
    };
    let now = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(secs);
    let diff = now.saturating_sub(secs);
    if diff < 60 {
        "Just now".into()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86_400 {
        format!("{}h ago", diff / 3600)
    } else if diff < 86_400 * 30 {
        format!("{}d ago", diff / 86_400)
    } else {
        format!("{}mo ago", diff / (86_400 * 30))
    }
}

pub fn free_space_bytes(path: &Path) -> Option<u64> {
    let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut st) } == 0 {
        Some((st.f_bavail as u64).saturating_mul(st.f_frsize as u64))
    } else {
        None
    }
}

pub fn parse_mounts(text: &str) -> Vec<(String, PathBuf)> {
    let mut drives = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(dev) = parts.next() else { continue };
        let Some(mnt) = parts.next() else { continue };
        let Some(fstype) = parts.next() else { continue };
        if mnt == "/" {
            continue;
        }
        let real_dev = dev.starts_with("/dev/");
        let user_mnt = mnt.starts_with("/media/")
            || mnt.starts_with("/mnt/")
            || mnt.starts_with("/run/media/");
        let skip_fs = matches!(
            fstype,
            "proc" | "sysfs" | "devtmpfs" | "devpts" | "tmpfs" | "cgroup" | "cgroup2" | "squashfs"
        );
        if (real_dev || user_mnt) && !skip_fs && seen.insert(mnt.to_owned()) {
            let unescaped = mnt.replace("\\040", " ");
            let label = Path::new(&unescaped)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| unescaped.clone());
            drives.push((label, PathBuf::from(unescaped)));
        }
    }
    drives
}

pub fn read_mounted_drives() -> Vec<(String, PathBuf)> {
    fs::read_to_string("/proc/mounts")
        .ok()
        .map(|s| parse_mounts(&s))
        .unwrap_or_default()
}

pub fn breadcrumbs(path: &Path) -> Vec<(String, PathBuf)> {
    let mut out = vec![("/".to_owned(), PathBuf::from("/"))];
    let mut acc = PathBuf::from("/");
    for comp in path.components() {
        if let std::path::Component::Normal(name) = comp {
            acc.push(name);
            out.push((name.to_string_lossy().into_owned(), acc.clone()));
        }
    }
    out
}

pub fn validate_entry_name(name: &str) -> Result<&str, &'static str> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Name cannot be empty");
    }
    if trimmed == "." || trimmed == ".." || trimmed.contains('/') || trimmed.contains('\0') {
        return Err("Invalid name");
    }
    Ok(trimmed)
}

pub fn create_folder(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let valid = validate_entry_name(name)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let target = parent.join(valid);
    fs::create_dir(&target)?;
    Ok(target)
}

pub fn rename_entry(path: &Path, new_name: &str) -> io::Result<PathBuf> {
    let valid = validate_entry_name(new_name)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Cannot rename root"))?;
    let target = parent.join(valid);
    if target.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "Target name already exists"));
    }
    fs::rename(path, &target)?;
    Ok(target)
}

pub fn unique_copy_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "copy".into());
    let ext = path
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    let first = parent.join(format!("{stem} copy{ext}"));
    if !first.exists() {
        return first;
    }
    for n in 2..1000 {
        let candidate = parent.join(format!("{stem} copy {n}{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}-{}{ext}", std::process::id()))
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir(dst)?;
    for entry in fs::read_dir(src)? {
        let de = entry?;
        let sp = de.path();
        let dp = dst.join(de.file_name());
        if sp.is_dir() && !sp.is_symlink() {
            copy_dir_recursive(&sp, &dp)?;
        } else {
            fs::copy(&sp, &dp)?;
        }
    }
    Ok(())
}

pub fn duplicate_entry(path: &Path) -> io::Result<PathBuf> {
    let dst = unique_copy_path(path);
    if path.is_dir() {
        copy_dir_recursive(path, &dst)?;
    } else {
        fs::copy(path, &dst)?;
    }
    Ok(dst)
}

pub fn delete_entry(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

pub fn open_with_system(path: &Path) -> Result<(), String> {
    for bin in ["finn-open", "xdg-open"] {
        if let Ok(mut child) = Command::new(bin).arg(path).spawn() {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }
    }
    Err("No opener available (finn-open / xdg-open)".into())
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_breadcrumbs() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(12 * 1024 * 1024), "12 MB");
        let crumbs = breadcrumbs(Path::new("/home/alice/docs"));
        assert_eq!(crumbs.len(), 4);
        assert_eq!(crumbs[0].0, "/");
        assert_eq!(crumbs[3].1, PathBuf::from("/home/alice/docs"));
    }

    #[test]
    fn mounts_filter_pseudo_filesystems() {
        let sample = "\
proc /proc proc rw 0 0
/dev/sda1 / ext4 rw 0 0
/dev/sda2 /boot/efi vfat rw 0 0
tmpfs /run tmpfs rw 0 0
/dev/sdb1 /media/USB\\040Drive exfat rw 0 0
";
        let drives = parse_mounts(sample);
        assert_eq!(drives.len(), 2);
        assert_eq!(drives[0].0, "efi");
        assert_eq!(drives[1].0, "USB Drive");
    }

    #[test]
    fn crud_helpers_and_validation() {
        assert!(validate_entry_name("").is_err());
        assert!(validate_entry_name("../etc").is_err());
        assert!(validate_entry_name("ok.txt").is_ok());

        let base = std::env::temp_dir().join(format!("finn-files-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let sub = create_folder(&base, "Projects").unwrap();
        assert!(sub.is_dir());
        let renamed = rename_entry(&sub, "Archive").unwrap();
        assert!(renamed.is_dir());
        let dup = duplicate_entry(&renamed).unwrap();
        assert!(dup.is_dir());
        assert!(dup.file_name().unwrap().to_string_lossy().contains("copy"));
        delete_entry(&dup).unwrap();
        delete_entry(&renamed).unwrap();
        assert!(!renamed.exists());
        let _ = fs::remove_dir_all(&base);
    }
}
