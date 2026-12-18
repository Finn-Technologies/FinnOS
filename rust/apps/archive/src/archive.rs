//! Pure-Rust archive inspection, creation, and strictly guarded extraction.

use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use tar::{Archive as TarArchive, Builder as TarBuilder, EntryType};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipArchive, ZipWriter};

pub const MAX_ENTRIES: usize = 50_000;
pub const MAX_EXTRACT_BYTES: u64 = 512 * 1024 * 1024;
const COPY_BUF_LIMIT_CHUNK: u64 = 128 * 1024 * 1024;
static TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    TarGz,
    Tar,
}

impl ArchiveFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::TarGz => "TAR.GZ",
            Self::Tar => "TAR",
        }
    }

    pub fn detect(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        if name.ends_with(".zip") {
            Some(Self::Zip)
        } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            Some(Self::TarGz)
        } else if name.ends_with(".tar") {
            Some(Self::Tar)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub path: String,
    pub is_dir: bool,
    pub is_unsafe: bool,
    pub kind_label: &'static str,
    pub uncompressed_size: u64,
    pub compressed_size: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct ArchiveSummary {
    pub path: PathBuf,
    pub format: ArchiveFormat,
    pub archive_size: u64,
    pub total_uncompressed: u64,
    pub entries: Vec<ArchiveEntry>,
    pub unsafe_count: usize,
}

impl ArchiveSummary {
    /// Returns compression savings percentage (e.g. `42.5%` saved), or `None` if unavailable.
    pub fn compression_ratio_label(&self) -> String {
        if self.total_uncompressed == 0 || self.archive_size == 0 {
            return "—".into();
        }
        let ratio = (1.0 - (self.archive_size as f64 / self.total_uncompressed as f64)) * 100.0;
        if ratio >= 0.0 {
            format!("{ratio:.1}% saved")
        } else {
            format!("{:.1}% larger", -ratio)
        }
    }
}

/// Validates and normalizes an archive member path, rejecting zip-slip, absolute paths,
/// Windows drive prefixes, NUL bytes, and parent directory escapes.
pub fn validate_entry_path(raw: &str) -> io::Result<PathBuf> {
    if raw.is_empty() || raw.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Invalid archive entry path: {raw:?}"),
        ));
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Rejected absolute archive entry: {raw:?}"),
        ));
    }
    // Reject Windows drive letters like `C:\foo` or `C:/foo`.
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Rejected drive-prefixed archive entry: {raw:?}"),
        ));
    }
    let normalized = raw.replace('\\', "/");
    let mut clean = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Rejected path-traversal archive entry: {raw:?}"),
                ));
            }
        }
    }
    Ok(clean)
}

fn ensure_within_root(root: &Path, candidate: &Path) -> io::Result<()> {
    let canon_root = root.canonicalize()?;
    // Walk up until an existing ancestor is found, canonicalize it, and verify prefix.
    let mut check = candidate;
    let mut tail = Vec::new();
    while !check.exists() {
        if let Some(name) = check.file_name() {
            tail.push(name);
        }
        check = check
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Path escapes target root"))?;
    }
    let mut resolved = check.canonicalize()?;
    for seg in tail.into_iter().rev() {
        resolved.push(seg);
    }
    if !resolved.starts_with(&canon_root) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("Blocked escape outside destination: {}", candidate.display()),
        ));
    }
    Ok(())
}

