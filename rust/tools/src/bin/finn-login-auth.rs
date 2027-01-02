//! Line-oriented `/run/finn/login.sock` (mode `0660`) PAM authentication daemon.
//! Loads `libpam.so.0` dynamically at runtime via `libloading` and refuses auth
//! loudly if `libpam.so.0` is missing (never fakes login).

mod login;
use finn_system::accounts::{list_accounts, AccountPolicy};
use finn_system::login_protocol::{
    format_account_line, parse_request_header, FailureLimiter, Reply, Verb, LOGIN_SOCKET_PATH,
    MAX_HEADER_BYTES,
};
use finn_tools_rs::pam::{self, AuthOutcome};
use login::directory;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{chown, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

fn read_header(stream: &mut UnixStream) -> Result<String, ()> {
    let mut buf = Vec::with_capacity(64);
    let mut byte = [0u8; 1];
    while buf.len() < MAX_HEADER_BYTES {
        match stream.read(&mut byte) {
            Ok(1) => {
                buf.push(byte[0]);
                if byte[0] == b'\n' {
                    return String::from_utf8(buf).map_err(|_| ());
                }
            }
            _ => return Err(()),
        }
    }
    Err(())
}

fn read_exact_bytes(stream: &mut UnixStream, len: usize) -> Result<Vec<u8>, ()> {
    let mut buf = vec![0u8; len];
    if stream.read_exact(&mut buf).is_err() {
        zeroize(&mut buf);
        return Err(());
    }
    Ok(buf)
}

fn zeroize(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg(target_os = "linux")]
fn authorized(stream: &UnixStream, group: u32) -> bool {
    let mut peer = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of_val(&peer) as libc::socklen_t;
    // Use credentials captured at connect time, including supplementary groups.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut peer as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    if rc != 0 || len as usize != std::mem::size_of_val(&peer) {
        return false;
    }
    if peer.uid == 0 || peer.gid == group {
        return true;
    }
    let mut groups = [0u32; 256];
    len = std::mem::size_of_val(&groups) as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERGROUPS,
            groups.as_mut_ptr().cast(),
            &mut len,
        )
    };
    rc == 0
        && groups
            .get(..len as usize / 4)
            .is_some_and(|g| g.contains(&group))
}

#[cfg(not(target_os = "linux"))]
fn authorized(_: &UnixStream, _: u32) -> bool {
    false
}

#[derive(Default)]
struct PendingChanges(HashMap<String, (u32, Instant)>);

impl PendingChanges {
    fn prune(&mut self, now: Instant) {
        self.0
            .retain(|_, (_, at)| now.duration_since(*at) < Duration::from_secs(600));
    }

    fn accepts(&self, name: &str, uid: u32) -> bool {
        self.0.get(name).is_some_and(|(id, _)| *id == uid)
    }
}

