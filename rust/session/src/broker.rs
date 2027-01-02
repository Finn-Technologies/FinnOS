//! Drop-in Rust replacement for the user-level `finn-session` launch broker.
//!
//! Binds `$XDG_RUNTIME_DIR/finn/session.sock` (mode `0600`), verifies
//! `SO_PEERCRED` peer UID strictly equals `geteuid()`, loads app metadata from
//! `apps.registry` and installed state from `/var/lib/finn/installed` (never
//! fabricating installed apps), and speaks the exact line-oriented IPC protocol
//! used by `src/session`.

use std::{
    collections::HashSet,
    env, fs,
    io::{self, BufRead, BufReader, Error, ErrorKind, Write},
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        io::AsRawFd,
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime},
};

use crate::{CATALOGUE, INSTALLED};

const MAX_REQUEST_BYTES: usize = 65_536;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL_MS: i32 = 200;

/// Runtime configuration for `finn-session-rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerConfig {
    pub socket_path: PathBuf,
    pub registry_path: PathBuf,
    pub installed_path: PathBuf,
}

impl BrokerConfig {
    pub fn from_env_and_args(args: &[String]) -> io::Result<Option<Self>> {
        let env_path = |key| {
            env::var_os(key)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let mut socket_path = env_path("FINN_SESSION_SOCK");
        let mut registry_path =
            env_path("FINN_REGISTRY").unwrap_or_else(|| PathBuf::from(CATALOGUE));
        let mut installed_path =
            env_path("FINN_INSTALLED").unwrap_or_else(|| PathBuf::from(INSTALLED));

        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "-h" | "--help" => {
                    println!(
                        "usage: finn-session-rs [--socket PATH] [--registry PATH] [--installed PATH]"
                    );
                    return Ok(None);
                }
                "--version" => {
                    println!("finn-session-rs {}", env!("CARGO_PKG_VERSION"));
                    return Ok(None);
                }
                "--socket" => {
                    i += 1;
                    socket_path = Some(PathBuf::from(args.get(i).ok_or_else(|| {
                        Error::new(ErrorKind::InvalidInput, "--socket requires a path")
                    })?));
                }
                "--registry" => {
                    i += 1;
                    registry_path = PathBuf::from(args.get(i).ok_or_else(|| {
                        Error::new(ErrorKind::InvalidInput, "--registry requires a path")
                    })?);
                }
                "--installed" => {
                    i += 1;
                    installed_path = PathBuf::from(args.get(i).ok_or_else(|| {
                        Error::new(ErrorKind::InvalidInput, "--installed requires a path")
                    })?);
                }
                other => {
                    return Err(Error::new(
                        ErrorKind::InvalidInput,
                        format!("unknown argument: {other}"),
                    ));
                }
            }
            i += 1;
        }

        let socket_path = match socket_path {
            Some(p) => p,
            None => {
                let dir = env_path("XDG_RUNTIME_DIR")
                    .filter(|p| p.is_absolute())
                    .ok_or_else(|| {
                        Error::new(
                            ErrorKind::NotFound,
                            "missing absolute XDG_RUNTIME_DIR or --socket / FINN_SESSION_SOCK",
                        )
                    })?;
                dir.join(env!("kSessionDirectory"))
                    .join(env!("kSessionSocket"))
            }
        };

        Ok(Some(Self {
            socket_path,
            registry_path,
            installed_path,
        }))
    }
}