/// Inspects a ZIP, TAR.GZ, or TAR archive without spawning subprocesses.
pub fn inspect_archive(path: &Path) -> io::Result<ArchiveSummary> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("Choose a regular archive file"));
    }
    let format = ArchiveFormat::detect(path).ok_or_else(|| {
        io::Error::other("Unsupported format. Open a .zip, .tar.gz, .tgz, or .tar file.")
    })?;
    let archive_size = meta.len();
    let mut entries = Vec::new();
    let mut total_uncompressed = 0u64;
    let mut unsafe_count = 0usize;

    match format {
        ArchiveFormat::Zip => {
            let file = File::open(path)?;
            let mut zip = ZipArchive::new(file)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("Invalid ZIP: {e}")))?;
            if zip.len() > MAX_ENTRIES {
                return Err(io::Error::other(format!(
                    "Archive exceeds the {MAX_ENTRIES} entry safety limit"
                )));
            }
            for i in 0..zip.len() {
                let entry = zip
                    .by_index_raw(i)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
                let raw_name = entry
                    .name()
                    .map(|s| s.into_owned())
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("Invalid entry name: {e}")))?;
                let is_symlink = entry
                    .unix_mode()
                    .is_some_and(|m| (m & 0o170000) == 0o120000);
                let bad_path = validate_entry_path(&raw_name).is_err();
                let is_unsafe = is_symlink || bad_path;
                if is_unsafe {
                    unsafe_count += 1;
                }
                let size = entry.size();
                total_uncompressed = total_uncompressed.saturating_add(size);
                entries.push(ArchiveEntry {
                    path: raw_name,
                    is_dir: entry.is_dir(),
                    is_unsafe,
                    kind_label: if is_symlink {
                        "Symlink (blocked)"
                    } else if entry.is_dir() {
                        "Folder"
                    } else if bad_path {
                        "Unsafe path"
                    } else {
                        "File"
                    },
                    uncompressed_size: size,
                    compressed_size: Some(entry.compressed_size()),
                });
            }
        }
        ArchiveFormat::TarGz | ArchiveFormat::Tar => {
            let file = File::open(path)?;
            let reader: Box<dyn Read> = match format {
                ArchiveFormat::TarGz => Box::new(GzDecoder::new(file)),
                ArchiveFormat::Tar => Box::new(file),
                ArchiveFormat::Zip => unreachable!(),
            };
            let mut tar = TarArchive::new(reader);
            for (idx, item) in tar.entries()?.enumerate() {
                if idx >= MAX_ENTRIES {
                    return Err(io::Error::other(format!(
                        "Archive exceeds the {MAX_ENTRIES} entry safety limit"
                    )));
                }
                let entry = item?;
                let etype = entry.header().entry_type();
                let raw_name = entry.path()?.to_string_lossy().to_string();
                let bad_path = validate_entry_path(&raw_name).is_err();
                let disallowed_type = matches!(
                    etype,
                    EntryType::Symlink
                        | EntryType::Link
                        | EntryType::Char
                        | EntryType::Block
                        | EntryType::Fifo
                );
                let is_unsafe = bad_path || disallowed_type;
                if is_unsafe {
                    unsafe_count += 1;
                }
                let size = entry.size();
                total_uncompressed = total_uncompressed.saturating_add(size);
                entries.push(ArchiveEntry {
                    path: raw_name,
                    is_dir: etype == EntryType::Directory,
                    is_unsafe,
                    kind_label: match etype {
                        EntryType::Directory => {
                            if bad_path { "Unsafe path" } else { "Folder" }
                        }
                        EntryType::Symlink => "Symlink (blocked)",
                        EntryType::Link => "Hardlink (blocked)",
                        EntryType::Char | EntryType::Block | EntryType::Fifo => "Special (blocked)",
                        _ => {
                            if bad_path { "Unsafe path" } else { "File" }
                        }
                    },
                    uncompressed_size: size,
                    compressed_size: None,
                });
            }
        }
    }

    Ok(ArchiveSummary {
        path: path.to_path_buf(),
        format,
        archive_size,
        total_uncompressed,
        entries,
        unsafe_count,
    })
}

#[derive(Clone, Copy, Debug)]
pub struct ExtractReport {
    pub files: usize,
    pub dirs: usize,
    pub bytes: u64,
}

fn copy_bounded(
    reader: &mut impl Read,
    writer: &mut impl Write,
    remaining_total: u64,
) -> io::Result<u64> {
    let limit = remaining_total.min(COPY_BUF_LIMIT_CHUNK);
    let mut limited = reader.take(limit.saturating_add(1));
    let copied = io::copy(&mut limited, writer)?;
    if copied > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Extraction aborted: archive exceeded safe decompression size limit",
        ));
    }
    Ok(copied)
}

/// Extracts an archive strictly inside `dest_dir`, refusing zip-slip, symlinks, hardlinks,
/// device nodes, bombs, and overwriting existing files.
pub fn extract_archive(
    archive_path: &Path,
    dest_dir: &Path,
    allow_overwrite: bool,
) -> io::Result<ExtractReport> {
    extract_archive_with_limit(archive_path, dest_dir, allow_overwrite, MAX_EXTRACT_BYTES)
}

