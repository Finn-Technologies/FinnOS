//! The marker is the compositor's authority for the signed-in UID. Publish
//! it last and revoke it before returning to the greeter.
pub mod commands;
pub mod directory;
use finn_system::accounts::{
    account_offered_to_greeter, is_valid_username, list_accounts, Account, AccountPolicy,
};
use finn_system::login_protocol::parse_marker;
use std::{
    ffi::{CStr, CString},
    fs::{self, File, OpenOptions, Permissions},
    io::{self, ErrorKind, Read, Write},
    os::unix::{
        fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        io::AsRawFd,
    },
    path::{Path, PathBuf},
    process::Command,
    thread::sleep,
    time::Duration,
};

const MARKER: &str = env!("kLoginMarkerPath");
const REQUEST: &str = env!("kLogoutRequestPath");
const UNITS: [&str; 4] = [
    "finn-session",
    "finn-user-runtime",
    "finn-shell",
    "finn-wallpaper",
];

fn systemctl(args: &[&str]) -> io::Result<()> {
    if Command::new("/usr/bin/systemctl")
        .args(args)
        .status()?
        .success()
    {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "systemctl {} failed",
            args.join(" ")
        )))
    }
}

fn remove(path: impl AsRef<Path>) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn atomic(path: &Path, data: &str) -> io::Result<()> {
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temp)?;
    let result = (|| {
        file.write_all(data.as_bytes())?;
        file.set_permissions(Permissions::from_mode(0o644))?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = remove(temp);
    }
    result
}

fn unit_dir(unit: &str) -> PathBuf {
    Path::new(env!("kSystemdUnitDir")).join(format!("{unit}.service.d"))
}

fn valid_home(home: &str) -> bool {
    home.starts_with('/')
        && home.len() > 1
        && home
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/_-.".contains(&c))
        && !home.split('/').any(|p| matches!(p, "." | ".."))
}

pub fn supported(user: &Account) -> bool {
    account_offered_to_greeter(user)
        && is_valid_username(&user.username)
        && valid_home(&user.home)
        && user.uid != 0
        && user.gid != 0
        && AccountPolicy::default()
            .allowed_shells
            .contains(&user.shell)
}

pub fn confirm(user: &Account) -> io::Result<()> {
    let policy = AccountPolicy::default();
    let current = list_accounts(&policy, "");
    if !current.error.is_empty()
        || !supported(user)
        || !current.accounts.iter().any(|a| {
            a.username == user.username
                && a.uid == user.uid
                && a.gid == user.gid
                && a.home == user.home
                && a.shell == user.shell
                && account_offered_to_greeter(a)
        })
    {
        return Err(io::Error::other("account changed or unsupported"));
    }
    let name = CString::new(user.username.as_bytes())?;
    // The daemon is single threaded; compare before the next NSS call.
    unsafe {
        let entry = libc::getpwnam(name.as_ptr())
            .as_ref()
            .ok_or_else(|| io::Error::other("NSS account missing"))?;
        if entry.pw_uid != user.uid
            || entry.pw_gid != user.gid
            || entry.pw_dir.is_null()
            || CStr::from_ptr(entry.pw_dir).to_bytes() != user.home.as_bytes()
            || entry.pw_shell.is_null()
            || CStr::from_ptr(entry.pw_shell).to_bytes() != user.shell.as_bytes()
            || entry.pw_name.is_null()
            || CStr::from_ptr(entry.pw_name) != name.as_c_str()
        {
            return Err(io::Error::other("NSS account mismatch"));
        }
    }
    Ok(())
}