/// Full catalogue entry resolved against the installed-apps marker file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerApp {
    pub id: String,
    pub installed: bool,
    pub name: String,
    pub icon: String,
    pub command: String,
    pub source: String,
    pub category: String,
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    Some(FileStamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

/// Caches registry state and reloads only when registry or installed file changes.
pub struct RegistryCache {
    registry_path: PathBuf,
    installed_path: PathBuf,
    registry_stamp: Option<FileStamp>,
    installed_stamp: Option<FileStamp>,
    apps: Vec<BrokerApp>,
}

impl RegistryCache {
    pub fn new(registry_path: PathBuf, installed_path: PathBuf) -> Self {
        Self {
            registry_path,
            installed_path,
            registry_stamp: None,
            installed_stamp: None,
            apps: Vec::new(),
        }
    }

    pub fn load_now(&mut self) -> io::Result<&[BrokerApp]> {
        let reg_stamp = file_stamp(&self.registry_path);
        let inst_stamp = file_stamp(&self.installed_path);
        if self.registry_stamp != reg_stamp || self.installed_stamp != inst_stamp || self.apps.is_empty() {
            let apps = load_apps(&self.registry_path, &self.installed_path)?;
            self.registry_stamp = reg_stamp;
            self.installed_stamp = inst_stamp;
            self.apps = apps;
        }
        Ok(&self.apps)
    }
}

/// Loads installed app IDs. Missing file honestly yields an empty set.
pub fn load_installed(path: &Path) -> io::Result<HashSet<String>> {
    match fs::read_to_string(path) {
        Ok(text) => {
            let mut ids = HashSet::new();
            for line in text.lines() {
                let trimmed = line.trim();
                if !trimmed.is_empty() && !trimmed.starts_with('#') {
                    ids.insert(trimmed.to_owned());
                }
            }
            Ok(ids)
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(HashSet::new()),
        Err(err) => Err(err),
    }
}

fn infer_native_category(id: &str) -> &'static str {
    match id {
        "settings" | "monitor" | "store" => "System",
        "terminal" => "Developer",
        "notes" | "files" => "Productivity",
        "viewer" => "Media",
        _ => "System",
    }
}

fn normalize_source(raw: Option<&str>) -> String {
    match raw.map(str::trim).unwrap_or("") {
        "" | "native" => "native",
        "flatpak" => "flatpak",
        "winget" => "winget",
        "desktop" | "linux" => "desktop",
        "windows" | "wine" => "windows",
        "macos" | "darwin" => "macos",
        "ohos" | "openharmony" => "ohos",
        "android" | "apk" => "android",
        _ => "unknown",
    }
    .to_owned()
}

/// Loads registry catalogue merged with installed state. Supports 5, 6, or 7
/// pipe-delimited columns (`id|name|icon|command|note[|source[|category]]`).
pub fn load_apps(registry_path: &Path, installed_path: &Path) -> io::Result<Vec<BrokerApp>> {
    let text = fs::read_to_string(registry_path)?;
    let installed = load_installed(installed_path)?;
    parse_apps(&text, &installed)
}

pub fn parse_apps(text: &str, installed: &HashSet<String>) -> io::Result<Vec<BrokerApp>> {
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let fields: Vec<_> = trimmed.split('|').map(str::trim).collect();
        if !(5..=7).contains(&fields.len()) || fields[0].is_empty() || fields[1].is_empty() {
            return Err(Error::new(
                ErrorKind::InvalidData,
                format!("malformed registry entry at line {}", index + 1),
            ));
        }
        if !seen.insert(fields[0]) {
            return Err(Error::new(
                ErrorKind::InvalidData,
                format!("duplicate registry id '{}' at line {}", fields[0], index + 1),
            ));
        }
        let source = normalize_source(fields.get(5).copied());
        let category = fields
            .get(6)
            .copied()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| infer_native_category(fields[0]))
            .to_owned();
        apps.push(BrokerApp {
            id: fields[0].to_owned(),
            installed: installed.contains(fields[0]),
            name: fields[1].to_owned(),
            icon: fields[2].to_owned(),
            command: fields[3].to_owned(),
            source,
            category,
            note: fields[4].to_owned(),
        });
    }
    Ok(apps)
}

/// Replaces control characters and protocol delimiters so replies stay strictly
/// line- and pipe-delimited.
pub fn sanitize_field(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_control() || c == '|' {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// Splits a registry command into `(program, args)` with basic quote handling
/// and zero shell invocation.
pub fn parse_argv(command: &str) -> io::Result<Vec<String>> {
    let mut argv = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = command.chars();

    while let Some(ch) = chars.next() {
        if ch == '\0' {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "command contains NUL byte",
            ));
        }
        match quote {
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            Some('"') => {
                if ch == '"' {
                    quote = None;
                } else if ch == '\\' {
                    let next = chars.next().ok_or_else(|| {
                        Error::new(ErrorKind::InvalidInput, "trailing escape in command")
                    })?;
                    current.push(next);
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    in_token = true;
                }
                '\\' => {
                    let next = chars.next().ok_or_else(|| {
                        Error::new(ErrorKind::InvalidInput, "trailing escape in command")
                    })?;
                    current.push(next);
                    in_token = true;
                }
                c if c.is_whitespace() => {
                    if in_token {
                        argv.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                }
                c => {
                    current.push(c);
                    in_token = true;
                }
            },
            Some(_) => unreachable!(),
        }
    }

    if quote.is_some() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "unclosed quote in command",
        ));
    }
    if in_token {
        argv.push(current);
    }
    if argv.is_empty() || argv[0].is_empty() {
        return Err(Error::new(ErrorKind::InvalidInput, "empty command"));
    }
    Ok(argv)
}

/// Strict same-user check: never grants root or other users access.
pub const fn verify_peer_uid(peer_uid: u32, expected_uid: u32) -> bool {
    peer_uid == expected_uid
}

/// Effective UID of the current broker process.
pub fn current_euid() -> u32 {
    unsafe { libc::geteuid() }
}

// The host test suite must exercise kernel credentials even without Linux SO_PEERCRED.
#[cfg(target_os = "macos")]
pub fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: stream owns a valid descriptor and both outputs live through the call.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(Error::last_os_error());
    }
    Ok(uid)
}

#[cfg(not(target_os = "macos"))]
/// Reads the kernel-authenticated peer UID via `SO_PEERCRED`.
pub fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    let mut cred = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return Err(Error::last_os_error());
    }
    if len as usize != std::mem::size_of::<libc::ucred>() {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "short SO_PEERCRED payload",
        ));
    }
    Ok(cred.uid)
}