fn handle_client(
    mut stream: UnixStream,
    limiter: &mut FailureLimiter,
    pending: &mut PendingChanges,
    service: &str,
    group: u32,
    live: bool,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    if !authorized(&stream, group) {
        let _ = stream.write_all(Reply::PermissionDenied.format(0).as_bytes());
        return;
    }
    let Ok(raw_hdr) = read_header(&mut stream) else {
        let _ = stream.write_all(Reply::ProtocolError.format(0).as_bytes());
        return;
    };
    let Ok(hdr) = parse_request_header(&raw_hdr) else {
        let _ = stream.write_all(Reply::ProtocolError.format(0).as_bytes());
        return;
    };

    let policy = AccountPolicy::default();
    match hdr.verb {
        Verb::List => {
            let list = list_accounts(&policy, "");
            if !list.error.is_empty() {
                let _ = stream.write_all(Reply::AccountStatusUnknown.format(0).as_bytes());
                return;
            }
            let roster = directory::roster(&list);
            let offered: Vec<_> = list.accounts.into_iter().filter(login::supported).collect();
            let _ = stream.write_all(
                Reply::Count
                    .format((offered.len() + roster.len()) as u32)
                    .as_bytes(),
            );
            for acct in offered {
                let _ = stream.write_all(format_account_line(&acct, "").as_bytes());
            }
            for acct in roster {
                let _ = stream.write_all(format_account_line(&acct, "blue").as_bytes());
            }
        }
        Verb::Auth => {
            let now = Instant::now();
            let accounts = list_accounts(&policy, "");
            let local = accounts.accounts.iter().find(|a| {
                accounts.error.is_empty() && a.username == hdr.username && login::supported(a)
            });
            let pinned = if live && local.is_none() {
                directory::roster(&accounts)
                    .into_iter()
                    .find(|a| a.username == hdr.username)
            } else {
                None
            };
            let directory = pinned.is_some();
            let user = local.or(pinned.as_ref());
            // Unknown names share one entry so the limiter stays bounded.
            let key = user.map_or("", |a| a.username.as_str());
            let wait = limiter.retry_after(key, now);
            if wait > 0 {
                let _ = stream.write_all(Reply::Locked.format(wait).as_bytes());
                return;
            }
            let Ok(mut pw_bytes) = read_exact_bytes(&mut stream, hdr.first_bytes) else {
                let _ = stream.write_all(Reply::ProtocolError.format(0).as_bytes());
                return;
            };
            if live && login::active().unwrap_or(true) {
                zeroize(&mut pw_bytes);
                let _ = stream.write_all(Reply::SessionActive.format(0).as_bytes());
                return;
            }
            let Some(user) = user.filter(|_| !pw_bytes.is_empty()) else {
                zeroize(&mut pw_bytes);
                limiter.note_failure(key, now);
                let _ = stream.write_all(Reply::AuthFailed.format(0).as_bytes());
                return;
            };
            let resolved;
            let user = if directory {
                let Some(identity) = directory::resolve(user.clone()) else {
                    zeroize(&mut pw_bytes);
                    limiter.note_failure(key, Instant::now());
                    let _ = stream.write_all(Reply::AuthFailed.format(0).as_bytes());
                    return;
                };
                resolved = identity;
                &resolved
            } else {
                user
            };
            let mut ticket = directory::Ticket::new(user, directory);
            let reply = match std::str::from_utf8(&pw_bytes) {
                Ok(pw) => match if directory {
                    pam::authenticate_directory(&hdr.username, pw, &mut || ticket.issued())
                } else {
                    pam::authenticate(service, &hdr.username, pw)
                } {
                    Ok(AuthOutcome::Success) => {
                        zeroize(&mut pw_bytes);
                        pending.0.remove(&hdr.username);
                        if !live {
                            Reply::Unavailable
                        } else if let Err(e) = login::start(user, directory, ticket.cache()) {
                            eprintln!("finn-login-auth: session start: {e}");
                            Reply::SessionStartFailed
                        } else {
                            ticket.handed_off();
                            limiter.note_success(&hdr.username);
                            Reply::LoggedIn
                        }
                    }
                    Ok(AuthOutcome::PasswordChangeRequired) if live && !directory => {
                        pending.prune(Instant::now());
                        pending
                            .0
                            .insert(hdr.username.clone(), (user.uid, Instant::now()));
                        Reply::PasswordChangeRequired
                    }
                    Ok(AuthOutcome::AuthFailed | AuthOutcome::PasswordChangeRequired) => {
                        limiter.note_failure(&hdr.username, Instant::now());
                        Reply::AuthFailed
                    }
                    Ok(_) => Reply::Unavailable,
                    Err(msg) => {
                        eprintln!("finn-login-auth: {msg}");
                        Reply::Unavailable
                    }
                },
                Err(_) => Reply::ProtocolError,
            };
            zeroize(&mut pw_bytes);
            let _ = stream.write_all(reply.format(0).as_bytes());
            // Stopping the greeter closes its socket. Send the decision first.
            match reply {
                Reply::LoggedIn => login::greeter(false),
                Reply::SessionStartFailed => login::greeter(true),
                _ => (),
            }
        }
        Verb::Chpass => {
            let Ok(mut payload) = read_exact_bytes(&mut stream, hdr.first_bytes + hdr.second_bytes)
            else {
                let _ = stream.write_all(Reply::ProtocolError.format(0).as_bytes());
                return;
            };
            let (old, new) = payload.split_at(hdr.first_bytes);
            let mut wait = 0;
            let reply = (|| {
                if !live {
                    return Reply::Unavailable;
                }
                let accounts = list_accounts(&policy, "");
                let Some(user) = accounts
                    .accounts
                    .iter()
                    .find(|a| a.username == hdr.username && login::supported(a))
                else {
                    return Reply::AuthFailed;
                };
                wait = limiter.retry_after(&hdr.username, Instant::now());
                if wait > 0 {
                    return Reply::Locked;
                }
                pending.prune(Instant::now());
                if !pending.accepts(&hdr.username, user.uid) {
                    return Reply::PasswordChangeNotRequired;
                }
                if login::active().unwrap_or(true) {
                    return Reply::SessionActive;
                }
                if new.len() < 8 {
                    return Reply::PasswordTooShort;
                }
                let (Ok(old), Ok(new)) = (std::str::from_utf8(old), std::str::from_utf8(new))
                else {
                    return Reply::ProtocolError;
                };
                if old.contains('\0') || new.contains('\0') {
                    return Reply::ProtocolError;
                }
                if login::confirm(user).is_err() {
                    return Reply::AccountStatusUnknown;
                }
                match pam::change_expired(service, &hdr.username, old, new) {
                    Ok(AuthOutcome::PasswordChanged) => {
                        pending.0.remove(&hdr.username);
                        limiter.note_success(&hdr.username);
                        Reply::PasswordChanged
                    }
                    Ok(AuthOutcome::Success) => {
                        // The account may have been reset since the first AUTH.
                        pending.0.remove(&hdr.username);
                        Reply::PasswordChangeNotRequired
                    }
                    Ok(AuthOutcome::AuthFailed) => {
                        limiter.note_failure(&hdr.username, Instant::now());
                        Reply::AuthFailed
                    }
                    _ => Reply::Unavailable,
                }
            })();
            zeroize(&mut payload);
            let _ = stream.write_all(reply.format(wait).as_bytes());
        }
        Verb::Power => {
            if !live {
                let _ = stream.write_all(Reply::Unavailable.format(0).as_bytes());
                return;
            }
            let status = Command::new("/usr/bin/systemctl").arg(&hdr.power).status();
            let reply = match status {
                Ok(s) if s.success() => Reply::Ok,
                _ => Reply::Unavailable,
            };
            let _ = stream.write_all(reply.format(0).as_bytes());
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("Usage: finn-login-auth [--logout | --socket TEST_PATH [--service NAME]]");
        return ExitCode::SUCCESS;
    }

    if args == ["--logout"] && unsafe { libc::geteuid() } == 0 {
        return match login::logout(None) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("finn-login-auth: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let live = args.is_empty();
    let mut sock_path = LOGIN_SOCKET_PATH.to_owned();
    let mut service = "finn-login-auth".to_owned();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--socket" if i + 1 < args.len() => {
                sock_path = args[i + 1].clone();
                i += 2;
            }
            "--service" if i + 1 < args.len() => {
                service = args[i + 1].clone();
                i += 2;
            }
            other => {
                eprintln!("finn-login-auth: unknown argument '{other}'");
                return ExitCode::from(2);
            }
        }
    }

    if !live && sock_path == LOGIN_SOCKET_PATH {
        eprintln!("finn-login-auth: custom PAM services require a test socket");
        return ExitCode::FAILURE;
    }
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("finn-login-auth: requires root");
        return ExitCode::FAILURE;
    }
    let greeter = unsafe { libc::getgrnam(c"greeter".as_ptr()) };
    if greeter.is_null() {
        eprintln!("finn-login-auth: missing greeter group");
        return ExitCode::FAILURE;
    }
    let group = unsafe { (*greeter).gr_gid };
    let path = Path::new(&sock_path);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = path.symlink_metadata() {
        if !meta.file_type().is_socket()
            || meta.uid() != 0
            || !matches!(UnixStream::connect(path), Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused)
        {
            eprintln!("finn-login-auth: refusing to replace {sock_path}");
            return ExitCode::FAILURE;
        }
        let _ = fs::remove_file(path);
    }
    unsafe {
        libc::umask(0o077);
    }

    let listener = match UnixListener::bind(path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("finn-login-auth: cannot bind {sock_path}: {e}");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = chown(path, Some(0), Some(group))
        .and_then(|_| fs::set_permissions(path, fs::Permissions::from_mode(0o660)))
    {
        eprintln!("finn-login-auth: cannot chmod 0660 {sock_path}: {e}");
        return ExitCode::from(1);
    }

    let mut limiter = FailureLimiter::default();
    let mut pending = PendingChanges::default();
    if live {
        if let Err(e) = login::active() {
            eprintln!("finn-login-auth: reconcile: {e}");
        }
    }
    loop {
        if live {
            if let Err(e) = login::poll_logout() {
                eprintln!("finn-login-auth: logout: {e}");
            }
        }
        let mut fd = libc::pollfd {
            fd: listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut fd, 1, 500) };
        if ready == 0
            || (ready < 0
                && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted)
        {
            continue;
        }
        if ready < 0 || fd.revents & libc::POLLIN == 0 {
            return ExitCode::FAILURE;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                handle_client(stream, &mut limiter, &mut pending, &service, group, live)
            }
            Err(e) => eprintln!("finn-login-auth: accept error: {e}"),
        }
    }
}

#[test]
fn changes_expire_and_are_bound_to_identity() {
    let mut pending = PendingChanges::default();
    let now = Instant::now();
    pending.0.insert("qa".into(), (1001, now));
    assert!(!pending.accepts("other", 1001));
    assert!(!pending.accepts("qa", 1002));
    pending.prune(now + Duration::from_secs(599));
    assert!(pending.accepts("qa", 1001));
    pending.prune(now + Duration::from_secs(600));
    assert!(!pending.accepts("qa", 1001));
}
