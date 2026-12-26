//! Shared NetworkManager profile queries. Only a checked UUID is used
//! as a selector. Field lists are fixed by the calling view.
use std::collections::BTreeMap;
pub const INVALID: &str = "Invalid connection details";
pub const CHANGED: &str = "Connection changed. Refresh to check.";
pub const UNAVAILABLE: &str = "NetworkManager unavailable";

pub fn uuid(text: &str) -> bool {
    text.len() == 36
        && text != "00000000-0000-0000-0000-000000000000"
        && text.bytes().enumerate().all(|(n, b)| {
            if matches!(n, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

pub fn query(
    id: &str,
    fields: &'static str,
    missing: &'static str,
) -> Result<String, &'static str> {
    if !uuid(id) {
        return Err(INVALID);
    }
    crate::probe::run(
        "nmcli",
        &[
            "-t",
            "-e",
            "no",
            "-m",
            "multiline",
            "-f",
            fields,
            "connection",
            "show",
            "uuid",
            id,
        ],
        missing,
    )
}

pub fn fields<'a>(
    text: &'a str,
    id: &str,
    name: &str,
    kind: &str,
) -> Result<BTreeMap<&'a str, &'a str>, &'static str> {
    let fields = parse(text)?;
    if fields.get("connection.id") != Some(&name)
        || fields.get("connection.type") != Some(&kind)
        || fields.get("connection.uuid") != Some(&id)
    {
        return Err(CHANGED);
    }
    Ok(fields)
}

pub fn parse(text: &str) -> Result<BTreeMap<&str, &str>, &'static str> {
    // Multiline mode with escaping disabled preserves colons inside
    // names and IPv6 addresses. Indexed IP fields can occur repeatedly.
    let mut fields = BTreeMap::new();
    for line in text.lines().filter(|s| !s.is_empty()) {
        let (key, value) = line.split_once(':').ok_or(INVALID)?;
        if key.is_empty()
            || line.chars().any(char::is_control)
            || fields.insert(key, value).is_some()
            || fields.len() > 256
        {
            return Err(INVALID);
        }
    }
    Ok(fields)
}

pub fn hardware_address(value: &str) -> bool {
    let mut bytes = [0u8; 6];
    let mut parts = value.split(':');
    for byte in &mut bytes {
        let Some(part) = parts
            .next()
            .filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        else {
            return false;
        };
        let Ok(value) = u8::from_str_radix(part, 16) else {
            return false;
        };
        *byte = value;
    }
    parts.next().is_none() && bytes[0] & 1 == 0 && bytes != [0; 6]
}

pub fn mac_policy(value: &str) -> crate::details::Cell {
    match value {
        "" => "Default".into(),
        "random" => "Random".into(),
        "stable" => "Stable".into(),
        "stable-ssid" => "Stable per SSID".into(),
        "permanent" => "Hardware".into(),
        "preserve" => "Keep current address".into(),
        value => value.to_owned().into(),
    }
}

pub(super) const FAILED: &str = "Could not change the saved network.";

// Preflight and readback are separate service calls. Never retry
// automatically when a timeout might have followed a successful save.
pub(super) fn confirm<T: Eq>(
    original: &T,
    next: &T,
    args: Vec<&str>,
    reread: impl Fn() -> Option<T>,
) -> Result<(), &'static str> {
    use std::{process::Command, time::Duration};
    if next == original || reread().as_ref() != Some(original) {
        return Err(CHANGED);
    }
    let write = crate::probe::bytes(Command::new("nmcli").args(args), Duration::from_secs(12));
    match (write, reread().as_ref()) {
        (Ok(_), Some(actual)) if actual == next => Ok(()),
        (Err(_), Some(actual)) if actual == original => Err(FAILED),
        _ => Err("Change unconfirmed. Refresh to check."),
    }
}
