//! Keep the source file with its owner. Only nmcli parses its contents.
//! Review and confirmation run separately on worker threads.
use super::{identities, profile, terse, Status};
use crate::probe;
use rustix::{fs::OFlags, process::geteuid};
use std::{
    collections::BTreeMap,
    fs::{self, File, Metadata},
    os::unix::fs::{symlink, DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

const INVALID: &str = "Enter an absolute path to a .conf file.";
const BAD_NAME: &str = "Use 1–15 letters, numbers, dots, underscores or hyphens before .conf.";
const UNREADABLE: &str = "Choose a readable file you own. Avoid links and shared write access.";
const CHANGED: &str = "The file changed. Review it again.";
const EXISTS: &str = "A profile or device already uses this name.";
const UNAVAILABLE: &str = "Cannot prepare a private import.";
const FAILED: &str = "Import failed. Check the file and your permissions.";
const UNCONFIRMED: &str = "Import unconfirmed. Check VPN profiles before retrying.";

type Result<T> = std::result::Result<T, &'static str>;

pub(super) fn name(text: &str) -> Result<&str> {
    if !Path::new(text).is_absolute() || text.chars().any(char::is_control) {
        return Err(INVALID);
    }
    let stem = text
        .rsplit('/')
        .next()
        .and_then(|v| v.strip_suffix(".conf"))
        .ok_or(INVALID)?;
    if !(1..=15).contains(&stem.len())
        || matches!(stem, "." | "..")
        || !stem
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(BAD_NAME);
    }
    Ok(stem)
}

// A timestamp alone need not change on replacement. Check the open file
// as well as the directory entry and ignore only read access time.
#[derive(Eq, PartialEq)]
struct Source {
    device: u64,
    inode: u64,
    len: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Source {
    fn inspect(meta: Metadata) -> Result<Self> {
        if !meta.is_file() || meta.uid() != geteuid().as_raw() || meta.mode() & 0o022 != 0 {
            return Err(UNREADABLE);
        }
        if meta.len() == 0 {
            return Err("The file is empty.");
        }
        Ok(Self {
            device: meta.dev(),
            inode: meta.ino(),
            len: meta.len(),
            modified: (meta.mtime(), meta.mtime_nsec()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        })
    }

    fn at(path: &Path) -> Result<Self> {
        Self::inspect(fs::symlink_metadata(path).map_err(|_| UNREADABLE)?)
    }

    fn open(&self, path: &Path) -> Result<File> {
        if Self::at(path).as_ref() != Ok(self) {
            return Err(CHANGED);
        }
        let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY;
        let file = File::options()
            .read(true)
            .custom_flags(flags.bits() as i32)
            .open(path)
            .map_err(|_| UNREADABLE)?;
        if Self::inspect(file.metadata().map_err(|_| UNREADABLE)?).as_ref() != Ok(self) {
            return Err(CHANGED);
        }
        Ok(file)
    }
}

// nmcli derives the interface name from a filename ending in .conf.
// Give it a private alias for its own stdin. There is no temporary copy
// of the configuration or path back to the supplied filename.
struct Alias(PathBuf);

impl Alias {
    fn new(dir: &Path, name: &str) -> Result<Self> {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let meta = fs::symlink_metadata(dir).map_err(|_| UNAVAILABLE)?;
        if !dir.is_absolute()
            || !meta.is_dir()
            || meta.uid() != geteuid().as_raw()
            || meta.mode() & 0o077 != 0
        {
            return Err(UNAVAILABLE);
        }
        let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let tmp = dir.join(format!("finn-vpn-{}-{id}", std::process::id()));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&tmp)
            .map_err(|_| UNAVAILABLE)?;
        let path = tmp.join(format!("{name}.conf"));
        if symlink("/proc/self/fd/0", &path).is_err() {
            let _ = fs::remove_dir(tmp);
            return Err(UNAVAILABLE);
        }
        Ok(Self(path))
    }
}

impl Drop for Alias {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        if let Some(dir) = self.0.parent() {
            let _ = fs::remove_dir(dir);
        }
    }
}

fn connections() -> Result<BTreeMap<String, Option<Status>>> {
    identities(&probe::run("nmcli", &super::FIELDS, profile::UNAVAILABLE)?)
}

fn check_name(name: &str) -> Result<()> {
    if connections()?.contains_key(name) {
        return Err(EXISTS);
    }
    let devices = probe::run(
        "nmcli",
        &["-t", "-f", "DEVICE", "device", "status"],
        profile::UNAVAILABLE,
    )?;
    for line in devices.lines() {
        let [device] = terse(line, super::BAD)?;
        if device == name {
            return Err(EXISTS);
        }
    }
    Ok(())
}

fn verify(name: &str, reply: Option<&str>, after: &BTreeMap<String, Option<Status>>) -> Result<()> {
    let Some(reply) = reply else {
        return Err(if after.contains_key(name) {
            UNCONFIRMED
        } else {
            FAILED
        });
    };
    let Some(Some(saved)) = after.get(name) else {
        return Err(UNCONFIRMED);
    };
    // A successful exit or a name appearing in the list alone cannot
    // establish that this was our request.
    if saved.kind == "wireguard"
        && reply.trim() == format!("Connection '{name}' ({}) successfully added.", saved.uuid)
    {
        Ok(())
    } else {
        Err(UNCONFIRMED)
    }
}

pub(super) struct Review {
    pub name: String,
    path: PathBuf,
    source: Source,
}

impl Review {
    pub fn prepare(text: String) -> Result<Self> {
        if geteuid().is_root() {
            return Err(UNAVAILABLE);
        }
        let name = name(&text)?.to_owned();
        let path = PathBuf::from(text);
        let source = Source::at(&path)?;
        source.open(&path)?;
        check_name(&name)?;
        Ok(Self { name, path, source })
    }

    pub fn import(self) -> Result<()> {
        check_name(&self.name)?;
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or(UNAVAILABLE)?;
        let alias = Alias::new(Path::new(&runtime), &self.name)?;
        let input = self.source.open(&self.path)?;
        let output = probe::bytes_with_input(
            Command::new("nmcli")
                .args([
                    "--wait",
                    "15",
                    "connection",
                    "import",
                    "type",
                    "wireguard",
                    "file",
                ])
                .arg(&alias.0),
            input.into(),
            Duration::from_secs(20),
        );
        drop(alias);
        if Source::at(&self.path).as_ref() != Ok(&self.source)
            || output
                .as_ref()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::TimedOut)
        {
            return Err(UNCONFIRMED);
        }
        let after = connections().map_err(|_| UNCONFIRMED)?;
        let reply = output
            .as_deref()
            .ok()
            .and_then(|v| std::str::from_utf8(v).ok());
        verify(&self.name, reply, &after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn require_an_absolute_path_and_an_interface_filename() {
        for path in [
            "",
            "wg0.conf",
            "~/wg0.conf",
            "/wg.conf/",
            "/dir/wg.conf.bak",
            "/.conf",
            "/..conf",
            "/...conf",
            "/a\n/wg.conf",
            "/a b.conf",
            "/etc/İş.conf",
            "/abcdefghijklmnop.conf",
            "/foo:bar.conf",
        ] {
            assert!(name(path).is_err(), "{path:?}");
        }
        assert_eq!(
            name("/home/İş files/abcde-12.34_567.conf"),
            Ok("abcde-12.34_567")
        );
    }

    #[test]
    fn an_import_requires_the_returned_uuid_and_one_matching_wireguard_profile() {
        let uuid = "b33a78f4-c01a-4ef2-9296-501e21912530";
        let reply = format!("Connection 'wg' ({uuid}) successfully added.\n");
        let line = format!("wg:{uuid}:wireguard:no:");
        let after = identities(&line).unwrap();
        assert_eq!(verify("wg", Some(&reply), &after), Ok(()));
        let up = identities(&format!("wg:{uuid}:wireguard:yes:activating")).unwrap();
        assert_eq!(verify("wg", Some(&reply), &up), Ok(()));
        let missing = identities("").unwrap();
        assert_eq!(verify("wg", None, &missing), Err(FAILED));
        assert_eq!(verify("wg", None, &after), Err(UNCONFIRMED));
        for report in [
            String::new(),
            line.replace("wg:", "other:"),
            line.replace("wireguard", "vpn"),
            line.replace("530:", "532:"),
            format!("{line}\n{}", line.replace("530:", "532:")),
        ] {
            assert_eq!(
                verify("wg", Some(&reply), &identities(&report).unwrap()),
                Err(UNCONFIRMED)
            );
        }
        for unexpected in [
            String::new(),
            reply.replace("'wg'", "'other'"),
            reply.replace("530", "533"),
        ] {
            assert_eq!(verify("wg", Some(&unexpected), &after), Err(UNCONFIRMED));
        }
    }

    #[test]
    fn confirmation_rejects_replacement_shared_writers_and_special_files() {
        let dir = std::env::temp_dir().join(format!("wg-input-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("wg.conf");
        let next = dir.join("next.conf");
        // A group-writable login umask would invalidate both positive
        // fixtures before the explicit shared-writer case below.
        for file in [&path, &next] {
            File::options().write(true).create_new(true).mode(0o600).open(file).unwrap();
        }
        assert!(Source::at(&path).is_err());
        assert!(Source::at(&dir).is_err());
        fs::write(&path, b"[Interface]\n").unwrap();
        let before = Source::at(&path).unwrap();
        let held = before.open(&path).unwrap();
        fs::write(&next, b"[Interface]\n").unwrap();
        fs::rename(&next, &path).unwrap();
        assert_eq!(before.open(&path).unwrap_err(), CHANGED);
        assert_ne!(
            held.metadata().unwrap().ino(),
            fs::metadata(&path).unwrap().ino()
        );
        let before = Source::at(&path).unwrap();
        fs::write(&path, b"changed").unwrap();
        assert_eq!(before.open(&path).unwrap_err(), CHANGED);
        symlink(&path, &next).unwrap();
        assert!(Source::at(&next).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o620)).unwrap();
        assert!(Source::at(&path).is_err());
        fs::remove_file(path).unwrap();
        fs::remove_file(next).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn aliases_are_private_contain_only_the_descriptor_link_and_are_removed() {
        let dir = std::env::temp_dir().join(format!("wg-alias-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let file = {
            let alias = Alias::new(&dir, "wg0").unwrap();
            assert_eq!(alias.0.file_name().unwrap(), "wg0.conf");
            assert_eq!(
                fs::read_link(&alias.0).unwrap(),
                Path::new("/proc/self/fd/0")
            );
            assert_eq!(
                fs::metadata(alias.0.parent().unwrap()).unwrap().mode() & 0o777,
                0o700
            );
            alias.0.clone()
        };
        assert!(!file.parent().unwrap().exists());
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Alias::new(&dir, "wg0").is_err());
        fs::remove_dir(dir).unwrap();
    }
}
