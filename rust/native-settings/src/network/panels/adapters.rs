//! Review one saved Wi-Fi profile on the devices reported by NetworkManager.
//! Never accept a display string as an object path or create a new connection.
use super::{
    profile::{CHANGED, INVALID, UNAVAILABLE},
    saved::WIFI,
    Profile,
};
use crate::{
    details::{Cell, Row, Snapshot},
    network::terse,
    probe,
};
use std::{
    collections::BTreeSet,
    process::Command,
    sync::mpsc::{self, Receiver},
    time::Duration,
};

const SERVICE: &str = "org.freedesktop.NetworkManager";
const ROOT: &str = "/org/freedesktop/NetworkManager";
const FAILED: &str = "Could not change the Wi-Fi connection.";
const UNCERTAIN: &str = "Connection change unconfirmed. Refresh to check.";
const PROFILE_FIELDS: &str = "NAME,UUID,TYPE,ACTIVE,STATE,DBUS-PATH,ACTIVE-PATH";
const DEVICE_FIELDS: &str = "DEVICE,TYPE,STATE,CON-UUID,DBUS-PATH";

fn bus(args: &[&str]) -> Result<String, &'static str> {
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

fn object(s: &str, category: &str) -> bool {
    s.strip_prefix(ROOT)
        .and_then(|suffix| suffix.strip_prefix(category))
        .is_some_and(decimal)
}

fn owner() -> Result<String, &'static str> {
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

fn available(reply: &str, profile: &str) -> bool {
    // busctl prints an array of typed D-Bus paths with an explicit length.
    // A truncated response or a substring of another profile is insufficient.
    let mut words = reply.split_ascii_whitespace();
    if words.next() != Some("ao") {
        return false;
    }
    let Some(count) = words.next().and_then(|s| s.parse::<usize>().ok()) else {
        return false;
    };
    let mut entries = BTreeSet::new();
    for word in words {
        let Some(path) = word.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
            return false;
        };
        if !object(path, "/Settings/") || !entries.insert(path) {
            return false;
        }
    }
    entries.len() == count && entries.contains(profile)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Identity {
    path: String,
    active: Option<String>,
}

fn identify(text: &str, selected: &Profile) -> Result<Identity, &'static str> {
    let mut found = None;
    let mut paths = BTreeSet::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let [name, id, kind, flag, state, path, active] = terse(line, INVALID)?;
        if !object(&path, "/Settings/")
            || !paths.insert(path.clone())
            || (!active.is_empty()
                && (!object(&active, "/ActiveConnection/") || !paths.insert(active.clone())))
        {
            return Err(INVALID);
        }
        if !id.eq_ignore_ascii_case(selected.uuid()) {
            continue;
        }
        if found.is_some() || id != selected.uuid() || name != selected.name() || kind != WIFI {
            return Err(CHANGED);
        }
        let active = match (flag.as_str(), state.as_str(), active.as_str()) {
            ("no", "", "") if selected.live().is_none() => None,
            ("yes", "activated", p)
                if !p.is_empty()
                    && matches!(selected.live(), Some(("activated", d, uuid))
                    if !d.trim().is_empty() && d != "--" && uuid == id) =>
            {
                Some(active)
            }
            _ => return Err(CHANGED),
        };
        found = Some(Identity { path, active });
    }
    found.ok_or(CHANGED)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Device {
    name: String,
    state: String,
    uuid: String,
    path: String,
}

fn devices(text: &str) -> Result<Vec<Device>, &'static str> {
    let mut rows = Vec::new();
    let mut names = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let [name, kind, state, uuid, path] = terse(line, INVALID)?;
        if kind != "wifi" {
            continue;
        }
        if name.trim().is_empty()
            || !object(&path, "/Devices/")
            || !paths.insert(path.clone())
            || !names.insert(name.clone())
            || state.is_empty()
        {
            return Err(INVALID);
        }
        rows.push(Device {
            name,
            state,
            uuid,
            path,
        });
    }
    Ok(rows)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    profile: Profile,
    focus: String,
    owner: String,
    id: Identity,
    device: Device,
}

impl Binding {
    pub fn uuid(&self) -> &str {
        self.profile.uuid()
    }
    pub fn key(&self) -> &str {
        &self.focus
    }
    pub fn connected(&self) -> bool {
        self.id.active.is_some()
    }