pub fn extract_archive_with_limit(
    archive_path: &Path,
    dest_dir: &Path,
    allow_overwrite: bool,
    max_total_bytes: u64,
) -> io::Result<ExtractReport> {
    let format = ArchiveFormat::detect(archive_path)
        .ok_or_else(|| io::Error::other("Unsupported archive format"))?;
    fs::create_dir_all(dest_dir)?;
    let canon_dest = dest_dir.canonicalize()?;
    let mut report = ExtractReport {
        files: 0,
        dirs: 0,
        bytes: 0,
    };

    match format {
        ArchiveFormat::Zip => {
            let file = File::open(archive_path)?;
            let mut zip = ZipArchive::new(file)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            if zip.len() > MAX_ENTRIES {
                return Err(io::Error::other("Archive has too many entries"));
            }
            for i in 0..zip.len() {
                let mut entry = zip
                    .by_index(i)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
                let raw_name = entry
                    .name()
                    .map(|s| s.into_owned())
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("Invalid entry name: {e}")))?;
                if entry
                    .unix_mode()
                    .is_some_and(|m| (m & 0o170000) == 0o120000)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("Refusing to extract symlink: {raw_name}"),
                    ));
                }
                let rel = validate_entry_path(&raw_name)?;
                if rel.as_os_str().is_empty() {
                    continue;
                }
                let target = canon_dest.join(&rel);
                ensure_within_root(&canon_dest, &target)?;

                if entry.is_dir() {
                    fs::create_dir_all(&target)?;
                    report.dirs += 1;
                    continue;
                }
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                    ensure_within_root(&canon_dest, parent)?;
                }
                let mut out = open_output_file(&target, allow_overwrite)?;
                let remaining = max_total_bytes.saturating_sub(report.bytes);
                let written = copy_bounded(&mut entry, &mut out, remaining)?;
                report.bytes = report.bytes.saturating_add(written);
                report.files += 1;
            }
        }
        ArchiveFormat::TarGz | ArchiveFormat::Tar => {
            let file = File::open(archive_path)?;
            let reader: Box<dyn Read> = match format {
                ArchiveFormat::TarGz => Box::new(GzDecoder::new(file)),
                ArchiveFormat::Tar => Box::new(file),
                ArchiveFormat::Zip => unreachable!(),
            };
            let mut tar = TarArchive::new(reader);
            for (idx, item) in tar.entries()?.enumerate() {
                if idx >= MAX_ENTRIES {
                    return Err(io::Error::other("Archive has too many entries"));
                }
                let mut entry = item?;
                let etype = entry.header().entry_type();
                let raw = entry.path()?.to_string_lossy().to_string();
                let rel = validate_entry_path(&raw)?;
                if rel.as_os_str().is_empty() {
                    continue;
                }
                match etype {
                    EntryType::Directory => {
                        let target = canon_dest.join(&rel);
                        ensure_within_root(&canon_dest, &target)?;
                        fs::create_dir_all(&target)?;
                        report.dirs += 1;
                    }
                    EntryType::Regular | EntryType::GNULongName | EntryType::Continuous => {
                        let target = canon_dest.join(&rel);
                        ensure_within_root(&canon_dest, &target)?;
                        if let Some(parent) = target.parent() {
                            fs::create_dir_all(parent)?;
                            ensure_within_root(&canon_dest, parent)?;
                        }
                        let mut out = open_output_file(&target, allow_overwrite)?;
                        let remaining = max_total_bytes.saturating_sub(report.bytes);
                        let written = copy_bounded(&mut entry, &mut out, remaining)?;
                        report.bytes = report.bytes.saturating_add(written);
                        report.files += 1;
                    }
                    other => {
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            format!("Refusing to extract unsupported entry type ({other:?}): {raw}"),
                        ));
                    }
                }
            }
        }
    }

    Ok(report)
}

fn open_output_file(target: &Path, allow_overwrite: bool) -> io::Result<File> {
    if target.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("Refusing to write through symlink: {}", target.display()),
        ));
    }
    let mut opts = OpenOptions::new();
    opts.write(true).mode(0o644);
    if allow_overwrite {
        opts.create(true).truncate(true);
    } else {
        opts.create_new(true);
    }
    opts.open(target).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("File already exists (overwrite protected): {}", target.display()),
            )
        } else {
            e
        }
    })
}