/// Reads one newline-terminated UTF-8 request capped at `max_bytes`.
/// Returns `Ok(None)` on clean EOF before any bytes are received.
pub fn read_bounded_line(reader: &mut impl BufRead, max_bytes: usize) -> io::Result<Option<String>> {
    let mut buf = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return if buf.is_empty() {
                Ok(None)
            } else {
                Err(Error::new(
                    ErrorKind::InvalidData,
                    "unterminated request frame",
                ))
            };
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            if buf.len() + pos + 1 > max_bytes {
                return Err(Error::new(ErrorKind::InvalidData, "request frame too large"));
            }
            buf.extend_from_slice(&available[..pos]);
            reader.consume(pos + 1);
            break;
        }
        if buf.len() + available.len() >= max_bytes {
            return Err(Error::new(ErrorKind::InvalidData, "request frame too large"));
        }
        buf.extend_from_slice(available);
        let len = available.len();
        reader.consume(len);
    }
    if buf.iter().any(|&b| b == 0 || b == b'\r') {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "request contains forbidden control byte",
        ));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| Error::new(ErrorKind::InvalidData, "request is not valid UTF-8"))
}

/// Dispatches one parsed IPC line into response lines (each without trailing `\n`).
pub fn dispatch_line(
    line: &str,
    apps: &[BrokerApp],
    launcher: &dyn Fn(&BrokerApp, Option<&str>) -> io::Result<()>,
    power_runner: &dyn Fn(&str) -> io::Result<()>,
) -> Vec<String> {
    if line == "PING" {
        return vec!["OK pong".to_owned()];
    }
    if line == "APP.LIST" {
        let mut out = Vec::with_capacity(apps.len() + 1);
        out.push(format!("OK count={}", apps.len()));
        for app in apps {
            out.push(format!(
                "{}|{}|{}|{}|{}|{}|{}",
                sanitize_field(&app.id),
                u8::from(app.installed),
                sanitize_field(&app.name),
                sanitize_field(&app.icon),
                sanitize_field(&app.source),
                sanitize_field(&app.category),
                sanitize_field(&app.note),
            ));
        }
        return out;
    }
    if let Some(target) = line.strip_prefix("APP.OPEN ") {
        if target.is_empty() || target.chars().any(|c| c != '\t' && c.is_control()) {
            return vec!["ERR invalid open target".to_owned()];
        }
        let lower = target.to_ascii_lowercase();
        let launch = if apps.iter().any(|app| app.id == target && app.installed) {
            format!("APP.LAUNCH {target}")
        } else {
            let web_url = lower.starts_with("http://") || lower.starts_with("https://");
            if !web_url && [".apk", ".xapk", ".apkm", ".apks"]
                .iter()
                .any(|ext| lower.ends_with(*ext))
            {
                return vec![
                    "ERR APK installation requires the full FinnOS desktop session".to_owned(),
                ];
            }
            let handler = if web_url {
                "elaris"
            } else if [".txt", ".md"].iter().any(|ext| lower.ends_with(*ext)) {
                "notes"
            } else if [".png", ".jpg", ".jpeg", ".webp", ".svg"]
                .iter()
                .any(|ext| lower.ends_with(*ext))
            {
                "viewer"
            } else if [".zip", ".tar", ".gz", ".zst", ".xz"]
                .iter()
                .any(|ext| lower.ends_with(*ext))
            {
                "archive"
            } else {
                "files"
            };
            format!("APP.LAUNCH {handler}\t{target}")
        };
        let mut reply = dispatch_line(&launch, apps, launcher, power_runner);
        if reply.first().map(String::as_str) == Some("OK launched") {
            reply[0] = "OK opened".to_owned();
        }
        return reply;
    }
    if let Some(payload) = line.strip_prefix("APP.LAUNCH ") {
        let (id, arg) = match payload.split_once('\t') {
            Some((id, rest)) => (id, if rest.is_empty() { None } else { Some(rest) }),
            None => (payload, None),
        };
        if id.trim().is_empty()
            || id.chars().any(char::is_control)
            || arg.is_some_and(|a| a.chars().any(|c| c != '\t' && c.is_control()))
        {
            return vec!["ERR invalid launch id or argument".to_owned()];
        }
        let Some(app) = apps.iter().find(|a| a.id == id) else {
            return vec![format!("ERR unknown app: {}", sanitize_field(id))];
        };
        if !app.installed {
            return vec![format!("ERR app is not installed: {}", sanitize_field(id))];
        }
        if app.command.trim().is_empty() {
            return vec![format!("ERR app has no launch command: {}", sanitize_field(id))];
        }
        return match launcher(app, arg) {
            Ok(()) => vec!["OK launched".to_owned()],
            Err(err) => vec![format!("ERR {}", sanitize_field(&err.to_string()))],
        };
    }
    if let Some(action) = line.strip_prefix("POWER.ACTION ") {
        if !matches!(action, "suspend" | "poweroff" | "reboot") {
            return vec![format!(
                "ERR unsupported power action: {}",
                sanitize_field(action)
            )];
        }
        return match power_runner(action) {
            Ok(()) => vec!["OK done".to_owned()],
            Err(err) => vec![format!("ERR {}", sanitize_field(&err.to_string()))],
        };
    }
    vec!["ERR unknown command".to_owned()]
}

