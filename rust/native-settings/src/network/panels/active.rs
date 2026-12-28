//! Inspect the first active wired or wireless profile, matching Settings.
//! Request only the display fields, never secrets or unrelated sections.
mod hardware;
mod link;
use super::profile::{self, uuid, CHANGED, INVALID, UNAVAILABLE};
use crate::{
    details::{Cell, Row, Snapshot},
    network::terse,
    probe,
};
pub use link::Link;
pub(super) use link::{address, Editor};
const FIELDS: &str = concat!(
    "connection.id,connection.type,connection.uuid,connection.autoconnect,",
    "ipv4.method,ipv4.addresses,ipv4.gateway,ipv4.dns,ipv4.dns-search,ipv4.ignore-auto-dns,",
    "ipv6.method,802-3-ethernet.mtu,802-11-wireless.mtu,",
    "802-3-ethernet.cloned-mac-address,802-11-wireless.cloned-mac-address,GENERAL.DEVICES,",
    "IP4.ADDRESS,IP4.GATEWAY,IP4.DNS,IP4.DOMAIN,IP6.ADDRESS,IP6.GATEWAY,IP6.DNS"
);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Profile {
    name: String,
    device: String,
    kind: String,
    uuid: String,
}

fn selected(text: &str) -> Result<Option<Profile>, &'static str> {
    for line in text.lines().filter(|s| !s.is_empty()) {
        let [name, device, kind, id] = terse(line, INVALID)?;
        if !matches!(kind.as_str(), "802-3-ethernet" | "802-11-wireless") {
            continue;
        }
        if !uuid(&id) || name.is_empty() || !hardware::interface(&device) {
            return Err(INVALID);
        }
        return Ok(Some(Profile {
            name,
            device,
            kind,
            uuid: id,
        }));
    }
    Ok(None)
}

pub(super) fn snapshot() -> Snapshot {
    let current = probe::run(
        "nmcli",
        &[
            "-t",
            "-e",
            "yes",
            "-f",
            "NAME,DEVICE,TYPE,UUID",
            "connection",
            "show",
            "--active",
        ],
        UNAVAILABLE,
    )?;
    let Some(profile) = selected(&current)? else {
        return Ok(Vec::new());
    };
    let data = profile::query(&profile.uuid, FIELDS, UNAVAILABLE)?;
    let mut rows = profile.rows(&data)?;
    if let Some(device) = hardware::read(&profile)? {
        address::controls(&mut rows);
        rows.extend(device);
    } else {
        // Keep the profile visible, but don't edit it without a
        // second identity check against the actual device.
        rows[0].detail = profile.device.into();
        rows.push(Row {
            title: "Hardware".into(),
            state: "".into(),
            detail: "Not reported".into(),
        });
    }
    Ok(rows)
}

fn method(name: &str) -> Cell {
    match name {
        "auto" => "Automatic".into(),
        "manual" => "Manual".into(),
        "disabled" => "Disabled".into(),
        "" => "Unknown".into(),
        other => other.to_owned().into(),
    }
}

// Classify only live unicast addresses. Keep the original spelling, zone
// and prefix in the value. Even a global address can be unreachable.
fn ipv6_title(value: &str) -> &'static str {
    let literal = match value.split_once('/') {
        Some((ip, bits))
            if bits.bytes().all(|b| b.is_ascii_digit())
                && matches!(bits.parse::<u8>(), Ok(0..=128)) =>
        {
            ip
        }
        Some(_) => return "IPv6",
        None => value,
    };
    let (address, zone) = match literal.split_once('%') {
        Some((ip, zone)) if hardware::interface(zone) && !zone.contains('%') => (ip, true),
        Some(_) => return "IPv6",
        None => (literal, false),
    };
    let Ok(ip) = address.parse::<std::net::Ipv6Addr>() else {
        return "IPv6";
    };
    if ip.is_unicast_link_local() {
        "IPv6 link-local"
    } else if !zone && ip.is_unique_local() {
        "IPv6 unique local"
    } else if !zone && (0x2000..=0x3fff).contains(&ip.segments()[0]) {
        "IPv6 global"
    } else {
        "IPv6"
    }
}

