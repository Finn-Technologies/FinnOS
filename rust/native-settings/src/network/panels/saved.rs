//! Read saved profiles separately from cached scans, including profiles
//! outside radio range. The secret fields are never requested.
use super::profile::{self, INVALID, UNAVAILABLE};
use crate::{
    details::{Cell, Links, Query, Row, Snapshot},
    network::terse,
    probe,
};
use std::{collections::BTreeMap, sync::Arc};

pub(super) const WIFI: &str = "802-11-wireless";
pub(super) const FIELDS: &str = concat!(
    "connection.id,connection.uuid,connection.type,connection.autoconnect,",
    "connection.autoconnect-priority,connection.metered,802-11-wireless.ssid,",
    "802-11-wireless.hidden,802-11-wireless.cloned-mac-address,802-11-wireless.mode,",
    "802-11-wireless-security.key-mgmt,GENERAL.STATE,GENERAL.DEVICES,GENERAL.UUID"
);

pub(super) fn list() -> Links {
    profiles(&probe::run(
        "nmcli",
        &[
            "-t",
            "-f",
            "NAME,UUID,TYPE,AUTOCONNECT,ACTIVE",
            "connection",
            "show",
        ],
        UNAVAILABLE,
    )?)
}

fn flag(value: &str) -> Result<bool, &'static str> {
    match value {
        "yes" => Ok(true),
        "no" => Ok(false),
        _ => Err(INVALID),
    }
}

fn profiles(text: &str) -> Links {
    let mut seen = BTreeMap::new();
    let mut rows = Vec::new();
    for line in text.lines().filter(|s| !s.is_empty()) {
        let [name, id, kind, auto, active] = terse(line, INVALID)?;
        if kind != WIFI {
            continue;
        }
        if name.trim().is_empty() || !profile::uuid(&id) {
            return Err(INVALID);
        }
        let active = flag(&active)?;
        let auto = flag(&auto)?;
        // Multiple active devices can refer to the same profile. Names
        // usually match the SSID, but neither is a unique identifier.
        let info = (name.clone(), auto, active);
        if let Some(previous) = seen.insert(id.clone(), info.clone()) {
            if previous != info {
                return Err(INVALID);
            }
            continue;
        }
        let row = Row {
            title: name.clone().into(),
            state: Cell::SavedStatus(id.clone(), active),
            detail: if auto {
                "Connects automatically"
            } else {
                "Manual"
            }
            .into(),
        };
        let query: Query = Arc::new(move || {
            let text = profile::query(&id, FIELDS, "Could not read the saved network.")?;
            details(&text, &id, &name)
        });
        rows.push((row, query));
    }
    Ok(rows)
}

// Unlike the saved fields, GENERAL belongs to the current connection.
// An inactive profile may omit the section entirely. Never present its
// automatic connection policy or a cached list flag as a live status.
fn link_status(fields: &BTreeMap<&str, &str>, id: &str) -> Result<Cell, &'static str> {
    let state = fields.get("GENERAL.STATE").copied().unwrap_or("");
    let devices = fields.get("GENERAL.DEVICES").copied().unwrap_or("");
    let uuid = fields.get("GENERAL.UUID").copied().unwrap_or("");
    if state.is_empty() && devices.is_empty() && uuid.is_empty() {
        return Ok("".into());
    }
    if uuid != id {
        return Err(profile::CHANGED);
    }
    Ok(match state {
        "activated" if !devices.trim().is_empty() && devices != "--" => {
            Cell::Joined("  ·  ", vec!["Connected".into(), devices.to_owned().into()])
        }
        "activating" => "Connecting…".into(),
        "deactivating" => "Disconnecting…".into(),
        "deactivated" => "Inactive".into(),
        _ => "Unknown".into(),
    })
}