/// Spawns a registry executable detached in its own session without a shell.
pub fn spawn_app(app: &BrokerApp, arg: Option<&str>) -> io::Result<()> {
    let mut argv = parse_argv(&app.command)?;
    if let Some(extra) = arg.filter(|s| !s.is_empty()) {
        if extra.contains('\0') {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "argument contains NUL byte",
            ));
        }
        argv.push(extra.to_owned());
    }
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Put the launched app in a fresh session so broker signals/shutdown never
    // kill user windows.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    // Reap detached child asynchronously to avoid zombie accumulation.
    let _ = std::thread::Builder::new()
        .name("finn-reap".to_owned())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

fn run_sync(program: &str, args: &[&str]) -> io::Result<()> {
    let status = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::other(format!(
            "{program} exited with code {}",
            status.code().unwrap_or(-1)
        )))
    }
}

/// Executes a power transition via `systemctl --no-ask-password`, falling back
/// to `loginctl --no-ask-password`, reporting failures honestly.
pub fn run_power_action(action: &str) -> io::Result<()> {
    if !matches!(action, "suspend" | "poweroff" | "reboot") {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            format!("unsupported power action: {action}"),
        ));
    }
    match run_sync("systemctl", &["--no-ask-password", action]) {
        Ok(()) => Ok(()),
        Err(err1) => match run_sync("loginctl", &["--no-ask-password", action]) {
            Ok(()) => Ok(()),
            Err(err2) => Err(Error::other(format!("{err1}; {err2}"))),
        },
    }
}

fn request_logout(uid: u32, marker: &Path, request: &Path) -> io::Result<()> {
    let data = fs::read_to_string(marker)?;
    let (name, id) = data.split_once('\n').ok_or_else(|| Error::other("missing login"))?;
    if uid == 0 || name.is_empty() || name.len() > 32 || id != format!("{uid}\n") {
        return Err(Error::other("not the signed-in user"));
    }
    let temporary = request.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&temporary)?;
    let result = file.write_all(data.as_bytes()).and_then(|_| fs::rename(&temporary, request));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn write_replies(stream: &mut UnixStream, lines: &[String]) -> io::Result<()> {
    for line in lines {
        stream.write_all(line.as_bytes())?;
        stream.write_all(b"\n")?;
    }
    stream.flush()
}

/// SHARE.V1 FILES or SCREEN opens a chooser. FILES.GRANT passes the authenticated
/// connection to one picker. Wait for READY before sending one SCM_RIGHTS
/// message with a count byte and 1..64 readable roots. No path or destination
/// is accepted on this line. A launch reply never indicates delivery.
fn sharing_route(request: &str) -> Option<(&'static str, bool)> {
    match request {
        "SHARE.V1 FILES" => Some(("--file-sharing", false)),
        "SHARE.V1 SCREEN" => Some(("--screen-sharing", false)),
        "SHARE.V1 FILES.GRANT" => Some(("--share-grant-v1", true)),
        _ => None,
    }
}

fn share_picker(broker: &Path) -> io::Result<PathBuf> {
    let dir = broker.parent().ok_or(ErrorKind::NotFound)?;
    let picker = dir.join("finn-share-ui-native");
    // Trust the broker installation, never a caller, registry command or PATH.
    let owner = fs::metadata(broker)?.uid();
    for path in dir.ancestors().chain(std::iter::once(picker.as_path())) {
        let meta = fs::symlink_metadata(path)?;
        // The filesystem root cannot be substituted via a parent, and a
        // user namespace may report its unmapped owner as overflowuid.
        if (path.parent().is_some() && meta.uid() != owner && meta.uid() != 0)
            || meta.mode() & 0o022 != 0
        {
            return Err(ErrorKind::PermissionDenied.into());
        }
        if path == picker && (!meta.is_file() || meta.mode() & 0o111 == 0) {
            return Err(ErrorKind::PermissionDenied.into());
        }
    }
    Ok(picker)
}

// Bound outstanding chooser processes, including clients that stall after READY.
// The reaper owns its permit until the child exits, independently of socket EOF.
struct PickerSlot(&'static std::sync::atomic::AtomicUsize);

impl PickerSlot {
    fn acquire(counter: &'static std::sync::atomic::AtomicUsize) -> io::Result<Self> {
        counter
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 4).then_some(n + 1)
            })
            .map(|_| Self(counter))
            .map_err(|_| ErrorKind::WouldBlock.into())
    }
}