/// Allocates a non-conflicting extraction folder alongside `archive_path`.
pub fn default_extract_here_dir(archive_path: &Path) -> io::Result<PathBuf> {
    let parent = archive_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let fname = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("extracted");
    let stem = fname
        .strip_suffix(".tar.gz")
        .or_else(|| fname.strip_suffix(".TAR.GZ"))
        .or_else(|| fname.strip_suffix(".tgz"))
        .or_else(|| fname.strip_suffix(".zip"))
        .or_else(|| fname.strip_suffix(".tar"))
        .unwrap_or(fname);
    let first = parent.join(stem);
    if !first.exists() {
        return Ok(first);
    }
    for i in 2..1000 {
        let candidate = parent.join(format!("{stem} ({i})"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err(io::Error::other("Could not allocate a unique output folder"))
}

fn temp_sibling(dest: &Path) -> io::Result<PathBuf> {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    Ok(parent.join(format!(
        ".finn-archive.{}.{nanos}.{seq}.tmp",
        std::process::id()
    )))
}

/// Recursively collects regular files and directories inside `source` without following symlinks.
fn walk_source(root: &Path, current: &Path, out: &mut Vec<(PathBuf, PathBuf, bool)>) -> io::Result<()> {
    let prefix_root = root
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(root);
    let meta = current.symlink_metadata()?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    let rel = current
        .strip_prefix(prefix_root)
        .unwrap_or(current)
        .to_path_buf();
    if meta.is_dir() {
        out.push((current.to_path_buf(), rel, true));
        let mut children: Vec<_> = fs::read_dir(current)?.collect::<io::Result<Vec<_>>>()?;
        children.sort_by_key(|e| e.file_name());
        for child in children {
            walk_source(root, &child.path(), out)?;
        }
    } else if meta.is_file() {
        out.push((current.to_path_buf(), rel, false));
    }
    Ok(())
}

/// Creates a `.zip` (deflate) or `.tar.gz` (gzip) archive atomically without overwriting
/// an existing output file or packing the archive into itself.
pub fn create_archive(source_dir: &Path, output_path: &Path) -> io::Result<()> {
    let format = ArchiveFormat::detect(output_path)
        .filter(|f| matches!(f, ArchiveFormat::Zip | ArchiveFormat::TarGz))
        .ok_or_else(|| io::Error::other("Output filename must end in .zip or .tar.gz"))?;
    let canon_source = source_dir.canonicalize()?;
    if !canon_source.is_dir() {
        return Err(io::Error::other("Select a folder to archive"));
    }
    let out_parent = output_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    if out_parent.starts_with(&canon_source) {
        return Err(io::Error::other(
            "Save the archive outside the selected folder",
        ));
    }
    if output_path.try_exists()? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Destination archive already exists — choose a new filename",
        ));
    }

    let mut items = Vec::new();
    walk_source(&canon_source, &canon_source, &mut items)?;
    let tmp = temp_sibling(output_path)?;
    let tmp_file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;

    let res = (|| -> io::Result<()> {
        match format {
            ArchiveFormat::Zip => {
                let mut writer = ZipWriter::new(tmp_file);
                let opts = SimpleFileOptions::default()
                    .compression_method(CompressionMethod::Deflated);
                for (abs, rel, is_dir) in items {
                    let name = rel.to_string_lossy().replace('\\', "/");
                    if is_dir {
                        writer
                            .add_directory(format!("{name}/"), opts)
                            .map_err(|e| io::Error::other(e.to_string()))?;
                    } else {
                        writer
                            .start_file(name, opts)
                            .map_err(|e| io::Error::other(e.to_string()))?;
                        let mut src = File::open(&abs)?;
                        io::copy(&mut src, &mut writer)?;
                    }
                }
                let finished = writer
                    .finish()
                    .map_err(|e| io::Error::other(e.to_string()))?;
                finished.sync_all()?;
            }
            ArchiveFormat::TarGz => {
                let enc = GzEncoder::new(tmp_file, Compression::default());
                let mut builder = TarBuilder::new(enc);
                builder.follow_symlinks(false);
                for (abs, rel, is_dir) in items {
                    if is_dir {
                        builder.append_dir(&rel, &abs)?;
                    } else {
                        builder.append_path_with_name(&abs, &rel)?;
                    }
                }
                let enc = builder.into_inner()?;
                let finished = enc.finish()?;
                finished.sync_all()?;
            }
            ArchiveFormat::Tar => unreachable!(),
        }
        fs::hard_link(&tmp, output_path)
    })();
    let _ = fs::remove_file(&tmp);
    res
}