    fn observed(&self) -> Result<Self, &'static str> {
        let snapshot = Inventory::read(&self.profile)?;
        let device = snapshot
            .devices
            .iter()
            .find(|d| d.path == self.device.path && d.name == self.device.name)
            .ok_or(CHANGED)?;
        Ok(snapshot.binding(device))
    }

    fn send(&self) -> Result<Option<String>, &'static str> {
        if let Some(path) = &self.id.active {
            let result = bus(&[
                "call",
                &self.owner,
                ROOT,
                SERVICE,
                "DeactivateConnection",
                "o",
                path,
            ])?;
            return if result.trim().is_empty() {
                Ok(None)
            } else {
                Err(INVALID)
            };
        }
        let result = bus(&[
            "call",
            &self.owner,
            ROOT,
            SERVICE,
            "ActivateConnection",
            "ooo",
            &self.id.path,
            &self.device.path,
            "/",
        ])?;
        result
            .trim()
            .strip_prefix("o \"")
            .and_then(|s| s.strip_suffix('"'))
            .filter(|s| object(s, "/ActiveConnection/"))
            .map(|p| Some(p.to_owned()))
            .ok_or(INVALID)
    }

    fn matches(&self, after: &Self, expected: Option<&str>) -> bool {
        self.owner == after.owner
            && self.id.path == after.id.path
            && self.device.path == after.device.path
            && self.device.name == after.device.name
            && self.profile.same_settings(&after.profile)
            && after.id.active.as_deref() == expected
            && if expected.is_some() {
                after.device.state == "connected"
                    && after.device.uuid == self.profile.uuid()
                    && after.profile.live()
                        == Some(("activated", after.device.name.as_str(), self.profile.uuid()))
            } else {
                after.device.state == "disconnected" && after.device.uuid.is_empty()
            }
    }

    fn request(self) -> Result<(), &'static str> {
        let before = Inventory::read(&self.profile)?;
        if before.target(&self.device).as_ref() != Some(&self) || owner()? != self.owner {
            return Err(CHANGED);
        }
        // Only the previously observed daemon can receive this request.
        // One delayed read distinguishes acceptance from a confirmed link.
        let result = self.send();
        if result.is_ok() {
            std::thread::sleep(Duration::from_millis(600));
        }
        let after = self.observed().map_err(|_| UNCERTAIN)?;
        match result {
            Ok(path) if self.matches(&after, path.as_deref()) => Ok(()),
            Err(UNAVAILABLE) if self == after => Err(FAILED),
            _ => Err(UNCERTAIN),
        }
    }

    pub fn start(self) -> Receiver<Result<(), String>> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(self.request().map_err(str::to_owned));
        });
        rx
    }
}

struct Inventory {
    profile: Profile,
    owner: String,
    id: Identity,
    power: &'static str,
    devices: Vec<Device>,
}

impl Inventory {
    fn read(selected: &Profile) -> Result<Self, &'static str> {
        let daemon = owner()?;
        let profile = selected
            .reread()
            .filter(|p| p.same_settings(selected))
            .ok_or(CHANGED)?;
        let report = probe::run(
            "nmcli",
            &["-t", "-f", PROFILE_FIELDS, "connection", "show"],
            UNAVAILABLE,
        )?;
        let id = identify(&report, &profile)?;
        let power = match probe::run(
            "nmcli",
            &["-t", "-f", "WIFI-HW,WIFI", "general"],
            UNAVAILABLE,
        )?
        .trim()
        {
            "enabled:enabled" => "On",
            "enabled:disabled" => "Off",
            "disabled:enabled" | "disabled:disabled" => "Blocked",
            _ => "Unknown",
        };
        let report = probe::run(
            "nmcli",
            &["-t", "-f", DEVICE_FIELDS, "dev", "status"],
            UNAVAILABLE,
        )?;
        let devices = devices(&report)?;
        if owner()? != daemon {
            return Err(CHANGED);
        }
        Ok(Self {
            profile,
            owner: daemon,
            id,
            power,
            devices,
        })
    }

    fn binding(&self, device: &Device) -> Binding {
        Binding {
            // An object path may be reused when the service restarts.
            // Keep focus through a status change on this exact device.
            focus: format!(
                "{} {} {} {}",
                self.owner, self.id.path, device.path, device.name
            ),
            profile: self.profile.clone(),
            owner: self.owner.clone(),
            id: self.id.clone(),
            device: device.clone(),
        }
    }

    fn target(&self, device: &Device) -> Option<Binding> {
        if self.power != "On" || !self.devices.contains(device) {
            return None;
        }
        let mut assigned = self
            .devices
            .iter()
            .filter(|d| d.uuid.eq_ignore_ascii_case(self.profile.uuid()));
        if self.id.active.is_some() {
            if device.state != "connected"
                || device.uuid != self.profile.uuid()
                || assigned.next() != Some(device)
                || assigned.next().is_some()
                || self.profile.live()
                    != Some(("activated", device.name.as_str(), self.profile.uuid()))
            {
                return None;
            }
        } else {
            if device.state != "disconnected"
                || !device.uuid.is_empty()
                || assigned.next().is_some()
            {
                return None;
            }
            let reply = bus(&[
                "get-property",
                &self.owner,
                &device.path,
                "org.freedesktop.NetworkManager.Device",
                "AvailableConnections",
            ])
            .ok()?;
            if !available(&reply, &self.id.path) {
                return None;
            }
        }
        Some(self.binding(device))
    }
}