impl Drop for PickerSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn route_sharing(request: &str, stream: &UnixStream) -> io::Result<bool> {
    let (arg, grant) = sharing_route(request).ok_or(ErrorKind::InvalidInput)?;
    for marker in [env!("kSessionLockPath"), env!("kLogoutRequestPath")] {
        if Path::new(marker).try_exists()? {
            return Err(ErrorKind::PermissionDenied.into());
        }
    }
    static ACTIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let slot = PickerSlot::acquire(&ACTIVE)?;
    let input = if grant {
        Stdio::from(std::os::fd::OwnedFd::from(stream.try_clone()?))
    } else {
        Stdio::null()
    };
    let mut child = Command::new(share_picker(&env::current_exe()?)?)
        .arg(arg)
        .stdin(input)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let _ = std::thread::Builder::new()
        .name("share-reap".into())
        .spawn(move || {
            let _ = child.wait();
            drop(slot);
        });
    Ok(grant)
}

/// Authenticates peer UID and services one line-oriented IPC request.
pub fn handle_connection(
    mut stream: UnixStream,
    expected_uid: u32,
    cache: &mut RegistryCache,
    launcher: &dyn Fn(&BrokerApp, Option<&str>) -> io::Result<()>,
    power_runner: &dyn Fn(&str) -> io::Result<()>,
) {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));

    match peer_uid(&stream) {
        Ok(uid) if verify_peer_uid(uid, expected_uid) => {}
        _ => {
            let _ = write_replies(&mut stream, &["ERR permission denied".to_owned()]);
            let _ = stream.shutdown(std::net::Shutdown::Write);
            return;
        }
    }

    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let request = match read_bounded_line(&mut reader, MAX_REQUEST_BYTES) {
        Ok(Some(line)) => line,
        Ok(None) => return,
        Err(err) => {
            let _ = write_replies(
                &mut stream,
                &[format!("ERR {}", sanitize_field(&err.to_string()))],
            );
            return;
        }
    };

    // Only reachable after SO_PEERCRED. This authorizes presentation, never
    // automatic sending, capture or an asserted application identity.
    if request.starts_with("SHARE.") {
        let reply = match route_sharing(&request, &stream) {
            Ok(true) => return, // the picker now owns the single response
            Ok(false) => "OK launched",
            Err(_) => "ERR sharing unavailable",
        };
        let _ = write_replies(&mut stream, &[reply.to_owned()]);
        return;
    }
    // Logout must still work when the application registry cannot be loaded.
    if request == "LOGOUT" {
        let result = request_logout(expected_uid, Path::new(env!("kLoginMarkerPath")),
                                    Path::new(env!("kLogoutRequestPath")));
        let reply = if result.is_ok() { "OK logging out" } else { "ERR could not record the logout" };
        let _ = write_replies(&mut stream, &[reply.to_owned()]);
        return;
    }
    let apps = match cache.load_now() {
        Ok(apps) => apps,
        Err(err) => {
            let _ = write_replies(
                &mut stream,
                &[format!("ERR registry unavailable: {}", sanitize_field(&err.to_string()))],
            );
            return;
        }
    };
    let replies = dispatch_line(&request, apps, launcher, power_runner);
    let _ = write_replies(&mut stream, &replies);
}

/// Removes the bound socket file when the broker exits.
pub struct SocketGuard {
    path: PathBuf,
    listener: UnixListener,
    inode: (u64, u64),
}

impl SocketGuard {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn listener(&self) -> &UnixListener {
        &self.listener
    }
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        if fs::symlink_metadata(&self.path)
            .is_ok_and(|m| (m.dev(), m.ino()) == self.inode && m.file_type().is_socket())
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Binds the broker UNIX socket with mode `0600`, refusing to clobber a live
/// listener while cleaning up any stale socket file.
pub fn bind_socket(path: &Path) -> io::Result<SocketGuard> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
    }
    if let Ok(meta) = fs::symlink_metadata(path) {
        if !meta.file_type().is_socket() || meta.uid() != current_euid() {
            return Err(Error::new(ErrorKind::AlreadyExists, "unsafe socket path"));
        }
        match UnixStream::connect(path) {
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => fs::remove_file(path)?,
            Err(e) => return Err(e),
            Ok(_) => {
                return Err(Error::new(
                    ErrorKind::AlreadyExists,
                    format!("session broker already listening on {}", path.display()),
                ));
            }
        }
    }
    let listener = UnixListener::bind(path)?;
    let meta = fs::symlink_metadata(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    Ok(SocketGuard {
        path: path.to_owned(),
        listener,
        inode: (meta.dev(), meta.ino()),
    })
}

