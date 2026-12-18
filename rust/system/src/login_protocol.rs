//! Line-oriented `finn-login-auth` wire framing, reply formatting, marker parsing,
//! and rate-limiting matching `src/system/login_session.hpp`.

use crate::accounts::{is_valid_username, sanitize_full_name, Account};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub const LOGIN_SOCKET_PATH: &str = "/run/finn/login.sock";
pub const LOGIN_MARKER_PATH: &str = "/run/finn/login-user";
pub const MAX_HEADER_BYTES: usize = 1024;
pub const MAX_PASSWORD_BYTES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    List,
    Auth,
    Chpass,
    Power,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestHeader {
    pub verb: Verb,
    pub username: String,
    pub first_bytes: usize,
    pub second_bytes: usize,
    pub power: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Ok,
    LoggedIn,
    LoggedOut,
    PasswordChanged,
    Count,
    AuthFailed,
    PasswordChangeRequired,
    PasswordChangeNotRequired,
    PasswordTooShort,
    Locked,
    AccountStatusUnknown,
    SessionStartFailed,
    Unavailable,
    ProtocolError,
    SessionActive,
    PermissionDenied,
}

impl Reply {
    pub fn format(self, value: u32) -> String {
        match self {
            Self::Ok => "OK\n".into(),
            Self::LoggedIn => "OK logged-in\n".into(),
            Self::LoggedOut => "OK logged-out\n".into(),
            Self::PasswordChanged => "OK password-changed\n".into(),
            Self::Count => format!("OK count={value}\n"),
            Self::AuthFailed => "ERR auth-failed\n".into(),
            Self::PasswordChangeRequired => "ERR password-change-required\n".into(),
            Self::PasswordChangeNotRequired => "ERR password-change-not-required\n".into(),
            Self::PasswordTooShort => "ERR password-too-short\n".into(),
            Self::Locked => format!("ERR locked {value}\n"),
            Self::AccountStatusUnknown => "ERR account-status-unknown\n".into(),
            Self::SessionStartFailed => "ERR session-start-failed\n".into(),
            Self::Unavailable => "ERR unavailable\n".into(),
            Self::ProtocolError => "ERR protocol-error\n".into(),
            Self::SessionActive => "ERR session-active\n".into(),
            Self::PermissionDenied => "ERR permission-denied\n".into(),
        }
    }

    pub fn parse(line: &str) -> (Self, u32) {
        let s = line.trim();
        match s {
            "OK" => (Self::Ok, 0),
            "OK logged-in" => (Self::LoggedIn, 0),
            "OK logged-out" => (Self::LoggedOut, 0),
            "OK password-changed" => (Self::PasswordChanged, 0),
            "ERR auth-failed" => (Self::AuthFailed, 0),
            "ERR password-change-required" => (Self::PasswordChangeRequired, 0),
            "ERR password-change-not-required" => (Self::PasswordChangeNotRequired, 0),
            "ERR password-too-short" => (Self::PasswordTooShort, 0),
            "ERR account-status-unknown" => (Self::AccountStatusUnknown, 0),
            "ERR session-start-failed" => (Self::SessionStartFailed, 0),
            "ERR session-active" => (Self::SessionActive, 0),
            "ERR permission-denied" => (Self::PermissionDenied, 0),
            "ERR unavailable" => (Self::Unavailable, 0),
            "ERR protocol-error" => (Self::ProtocolError, 0),
            _ => {
                if let Some(rest) = s.strip_prefix("OK count=") {
                    if let Ok(n) = rest.trim().parse::<u32>() {
                        return (Self::Count, n);
                    }
                }
                if let Some(rest) = s.strip_prefix("ERR locked ") {
                    if let Ok(n) = rest.trim().parse::<u32>() {
                        return (Self::Locked, n);
                    }
                }
                (Self::ProtocolError, 0)
            }
        }
    }
}

fn parse_len(tok: &str) -> Result<usize, String> {
    if tok.is_empty() || !tok.bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid password length".into());
    }
    let val = tok
        .parse::<usize>()
        .map_err(|_| "invalid password length".to_owned())?;
    if val > MAX_PASSWORD_BYTES {
        return Err("password exceeds maximum wire length".into());
    }
    Ok(val)
}

