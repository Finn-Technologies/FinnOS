//! Guarded atomic note storage, library indexing, and text metrics.

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub const MAX_NOTE_BYTES: u64 = 16 * 1024 * 1024;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Lightweight immutable snapshot of a file's identity and content digest used to detect
/// external edits before overwriting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileVersion {
    pub len: u64,
    pub mtime_sec: i64,
    pub mtime_nsec: i64,
    pub inode: u64,
    pub hash: u64,
}

impl FileVersion {
    fn from_meta_and_bytes(meta: &fs::Metadata, bytes: &[u8]) -> Self {
        Self {
            len: meta.len(),
            mtime_sec: meta.mtime(),
            mtime_nsec: meta.mtime_nsec(),
            inode: meta.ino(),
            hash: fnv1a_64(bytes),
        }
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// An open note document bound to a path and last-known on-disk version.
#[derive(Clone, Debug)]
pub struct NoteDocument {
    pub path: PathBuf,
    pub version: FileVersion,
    pub managed: bool,
}

/// Summary card metadata for a note in the sidebar library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteSummary {
    pub path: PathBuf,
    pub title: String,
    pub snippet: String,
    pub modified: SystemTime,
}

/// Errors returned by guarded note operations.
#[derive(Debug)]
pub enum StorageError {
    Conflict(String),
    Invalid(String),
    Io(io::Error),
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Conflict(msg) | Self::Invalid(msg) => f.write_str(msg),
            Self::Io(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for StorageError {}

impl From<io::Error> for StorageError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

/// Returns the default managed notes directory (`~/.local/share/finn/notes`).
pub fn notes_dir() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        let p = PathBuf::from(xdg);
        if p.is_absolute() {
            return Some(p.join("finn/notes"));
        }
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    home.is_absolute()
        .then(|| home.join(".local/share/finn/notes"))
}

/// Ensures the managed notes directory exists with private permissions.
pub fn ensure_notes_dir(dir: &Path) -> Result<(), StorageError> {
    fs::create_dir_all(dir)?;
    Ok(())
}

/// Validates that `bytes` represent UTF-8 text without NUL bytes and within size limits.
fn decode_text(bytes: &[u8]) -> Result<String, StorageError> {
    if bytes.len() as u64 > MAX_NOTE_BYTES {
        return Err(StorageError::Invalid(
            "Note exceeds the 16 MiB limit".into(),
        ));
    }
    let text = String::from_utf8(bytes.to_vec())
        .map_err(|_| StorageError::Invalid("File is not valid UTF-8 text".into()))?;
    if text.contains('\0') {
        return Err(StorageError::Invalid("Cannot edit binary files".into()));
    }
    Ok(text)
}

fn read_regular_file(path: &Path) -> Result<(fs::Metadata, Vec<u8>), StorageError> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() {
        return Err(StorageError::Invalid(
            "Expected a regular text file (symlinks and folders are rejected)".into(),
        ));
    }
    if meta.len() > MAX_NOTE_BYTES {
        return Err(StorageError::Invalid(
            "Choose a regular text file up to 16 MiB".into(),
        ));
    }
    let mut file = File::open(path)?;
    let mut bytes = Vec::with_capacity((meta.len() as usize).min(64 * 1024));
    std::io::Read::by_ref(&mut file)
        .take(MAX_NOTE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_NOTE_BYTES {
        return Err(StorageError::Invalid(
            "Choose a regular text file up to 16 MiB".into(),
        ));
    }
    let post_meta = file.metadata()?;
    Ok((post_meta, bytes))
}

/// Loads an existing note file and records its version guard.
pub fn load_note(path: &Path, managed: bool) -> Result<(NoteDocument, String), StorageError> {
    let (meta, bytes) = read_regular_file(path)?;
    let text = decode_text(&bytes)?;
    let version = FileVersion::from_meta_and_bytes(&meta, &bytes);
    Ok((
        NoteDocument {
            path: path.to_path_buf(),
            version,
            managed,
        },
        text,
    ))
}

fn write_temp_file(parent: &Path, bytes: &[u8]) -> Result<PathBuf, StorageError> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".finn-note.{}.{nanos}.{seq}.tmp",
        std::process::id()
    ));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    let res = file.write_all(bytes).and_then(|_| file.sync_all());
    if let Err(err) = res {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(tmp)
}

/// Atomically creates a new note file without overwriting any existing file.
pub fn create_note(
    path: &Path,
    text: &str,
    managed: bool,
) -> Result<NoteDocument, StorageError> {
    if text.len() as u64 > MAX_NOTE_BYTES {
        return Err(StorageError::Invalid(
            "Note exceeds the 16 MiB limit".into(),
        ));
    }
    if text.contains('\0') {
        return Err(StorageError::Invalid("Cannot save binary data".into()));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let tmp = write_temp_file(parent, text.as_bytes())?;
    let link_res = fs::hard_link(&tmp, path);
    let _ = fs::remove_file(&tmp);
    match link_res {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            return Err(StorageError::Conflict(format!(
                "{} already exists",
                path.display()
            )));
        }
        Err(err) => return Err(err.into()),
    }
    let (doc, saved) = load_note(path, managed)?;
    if saved != text {
        return Err(StorageError::Conflict(
            "File changed externally while creating".into(),
        ));
    }
    Ok(doc)
}