/// Runs the broker event loop until `shutdown` becomes true.
pub fn run(config: &BrokerConfig, shutdown: &AtomicBool) -> io::Result<()> {
    let guard = bind_socket(&config.socket_path)?;
    let expected_uid = current_euid();
    let mut cache = RegistryCache::new(config.registry_path.clone(), config.installed_path.clone());
    // Fail loudly at startup if the configured catalogue is unreadable/invalid.
    let _ = cache.load_now()?;

    let mut pfd = libc::pollfd {
        fd: guard.listener().as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    while !shutdown.load(Ordering::Relaxed) {
        pfd.revents = 0;
        let rc = unsafe { libc::poll(&mut pfd, 1, POLL_INTERVAL_MS) };
        if rc < 0 {
            let err = Error::last_os_error();
            if err.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if rc == 0 || (pfd.revents & libc::POLLIN) == 0 {
            continue;
        }
        loop {
            match guard.listener().accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    handle_connection(stream, expected_uid, &mut cache, &spawn_app, &run_power_action);
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::PermissionsExt,
        sync::Arc,
        thread,
        sync::atomic::AtomicUsize,
    };

    fn temp_dir(label: &str) -> PathBuf {
        // macOS supplies a long per-user TMPDIR and only 104 bytes for sun_path.
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("fs-{}-{id}-{label}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    fn write_fixture(dir: &Path, registry: &str, installed: Option<&str>) -> (PathBuf, PathBuf) {
        let reg = dir.join("apps.registry");
        let inst = dir.join("installed");
        fs::write(&reg, registry).unwrap();
        if let Some(text) = installed {
            fs::write(&inst, text).unwrap();
        }
        (reg, inst)
    }

    #[test]
    fn picker_quota_releases_on_drop() {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let mut permits: Vec<_> = (0..4).map(|_| PickerSlot::acquire(&COUNT).unwrap()).collect();
        assert!(PickerSlot::acquire(&COUNT).is_err());
        permits.pop();
        assert!(PickerSlot::acquire(&COUNT).is_ok());
    }

    #[test]
    fn sharing_is_an_exact_fixed_chooser_protocol() {
        assert_eq!(sharing_route("SHARE.V1 FILES"), Some(("--file-sharing", false)));
        assert_eq!(sharing_route("SHARE.V1 SCREEN"), Some(("--screen-sharing", false)));
        assert_eq!(sharing_route("SHARE.V1 FILES.GRANT"), Some(("--share-grant-v1", true)));
        for invalid in [
            "SHARE.V2 FILES", "SHARE.V1 FILES\t/tmp/a", "SHARE.V1 SCREEN sink",
            "SHARE.V1 FILES.GRANT --send", "SHARE.V1 CAPTURE", "SHARE.V1 SCREEN.GRANT",
        ] {
            assert!(sharing_route(invalid).is_none());
        }
    }

    #[test]
    fn peer_cred_matches_current_euid_and_rejects_mismatch() {
        let (a, _b) = UnixStream::pair().unwrap();
        let euid = current_euid();
        assert_eq!(peer_uid(&a).unwrap(), euid);
        assert!(verify_peer_uid(euid, euid));
        assert!(!verify_peer_uid(euid.wrapping_add(1), euid));
        assert!(!verify_peer_uid(0, 1000));
    }

    #[test]
    fn missing_installed_file_never_fakes_installed_apps() {
        let dir = temp_dir("missing-inst");
        let (reg, inst) = write_fixture(
            &dir,
            "alpha | Alpha | a.svg | /bin/true | Example app\n",
            None,
        );
        let apps = load_apps(&reg, &inst).unwrap();
        assert_eq!(apps.len(), 1);
        assert!(!apps[0].installed);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn socket_mode_is_0600_and_removed_on_drop() {
        let dir = temp_dir("mode");
        let sock = dir.join("session.sock");
        {
            let guard = bind_socket(&sock).unwrap();
            let mode = fs::metadata(guard.path()).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert!(!sock.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn logout_requires_the_marked_uid_and_publishes_one_complete_record() {
        let dir = temp_dir("logout");
        let marker = dir.join("marker");
        let request = dir.join("request");
        fs::write(&marker, "ada\n1000\n").unwrap();
        assert!(request_logout(1001, &marker, &request).is_err());
        assert!(!request.exists());
        request_logout(1000, &marker, &request).unwrap();
        assert_eq!(fs::read_to_string(&request).unwrap(), "ada\n1000\n");
        assert_eq!(request.metadata().unwrap().mode() & 0o777, 0o600);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn never_unlinks_an_unrelated_file_or_replacement_listener() {
        let dir = temp_dir("replacement");
        let path = dir.join("session.sock");
        fs::write(&path, "keep").unwrap();
        assert!(bind_socket(&path).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "keep");
        fs::remove_file(&path).unwrap();
        let guard = bind_socket(&path).unwrap();
        fs::remove_file(&path).unwrap();
        let replacement = bind_socket(&path).unwrap();
        drop(guard);
        assert!(UnixStream::connect(&path).is_ok());
        drop(replacement);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stale_socket_is_cleaned_up_before_bind() {
        let dir = temp_dir("stale");
        let sock = dir.join("session.sock");
        // Bind and drop a raw listener without unlinking to leave a stale socket.
        drop(UnixListener::bind(&sock).unwrap());
        assert!(sock.exists());
        let guard = bind_socket(&sock).unwrap();
        assert!(guard.path().exists());
        drop(guard);
        assert!(!sock.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn opens_preview_targets_with_the_registry_without_installing_apks() {
        let dir = temp_dir("open-targets");
        let (reg, inst) = write_fixture(
            &dir,
            "notes|Notes|notes.svg|/bin/true|Text\nelaris|Elaris|elaris.svg|/bin/true|Web\n",
            Some("notes\nelaris\n"),
        );
        let apps = load_apps(&reg, &inst).unwrap();
        let calls = std::cell::RefCell::new(Vec::new());
        let launch = |app: &BrokerApp, arg: Option<&str>| {
            calls.borrow_mut().push((app.id.clone(), arg.map(str::to_owned)));
            Ok(())
        };
        let open = |line: &str| dispatch_line(line, &apps, &launch, &|_| Ok(()));
        assert_eq!(open("APP.OPEN notes"), vec!["OK opened"]);
        assert_eq!(open("APP.OPEN /tmp/Note file.md"), vec!["OK opened"]);
        assert_eq!(open("APP.OPEN https://example.org/app.APK"), vec!["OK opened"]);
        assert_eq!(open("APP.OPEN /tmp/Note\tfile.md"), vec!["OK opened"]);
        assert!(open("APP.OPEN /tmp/file\r.md")[0].starts_with("ERR invalid"));
        assert!(open("APP.OPEN /tmp/unsigned.APK")[0].starts_with("ERR APK installation"));
        assert_eq!(calls.borrow().len(), 4);
        assert!(calls.borrow()[0].1.is_none());
        assert_eq!(calls.borrow()[1].1.as_deref(), Some("/tmp/Note file.md"));
        assert_eq!(calls.borrow()[2].0, "elaris");
        assert_eq!(calls.borrow()[2].1.as_deref(), Some("https://example.org/app.APK"));
        assert_eq!(calls.borrow()[3].1.as_deref(), Some("/tmp/Note\tfile.md"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn real_unix_stream_list_and_launch_and_rejections() {
        let dir = temp_dir("roundtrip");
        let sock = dir.join("session.sock");
        let (reg, inst) = write_fixture(
            &dir,
            "alpha | Alpha | alpha.svg | /usr/bin/env -- alpha | First app\n\
             beta | Beta | beta.svg | /usr/bin/env beta | Second app | flatpak\n\
             notes | Notes | notes.svg | /usr/bin/env notes | Text app\n",
            Some("# comment\nalpha\nnotes\n"),
        );

        let guard = bind_socket(&sock).unwrap();
        let expected_uid = current_euid();
        let launched = Arc::new(std::sync::Mutex::new(Vec::<(String, Option<String>)>::new()));
        let launched_srv = Arc::clone(&launched);
        let power_calls = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let power_srv = Arc::clone(&power_calls);
        let reg_srv = reg.clone();
        let inst_srv = inst.clone();

        let server = thread::spawn(move || {
            let mut cache = RegistryCache::new(reg_srv, inst_srv);
            let launcher = move |app: &BrokerApp, arg: Option<&str>| {
                launched_srv
                    .lock()
                    .unwrap()
                    .push((app.id.clone(), arg.map(str::to_owned)));
                Ok(())
            };
            let power = move |action: &str| {
                power_srv.lock().unwrap().push(action.to_owned());
                if action == "suspend" {
                    Ok(())
                } else {
                    Err(Error::other("polkit denied"))
                }
            };
            // Serve 14 requests from test client below.
            for _ in 0..14 {
                loop {
                    match guard.listener().accept() {
                        Ok((stream, _)) => {
                            let _ = stream.set_nonblocking(false);
                            handle_connection(stream, expected_uid, &mut cache, &launcher, &power);
                            break;
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(e) => panic!("{e}"),
                    }
                }
            }
        });

        let send_all = |payload: &[u8]| -> String {
            let mut s = UnixStream::connect(&sock).unwrap();
            s.write_all(payload).unwrap();
            s.shutdown(std::net::Shutdown::Write).unwrap();
            let mut out = String::new();
            std::io::Read::read_to_string(&mut s, &mut out).unwrap();
            out
        };

        // 1. APP.LIST parses cleanly through client snapshot()
        let list_reply = send_all(b"APP.LIST\n");
        let apps = crate::snapshot(list_reply.as_bytes()).unwrap();
        assert_eq!(apps.len(), 3);
        assert!(apps[0].installed);
        assert!(!apps[1].installed);
        assert_eq!(apps[1].source, "flatpak");

        // 2. Installed app launch with shell metacharacters passes raw arg safely
        assert_eq!(
            send_all(b"APP.LAUNCH alpha\tfoo; touch /tmp/never\n"),
            "OK launched\n"
        );
        // 3. Uninstalled app launch refused
        assert!(send_all(b"APP.LAUNCH beta\n").starts_with("ERR app is not installed:"));
        // 4. Unknown app launch refused
        assert!(send_all(b"APP.LAUNCH ghost\n").starts_with("ERR unknown app:"));
        // 5. PING
        assert_eq!(send_all(b"PING\n"), "OK pong\n");
        // 6. POWER.ACTION ok + honest failure + unsupported
        assert_eq!(send_all(b"POWER.ACTION suspend\n"), "OK done\n");
        assert_eq!(send_all(b"POWER.ACTION reboot\n"), "ERR polkit denied\n");
        assert!(send_all(b"POWER.ACTION hibernate\n").starts_with("ERR unsupported power action:"));
        // 7. Malformed frames: unterminated, embedded NUL, unknown verb
        assert!(send_all(b"APP.LIST").starts_with("ERR unterminated"));
        assert!(send_all(b"APP.LAUNCH a\0b\n").starts_with("ERR request contains"));
        assert_eq!(send_all(b"NOPE\n"), "ERR unknown command\n");
        assert_eq!(send_all(b"APP.OPEN alpha\n"), "OK opened\n");
        assert_eq!(send_all(b"APP.OPEN /tmp/notes file.txt\n"), "OK opened\n");
        assert!(send_all(b"APP.OPEN /tmp/file.apk\n").starts_with("ERR APK installation"));

        server.join().unwrap();
        assert_eq!(
            *launched.lock().unwrap(),
            vec![
                ("alpha".to_owned(), Some("foo; touch /tmp/never".to_owned())),
                ("alpha".to_owned(), None),
                ("notes".to_owned(), Some("/tmp/notes file.txt".to_owned())),
            ]
        );
        assert_eq!(
            *power_calls.lock().unwrap(),
            vec!["suspend".to_owned(), "reboot".to_owned()]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn peer_uid_mismatch_is_rejected_before_reading() {
        let dir = temp_dir("uid-reject");
        let sock = dir.join("session.sock");
        let (reg, inst) = write_fixture(&dir, "a|A|a.svg|/bin/true|note\n", Some("a\n"));
        let guard = bind_socket(&sock).unwrap();
        let wrong_uid = current_euid().wrapping_add(1);
        let srv = thread::spawn(move || {
            let mut cache = RegistryCache::new(reg, inst);
            let stream = loop {
                match guard.listener().accept() {
                    Ok((s, _)) => break s,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(e) => panic!("{e}"),
                }
            };
            let _ = stream.set_nonblocking(false);
            handle_connection(
                stream,
                wrong_uid,
                &mut cache,
                &|_, _| panic!("must not launch"),
                &|_| panic!("must not run power"),
            );
        });
        // A rejected peer must receive a denial without sending a single byte.
        // Writing here races the broker closing the connection after denial.
        let s = UnixStream::connect(&sock).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut out = String::new();
        BufReader::new(s).read_line(&mut out).unwrap();
        srv.join().unwrap();
        assert_eq!(out, "ERR permission denied\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn oversized_and_cr_frames_rejected() {
        let big = vec![b'a'; MAX_REQUEST_BYTES + 16];
        assert!(read_bounded_line(&mut big.as_slice(), MAX_REQUEST_BYTES).is_err());
        assert!(read_bounded_line(&mut b"PING\r\n".as_slice(), MAX_REQUEST_BYTES).is_err());
        assert_eq!(read_bounded_line(&mut b"".as_slice(), MAX_REQUEST_BYTES).unwrap(), None);
        assert_eq!(
            read_bounded_line(&mut b"PING\n".as_slice(), MAX_REQUEST_BYTES).unwrap(),
            Some("PING".to_owned())
        );
    }

    #[test]
    fn argv_parser_handles_quotes_without_shell() {
        assert_eq!(
            parse_argv("/usr/bin/app \"hello world\" 'a;b' plain").unwrap(),
            vec!["/usr/bin/app", "hello world", "a;b", "plain"]
        );
        assert!(parse_argv("").is_err());
        assert!(parse_argv("/bin/app 'unclosed").is_err());
        assert!(parse_argv("/bin/app\0evil").is_err());
    }

    #[test]
    fn shutdown_flag_exits_run_cleanly_and_removes_socket() {
        let dir = temp_dir("shutdown");
        let sock = dir.join("session.sock");
        let (reg, inst) = write_fixture(&dir, "a|A|a.svg|/bin/true|note\n", None);
        let cfg = BrokerConfig {
            socket_path: sock.clone(),
            registry_path: reg,
            installed_path: inst,
        };
        let shutdown = Arc::new(AtomicBool::new(false));
        let shutdown_bg = Arc::clone(&shutdown);
        let handle = thread::spawn(move || run(&cfg, &shutdown_bg));
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(sock.exists());
        shutdown.store(true, Ordering::Relaxed);
        handle.join().unwrap().unwrap();
        assert!(!sock.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
