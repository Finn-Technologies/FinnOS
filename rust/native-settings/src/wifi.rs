//! NetworkManager's cached observations only. Never prompt, scan or obtain secrets.
use crate::{
    details::{Row, Snapshot, Source},
    probe,
};
use std::collections::BTreeMap;

pub const SOURCE: Source = Source {
    read: snapshot,
    loading: "Reading Wi-Fi status…",
    empty: "No Wi-Fi adapter reported",
    more: "Open full Wi-Fi settings",
};

const INVALID: &str = "Invalid Wi-Fi response";

fn fields<const N: usize>(line: &str) -> Result<[String; N], &'static str> {
    let mut values = std::array::from_fn(|_| String::new());
    let mut index = 0;
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some(c @ (':' | '\\')) => values[index].push(c),
                _ => return Err(INVALID),
            },
            ':' if index + 1 < N => index += 1,
            c if c == ':' || c.is_control() => return Err(INVALID),
            c => values[index].push(c),
        }
    }
    if index + 1 != N {
        return Err(INVALID);
    }
    Ok(values)
}

fn adapters(text: &str) -> Snapshot {
    let mut rows = Vec::new();
    for line in text.lines().filter(|s| !s.is_empty()) {
        let [title, kind, state, profile] = fields(line)?;
        if kind != "wifi" {
            continue;
        }
        if title.is_empty() || state.is_empty() {
            return Err(INVALID);
        }
        rows.push(Row {
            title,
            state,
            detail: if profile.is_empty() || profile == "--" {
                "Wi-Fi adapter".into()
            } else {
                format!("Profile  {profile}")
            },
        });
    }
    Ok(rows)
}

fn networks(text: &str) -> Snapshot {
    // Several access points can advertise one name. Prefer the active one
    // over stronger neighbours but keep different security modes separate.
    let mut seen = BTreeMap::new();
    for line in text.lines().filter(|s| !s.is_empty()) {
        let [marker, name, strength, security] = fields(line)?;
        let active = match marker.as_str() {
            "*" => true,
            "" | " " => false,
            _ => return Err(INVALID),
        };
        let signal = strength
            .parse::<u8>()
            .ok()
            .filter(|s| *s <= 100)
            .ok_or(INVALID)?;
        if !name.is_empty() {
            let value = seen.entry((name, security)).or_insert((active, signal));
            *value = (*value).max((active, signal));
        }
    }
    let mut items: Vec<_> = seen.into_iter().collect();
    items.sort_by_key(|(_, state)| std::cmp::Reverse(*state));
    Ok(items
        .into_iter()
        .map(|((title, security), (active, signal))| {
            let status = if active { "Connected" } else { "Cached" };
            Row {
                title,
                state: format!("{signal}% signal"),
                detail: if security.is_empty() || security == "--" {
                    format!("{status}  ·  No security reported")
                } else {
                    format!("{status}  ·  {security}")
                },
            }
        })
        .collect())
}

fn nm(args: &[&str]) -> Result<String, &'static str> {
    probe::run("nmcli", args, "NetworkManager unavailable")
}

fn snapshot() -> Snapshot {
    let mut rows = adapters(&nm(&[
        "-t",
        "-f",
        "DEVICE,TYPE,STATE,CONNECTION",
        "dev",
        "status",
    ])?)?;
    if rows.is_empty() {
        return Ok(rows);
    }
    let radio = nm(&["-t", "-f", "WIFI", "general"]);
    let enabled = match radio.as_deref().map(str::trim) {
        Ok("enabled") => "On",
        Ok("disabled") => "Off",
        _ => "Unknown",
    };
    rows.insert(
        0,
        Row {
            title: "Wi-Fi".into(),
            state: enabled.into(),
            detail: "NetworkManager radio".into(),
        },
    );
    if enabled == "On" {
        let list = nm(&[
            "-t",
            "-f",
            "IN-USE,SSID,SIGNAL,SECURITY",
            "dev",
            "wifi",
            "list",
            "--rescan",
            "no",
        ])
        .and_then(|s| networks(&s));
        match list {
            Ok(items) if !items.is_empty() => rows.extend(items),
            result => rows.push(Row {
                title: "Cached networks".into(),
                state: String::new(),
                detail: result.err().unwrap_or("No named networks reported").into(),
            }),
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_profiles_and_ignores_other_interfaces() {
        let rows =
            adapters("en1:ethernet:connected:Work\nwlan0:wifi:connected:My\\:Wi\\\\Fi\n").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].detail, "Profile  My:Wi\\Fi");
        assert!(adapters("p2p0:wifi-p2p:disconnected:").unwrap().is_empty());
        assert!(adapters("wlan0:wifi:broken").is_err());
    }

    #[test]
    fn active_access_point_wins_and_security_is_not_inferred() {
        let rows =
            networks(":Lab:91:WPA2\n*:Lab:45:WPA2\n:Lab:87:\n::75:WPA3\n:A\\:B:94:WPA3").unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].state, "45% signal");
        assert_eq!(rows[0].detail, "Connected  ·  WPA2");
        assert_eq!(rows[1].title, "A:B");
        assert_eq!(rows[2].detail, "Cached  ·  No security reported");
        for text in [
            ":A:101:",
            "?:name:0:",
            ":A:x:",
            ":A:25:bad\\",
            ":A:12:extra:field",
        ] {
            assert!(networks(text).is_err());
        }
    }
}
