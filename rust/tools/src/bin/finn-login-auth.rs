//! Line-oriented `/run/finn/login.sock` (mode `0660`) PAM authentication daemon.
//! Loads `libpam.so.0` dynamically at runtime via `libloading` and refuses auth
//! loudly if `libpam.so.0` is missing (never fakes login).

use finn_system::accounts::{account_offered_to_greeter, list_accounts, AccountPolicy};
use finn_system::login_protocol::{
    format_account_line, parse_request_header, FailureLimiter, Reply, Verb, LOGIN_SOCKET_PATH,
    MAX_HEADER_BYTES,
};
use finn_tools_rs::pam::{self, AuthOutcome};
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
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
    stream.read_exact(&mut buf).map_err(|_| ())?;
    Ok(buf)
}

fn zeroize(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

fn handle_client(mut stream: UnixStream, limiter: &mut FailureLimiter, service: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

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
            let offered: Vec<_> = list
                .accounts
                .into_iter()
                .filter(account_offered_to_greeter)
                .collect();
            let _ = stream.write_all(Reply::Count.format(offered.len() as u32).as_bytes());
            for acct in offered {
                let _ = stream.write_all(format_account_line(&acct, "").as_bytes());
            }
        }
        Verb::Auth => {
            let now = Instant::now();
            let wait = limiter.retry_after(&hdr.username, now);
            if wait > 0 {
                let _ = stream.write_all(Reply::Locked.format(wait).as_bytes());
                return;
            }
            let Ok(mut pw_bytes) = read_exact_bytes(&mut stream, hdr.first_bytes) else {
                let _ = stream.write_all(Reply::ProtocolError.format(0).as_bytes());
                return;
            };
            let reply = match std::str::from_utf8(&pw_bytes) {
                Ok(pw) => match pam::authenticate(service, &hdr.username, pw) {
                    Ok(AuthOutcome::Success) => {
                        limiter.note_success(&hdr.username);
                        Reply::LoggedIn
                    }
                    Ok(AuthOutcome::PasswordChangeRequired) => Reply::PasswordChangeRequired,
                    Ok(AuthOutcome::AuthFailed) => {
                        limiter.note_failure(&hdr.username, now);
                        Reply::AuthFailed
                    }
                    Ok(AuthOutcome::Unavailable) => Reply::Unavailable,
                    Err(msg) => {
                        eprintln!("finn-login-auth: {msg}");
                        Reply::Unavailable
                    }
                },
                Err(_) => Reply::ProtocolError,
            };
            zeroize(&mut pw_bytes);
            let _ = stream.write_all(reply.format(0).as_bytes());
        }
        Verb::Chpass => {
            // Drain both payloads and wipe them before replying honestly.
            let mut old_pw = read_exact_bytes(&mut stream, hdr.first_bytes).unwrap_or_default();
            let mut new_pw = read_exact_bytes(&mut stream, hdr.second_bytes).unwrap_or_default();
            zeroize(&mut old_pw);
            zeroize(&mut new_pw);
            let _ = stream.write_all(Reply::Unavailable.format(0).as_bytes());
        }
        Verb::Power => {
            let status = Command::new("systemctl").arg(&hdr.power).status();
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
        println!("Usage: finn-login-auth [--socket PATH] [--service NAME]");
        return ExitCode::SUCCESS;
    }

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

    let path = Path::new(&sock_path);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::remove_file(path);

    let listener = match UnixListener::bind(path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("finn-login-auth: cannot bind {sock_path}: {e}");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = fs::set_permissions(path, fs::Permissions::from_mode(0o660)) {
        eprintln!("finn-login-auth: cannot chmod 0660 {sock_path}: {e}");
        return ExitCode::from(1);
    }

    let mut limiter = FailureLimiter::default();
    for conn in listener.incoming() {
        match conn {
            Ok(stream) => handle_client(stream, &mut limiter, &service),
            Err(e) => eprintln!("finn-login-auth: accept error: {e}"),
        }
    }
    ExitCode::SUCCESS
}