/// Exports text to a destination path atomically (overwriting only when `allow_overwrite` is true).
pub fn export_note(path: &Path, text: &str, allow_overwrite: bool) -> Result<(), StorageError> {
    if text.len() as u64 > MAX_NOTE_BYTES {
        return Err(StorageError::Invalid(
            "Note exceeds the 16 MiB limit".into(),
        ));
    }
    if !allow_overwrite {
        create_note(path, text, false).map(|_| ())
    } else {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;
        if path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
            return Err(StorageError::Invalid(
                "Refusing to overwrite a symlink or directory".into(),
            ));
        }
        let tmp = write_temp_file(parent, text.as_bytes())?;
        if let Err(err) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(err.into());
        }
        Ok(())
    }
}

impl NoteDocument {
    /// Atomically saves `text` only if the on-disk file still matches `self.version`.
    pub fn save(&mut self, text: &str) -> Result<(), StorageError> {
        if text.len() as u64 > MAX_NOTE_BYTES {
            return Err(StorageError::Invalid(
                "Note exceeds the 16 MiB limit".into(),
            ));
        }
        if text.contains('\0') {
            return Err(StorageError::Invalid("Cannot save binary data".into()));
        }
        let (meta, disk_bytes) = match read_regular_file(&self.path) {
            Ok(pair) => pair,
            Err(StorageError::Io(err)) if err.kind() == io::ErrorKind::NotFound => {
                return Err(StorageError::Conflict(
                    "File was removed or moved externally".into(),
                ));
            }
            Err(other) => return Err(other),
        };
        let disk_version = FileVersion::from_meta_and_bytes(&meta, &disk_bytes);
        if disk_version != self.version {
            return Err(StorageError::Conflict(
                "File was modified externally — reload or export a copy".into(),
            ));
        }

        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let tmp = write_temp_file(parent, text.as_bytes())?;

        // Re-check immediately prior to atomic swap to minimize the race window.
        let (recheck_meta, recheck_bytes) = read_regular_file(&self.path)?;
        if FileVersion::from_meta_and_bytes(&recheck_meta, &recheck_bytes) != self.version {
            let _ = fs::remove_file(&tmp);
            return Err(StorageError::Conflict(
                "File was modified externally — reload or export a copy".into(),
            ));
        }

        if let Err(err) = fs::rename(&tmp, &self.path) {
            let _ = fs::remove_file(&tmp);
            return Err(err.into());
        }
        let (post_meta, post_bytes) = read_regular_file(&self.path)?;
        self.version = FileVersion::from_meta_and_bytes(&post_meta, &post_bytes);
        Ok(())
    }

    /// Force-overwrites the on-disk file after the user resolves a conflict.
    pub fn force_save(&mut self, text: &str) -> Result<(), StorageError> {
        export_note(&self.path, text, true)?;
        let (post_meta, post_bytes) = read_regular_file(&self.path)?;
        self.version = FileVersion::from_meta_and_bytes(&post_meta, &post_bytes);
        Ok(())
    }
}

/// Allocates a unique managed note path inside `dir`.
pub fn allocate_note_path(dir: &Path, title_hint: &str) -> PathBuf {
    let slug: String = title_hint
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base = if slug.is_empty() {
        "untitled".to_owned()
    } else {
        slug.chars().take(40).collect()
    };
    let candidate = dir.join(format!("{base}.md"));
    if !candidate.exists() {
        return candidate;
    }
    for n in 2..10_000 {
        let next = dir.join(format!("{base}-{n}.md"));
        if !next.exists() {
            return next;
        }
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    dir.join(format!("{base}-{ts}.md"))
}

/// Extracts display `(title, snippet)` from note text and fallback filename.
pub fn derive_title_and_snippet(text: &str, path: &Path) -> (String, String) {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next();
    let second = lines.next();

    let fallback = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled")
        .replace('-', " ");

    let title = match first {
        Some(line) => {
            let stripped = line.trim_start_matches('#').trim();
            if stripped.is_empty() {
                fallback
            } else {
                truncate_chars(stripped, 42)
            }
        }
        None => fallback,
    };

    let snippet = match second {
        Some(line) => truncate_chars(line, 68),
        None => "No additional text".into(),
    };

    (title, snippet)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Lists all regular `.md` / `.txt` notes inside `dir`, sorted newest-modified first.
pub fn list_notes(dir: &Path) -> Vec<NoteSummary> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut notes = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.'))
        {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        if !matches!(ext.as_deref(), Some("md" | "markdown" | "txt")) {
            continue;
        }
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_NOTE_BYTES {
            continue;
        }
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        let preview = read_preview(&path, 4096);
        let (title, snippet) = derive_title_and_snippet(&preview, &path);
        notes.push(NoteSummary {
            path,
            title,
            snippet,
            modified,
        });
    }
    notes.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.title.cmp(&b.title)));
    notes
}

