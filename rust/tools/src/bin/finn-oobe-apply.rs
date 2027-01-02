//! Opt-in, root-only first boot for a new local administrator.
use finn_system::accounts::{is_valid_username, AccountPolicy};
use finn_system::login_protocol::{Reply, LOGIN_SOCKET_PATH};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        fs::{symlink, MetadataExt, OpenOptionsExt},
        io::AsRawFd,
        net::UnixStream,
    },
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::Duration,
};

const DONE: &str = env!("kSystemOobeCompletePath");
const PRIMARY: &str = env!("kPrimaryUserPath");
const SETTINGS: &str = env!("kSettingsPath");
const LIMIT: usize = 8192;
type Result<T> = io::Result<T>;

fn require(ok: bool, error: &'static str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other(error))
    }
}

struct Request<'a>(BTreeMap<&'a str, &'a str>);

impl<'a> Request<'a> {
    fn parse(text: &'a str) -> Result<Self> {
        require(text.len() <= LIMIT, "request too large")?;
        let mut fields = BTreeMap::new();
        for line in text
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let (key, val) = line
                .split_once('=')
                .ok_or_else(|| io::Error::other("malformed field"))?;
            require(!val.chars().any(char::is_control), "control character")?;
            let token = |extra: &str| {
                val.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || extra.as_bytes().contains(&c))
            };
            let valid = match key {
                "username" => is_valid_username(val) && !matches!(val, "root" | "finn" | "greeter"),
                "password" => (8..=512).contains(&val.len()) && !val.trim().is_empty(),
                "full_name" => val.len() <= 128 && !val.contains([':', ',', ';']),
                "hostname" => {
                    (1..=63).contains(&val.len())
                        && token("-")
                        && !val.starts_with('-')
                        && !val.ends_with('-')
                        && val == val.to_ascii_lowercase()
                }
                "locale" => val.len() <= 48 && token("_.-"),
                "timezone" => val.len() <= 128 && token("_+-/") && !val.starts_with('/'),
                "region" => val.len() <= 128,
                "kb_layout" => {
                    (1..=16).contains(&val.len()) && token("_-") && !val.starts_with('-')
                }
                "kb_variant" | "avatar_color" => val.len() <= 24 && token("_-#"),
                "dark" | "screen_zoom_enabled" => matches!(val, "0" | "1"),
                _ => false,
            };
            require(
                valid && fields.insert(key, val).is_none(),
                "invalid or duplicate field",
            )?;
        }
        require(
            fields.contains_key("username") && fields.contains_key("password"),
            "explicit administrator credentials required",
        )?;
        for (key, default) in [
            ("hostname", "finnos"),
            ("full_name", ""),
            ("locale", ""),
            ("timezone", ""),
            ("kb_layout", "us"),
            ("kb_variant", ""),
            ("avatar_color", "blue"),
            ("dark", "0"),
        ] {
            fields.entry(key).or_insert(default);
        }
        Ok(Self(fields))
    }

    fn settings(&self, old: &str) -> String {
        let keys = [
            "kb_layout",
            "kb_variant",
            "dark",
            "avatar_color",
            "screen_zoom_enabled",
        ];
        let mut output = String::new();
        for line in old.lines() {
            if !line
                .split_once('=')
                .is_some_and(|(k, _)| keys.contains(&k) && self.0.contains_key(k))
            {
                output.push_str(line);
                output.push('\n');
            }
        }
        for key in keys {
            if let Some(value) = self.0.get(key).filter(|v| !v.is_empty()) {
                output.push_str(&format!("{key}={value}\n"));
            }
        }
        output
    }
}

fn command(program: &str, args: &[&str]) -> Command {
    let mut cmd = Command::new(format!("/usr/bin/{program}"));
    cmd.env_clear()
        .env("PATH", "/usr/bin")
        .env("LC_ALL", "C")
        .args(args)
        .stdin(Stdio::null());
    cmd
}

fn run(program: &str, args: &[&str]) -> Result<()> {
    require(
        command(program, args).status()?.success(),
        "system command failed",
    )
}

