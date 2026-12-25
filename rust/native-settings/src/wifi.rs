//! NetworkManager adapters and cached observations. Never prompt or request a scan.
use crate::{
    details::{Reader, Row, Snapshot, Source},
    probe,
    radio::{Kind, Power, Scan},
};
use std::collections::BTreeMap;

pub const SOURCE: Source = Source {
    read: Reader::Radio(Kind::Wifi),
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

fn status(rows: &[Row], response: &str) -> (&'static str, Option<Power>) {
    let on = match response.trim() {
        "enabled:enabled" => true,
        "enabled:disabled" => false,
        "disabled:enabled" | "disabled:disabled" => return ("Blocked", None),
        _ => return ("Unknown", None),
    };
    let mut adapters: Vec<_> = rows.iter().map(|row| row.title.clone()).collect();
    adapters.sort();
    if adapters.is_empty() || adapters.windows(2).any(|w| w[0] == w[1]) {
        return ("Unknown", None);
    }
    (if on { "On" } else { "Off" }, Some(Power { adapters, on }))
}

fn radio() -> Scan {
    let mut rows = adapters(&nm(&[
        "-t",
        "-f",
        "DEVICE,TYPE,STATE,CONNECTION",
        "dev",
        "status",
    ])?)?;
    if rows.is_empty() {
        return Ok((rows, None));
    }
    let response = nm(&["-t", "-f", "WIFI-HW,WIFI", "general"]);
    let (enabled, power) = match response {
        Ok(value) => status(&rows, &value),
        // Retain cached status on older tools without the hardware flag.
        // A software preference alone must not enable the control.
        Err(_) => match nm(&["-t", "-f", "WIFI", "general"])
            .as_deref()
            .map(str::trim)
        {
            Ok("enabled") => ("On", None),
            Ok("disabled") => ("Off", None),
            _ => ("Unknown", None),
        },
    };
    rows.insert(
        0,
        Row {
            title: "Wi-Fi".into(),
            state: enabled.into(),
            detail: "NetworkManager radio".into(),
        },
    );
    Ok((rows, power))
}

pub fn current() -> Option<Power> {
    radio().ok()?.1
}

pub fn snapshot() -> Scan {
    let (mut rows, power) = radio()?;
    if rows.first().is_some_and(|row| row.state == "On") {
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
    Ok((rows, power))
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
    fn only_an_unblocked_radio_with_known_adapters_can_change_power() {
        let mut rows = adapters("wlan1:wifi:connected:Demo\nwlan0:wifi:unavailable:").unwrap();
        for (response, on) in [("enabled:enabled", true), ("enabled:disabled\n", false)] {
            let (_, power) = status(&rows, response);
            assert_eq!(
                power,
                Some(Power {
                    adapters: vec!["wlan0".into(), "wlan1".into()],
                    on
                })
            );
        }
        assert_eq!(status(&rows, "disabled:enabled"), ("Blocked", None));
        for response in [
            "",
            "enabled",
            "unknown:enabled",
            "enabled:unknown",
            "enabled:enabled\nother",
        ] {
            assert_eq!(status(&rows, response), ("Unknown", None));
        }
        assert!(status(&[], "enabled:enabled").1.is_none());
        rows[1].title = "wlan1".into();
        assert!(status(&rows, "enabled:enabled").1.is_none());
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
