//! Read explicit BlueZ filters. A known device need not be paired or connected.
use crate::{
    details::{Cell, Reader, Row, Snapshot, Source},
    probe,
    radio::{Kind, Power, Reading, Scan},
};
use std::{collections::BTreeMap, process::Command, time::Duration};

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
            detail: field("Alias:").or_else(|| field("Name:")).map_or_else(
                || "Default controller".into(),
                |name| Cell::Literal(name.to_owned()),
            ),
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
        if names
            .insert(address.to_ascii_uppercase(), name.to_owned())
            .is_some()
        {
            return Err(bad);
        }
    }
    Ok(names)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub address: String,
    name: String,
    pub paired: bool,
    pub connected: bool,
}

impl Device {
    fn row(self) -> Row {
        Row {
            title: if self.name.is_empty() {
                "Unnamed device".into()
            } else {
                self.name.clone().into()
            },
            state: if self.connected {
                "Connected"
            } else if self.paired {
                "Paired"
            } else {
                "Not paired"
            }
            .into(),
            detail: Cell::Bluetooth(self),
        }
    }

    // The info query must describe exactly the device behind this button.
    // Never issue a connect on the strength of an old pairing alone.
    fn matches_info(&self, info: &str) -> bool {
        let once = |key: &str| {
            let mut fields = info
                .lines()
                .filter_map(|l| l.trim().strip_prefix(key))
                .map(str::trim);
            let value = fields.next()?;
            fields.next().is_none().then_some(value)
        };
        let flag = |value| if value { "yes" } else { "no" };
        once("Device ")
            .and_then(|d| d.split_whitespace().next())
            .is_some_and(|addr| self.address.eq_ignore_ascii_case(addr))
            && once("Alias:") == Some(self.name.as_str())
            && once("Paired:") == Some(flag(self.paired))
            && once("Connected:") == Some(flag(self.connected))
            && self.paired
            && (self.connected || once("Blocked:") == Some("no"))
    }

    fn request(&self, expected: &Power) -> Result<(), &'static str> {
        let changed = "Device changed or unavailable. Check the list.";
        if !expected.on
            || !valid_address(&self.address)
            || !self.matches_info(&bluez(&["info", &self.address]).map_err(|_| changed)?)
            || current().as_ref() != Some(expected)
        {
            return Err(changed);
        }
        let action = if self.connected {
            "disconnect"
        } else {
            "connect"
        };
        probe::bytes(
            Command::new("bluetoothctl").args([action, &self.address]),
            Duration::from_secs(18),
        )
        .map_err(|_| "Could not change the Bluetooth connection.")?;
        std::thread::sleep(Duration::from_millis(300));
        Ok(())
    }

    fn confirmed(&self, scan: &Scan, expected: &Power) -> bool {
        let Ok((rows, Some(power))) = scan else {
            return false;
        };
        if power != expected {
            return false;
        }
        rows.iter().any(|row| {
            matches!(&row.detail, Cell::Bluetooth(peer)
            if self.address == peer.address && self.paired == peer.paired
            && self.connected != peer.connected && self.name == peer.name)
        })
    }

    pub fn change(self, expected: Power) -> Reading {
        let result = self.request(&expected);
        let scan = snapshot();
        let warning = result.err().or_else(|| {
            (!self.confirmed(&scan, &expected))
                .then_some("Connection change unconfirmed. Refresh to check.")
        });
        Reading { scan, warning }
    }
}

fn inventory(paired: &str, connected: &str) -> Snapshot {
    let mut paired = devices(paired)?;
    let mut rows = Vec::new();
    for (address, name) in devices(connected)? {
        let known = paired.remove(&address);
        rows.push(
            Device {
                address,
                paired: known.is_some(),
                connected: true,
                name: if name.is_empty() {
                    known.unwrap_or_default()
                } else {
                    name
                },
            }
            .row(),
        );
    }
    for (address, title) in paired {
        rows.push(
            Device {
                address,
                name: title,
                paired: true,
                connected: false,
            }
            .row(),
        );
    }
    Ok(rows)
}

// The unfiltered BlueZ cache can also contain old discovery results.
// Keep the filtered lists authoritative for state, names and actions.
fn append_cached(rows: &mut Vec<Row>, text: &str) -> Result<(), &'static str> {
    let mut cache = devices(text)?;
    for row in rows.iter() {
        if let Cell::Bluetooth(peer) = &row.detail {
            cache.remove(&peer.address);
        }
    }
    rows.extend(cache.into_iter().map(|(address, name)| {
        Device {
            address,
            name,
            paired: false,
            connected: false,
        }
        .row()
    }));
    Ok(())
}

fn bluez(args: &[&str]) -> Result<String, &'static str> {
    probe::run("bluetoothctl", args, "Bluetooth service unavailable")
}

pub fn current() -> Option<Power> {
    controller(&bluez(&["show"]).ok()?).ok()?.1
}