fn send(program: &str, args: &[&str], data: &[&str]) -> Result<()> {
    let mut child = command(program, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let written = data.iter().try_for_each(|s| input.write_all(s.as_bytes()));
    drop(input);
    let status = child.wait()?;
    written?;
    require(status.success(), "account initialization failed")
}

fn present(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

// Keep the original inodes (including symlinks, modes and ownership) until
// the completion marker has been published. Never follow a target to write it.
#[derive(Default)]
struct Changes {
    files: Vec<(PathBuf, Option<PathBuf>)>,
    created: Option<String>,
    generated_locale: Option<PathBuf>,
}

// Only catalogue-style UTF-8 locales map to a system source and destination.
fn locale_source(locale: &str) -> Option<&str> {
    let source = locale.strip_suffix(".UTF-8")?;
    let (language, country) = source.split_once('_')?;
    ((2..=3).contains(&language.len())
        && language.bytes().all(|c| c.is_ascii_lowercase())
        && country.len() == 2
        && country.bytes().all(|c| c.is_ascii_uppercase()))
    .then_some(source)
}

fn installed_locale(locale: &str) -> Result<bool> {
    let locales = command("locale", &["-a"]).output()?;
    require(locales.status.success(), "cannot list installed locales")?;
    let normalize = |s: &str| s.to_ascii_lowercase().replace('-', "");
    Ok(String::from_utf8_lossy(&locales.stdout)
        .lines()
        .any(|l| normalize(l) == normalize(locale)))
}

impl Changes {
    fn save(&mut self, path: &Path) -> Result<()> {
        let old = if present(path)? {
            let meta = path.symlink_metadata()?;
            require(
                meta.is_file() || meta.is_symlink(),
                "invalid configuration target",
            )?;
            let backup = path.with_file_name(format!(
                ".finn-old-{}-{}",
                std::process::id(),
                self.files.len()
            ));
            fs::hard_link(path, &backup)?;
            Some(backup)
        } else {
            None
        };
        self.files.push((path.to_owned(), old));
        Ok(())
    }

    fn put(&mut self, name: &str, value: &str, mode: u32) -> Result<()> {
        let path = Path::new(name);
        let tmp = path.with_file_name(format!(".finn-new-{}", std::process::id()));
        self.save(path)?;
        let result = if mode == 0 {
            symlink(value, &tmp)?;
            fs::rename(&tmp, path)
        } else {
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(mode)
                .open(&tmp)?;
            file.write_all(value.as_bytes())
                .and_then(|_| file.sync_all())
                .and_then(|_| fs::rename(&tmp, path))
        };
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }

    fn finish(self, success: bool) -> Result<()> {
        let mut result = Ok(());
        for (path, backup) in self.files.into_iter().rev() {
            let action = match (backup, success) {
                (Some(old), true) => fs::remove_file(old),
                (Some(old), false) => {
                    // A failed replace may have left two links to the same inode.
                    fs::rename(&old, &path).and_then(|_| {
                        if present(&old)? {
                            fs::remove_file(old)
                        } else {
                            Ok(())
                        }
                    })
                }
                (None, false) if present(&path).unwrap_or(true) => fs::remove_file(path),
                _ => Ok(()),
            };
            result = result.and(action);
        }
        if !success {
            if let Some(name) = self.created {
                result = result.and(run("userdel", &["-r", &name]));
            }
            if let Some(dir) = self.generated_locale {
                result = result.and(fs::remove_dir_all(dir));
            }
        }
        result
    }

    fn prepare_locale(&mut self, locale: &str) -> Result<()> {
        if locale.is_empty() || installed_locale(locale)? {
            return Ok(());
        }
        let source = locale_source(locale).ok_or_else(|| io::Error::other("unsupported locale"))?;
        require(
            Path::new("/usr/share/i18n/locales").join(source).is_file(),
            "missing locale definition",
        )?;
        // Keep the shared archive untouched. A failed setup may remove only
        // the standalone directory created by this invocation.
        let target = Path::new("/usr/lib/locale").join(format!("{source}.utf8"));
        fs::create_dir(&target)?;
        self.generated_locale = Some(target.clone());
        run(
            "localedef",
            &[
                "--no-archive",
                "--no-hard-links",
                "-i",
                source,
                "-f",
                "UTF-8",
                target.to_str().unwrap(),
            ],
        )?;
        require(installed_locale(locale)?, "locale generation failed")
    }

    fn apply(&mut self, request: &Request) -> Result<()> {
        let f = &request.0;
        let (user, host, locale, zone) = (f["username"], f["hostname"], f["locale"], f["timezone"]);
        let home = format!("/home/{user}");
        require(
            !present(Path::new(&home))?
                && command("getent", &["passwd", user]).output()?.status.code() == Some(2),
            "administrator must be a new account",
        )?;
        if !zone.is_empty() {
            let path = Path::new("/usr/share/zoneinfo").join(zone);
            let mut magic = [0; 4];
            File::open(path)?.read_exact(&mut magic)?;
            require(&magic == b"TZif", "unknown timezone")?;
        }
        self.prepare_locale(locale)?;
        let settings = request.settings(&if present(Path::new(SETTINGS))? {
            fs::read_to_string(SETTINGS)?
        } else {
            String::new()
        });
        let policy = AccountPolicy::default();
        let mut groups = vec![policy.admin_group.as_str()];
        for group in &policy.base_groups {
            if command("getent", &["group", group])
                .output()?
                .status
                .success()
            {
                groups.push(group);
            }
        }
        require(groups.contains(&"finn"), "missing desktop group")?;
        run(
            "useradd",
            &[
                "-m",
                "-d",
                &home,
                "-G",
                &groups.join(","),
                "-s",
                "/bin/bash",
                "-c",
                f["full_name"],
                user,
            ],
        )?;
        self.created = Some(user.to_owned());
        let uid = command("id", &["-u", user]).output()?;
        require(
            uid.status.success()
                && String::from_utf8_lossy(&uid.stdout)
                    .trim()
                    .parse::<u32>()
                    .is_ok_and(|id| (policy.local_uid_min..=policy.local_uid_max).contains(&id)),
            "outside local UID range",
        )?;
        // Home contents may originate in /etc/skel. Only the account writes them.
        let dirs = [
            "Desktop",
            "Documents",
            "Downloads",
            "Music",
            "Pictures",
            "Videos",
            "Public",
            "Templates",
            ".config/finn",
        ];
        let mut xdg = String::new();
        for dir in dirs {
            run(
                "runuser",
                &[
                    "-u",
                    user,
                    "--",
                    "/usr/bin/mkdir",
                    "-p",
                    &format!("{home}/{dir}"),
                ],
            )?;
            if !dir.starts_with('.') {
                let key = if dir == "Public" {
                    "PUBLICSHARE".into()
                } else {
                    dir.to_ascii_uppercase()
                };
                xdg.push_str(&format!("XDG_{key}_DIR=\"$HOME/{dir}\"\n"));
            }
        }
        let write = |rel: &str, value: &str| {
            send(
                "runuser",
                &["-u", user, "--", "/usr/bin/tee", &format!("{home}/{rel}")],
                &[value],
            )
        };
        write(".config/user-dirs.dirs", &xdg)?;
        write(env!("kUserSettingsRel"), &settings)?;
        write(".config/finn/account.conf",&format!("username={user}\nfull_name={}\nhostname={host}\navatar_color={}\nlocale={locale}\n",f["full_name"],f["avatar_color"]))?;
        if !locale.is_empty() {
            write(
                env!("kUserLocaleRel"),
                &format!("LANG={locale}\nLC_ALL={locale}\n"),
            )?;
            self.put("/etc/locale.conf", &format!("LANG={locale}\n"), 0o644)?;
        }
        if !zone.is_empty() {
            self.put("/etc/localtime", &format!("/usr/share/zoneinfo/{zone}"), 0)?;
            self.put("/etc/timezone", &format!("{zone}\n"), 0o644)?;
        }
        let keymap = if f["kb_layout"] == "tr" && f["kb_variant"].is_empty() {
            "trq"
        } else {
            f["kb_layout"]
        };
        self.put("/etc/vconsole.conf", &format!("KEYMAP={keymap}\n"), 0o644)?;
        self.put("/etc/hostname", &format!("{host}\n"), 0o644)?;
        let mut hosts = fs::read_to_string("/etc/hosts")?
            .lines()
            .filter(|l| l.split_whitespace().next() != Some("127.0.1.1"))
            .collect::<Vec<_>>()
            .join("\n");
        hosts.push_str(&format!("\n127.0.1.1 {host}.localdomain {host}\n"));
        self.put("/etc/hosts", &hosts, 0o644)?;
        self.put(SETTINGS, &settings, 0o644)?;
        self.put(PRIMARY, &format!("{user}\n"), 0o644)?;
        self.put(
            "/etc/sudoers.d/10-wheel",
            "%wheel ALL=(ALL:ALL) ALL\n",
            0o440,
        )?;
        run("visudo", &["-cq"])?;
        for rule in [
            "/etc/sudoers.d/finn-oobe",
            "/etc/polkit-1/rules.d/49-finn-oobe.rules",
        ] {
            if present(Path::new(rule))? {
                self.save(Path::new(rule))?;
                fs::remove_file(rule)?;
            }
        }
        write(env!("kOobeCompleteRel"), "done\n")?;
        send("chpasswd", &[], &[user, ":", f["password"], "\n"])?;
        self.put(DONE, "done\n", 0o644)
    }
}

fn bootstrap_active() -> Result<bool> {
    let active = command("systemctl", &["is-active", "--quiet", "finn-shell"]).status()?;
    if active.code() == Some(3) {
        return Ok(false);
    }
    let owner = command(
        "systemctl",
        &["show", "finn-shell", "-p", "User", "--value"],
    )
    .output()?;
    require(
        active.success() && owner.status.success() && owner.stdout == b"finn\n",
        "unexpected shell owner or state",
    )?;
    Ok(true)
}

fn authenticate(request: &Request) -> Result<()> {
    // The setup process and its sudo child belong to the old shell cgroup.
    // Only the independent system service can safely tear that group down.
    run(
        "systemctl",
        &["stop", "finn-shell", "finn-wallpaper", "finn-session"],
    )?;
    run("loginctl", &["disable-linger", "finn"])?;
    run("loginctl", &["terminate-user", "finn"])?;
    let socket = Path::new(LOGIN_SOCKET_PATH);
    let parent = socket.parent().unwrap().symlink_metadata()?;
    let meta = socket.symlink_metadata()?;
    use std::os::unix::fs::FileTypeExt;
    require(
        parent.is_dir()
            && parent.uid() == 0
            && parent.mode() & 0o022 == 0
            && meta.file_type().is_socket()
            && meta.uid() == 0,
        "unsafe login socket",
    )?;
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(Duration::from_secs(60)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let user = request.0["username"];
    let password = request.0["password"];
    writeln!(stream, "AUTH {user} {}", password.len())?;
    stream.write_all(password.as_bytes())?;
    let mut reply = String::new();
    BufReader::new(stream.take(128)).read_line(&mut reply)?;
    require(
        reply == Reply::LoggedIn.format(0),
        "login service declined desktop startup",
    )
}

fn provision(text: &str, worker: bool) -> Result<()> {
    let request = Request::parse(text)?;
    if worker {
        require(
            fs::read_to_string("/proc/self/cgroup")?
                .lines()
                .any(|line| line == "0::/system.slice/finn-oobe-handoff.service"),
            "graphical worker requires the handoff service",
        )?;
    }
    if !worker && !present(Path::new(DONE))? && bootstrap_active()? {
        // Pass records on a pipe. Never put a password in the transient
        // unit definition, argv, journal, environment or a temporary file.
        let exe = std::env::current_exe()?;
        let path = exe
            .to_str()
            .ok_or_else(|| io::Error::other("invalid helper path"))?;
        return send(
            "systemd-run",
            &[
                "--quiet",
                "--pipe",
                "--wait",
                "--collect",
                "--unit=finn-oobe-handoff.service",
                "--service-type=exec",
                path,
                "--graphical-worker",
            ],
            &[text],
        );
    }
    let dir = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(Path::new(DONE).parent().unwrap())?;
    let meta = dir.metadata()?;
    require(
        meta.is_dir() && meta.uid() == 0 && meta.mode() & 0o022 == 0,
        "unsafe state directory",
    )?;
    require(
        unsafe { libc::flock(dir.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0,
        "setup busy",
    )?;
    require(
        Path::new(env!("kInstalledPath")).is_file(),
        "installation required",
    )?;
    for path in [
        DONE,
        PRIMARY,
        env!("kLoginMarkerPath"),
        env!("kRecoverySessionMarkerPath"),
    ] {
        require(
            !present(Path::new(path))?,
            "already configured or unavailable",
        )?;
    }
    let cmdline = fs::read_to_string("/proc/cmdline")?;
    require(
        !cmdline.split_whitespace().any(|arg| {
            arg.starts_with("archiso")
                || matches!(
                    arg.split('=').next(),
                    Some("finn.install" | "finn.recovery" | "rescue" | "single" | "emergency")
                )
                || matches!(
                    arg,
                    "systemd.unit=rescue.target" | "systemd.unit=emergency.target"
                )
        }),
        "normal boot required",
    )?;
    let bootstrap = command("passwd", &["-S", "finn"]).output()?;
    require(
        bootstrap.status.success()
            && String::from_utf8_lossy(&bootstrap.stdout)
                .split_whitespace()
                .nth(1)
                == Some("L"),
        "lock bootstrap account first",
    )?;
    let mut changes = Changes::default();
    require(bootstrap_active()? == worker, "setup shell changed")?;
    let result = changes.apply(&request);
    if let Err(e) = changes.finish(result.is_ok()) {
        eprintln!("finn-oobe-apply: cleanup requires inspection: {e}");
    }
    result?;
    if worker {
        // The account is committed. A failed login must retain its credentials
        // and completion records so the user can retry at the greeter.
        if let Err(e) = authenticate(&request) {
            if !present(Path::new(env!("kLoginMarkerPath")))? {
                run(
                    "systemctl",
                    &["stop", "finn-shell", "finn-wallpaper", "finn-session"],
                )?;
                run("systemctl", &["start", "finn-greeter"])?;
            }
            return Err(e);
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args == ["--help"] {
        println!("Usage: finn-oobe-apply < setup-records");
        return ExitCode::SUCCESS;
    }
    let worker = args == ["--graphical-worker"];
    if (!args.is_empty() && !worker) || unsafe { libc::geteuid() } != 0 {
        return ExitCode::FAILURE;
    }
    // Avoid retaining a second buffered copy of the password in stdin.
    let mut bytes = vec![0; LIMIT + 1];
    let mut used = 0;
    let result = (|| {
        use std::os::fd::AsFd;
        let mut input = File::from(io::stdin().as_fd().try_clone_to_owned()?);
        while used < bytes.len() {
            let n = input.read(&mut bytes[used..])?;
            if n == 0 {
                break;
            }
            used += n;
        }
        provision(
            std::str::from_utf8(&bytes[..used])
                .map_err(|_| io::Error::other("invalid encoding"))?,
            worker,
        )
    })();
    for byte in &mut bytes {
        unsafe { std::ptr::write_volatile(byte, 0) }
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("finn-oobe-apply: {e}");
            ExitCode::FAILURE
        }
    }
}

#[test]
fn locale_names_map_only_to_utf8_catalogue_entries() {
    assert_eq!(locale_source("en_GB.UTF-8"), Some("en_GB"));
    assert_eq!(locale_source("fil_PH.UTF-8"), Some("fil_PH"));
    for bad in [
        "../en_GB.UTF-8",
        "-i_GB.UTF-8",
        "en_GB",
        "en_GB.utf8",
        "en_US.UTF-8/..",
        "en_..UTF-8",
    ] {
        assert!(locale_source(bad).is_none());
    }
}

#[test]
fn credentials_are_explicit_and_unambiguous() {
    for bad in [
        "",
        "username=ada",
        "password=abcdefgh",
        "username=root\npassword=abcdefgh",
        "username=ada\npassword=abcdefgh\npassword=other123",
        "username=ada\npassword=abcdefgh\nusername=bob",
        "username=ada\npassword=short",
        "username=ada\npassword=abcdefgh\ntimezone=../etc",
    ] {
        assert!(Request::parse(bad).is_err());
    }
    let valid = Request::parse("username=ada\npassword=abc=defg\ndark=1").unwrap();
    assert_eq!(valid.0["password"], "abc=defg");
    let settings = valid.settings("accent=red\ndark=0\nscreen_zoom_enabled=1\n");
    assert!(settings.contains("accent=red\n") && settings.contains("screen_zoom_enabled=1\n"));
    assert!(!settings.contains("password") && !settings.contains("dark=0"));
}
