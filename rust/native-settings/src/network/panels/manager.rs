//! Address the verified instance of NetworkManager as the signed-in user.
use super::profile::{INVALID, UNAVAILABLE};
use crate::probe;
use std::{process::Command, time::Duration};

pub(super) const SERVICE: &str = "org.freedesktop.NetworkManager";
pub(super) const ROOT: &str = "/org/freedesktop/NetworkManager";

pub(super) fn bus(args: &[&str]) -> Result<String, &'static str> {
    if rustix::process::geteuid().is_root() {
        return Err(UNAVAILABLE);
    }
    let bytes = probe::bytes(
        Command::new("busctl")
            .args([
                "--system",
                "--no-pager",
                "--allow-interactive-authorization=no",
                "--timeout=5s",
            ])
            .args(args),
        Duration::from_secs(7),
    )
    .map_err(|_| UNAVAILABLE)?;
    String::from_utf8(bytes).map_err(|_| INVALID)
}

fn decimal(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && s.parse::<u64>().is_ok()
}

pub(super) fn object(s: &str, category: &str) -> bool {
    s.strip_prefix(ROOT)
        .and_then(|suffix| suffix.strip_prefix(category))
        .is_some_and(decimal)
}

pub(super) fn owner() -> Result<String, &'static str> {
    let reply = bus(&[
        "call",
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetNameOwner",
        "s",
        SERVICE,
    ])?;
    let name = reply
        .trim()
        .strip_prefix("s \"")
        .and_then(|s| s.strip_suffix('"'))
        .ok_or(INVALID)?;
    match name.strip_prefix(':').and_then(|n| n.split_once('.')) {
        Some((n, m)) if decimal(n) && decimal(m) => Ok(name.to_owned()),
        _ => Err(INVALID),
    }
}
