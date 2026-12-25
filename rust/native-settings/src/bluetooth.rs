//! Read explicit BlueZ filters. A known device need not be paired or connected.
use crate::{
    details::{Reader, Row, Snapshot, Source},
    probe,
    radio::{Kind, Power, Scan},
};
use std::collections::BTreeMap;

pub const SOURCE: Source = Source {
    read: Reader::Radio(Kind::Bluetooth),
    loading: "Reading Bluetooth status…",
    empty: "No Bluetooth controller reported",
    more: "Open full Bluetooth settings",
};

fn valid_address(address: &str) -> bool {
    address.len() == 17
        && address
            .split(':')
            .all(|v| v.len() == 2 && v.bytes().all(|c| c.is_ascii_hexdigit()))
}

fn controller(text: &str) -> Result<(Row, Option<Power>), &'static str> {
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.trim().strip_prefix(name))
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let address = field("Controller ")
        .and_then(|value| value.split_whitespace().next())
        .ok_or("Bluetooth controller unavailable")?;
    let mut states = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Powered:"));
    let state = match states.next().map(str::trim) {
        _ if states.next().is_some() => "Unknown",
        Some("yes") => "On",
        Some("no") => "Off",
        _ => "Unknown",
    };
    Ok((
        Row {
            title: "Bluetooth".into(),
            state: state.into(),
            detail: field("Alias:")
                .or_else(|| field("Name:"))
                .unwrap_or("Default controller")
                .into(),
        },
        (valid_address(address)
            && state != "Unknown"
            && text
                .lines()
                .filter(|l| l.trim().starts_with("Controller "))
                .count()
                == 1)
            .then(|| Power {
                adapters: vec![address.to_ascii_uppercase()],
                on: state == "On",
            }),
    ))
}

fn devices(text: &str) -> Result<BTreeMap<String, String>, &'static str> {
    let mut names = BTreeMap::new();
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let bad = "Invalid Bluetooth device list";
        let rest = line.strip_prefix("Device ").ok_or(bad)?;
        let (address, name) = rest.split_once(' ').unwrap_or((rest, ""));
        if !valid_address(address) || name.chars().any(char::is_control) {
            return Err(bad);
        }
        names.insert(address.to_ascii_uppercase(), name.to_owned());
    }
    Ok(names)
}

fn inventory(paired: &str, connected: &str) -> Snapshot {
    let mut paired = devices(paired)?;
    let mut rows = Vec::new();
    for (address, name) in devices(connected)? {
        let known = paired.remove(&address);
        rows.push(Row {
            title: if name.is_empty() {
                known.clone().unwrap_or_default()
            } else {
                name
            },
            state: "Connected".into(),
            detail: if known.is_some() {
                format!("Paired  ·  {address}")
            } else {
                address
            },
        });
    }
    for (address, title) in paired {
        rows.push(Row {
            title,
            state: "Paired".into(),
            detail: address,
        });
    }
    for row in &mut rows {
        if row.title.is_empty() {
            row.title = "Unnamed device".into();
        }
    }
    Ok(rows)
}

fn bluez(args: &[&str]) -> Result<String, &'static str> {
    probe::run("bluetoothctl", args, "Bluetooth service unavailable")
}

pub fn current() -> Option<Power> {
    controller(&bluez(&["show"]).ok()?).ok()?.1
}

pub fn snapshot() -> Scan {
    let (adapter, power) = controller(&bluez(&["show"])?)?;
    let mut rows = vec![adapter];
    if rows[0].state == "On" {
        let list = bluez(&["devices", "Paired"])
            .and_then(|paired| inventory(&paired, &bluez(&["devices", "Connected"])?));
        match list {
            Ok(items) if !items.is_empty() => rows.extend(items),
            result => rows.push(Row {
                title: "Devices".into(),
                state: String::new(),
                detail: result
                    .err()
                    .unwrap_or("No paired or connected devices reported")
                    .into(),
            }),
        }
    }
    Ok((rows, power))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_infer_an_active_radio_or_pairing() {
        assert!(controller("No default controller available").is_err());
        assert_eq!(
            controller("Controller ANY\nName: Test").unwrap().0.state,
            "Unknown"
        );
        let (row, power) = controller(
            "Controller 02:00:00:00:00:ab (public)\n  Powered: yes\nName: Radio\n Alias: Laptop",
        )
        .unwrap();
        let power = power.unwrap();
        assert!(power.on);
        assert_eq!(power.adapters, ["02:00:00:00:00:AB"]);
        assert_eq!(row.detail, "Laptop");
        let rows = inventory(
            "Device 00:00:00:00:00:AA Keyboard\nDevice 00:00:00:00:00:BB",
            "Device 00:00:00:00:00:aa Keyboard\nDevice 00:00:00:00:00:cc Headset",
        )
        .unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows[0].detail.starts_with("Paired"));
        assert_eq!(rows[1].state, "Connected");
        assert!(!rows[1].detail.contains("Paired"));
        assert_eq!(rows[2].title, "Unnamed device");
        assert_eq!(rows[2].state, "Paired");
        assert!(devices("Device invalid Keyboard").is_err());
        assert!(devices("Unknown command").is_err());
    }

    #[test]
    fn reject_controls_for_missing_or_ambiguous_power_and_identity() {
        let first = "Controller 02:00:00:00:00:00\n";
        for suffix in [
            "",
            "Powered: off",
            "Powered: yes\nPowered: no",
            "Powered: yes\nController 02:00:00:00:00:AB",
        ] {
            assert!(controller(&format!("{first}{suffix}")).unwrap().1.is_none());
        }
        assert!(controller("Controller ANY\nPowered: yes")
            .unwrap()
            .1
            .is_none());
        assert!(
            !controller(&format!("{first}Powered: no"))
                .unwrap()
                .1
                .unwrap()
                .on
        );
    }
}