fn discovering(text: &str) -> Option<bool> {
    let mut fields = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("Discovering:"))
        .map(str::trim);
    match (fields.next(), fields.next()) {
        (Some("yes"), None) => Some(true),
        (Some("no"), None) => Some(false),
        _ => None,
    }
}

const FAILED: &str = "Could not scan for Bluetooth devices.";
const UNCONFIRMED: &str = "Bluetooth scan unconfirmed. Refresh to check.";

fn discovery_result(output: &[u8]) -> Result<(), &'static str> {
    // bluetoothctl 5.82 also exits zero after a rejected StartDiscovery
    // when --timeout expires. Require a single explicit acknowledgment.
    let mut started = 0;
    for line in output.split(|b| *b == b'\n').map(<[u8]>::trim_ascii) {
        if line.starts_with(b"Failed to start discovery") {
            return Err(FAILED);
        }
        if line == b"Discovery started" {
            started += 1;
        }
    }
    (started == 1).then_some(()).ok_or(UNCONFIRMED)
}

fn discover(expected: &Power) -> Result<(), &'static str> {
    let text = bluez(&["show"])?;
    if !expected.on
        || controller(&text)?.1.as_ref() != Some(expected)
        || discovering(&text) != Some(false)
    {
        return Err("Radio changed. Review the latest status.");
    }
    // The client owns one short BlueZ discovery session. Let it exit
    // instead of trying to stop another application's discovery.
    let output = probe::bytes(
        Command::new("bluetoothctl").args(["--timeout", "5", "scan", "on"]),
        Duration::from_secs(8),
    )
    .map_err(|_| FAILED)?;
    discovery_result(&output)
}

pub fn request_scan(expected: Power) -> Reading {
    let result = discover(&expected);
    let scan = snapshot();
    let warning = result.err().or_else(|| {
        let confirmed = scan.as_ref().is_ok_and(|(rows, power)| {
            power.as_ref() == Some(&expected)
                && matches!(
                    rows.first().map(|row| &row.title),
                    Some(Cell::BluetoothDiscovery { .. })
                )
        });
        (!confirmed).then_some(UNCONFIRMED)
    });
    Reading { scan, warning }
}