fn details(text: &str, id: &str, name: &str) -> Snapshot {
    let fields = profile::fields(text, id, name, WIFI)?;
    let get = |k: &str| fields.get(k).copied().unwrap_or("");
    let literal = |value: &str| -> Cell {
        match value {
            "" => "Not reported".into(),
            s => s.to_owned().into(),
        }
    };
    let enabled = |key: &str| flag(get(key)).map(|on| if on { "On" } else { "Off" });
    let priority = get("connection.autoconnect-priority")
        .parse::<i32>()
        .map_err(|_| INVALID)?;
    let rank = match priority.cmp(&0) {
        std::cmp::Ordering::Greater => "High",
        std::cmp::Ordering::Equal => "Normal",
        std::cmp::Ordering::Less => "Low",
    };
    let metered = match get("connection.metered") {
        "yes" => "Metered",
        "no" => "Not metered",
        "unknown" => "Automatic",
        _ => "Not reported",
    };
    let mode = match get("802-11-wireless.mode") {
        "infrastructure" => "Infrastructure".into(),
        "ap" => "Access point".into(),
        "adhoc" => "Ad hoc".into(),
        "mesh" => "Mesh".into(),
        value => literal(value),
    };
    // Report the configured mechanism. It doesn't establish which
    // security protocol was negotiated on a live connection.
    let mechanism = match get("802-11-wireless-security.key-mgmt") {
        "sae" => "SAE".to_owned().into(),
        "wpa-psk" => "WPA-PSK".to_owned().into(),
        "wpa-eap" => "WPA-EAP".to_owned().into(),
        "wpa-eap-suite-b-192" => "WPA-EAP Suite B 192".to_owned().into(),
        "ieee8021x" => "IEEE 802.1X".to_owned().into(),
        "owe" => "OWE".to_owned().into(),
        value => literal(value),
    };
    let mac = profile::mac_policy(get("802-11-wireless.cloned-mac-address"));
    let row = |title: &'static str, detail: Cell| Row {
        title: title.into(),
        state: "".into(),
        detail,
    };
    let selected = super::Profile::parse(&fields);
    Ok(vec![
        Row {
            title: if selected.is_some() {
                Cell::Button("Profile", super::ADAPTERS, "Devices")
            } else {
                "Profile".into()
            },
            state: mode,
            detail: selected.map_or_else(|| name.to_owned().into(), |p| Cell::Saved(Box::new(p))),
        },
        Row {
            title: "SSID".into(),
            state: link_status(&fields, id)?,
            detail: literal(get("802-11-wireless.ssid")),
        },
        row("Hidden network", enabled("802-11-wireless.hidden")?.into()),
        row("Key management", mechanism),
        row(
            "Connect automatically",
            enabled("connection.autoconnect")?.into(),
        ),
        Row {
            title: "Priority".into(),
            state: rank.into(),
            detail: priority.to_string().into(),
        },
        row("Metered network", metered.into()),
        row("MAC address", mac),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    const ID: &str = "e1285c26-4f23-4514-8a01-113d374bef77";
    const DATA:&str="connection.id:Üniversite: Nord\\West\nconnection.uuid:e1285c26-4f23-4514-8a01-113d374bef77\n\
        connection.type:802-11-wireless\nconnection.autoconnect:yes\nconnection.autoconnect-priority:20\n\
        connection.metered:yes\n802-11-wireless.ssid:Review café\n802-11-wireless.hidden:yes\n\
        802-11-wireless.cloned-mac-address:stable\n802-11-wireless.mode:infrastructure\n\
        802-11-wireless-security.key-mgmt:sae\n";

    #[test]
    fn deduplicate_only_the_same_profile() {
        let text = format!("Settings:{ID}:{WIFI}:yes:yes");
        let list=profiles(&format!("{text}\n{text}\nSettings:9bba7f04-7d82-4c21-b606-45f3483b2684:{WIFI}:no:no\nWired:other:802-3-ethernet:no:no")).unwrap();
        assert_eq!(list.len(), 2);
        let first = list[0].0.visible(Language::German);
        assert_eq!(first.title, "Settings");
        assert_eq!(first.state, "Aktiv");
        assert_eq!(first.detail, "Verbindet automatisch");
        assert_eq!(list[1].0.english().detail, "Manual");
        assert!(profiles("").unwrap().is_empty());
        for bad in [
            text.replace(ID, "--help"),
            text.replace("yes", "unknown"),
            format!("{text}\n{}", text.replace("Settings", "Other")),
        ] {
            assert!(profiles(&bad).is_err());
        }
    }

    #[test]
    fn link_status_uses_the_live_uuid_and_preserves_interface_names() {
        let read = |status: &str, device: &str, uuid: &str| {
            details(
                &format!(
                    "{DATA}GENERAL.STATE:{status}\nGENERAL.DEVICES:{device}\nGENERAL.UUID:{uuid}\n"
                ),
                ID,
                r"Üniversite: Nord\West",
            )
        };
        let active = read("activated", "Display", ID).unwrap();
        let visible = active[1].visible(Language::German);
        assert_eq!(visible.state, "Verbunden  ·  Display");
        assert_eq!(visible.detail, "Review café");
        assert!(matches!(active[0].detail, Cell::Saved(_)));
        assert_eq!(read("activated", "wlan0", "other"), Err(profile::CHANGED));
        assert_eq!(read("activated", "wlan0", ""), Err(profile::CHANGED));
        for (state, device, expected) in [
            ("activating", "wlan0", "Connecting…"),
            ("deactivating", "wlan0", "Disconnecting…"),
            ("activated", "", "Unknown"),
            ("activated", "--", "Unknown"),
            ("deactivated", "", "Inactive"),
            ("unrecognized", "wlan0", "Unknown"),
        ] {
            assert_eq!(
                read(state, device, ID).unwrap()[1].english().state,
                expected
            );
        }
    }

    #[test]
    fn preserve_raw_ssid_and_reject_an_unrelated_or_changed_profile() {
        let read = |data: &str| details(data, ID, r"Üniversite: Nord\West");
        let rows = read(DATA).unwrap();
        assert_eq!(rows[0].english().detail, r"Üniversite: Nord\West");
        assert_eq!(rows[1].english().detail, "Review café");
        assert!(rows[1].english().state.is_empty());
        assert_eq!(rows[0].visible(Language::German).state, "Infrastruktur");
        assert_eq!(rows[3].english().detail, "SAE");
        assert_eq!(rows[5].english().state, "High");
        assert_eq!(rows[5].english().detail, "20");
        assert_eq!(rows[6].visible(Language::Turkish).detail, "Kotalı");
        assert_eq!(rows[7].english().detail, "Stable");
        for old in [ID, WIFI, "Nord"] {
            assert_eq!(read(&DATA.replace(old, "other")), Err(profile::CHANGED));
        }
        assert_eq!(read(&DATA.replace(":20", ":many")), Err(INVALID));
        let unknown = read(
            &DATA
                .replace(":20", ":-8")
                .replace("metered:yes", "metered:unknown")
                .replace("802-11-wireless-security.key-mgmt:sae", "")
                .replace(":stable", ":"),
        )
        .unwrap();
        assert_eq!(unknown[3].english().detail, "Not reported");
        assert_eq!(unknown[5].english().state, "Low");
        assert_eq!(unknown[6].english().detail, "Automatic");
        assert_eq!(unknown[7].english().detail, "Default");
    }
}