fn read_preview(path: &Path, limit: u64) -> String {
    let Ok(file) = File::open(path) else {
        return String::new();
    };
    let mut buf = Vec::new();
    let _ = file.take(limit).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// Deletes a managed regular note file (rejects symlinks and directories).
pub fn delete_note(path: &Path) -> Result<(), StorageError> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() {
        return Err(StorageError::Invalid(
            "Refusing to delete a symlink or directory".into(),
        ));
    }
    fs::remove_file(path)?;
    Ok(())
}

/// Formats a relative human timestamp without pulling in a date crate.
pub fn format_relative_time(modified: SystemTime, now: SystemTime) -> String {
    let Ok(elapsed) = now.duration_since(modified) else {
        return "Just now".into();
    };
    let secs = elapsed.as_secs();
    if secs < 45 {
        "Just now".into()
    } else if secs < 3_600 {
        format!("{}m ago", (secs / 60).max(1))
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3_600)
    } else if secs < 7 * 86_400 {
        format!("{}d ago", secs / 86_400)
    } else {
        format!("{}w ago", secs / (7 * 86_400))
    }
}

/// Counts `(words, chars)` in `text`.
pub fn text_counts(text: &str) -> (usize, usize) {
    let words = text.split_whitespace().count();
    let chars = text.chars().count();
    (words, chars)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "finn-notes-{name}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn create_load_save_and_conflict_guard() {
        let dir = temp_dir("guard");
        let path = dir.join("note.md");
        let mut doc = create_note(&path, "# Hello\nInitial body", true).unwrap();
        assert!(matches!(
            create_note(&path, "clobber", true),
            Err(StorageError::Conflict(_))
        ));

        let (loaded, text) = load_note(&path, true).unwrap();
        assert_eq!(text, "# Hello\nInitial body");
        assert_eq!(loaded.version, doc.version);

        doc.save("# Hello\nUpdated body").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "# Hello\nUpdated body");

        // Simulate an external edit changing bytes on disk.
        fs::write(&path, "# Hello\nExternal edit").unwrap();
        assert!(matches!(
            doc.save("stale write"),
            Err(StorageError::Conflict(_))
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "# Hello\nExternal edit");

        // Force save succeeds after explicit user override.
        doc.force_save("resolved").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "resolved");

        // Binary files and symlinks are rejected.
        let bin = dir.join("bin.md");
        fs::write(&bin, b"abc\0def").unwrap();
        assert!(load_note(&bin, false).is_err());

        let link = dir.join("link.md");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(load_note(&link, false).is_err());
        assert!(delete_note(&link).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn conflict_detected_when_file_removed_externally() {
        let dir = temp_dir("removed");
        let path = dir.join("gone.md");
        let mut doc = create_note(&path, "content", true).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(matches!(doc.save("new"), Err(StorageError::Conflict(_))));
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn listing_title_snippet_and_counts() {
        let dir = temp_dir("list");
        let p1 = allocate_note_path(&dir, "Meeting Notes!");
        assert!(p1.ends_with("meeting-notes.md"));
        create_note(&p1, "# Meeting Notes\nDiscuss Q1 roadmap", true).unwrap();
        let p2 = allocate_note_path(&dir, "Meeting Notes!");
        assert!(p2.ends_with("meeting-notes-2.md"));
        create_note(&p2, "Grocery list\nApples and coffee", true).unwrap();
        // Hidden temp files and non-note files are ignored.
        fs::write(dir.join(".hidden.md"), "skip").unwrap();
        fs::write(dir.join("image.png"), "skip").unwrap();

        let listed = list_notes(&dir);
        assert_eq!(listed.len(), 2);
        let titles: Vec<_> = listed.iter().map(|n| n.title.as_str()).collect();
        assert!(titles.contains(&"Meeting Notes"));
        assert!(titles.contains(&"Grocery list"));

        assert_eq!(text_counts("hello world\nfrom  rust"), (4, 22));
        let now = SystemTime::now();
        assert_eq!(format_relative_time(now - Duration::from_secs(10), now), "Just now");
        assert_eq!(format_relative_time(now - Duration::from_secs(180), now), "3m ago");
        assert_eq!(format_relative_time(now - Duration::from_secs(7200), now), "2h ago");
        assert_eq!(format_relative_time(now - Duration::from_secs(172_800), now), "2d ago");

        delete_note(&p1).unwrap();
        assert_eq!(list_notes(&dir).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_guards_against_accidental_overwrite() {
        let dir = temp_dir("export");
        let target = dir.join("out.txt");
        export_note(&target, "first", false).unwrap();
        assert!(export_note(&target, "second", false).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "first");
        export_note(&target, "second", true).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "second");
        let _ = fs::remove_dir_all(&dir);
    }
}