fn publish(user: &Account, directory: bool, cache: Option<&str>) -> io::Result<()> {
    let (uid, gid, name, home) = (user.uid, user.gid, &user.username, &user.home);
    let body = format!("[Unit]\nAfter=user-runtime-dir@{uid}.service\nWants=user-runtime-dir@{uid}.service\n\n\
        [Service]\nUser={name}\nGroup={gid}\nSupplementaryGroups=finn\nWorkingDirectory={home}\n\
        Environment=HOME={home}\nEnvironment=USER={name}\nEnvironment=LOGNAME={name}\nEnvironment=XDG_RUNTIME_DIR=/run/user/{uid}\n");
    for unit in UNITS {
        let dir = unit_dir(unit);
        match fs::create_dir(&dir) {
            Ok(()) => fs::set_permissions(&dir, Permissions::from_mode(0o755))?,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e),
        }
        let meta = dir.symlink_metadata()?;
        if !meta.is_dir() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
            return Err(io::Error::other("unsafe unit directory"));
        }
        let mut unit_body = body.clone();
        if directory && unit == "finn-shell" {
            unit_body.push_str(&format!(
                "Environment=FINN_DIRECTORY_SESSION={name}:{uid}:{gid}\n"
            ));
        }
        if unit == "finn-session" {
            if let Some(name) = cache {
                unit_body.push_str(&format!("ExecStopPost=-/usr/bin/kdestroy -c {name}\n"));
            }
        }
        atomic(&dir.join("10-login-user.conf"), &unit_body)?;
        remove(dir.join("10-oobe-user.conf"))?;
    }
    atomic(Path::new(MARKER), &format!("{name}\n{uid}\n"))
}

fn clear_lock() -> io::Result<()> {
    for path in [
        env!("kLockRequestPath"),
        env!("kSessionLockPath"),
        env!("kUnlockRequestPath"),
    ] {
        remove(path)?;
    }
    // The state directory is group writable. Never truncate an existing inode.
    let path = Path::new(env!("kUnlockRequestPath"));
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .write_all(b"1")?;
    for _ in 0..40 {
        if !path.try_exists()? {
            return Ok(());
        }
        sleep(Duration::from_millis(50));
    }
    Err(io::Error::other(
        "compositor did not consume unlock request",
    ))
}

fn runtime_ready(dir: &Path, uid: u32) -> bool {
    let owned = |p: &Path| p.symlink_metadata().ok().filter(|m| m.uid() == uid);
    owned(dir).is_some_and(|m| m.is_dir() && m.mode() & 0o777 == 0o700)
        && owned(&dir.join("bus")).is_some_and(|m| m.file_type().is_socket())
        && owned(&dir.join(env!("kSessionDirectory"))).is_some_and(|m| m.is_dir())
        && owned(
            &dir.join(env!("kSessionDirectory"))
                .join(env!("kSessionSocket")),
        )
        .is_some_and(|m| m.file_type().is_socket() && m.mode() & 0o777 == 0o600)
}

fn launch(user: &Account, directory: bool, cache: Option<&str>) -> io::Result<()> {
    publish(user, directory, cache)?;
    clear_lock()?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["restart", "finn-user-runtime", "finn-session"])?;
    systemctl(&[
        "is-active",
        "--quiet",
        &format!("user@{}.service", user.uid),
    ])?;
    let dir = PathBuf::from(format!("/run/user/{}", user.uid));
    for _ in 0..100 {
        if runtime_ready(&dir, user.uid) {
            systemctl(&["restart", "finn-shell", "finn-wallpaper"])?;
            for unit in UNITS {
                systemctl(&["is-active", "--quiet", unit])?;
            }
            return Ok(());
        }
        sleep(Duration::from_millis(50));
    }
    Err(io::Error::other("session bus or broker unavailable"))
}