pub fn parse_request_header(raw_line: &str) -> Result<RequestHeader, String> {
    let line = raw_line.trim_end_matches(['\n', '\r']);
    if line.is_empty() {
        return Err("empty header".into());
    }
    if line.len() > MAX_HEADER_BYTES {
        return Err("header too long".into());
    }
    if line.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("control byte in header".into());
    }

    let tokens: Vec<&str> = line.split(' ').collect();
    match tokens[0] {
        "LIST" => {
            if tokens.len() != 1 {
                return Err("trailing token".into());
            }
            Ok(RequestHeader {
                verb: Verb::List,
                username: String::new(),
                first_bytes: 0,
                second_bytes: 0,
                power: String::new(),
            })
        }
        "AUTH" => {
            if tokens.len() != 3 {
                return Err("AUTH needs a user and a length".into());
            }
            if !is_valid_username(tokens[1]) {
                return Err("invalid username".into());
            }
            Ok(RequestHeader {
                verb: Verb::Auth,
                username: tokens[1].to_owned(),
                first_bytes: parse_len(tokens[2])?,
                second_bytes: 0,
                power: String::new(),
            })
        }
        "CHPASS" => {
            if tokens.len() != 4 {
                return Err("CHPASS needs a user and two lengths".into());
            }
            if !is_valid_username(tokens[1]) {
                return Err("invalid username".into());
            }
            Ok(RequestHeader {
                verb: Verb::Chpass,
                username: tokens[1].to_owned(),
                first_bytes: parse_len(tokens[2])?,
                second_bytes: parse_len(tokens[3])?,
                power: String::new(),
            })
        }
        "POWER" => {
            if tokens.len() != 2 {
                return Err("POWER needs one action".into());
            }
            if !matches!(tokens[1], "reboot" | "poweroff" | "suspend") {
                return Err("unknown power action".into());
            }
            Ok(RequestHeader {
                verb: Verb::Power,
                username: String::new(),
                first_bytes: 0,
                second_bytes: 0,
                power: tokens[1].to_owned(),
            })
        }
        _ => Err("unknown verb".into()),
    }
}

pub fn format_account_line(account: &Account, avatar: &str) -> String {
    format!(
        "{}\t{}\t{}\t{}\n",
        sanitize_full_name(&account.username),
        sanitize_full_name(&account.full_name),
        account.uid,
        sanitize_full_name(avatar)
    )
}

pub fn parse_marker(text: &str) -> Option<(String, u32)> {
    let body = text.strip_suffix('\n')?;
    let (name, uid_s) = body.split_once('\n')?;
    if name.is_empty() || uid_s.is_empty() || uid_s.contains('\n') {
        return None;
    }
    let uid = uid_s.parse::<u32>().ok()?;
    Some((name.to_owned(), uid))
}

pub fn peer_is_greeter(uid: u32, gid: u32, proc_status: &str, greeter_gid: u32) -> bool {
    if uid == 0 || gid == greeter_gid {
        return true;
    }
    for line in proc_status.lines() {
        if let Some(groups) = line.strip_prefix("Groups:") {
            for tok in groups.split_whitespace() {
                let Ok(g) = tok.parse::<u32>() else {
                    return false;
                };
                if g == greeter_gid {
                    return true;
                }
            }
            return false;
        }
    }
    false
}

#[derive(Debug, Default)]
pub struct FailureLimiter {
    entries: BTreeMap<String, (u32, Option<Instant>, Instant)>,
}

impl FailureLimiter {
    pub fn retry_after(&self, key: &str, now: Instant) -> u32 {
        let Some((_, Some(until), _)) = self.entries.get(key) else {
            return 0;
        };
        until.saturating_duration_since(now).as_secs() as u32
    }

    pub fn note_failure(&mut self, key: &str, now: Instant) {
        let entry = self.entries.entry(key.to_owned()).or_insert((0, None, now));
        entry.0 = entry.0.saturating_add(1);
        entry.2 = now;
        if entry.0 >= 5 {
            let shift = (entry.0 - 5).min(5);
            let secs = (15u64 << shift).min(300);
            entry.1 = Some(now + Duration::from_secs(secs));
        }
    }

    pub fn note_success(&mut self, key: &str) {
        self.entries.remove(key);
    }
}