impl Profile {
    fn rows(&self, text: &str) -> Snapshot {
        let fields = profile::fields(text, &self.uuid, &self.name, &self.kind)?;
        let get = |key: &str| fields.get(key).copied().unwrap_or("");
        if get("GENERAL.DEVICES") != self.device {
            return Err(CHANGED);
        }
        let autoconnect = match get("connection.autoconnect") {
            "yes" => "On",
            "no" => "Off",
            _ => return Err(INVALID),
        };
        let dns_mode = match get("ipv4.ignore-auto-dns") {
            "yes" => "Custom only",
            "no" => "Auto DNS allowed",
            _ => return Err(INVALID),
        };
        let wired = self.kind == "802-3-ethernet";
        let mut rows = vec![Row {
            title: Cell::Literal(self.name.clone())
                .with_icon(if wired { "ethernet" } else { "wifi" }, false),
            state: if wired { "Ethernet" } else { "Wi-Fi" }.into(),
            detail: Link::parse(self, &fields)
                .map(|link| Cell::Link(Box::new(link)))
                .unwrap_or_else(|| self.device.clone().into()),
        }];
        let mut group = |label: &'static str,
                         key: &str,
                         fallback: Option<(&'static str, &str)>,
                         state: Cell| {
            let mut entries: Vec<_> = fields
                .iter()
                .filter_map(|(k, v)| {
                    let suffix = k.strip_prefix(key)?;
                    let index = if suffix.is_empty() {
                        0
                    } else {
                        suffix
                            .strip_prefix('[')?
                            .strip_suffix(']')?
                            .parse::<u32>()
                            .ok()?
                    };
                    (!v.is_empty()).then_some((index, *v))
                })
                .collect();
            entries.sort_by_key(|(n, _)| *n);
            if entries.is_empty() {
                // A configured value isn't necessarily in use. Report its
                // source explicitly if NetworkManager supplied no live data.
                let (title, detail) = match fallback {
                    Some((title, value)) if !value.is_empty() => (title, value.to_owned().into()),
                    _ => (label, "Not reported".into()),
                };
                rows.push(Row {
                    title: title.into(),
                    state,
                    detail,
                });
            } else {
                for (_, value) in entries {
                    let title = if key == "IP6.ADDRESS" {
                        ipv6_title(value)
                    } else {
                        label
                    };
                    rows.push(Row {
                        title: title.into(),
                        state: state.clone(),
                        detail: value.to_owned().into(),
                    });
                }
            }
        };
        group(
            "IPv4",
            "IP4.ADDRESS",
            Some(("Configured IPv4", get("ipv4.addresses"))),
            method(get("ipv4.method")),
        );
        group(
            "IPv4 gateway",
            "IP4.GATEWAY",
            Some(("Configured gateway", get("ipv4.gateway"))),
            "".into(),
        );
        group(
            "DNS",
            "IP4.DNS",
            Some(("Configured DNS", get("ipv4.dns"))),
            if get("ipv4.method") == "disabled" {
                "Disabled".into()
            } else {
                dns_mode.into()
            },
        );
        group(
            "Search domains",
            "IP4.DOMAIN",
            Some(("Configured domains", get("ipv4.dns-search"))),
            "".into(),
        );
        group("IPv6", "IP6.ADDRESS", None, method(get("ipv6.method")));
        group("IPv6 gateway", "IP6.GATEWAY", None, "".into());
        group("IPv6 DNS", "IP6.DNS", None, "".into());
        let mtu = get(if wired {
            "802-3-ethernet.mtu"
        } else {
            "802-11-wireless.mtu"
        });
        rows.push(Row {
            title: "Connect automatically".into(),
            state: autoconnect.into(),
            detail: match mtu {
                "" => "Not reported".into(),
                "0" | "auto" => "Automatic MTU".into(),
                value => Cell::Format("Configured MTU  %1", value.to_owned()),
            },
        });
        let policy = if wired {
            "802-3-ethernet.cloned-mac-address"
        } else {
            "802-11-wireless.cloned-mac-address"
        };
        if let Some(value) = fields.get(policy) {
            rows.push(Row {
                title: "Cloned MAC".into(),
                state: "".into(),
                detail: profile::mac_policy(value),
            });
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    const ID: &str = "ce253b94-06d3-48ba-9cac-6714cd596ef4";
    const DATA: &str = "connection.id:Geschäft: Nord\\West\nconnection.type:802-3-ethernet\n\
        connection.uuid:ce253b94-06d3-48ba-9cac-6714cd596ef4\nconnection.autoconnect:no\n\
        ipv4.method:manual\nipv4.addresses:192.0.2.89/24\nipv4.gateway:192.0.2.1\n\
        ipv4.dns:192.0.2.53\nipv4.dns-search:dept.test,docs.test\nipv4.ignore-auto-dns:yes\n\
        ipv6.method:auto\n802-3-ethernet.mtu:1432\nGENERAL.DEVICES:review0\n";

    fn read(text: &str) -> Snapshot {
        let list =
            format!("Tunnel:vpn0:vpn:{ID}\nGeschäft\\: Nord\\\\West:review0:802-3-ethernet:{ID}\n");
        selected(&list)?.unwrap().rows(text)
    }

    #[test]
    fn do_not_mix_selected_and_new_active_connections() {
        assert!(selected("").unwrap().is_none());
        assert!(selected(&format!("Local:lo:loopback:{ID}"))
            .unwrap()
            .is_none());
        for id in [
            "--help",
            "",
            "def",
            "00000000-0000-0000-0000-000000000000",
            "ee253b94-06d3-48ba-9cac-6714cd596efp",
        ] {
            assert!(selected(&format!("Review:wifi0:802-11-wireless:{id}")).is_err());
        }
        for old in [ID, "review0", "Nord", "802-3-ethernet"] {
            assert_eq!(read(&DATA.replace(old, "different")), Err(CHANGED));
        }
        for bad in ["ipv4.method:auto", "unknown", "invalid:\0"] {
            assert_eq!(read(&format!("{DATA}{bad}")), Err(INVALID));
        }
        assert_eq!(read(&DATA.replace(":yes", ":maybe")), Err(INVALID));
    }

    #[test]
    fn label_configuration_separately_from_live_addresses() {
        let rows = read(DATA).unwrap();
        assert_eq!(rows.len(), 9);
        assert!(matches!(
            rows[0].title,
            Cell::Icon {
                name: "ethernet",
                ..
            }
        ));
        assert_eq!(rows[0].english().title, r"Geschäft: Nord\West");
        assert_eq!(rows[0].english().detail, "review0");
        assert_eq!(rows[1].english().title, "Configured IPv4");
        assert_eq!(rows[2].english().title, "Configured gateway");
        assert_eq!(rows[3].english().title, "Configured DNS");
        assert_eq!(rows[4].english().detail, "dept.test,docs.test");
        assert_eq!(rows[5].english().title, "IPv6");
        assert_eq!(rows[5].english().detail, "Not reported");
        assert_eq!(
            rows[8].visible(Language::Turkish).detail,
            "Yapılandırılan MTU  1432"
        );
        let live = read(&format!(
            "{DATA}IP4.ADDRESS[1]:192.0.2.8/24\nIP4.DNS[10]:192.0.2.55\n\
            IP4.DNS[2]:192.0.2.54\nIP6.ADDRESS[1]:2001:db8::89/64\nIP6.GATEWAY:fe80::1\n"
        ))
        .unwrap();
        assert_eq!(live[1].english().title, "IPv4");
        assert_eq!(live[1].english().detail, "192.0.2.8/24");
        assert_eq!(live[3].english().detail, "192.0.2.54");
        assert_eq!(live[4].english().detail, "192.0.2.55");
        assert_eq!(live[6].english().title, "IPv6 global");
        assert_eq!(live[6].english().detail, "2001:db8::89/64");
        assert_eq!(live[7].english().title, "IPv6 gateway");
        assert_eq!(live[7].english().detail, "fe80::1");
    }

    #[test]
    fn ipv6_classes_preserve_every_live_address_and_its_method() {
        let live = read(&format!(
            "{DATA}IP6.ADDRESS[3]:fd12:3456::42/48\nIP6.ADDRESS[2]:FE80::1234%review0/64\n\
            IP6.ADDRESS[10]:unknown\nIP6.ADDRESS[1]:2001:db8::89/64\nIP6.DNS[1]:fd12::53\n"
        ))
        .unwrap();
        for (row, (label, value)) in live[5..9].iter().zip([
            ("IPv6 global", "2001:db8::89/64"),
            ("IPv6 link-local", "FE80::1234%review0/64"),
            ("IPv6 unique local", "fd12:3456::42/48"),
            ("IPv6", "unknown"),
        ]) {
            assert_eq!(row.english().title, label);
            assert_eq!(row.english().detail, value);
            assert_eq!(row.english().state, "Automatic");
        }
        assert_eq!(live[10].english().title, "IPv6 DNS");
        assert_eq!(ipv6_title("febf::8/128"), "IPv6 link-local");
        assert_eq!(ipv6_title("fc00::7"), "IPv6 unique local");
        for other in [
            "::",
            "::1",
            "ff02::1",
            "::ffff:192.0.2.1",
            "fec0::1",
            "2001:db8::1/129",
            "2001:db8::1/+64",
            "2001:db8::1%review0",
            "fe80::1%",
            "fe80::1%1%2",
            "fe80::1/64/64",
            "fe80:invalid",
        ] {
            assert_eq!(ipv6_title(other), "IPv6", "{other}");
        }
    }

    #[test]
    fn wireless_uses_its_own_mtu() {
        let profile = selected(&format!("Daire:wl0:802-11-wireless:{ID}"))
            .unwrap()
            .unwrap();
        let rows=profile.rows(&format!("connection.id:Daire\nconnection.type:802-11-wireless\n\
            connection.uuid:{ID}\nconnection.autoconnect:yes\nipv4.method:auto\nipv4.ignore-auto-dns:no\n\
            ipv6.method:disabled\n802-11-wireless.mtu:auto\n802-3-ethernet.mtu:1400\nGENERAL.DEVICES:wl0\n")).unwrap();
        assert_eq!(rows[0].english().state, "Wi-Fi");
        assert!(matches!(rows[0].title, Cell::Icon { name: "wifi", .. }));
        assert_eq!(rows[5].english().state, "Disabled");
        assert_eq!(rows[8].english().detail, "Automatic MTU");
        assert_eq!(rows[8].english().state, "On");
    }
}