pub fn snapshot() -> Scan {
    let (adapter, power) = controller(&bluez(&["show"])?)?;
    let mut rows = vec![adapter];
    if rows[0].state == Cell::Label("On") {
        let mut list = bluez(&["devices", "Paired"])
            .and_then(|paired| inventory(&paired, &bluez(&["devices", "Connected"])?));
        if let (Some(expected), Ok(items)) = (&power, &mut list) {
            // A missing or malformed auxiliary list must not remove the
            // paired devices. Never mix rows across a controller change.
            let cache = bluez(&["devices"]).and_then(|text| append_cached(items, &text));
            let text = bluez(&["show"])?;
            let (mut adapter, observed) = controller(&text)?;
            if observed.as_ref() != Some(expected) {
                return Err("Radio changed. Review the latest status.");
            }
            if let (Ok(()), Some(active)) = (cache, discovering(&text)) {
                adapter.title = Cell::BluetoothDiscovery { active };
            }
            rows[0] = adapter;
        }
        match list {
            Ok(items) if !items.is_empty() => rows.extend(items),
            result => rows.push(Row {
                title: "Devices".into(),
                state: "".into(),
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
    fn discovery_requires_an_unambiguous_state_and_explicit_acknowledgment() {
        assert_eq!(
            discovering("Alias: Discovering: yes\n Discovering: no"),
            Some(false)
        );
        assert_eq!(discovering("Discovering: yes"), Some(true));
        for state in [
            "",
            "Discovering:",
            "Discovering: unknown",
            "Discovering: no\nDiscovering: no",
            "Discovering: no\nDiscovering: yes",
        ] {
            assert_eq!(discovering(state), None);
        }
        assert!(
            discovery_result(b"SetDiscoveryFilter success\nDiscovery started\r\n[CHG] Device")
                .is_ok()
        );
        assert_eq!(
            discovery_result(b"Failed to start discovery: org.bluez.Error.Rejected"),
            Err(FAILED)
        );
        assert_eq!(
            discovery_result(b"SetDiscoveryFilter success"),
            Err(UNCONFIRMED)
        );
        for text in [
            "",
            "SetDiscoveryFilter success",
            "Failed to start discovery: org.bluez.Error.Rejected",
            "[NEW] Device 02:00:00:00:00:01 Discovery started",
            "Discovery started\nFailed to start discovery: org.bluez.Error.Failed",
            "Discovery started\nDiscovery started",
        ] {
            assert!(discovery_result(text.as_bytes()).is_err());
        }
    }

    #[test]
    fn cached_peers_cannot_replace_filtered_entries_or_acquire_actions() {
        let original = || {
            inventory(
                "Device 00:00:00:00:00:aa Headphones",
                "Device 00:00:00:00:00:bb Keyboard",
            )
            .unwrap()
        };
        let mut rows = original();
        for bad in [
            "Device 00:00:00:00:00:cc Mouse\nDevice 00:00:00:00:00:CC Mouse",
            "Device 00:00:00:00:00:cc Mouse\nUnexpected reply",
            "Device 00:00:00:00:00:cc Mouse\x1b[0m",
        ] {
            assert!(append_cached(&mut rows, bad).is_err());
            assert_eq!(rows, original());
        }
        append_cached(
            &mut rows,
            "Device 00:00:00:00:00:AA Old name\nDevice 00:00:00:00:00:BB Old keyboard\n\
             Device 00:00:00:00:00:cc Headphones\nDevice 00:00:00:00:00:dd",
        )
        .unwrap();
        assert_eq!(&rows[..2], &original());
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[2].english().title, "Headphones");
        assert_eq!(rows[2].english().detail, "00:00:00:00:00:CC");
        assert_eq!(rows[3].english().title, "Unnamed device");
        for row in &rows[2..] {
            assert_eq!(row.english().state, "Not paired");
            assert!(
                matches!(&row.detail, Cell::Bluetooth(peer) if !peer.paired && !peer.connected)
            );
        }
    }

    #[test]
    fn never_infer_an_active_radio_or_pairing() {
        assert!(controller("No default controller available").is_err());
        assert_eq!(
            controller("Controller ANY\nName: Test")
                .unwrap()
                .0
                .english()
                .state,
            "Unknown"
        );
        let (row, power) = controller(
            "Controller 02:00:00:00:00:ab (public)\n  Powered: yes\nName: Radio\n Alias: Laptop",
        )
        .unwrap();
        let power = power.unwrap();
        assert!(power.on);
        assert_eq!(power.adapters, ["02:00:00:00:00:AB"]);
        assert_eq!(row.english().detail, "Laptop");
        let rows = inventory(
            "Device 00:00:00:00:00:AA Keyboard\nDevice 00:00:00:00:00:BB",
            "Device 00:00:00:00:00:aa Keyboard\nDevice 00:00:00:00:00:cc Headset",
        )
        .unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows[0].english().detail.starts_with("Paired"));
        assert_eq!(rows[1].english().state, "Connected");
        assert!(!rows[1].english().detail.contains("Paired"));
        assert_eq!(rows[2].english().title, "Unnamed device");
        assert_eq!(rows[2].english().state, "Paired");
        assert!(devices("Device invalid Keyboard").is_err());
        assert!(devices("Unknown command").is_err());
    }

    #[test]
    fn device_info_requires_the_same_peer_pairing_and_connection() {
        let info = "Device 02:00:00:00:00:aa (public)\nAlias: Audio\nPaired: yes\nBlocked: no\nConnected: no";
        let mut peer = Device {
            address: "02:00:00:00:00:AA".into(),
            name: "Audio".into(),
            paired: true,
            connected: false,
        };
        assert!(peer.matches_info(info));
        for (from, to) in [
            ("aa", "ab"),
            ("Audio", "Sound"),
            ("Alias:", "Name:"),
            ("Paired: yes", "Paired: no"),
            ("Blocked: no", "Blocked: yes"),
            ("Blocked: no", ""),
            ("Connected: no", "Connected: yes"),
            ("Connected: no", "Connected: no\nConnected: no"),
            ("Audio", "Audio\nAlias: Other"),
        ] {
            assert!(!peer.matches_info(&info.replace(from, to)));
        }
        peer.connected = true;
        let online = info.replace("Connected: no", "Connected: yes");
        assert!(peer.matches_info(&online));
        peer.paired = false;
        assert!(!peer.matches_info(&online.replace("Paired: yes", "Paired: no")));
        assert!(devices("Device 02:00:00:00:00:aa A\nDevice 02:00:00:00:00:AA A").is_err());
    }

    #[test]
    fn fresh_inventory_must_show_the_requested_change_on_the_same_controller() {
        let paired = "Device 02:00:00:00:00:01 Audio";
        let peer = Device {
            address: "02:00:00:00:00:01".into(),
            name: "Audio".into(),
            paired: true,
            connected: false,
        };
        let expected = Power {
            adapters: vec!["02:00:00:00:00:00".into()],
            on: true,
        };
        let result = |paired, connected| {
            Ok((
                inventory(paired, connected).unwrap(),
                Some(expected.clone()),
            ))
        };
        let confirmed = result(paired, paired);
        assert!(peer.confirmed(&confirmed, &expected));
        assert!(!peer.confirmed(&result("", paired), &expected));
        assert!(!peer.confirmed(&result(paired, ""), &expected));
        assert!(!peer.confirmed(
            &result(paired, &paired.replace("Audio", "Other")),
            &expected
        ));
        assert!(!peer.confirmed(
            &confirmed,
            &Power {
                on: true,
                adapters: vec!["02:00:00:00:00:02".into()]
            }
        ));
        assert!(!peer.confirmed(&Err("No service"), &expected));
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