pub(super) fn rows(selected: &Profile) -> Snapshot {
    let inv = Inventory::read(selected)?;
    let mut rows = vec![
        Row {
            title: "Wi-Fi".into(),
            state: inv.power.into(),
            detail: Cell::Format("Profile  %1", selected.name().to_owned()),
        },
        Row {
            title: "SSID".into(),
            state: if inv.id.active.is_some() {
                "Active"
            } else {
                "Inactive"
            }
            .into(),
            detail: selected.ssid().to_owned().into(),
        },
    ];
    if inv.devices.is_empty() {
        rows.push(Row {
            title: "Wi-Fi".into(),
            state: "".into(),
            detail: "No Wi-Fi adapter reported".into(),
        });
    }
    for device in &inv.devices {
        let detail = match inv.target(device) {
            Some(binding) => Cell::Binding(Box::new(binding)),
            None if device.state == "connected" && device.uuid != selected.uuid() => {
                "Another connection is active".into()
            }
            None => "Unavailable".into(),
        };
        rows.push(Row {
            title: device.name.clone().into(),
            state: "".into(),
            detail,
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    const PATH: &str = "/org/freedesktop/NetworkManager/Settings/2";
    const DEV: &str = "/org/freedesktop/NetworkManager/Devices/8";
    const LINK: &str = "/org/freedesktop/NetworkManager/ActiveConnection/4";
    const ID: &str = "e1285c26-4f23-4514-8a01-113d374bef77";
    const NAME: &str = r"Üniversite: Nord\West";

    fn profile(active: bool) -> Profile {
        let mut fields = std::collections::BTreeMap::from([
            ("connection.uuid", ID),
            ("connection.id", NAME),
            ("connection.type", WIFI),
            ("802-11-wireless.mode", "infrastructure"),
            ("802-11-wireless.ssid", "Review café"),
            ("802-11-wireless.hidden", "yes"),
            ("connection.autoconnect", "no"),
            ("connection.autoconnect-priority", "0"),
            ("connection.metered", "unknown"),
            ("802-11-wireless.cloned-mac-address", ""),
        ]);
        if active {
            fields.extend([
                ("GENERAL.UUID", ID),
                ("GENERAL.DEVICES", "guest0"),
                ("GENERAL.STATE", "activated"),
            ]);
        }
        Profile::parse(&fields).unwrap()
    }

    fn inventory(active: bool) -> Inventory {
        let profile = profile(active);
        let status = if active {
            format!("yes:activated:{PATH}:{LINK}")
        } else {
            format!("no::{PATH}:")
        };
        let report = format!("Üniversite\\: Nord\\\\West:{ID}:{WIFI}:{status}");
        let id = identify(&report, &profile).unwrap();
        let state = if active {
            format!("connected:{ID}")
        } else {
            "disconnected:".into()
        };
        let devices = devices(&format!("guest0:wifi:{state}:{DEV}")).unwrap();
        Inventory {
            profile,
            id,
            owner: ":1.88".to_owned(),
            power: "On",
            devices,
        }
    }

    #[test]
    fn typed_paths_must_be_exactly_reported_and_unique() {
        let array = format!("ao 1 \"{PATH}\"");
        assert!(available(&array, PATH));
        for bad in [
            array.replace("ao 1", "ao 2"),
            array.replace("ao", "as"),
            array.replace("/2", "/21"),
            format!("ao 2 \"{PATH}\" \"{PATH}\""),
            format!("ao 2 \"{PATH}\" \"{DEV}\""),
            format!("ao 1 {PATH}"),
        ] {
            assert!(!available(&bad, PATH), "{bad}");
        }
        for bad in [
            format!("{LINK}/1"),
            format!("{LINK}x"),
            "--help".into(),
            DEV.into(),
            PATH.into(),
        ] {
            assert!(!object(&bad, "/ActiveConnection/"));
        }
    }

    #[test]
    fn mismatched_profiles_and_interfaces_are_never_targets() {
        let line = format!("Üniversite\\: Nord\\\\West:{ID}:{WIFI}:no::{PATH}:");
        for text in [
            format!("{line}\n{line}"),
            line.replace(WIFI, "vpn"),
            line.replace("Nord", "Other"),
            line.replace(PATH, DEV),
            line.replace("no::", "yes:activating:"),
        ] {
            assert!(identify(&text, &profile(false)).is_err());
        }
        assert!(identify(&line, &profile(true)).is_err());
        let iface = format!("w0:wifi:disconnected::{DEV}");
        for bad in [
            format!("{iface}\n{iface}"),
            format!("{iface}\n{iface}9"),
            format!("{iface}\n{}", iface.replace("w0", "w1")),
            iface.replace(DEV, PATH),
        ] {
            assert!(devices(&bad).is_err());
        }
    }

    #[test]
    fn restarted_services_and_reused_paths_do_not_inherit_focus() {
        let mut inv = inventory(false);
        let connect = inv.binding(&inv.devices[0]);
        let next = inventory(true);
        let disconnect = next.binding(&next.devices[0]);
        assert_eq!(connect.key(), disconnect.key());
        inv.owner = ":1.99".into();
        assert_ne!(connect.key(), inv.binding(&inv.devices[0]).key());
        inv.owner = connect.owner.clone();
        inv.devices[0].name.push('9');
        assert_ne!(connect.key(), inv.binding(&inv.devices[0]).key());
    }

    #[test]
    fn reject_a_shared_active_path_or_missing_live_status() {
        let report = format!("Üniversite\\: Nord\\\\West:{ID}:{WIFI}:yes:activated:{PATH}:{LINK}");
        let duplicate = format!("{report}\nOther:9bba7f04-7d82-4c21-b606-45f3483b2680:{WIFI}:yes:activated:{PATH}3:{LINK}");
        assert!(identify(&duplicate, &profile(true)).is_err());
        assert!(identify(&report, &profile(false)).is_err());
    }

    #[test]
    fn disconnect_requires_unique_active_device_and_power() {
        let mut inv = inventory(true);
        let dev = inv.devices[0].clone();
        assert!(inv.target(&dev).unwrap().connected());
        for power in ["Unknown", "Off", "Blocked"] {
            inv.power = power;
            assert!(inv.target(&dev).is_none());
        }
        inv.power = "On";
        inv.devices.push(Device {
            name: "guest1".into(),
            path: format!("{DEV}2"),
            ..dev.clone()
        });
        assert!(inv.target(&dev).is_none());
        inv.devices.remove(0);
        assert!(inv.target(&dev).is_none());
        assert!(inv.target(&inv.devices[0]).is_none());
    }

    #[test]
    fn confirmation_binds_the_owner_paths_device_and_transition() {
        let before = inventory(false);
        let after = inventory(true);
        let off = before.binding(&before.devices[0]);
        let on = after.binding(&after.devices[0]);
        assert!(off.matches(&on, Some(LINK)));
        assert!(on.matches(&off, None));
        assert!(!off.matches(&on, Some(&format!("{LINK}2"))));
        for field in 0..5 {
            let mut changed = on.clone();
            match field {
                0 => changed.owner.push('2'),
                1 => changed.device.name.push('2'),
                2 => changed.device.path.push('2'),
                3 => changed.id.path.push('2'),
                _ => changed.device.uuid.clear(),
            }
            assert!(!off.matches(&changed, Some(LINK)));
        }
    }
}