/// Formats byte sizes concisely for summary cards and entry rows.
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "finn-archive-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rejects_zip_slip_and_unsafe_paths() {
        for bad in [
            "",
            "/etc/passwd",
            "\\windows\\system32",
            "../escape.txt",
            "a/../../escape.txt",
            "a\\..\\..\\escape.txt",
            "C:/evil.txt",
            "C:\\evil.txt",
            "good\0evil.txt",
        ] {
            assert!(validate_entry_path(bad).is_err(), "should reject {bad:?}");
        }
        assert_eq!(
            validate_entry_path("folder/sub/file.txt").unwrap(),
            PathBuf::from("folder/sub/file.txt")
        );
        assert_eq!(
            validate_entry_path("./safe.txt").unwrap(),
            PathBuf::from("safe.txt")
        );
    }

    #[test]
    fn zip_roundtrip_and_overwrite_protection() {
        let root = temp_dir("zip-rt");
        let src = root.join("sample");
        fs::create_dir_all(src.join("nested")).unwrap();
        fs::write(src.join("hello.txt"), "Hello FinnOS Archive!\n".repeat(20)).unwrap();
        fs::write(src.join("nested/data.json"), "{\"ok\":true}").unwrap();

        let archive = root.join("sample.zip");
        assert!(create_archive(&src, &src.join("inside.zip")).is_err());
        create_archive(&src, &archive).unwrap();
        assert!(create_archive(&src, &archive).is_err(), "must not overwrite existing archive");

        let summary = inspect_archive(&archive).unwrap();
        assert_eq!(summary.format, ArchiveFormat::Zip);
        assert_eq!(summary.unsafe_count, 0);
        assert!(summary.entries.iter().any(|e| e.path.ends_with("hello.txt")));
        assert!(summary.entries.iter().any(|e| e.path.ends_with("nested/data.json")));

        let out = root.join("extracted");
        let report = extract_archive(&archive, &out, false).unwrap();
        assert_eq!(report.files, 2);
        assert_eq!(
            fs::read_to_string(out.join("sample/nested/data.json")).unwrap(),
            "{\"ok\":true}"
        );
        // Overwrite protection rejects re-extracting without confirmation.
        assert!(extract_archive(&archive, &out, false).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn targz_roundtrip_and_symlink_block() {
        let root = temp_dir("targz-rt");
        let src = root.join("bundle");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("readme.md"), "# Bundle\nPure Rust tar.gz test").unwrap();

        let archive = root.join("bundle.tar.gz");
        create_archive(&src, &archive).unwrap();
        let summary = inspect_archive(&archive).unwrap();
        assert_eq!(summary.format, ArchiveFormat::TarGz);
        assert_eq!(summary.unsafe_count, 0);

        let out = root.join("out");
        let report = extract_archive(&archive, &out, false).unwrap();
        assert_eq!(report.files, 1);
        assert!(out.join("bundle/readme.md").is_file());

        // Craft a malicious tar.gz containing a symlink and ensure inspect flags + extract blocks.
        let evil_path = root.join("evil-link.tar.gz");
        {
            let f = File::create(&evil_path).unwrap();
            let enc = GzEncoder::new(f, Compression::fast());
            let mut b = TarBuilder::new(enc);
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            header.set_cksum();
            b.append_link(&mut header, "escape", "/etc/passwd").unwrap();
            b.into_inner().unwrap().finish().unwrap();
        }
        let evil_summary = inspect_archive(&evil_path).unwrap();
        assert_eq!(evil_summary.unsafe_count, 1);
        let evil_out = root.join("evil-out");
        assert!(extract_archive(&evil_path, &evil_out, false).is_err());
        assert!(!evil_out.join("escape").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn zip_slip_payload_rejected_on_extract() {
        let root = temp_dir("zip-slip");
        let evil_zip = root.join("slip.zip");
        {
            let f = File::create(&evil_zip).unwrap();
            let mut w = ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            w.start_file("../escaped.txt", opts).unwrap();
            w.write_all(b"pwned").unwrap();
            w.finish().unwrap();
        }
        let summary = inspect_archive(&evil_zip).unwrap();
        assert_eq!(summary.unsafe_count, 1);
        let dest = root.join("dest");
        assert!(extract_archive(&evil_zip, &dest, false).is_err());
        assert!(!root.join("escaped.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn extraction_enforces_byte_limit() {
        let root = temp_dir("limit");
        let z = root.join("big.zip");
        {
            let f = File::create(&z).unwrap();
            let mut w = ZipWriter::new(f);
            w.start_file("a.txt", SimpleFileOptions::default()).unwrap();
            w.write_all(&vec![b'A'; 4096]).unwrap();
            w.finish().unwrap();
        }
        let dest = root.join("out");
        assert!(extract_archive_with_limit(&z, &dest, false, 1024).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