fn cleanup() -> io::Result<()> {
    let mut result = remove(MARKER);
    for unit in UNITS {
        let dir = unit_dir(unit);
        let removed = match dir.symlink_metadata() {
            Ok(m) if m.is_dir() && m.uid() == 0 && m.mode() & 0o022 == 0 => {
                remove(dir.join("10-login-user.conf"))
            }
            Ok(_) => Err(io::Error::other("unsafe unit directory")),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
        result = result.and(removed);
    }
    result.and(systemctl(&["daemon-reload"]))
}

fn stop() -> io::Result<()> {
    systemctl(&["stop", "finn-shell", "finn-wallpaper"]).and(systemctl(&[
        "stop",
        "finn-session",
        "finn-user-runtime",
    ]))
}

pub fn greeter(show: bool) {
    if let Err(e) = systemctl(&[if show { "start" } else { "stop" }, "finn-greeter"]) {
        eprintln!("finn-login-auth: {e}");
    }
}

fn marker() -> io::Result<Option<(String, u32)>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(MARKER)
    {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o022 != 0 || meta.len() > 256 {
        return Err(io::Error::other("unsafe login marker"));
    }
    let mut text = String::new();
    file.take(257).read_to_string(&mut text)?;
    let pair = parse_marker(&text)
        .filter(|(name, uid)| {
            *uid != 0 && is_valid_username(name) && text == format!("{name}\n{uid}\n")
        })
        .ok_or_else(|| io::Error::other("invalid marker"))?;
    Ok(Some(pair))
}

// Serialize command-line logout with daemon requests, including across reloads.
fn lock() -> io::Result<File> {
    let dir = File::open(Path::new(MARKER).parent().unwrap())?;
    if unsafe { libc::flock(dir.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(dir)
}

pub fn active() -> io::Result<bool> {
    let _guard = lock()?;
    let Some((name, _)) = marker()? else {
        return Ok(false);
    };
    let status = Command::new("/usr/bin/systemctl")
        .args(["is-active", "--quiet", "finn-session"])
        .status()?;
    if status.code() != Some(3) {
        return Ok(true);
    }
    let state = Command::new("/usr/bin/loginctl")
        .args(["show-user", &name, "-p", "State"])
        .output()?;
    if state.stdout == b"State=active\n" {
        return Ok(true);
    }
    stop().and(cleanup())?;
    Ok(false)
}

pub fn start(user: &Account, directory: bool, cache: Option<&str>) -> io::Result<()> {
    let _guard = lock()?;
    if marker()?.is_some() || !Path::new(env!("kSystemOobeCompletePath")).try_exists()? {
        return Err(io::Error::other("desktop unavailable"));
    }
    if directory {
        directory::confirm(user)?;
    } else {
        confirm(user)?;
    }
    launch_or_rollback(user, directory, cache)
}

// The caller holds the session lock and has confirmed the account.
fn launch_or_rollback(user: &Account, directory: bool, cache: Option<&str>) -> io::Result<()> {
    if let Err(e) = launch(user, directory, cache) {
        if let Err(rollback) = stop().and(cleanup()) {
            eprintln!("finn-login-auth: rollback: {rollback}");
        }
        return Err(e);
    }
    Ok(())
}

pub fn logout(request: Option<(u32, &[u8])>) -> io::Result<()> {
    let _guard = lock()?;
    let (name, uid) = marker()?.ok_or_else(|| io::Error::other("no active login"))?;
    if let Some((owner, data)) = request {
        if owner != uid || data != format!("{name}\n{uid}\n").as_bytes() {
            return Err(io::Error::other("logout request mismatch"));
        }
    }
    let stopped = stop();
    let terminated = Command::new("/usr/bin/loginctl")
        .args(["terminate-user", &uid.to_string()])
        .status()
        .and_then(|s| {
            if s.success() {
                Ok(())
            } else {
                Err(io::Error::other("terminate-user failed"))
            }
        });
    let result = stopped.and(terminated).and(clear_lock()).and(cleanup());
    greeter(true);
    result
}

pub fn poll_logout() -> io::Result<()> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(REQUEST)
    {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    let meta = file.metadata()?;
    let current = fs::symlink_metadata(REQUEST)?;
    if current.ino() != meta.ino() || current.dev() != meta.dev() {
        return Ok(());
    }
    remove(REQUEST)?;
    if !meta.is_file() || meta.len() > 256 {
        return Err(io::Error::other("invalid logout request"));
    }
    let mut data = Vec::new();
    file.take(257).read_to_end(&mut data)?;
    logout(Some((meta.uid(), &data)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn home_is_one_literal_systemd_value() {
        assert!(valid_home("/home/ada-l"));
        for value in [
            "",
            "/",
            "../home",
            "/home/../root",
            "/home/%u",
            "/home/x\nUser=root",
            "/home/a b",
        ] {
            assert!(!valid_home(value));
        }
    }
}
