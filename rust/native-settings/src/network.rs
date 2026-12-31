//! Keep the kernel interface snapshot independent of the NetworkManager
//! and VPN subpages. Neither link nor profile activity proves Internet access.
use crate::details::{Cell, Overview, Row, Snapshot, Stat, Summary};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};
#[cfg(feature = "sdk-preferences")]
mod apple;
#[cfg(feature = "sdk-preferences")]
pub use apple::{APPLE_WIFI, COPY_REPORT};
#[cfg(feature = "sdk-preferences")]
mod panels;
#[cfg(feature = "sdk-preferences")]
mod portal;
#[cfg(feature = "sdk-preferences")]
pub mod sharing;
#[cfg(feature = "sdk-preferences")]
pub use panels::{
    links, saved_link, Binding, Import, Interface, Link, Panel, Profile, Tunnel, ADAPTERS, BACK,
    DETAILS, IMPORT, SAVED, VPN,
};
#[cfg(feature = "sdk-preferences")]
pub use portal::{open_sign_in, SIGN_IN};

// nmcli's terse mode escapes both colon and backslash in profile names.
pub fn terse<const N: usize>(
    line: &str,
    invalid: &'static str,
) -> Result<[String; N], &'static str> {
    if N == 0 {
        return Err(invalid);
    }
    let mut values = std::array::from_fn(|_| String::new());
    let mut index = 0;
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some(c @ (':' | '\\')) => values[index].push(c),
                _ => return Err(invalid),
            },
            ':' if index + 1 < N => index += 1,
            c if c == ':' || c.is_control() => return Err(invalid),
            c => values[index].push(c),
        }
    }
    if index + 1 != N {
        return Err(invalid);
    }
    Ok(values)
}

pub const SOURCE: crate::details::Source = crate::details::Source {
    read: crate::details::Reader::Summary(snapshot),
    loading: "Reading network interfaces…",
    empty: "No non-loopback interfaces",
    more: "Open full network settings",
};

// A single value is useful at a glance. Never pick a primary interface
// or truncate a list of addresses when the kernel reports several.
fn stat<T: ToString>(
    items: &BTreeSet<T>,
    single: &'static str,
    plural: &'static str,
    unknown: bool,
) -> Stat {
    let (label, value) = match (items.iter().next(), items.len()) {
        (None, _) if unknown => (single, Cell::Label("Not reported")),
        (Some(item), 1) => (single, Cell::Literal(item.to_string())),
        (_, n) => (plural, Cell::Literal(n.to_string())),
    };
    Stat {
        label,
        value,
        alert: false,
    }
}

struct InterfaceStatus<'a> {
    name: &'a str,
    state: &'a str,
    addresses: Vec<(IpAddr, u8)>,
}

fn interfaces(text: &str) -> Result<Vec<InterfaceStatus<'_>>, &'static str> {
    let bad = "Cannot read interface details";
    let mut links = Vec::new();
    for line in text.lines().filter(|s| !s.trim().is_empty()) {
        let mut fields = line.split_whitespace();
        let name = fields.next().ok_or(bad)?;
        let state = fields.next().ok_or(bad)?;
        if name == "lo" {
            continue;
        }
        let mut addresses = Vec::new();
        // ip may print route metrics between addresses.
        while let Some(field) = fields.next() {
            if field == "metric" {
                fields.next().ok_or(bad)?.parse::<u32>().map_err(|_| bad)?;
                continue;
            }
            let (ip, bits) = field.split_once('/').ok_or(bad)?;
            let ip = ip.parse::<IpAddr>().map_err(|_| bad)?;
            let bits = bits.parse::<u8>().map_err(|_| bad)?;
            if bits > if ip.is_ipv4() { 32 } else { 128 } {
                return Err(bad);
            }
            addresses.push((ip, bits));
        }
        links.push(InterfaceStatus {
            name,
            state,
            addresses,
        });
    }
    Ok(links)
}

pub(super) fn read_interfaces() -> Result<String, &'static str> {
    crate::probe::run(
        "ip",
        &["-brief", "address", "show"],
        "Cannot list network interfaces",
    )
}

// Keep inactive names too. When NetworkManager is unavailable, a wireless
// device can exist even while it has no address. Do not infer a route.
pub(super) fn addressed_links(text: &str) -> Result<BTreeMap<&str, bool>, &'static str> {
    let mut links = BTreeMap::new();
    for link in interfaces(text)? {
        let active = link.state == "UP"
            && link.addresses.iter().any(|(ip, _)| {
                !ip.is_loopback()
                    && !ip.is_unspecified()
                    && !ip.is_multicast()
                    && match ip {
                        IpAddr::V4(v4) => !v4.is_broadcast(),
                        IpAddr::V6(v6) => {
                            !v6.is_unicast_link_local() && v6.to_ipv4_mapped().is_none()
                        }
                    }
            });
        links
            .entry(link.name)
            .and_modify(|old| *old = false)
            .or_insert(active);
    }
    Ok(links)
}

fn parse(text: &str) -> Result<(Summary, Vec<Row>), &'static str> {
    let mut rows = Vec::new();
    let mut active = BTreeSet::new();
    let mut ipv4 = BTreeSet::new();
    let mut uncertain = false;
    for link in interfaces(text)? {
        let (name, state) = (link.name, link.state);
        match state {
            "UP" => {
                active.insert(name);
            }
            "DOWN" => {}
            _ => uncertain = true,
        }
        let row = |address: Option<String>| Row {
            title: name.to_owned().into(),
            state: match state {
                "UP" => "UP".into(),
                "DOWN" => "DOWN".into(),
                "UNKNOWN" => "UNKNOWN".into(),
                other => other.to_owned().into(),
            },
            detail: address.map_or_else(|| "No address assigned".into(), Into::into),
        };
        if link.addresses.is_empty() {
            rows.push(row(None));
        }
        for (ip, bits) in link.addresses {
            if let IpAddr::V4(addr) = ip {
                if state == "UP"
                    && !addr.is_loopback()
                    && !addr.is_unspecified()
                    && !addr.is_multicast()
                {
                    ipv4.insert(addr);
                }
            }
            rows.push(row(Some(format!("{ip}/{bits}"))));
        }
    }
    Ok((
        [
            stat(&active, "Active interface", "Active interfaces", uncertain),
            stat(&ipv4, "Active IPv4 address", "Active IPv4 addresses", true),
        ],
        rows,
    ))
}

fn snapshot() -> Overview {
    let reading = read_interfaces().and_then(|text| parse(&text));
    #[cfg(feature = "sdk-preferences")]
    let notices = |rows| apple::prepend(rows).map(portal::prepend);
    #[cfg(not(feature = "sdk-preferences"))]
    let notices = std::convert::identity;
    overview(reading, notices)
}

fn overview(
    reading: Result<(Summary, Vec<Row>), &'static str>,
    notices: impl FnOnce(Snapshot) -> Snapshot,
) -> Overview {
    let (summary, rows) = match reading {
        Ok((summary, rows)) => (Some(summary), Ok(rows)),
        Err(message) => (None, Err(message)),
    };
    let count = rows.as_ref().map_or(0, Vec::len);
    let rows = notices(rows);
    // Notices take priority and retain their existing first-page targets.
    let summary = summary.filter(|_| count > 0 && rows.as_ref().is_ok_and(|r| r.len() == count));
    (summary, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    #[test]
    fn addressed_links_require_operational_state_and_a_usable_local_address() {
        let links = addressed_links(concat!(
            "lo UNKNOWN 127.0.0.1/8 ::1/128\n",
            "wifi0 UNKNOWN 192.0.2.3/24\n",
            "off DOWN 192.0.2.4/24\n",
            "empty UP\n",
            "lan UP 192.0.2.4/24 metric 10 fe80::1/64\n",
            "self UP 169.254.55.1/16\n",
            "local UP 127.0.0.1/8 0.0.0.0/8 224.0.0.1/32 255.255.255.255/32\n",
            "v6local UP fe80::1/64 ::1/128 ::/128 ff02::1/128 ::ffff:127.0.0.1/128\n",
            "v6 UP 2001:db8::42/64\n",
            "ambiguous UP 192.0.2.8/24\nambiguous DOWN",
        ))
        .unwrap();
        assert!(!links.contains_key("lo"));
        for name in ["lan", "self", "v6"] {
            assert!(links[name], "{name}");
        }
        for name in ["wifi0", "off", "empty", "local", "v6local", "ambiguous"] {
            assert!(!links[name], "{name}");
        }
        for bad in [
            "eth0 UP ::1/129",
            "en0 UP 192.0.2.1/33",
            "en0 UP 192.0.2.1/24 metric bad",
        ] {
            assert!(addressed_links(bad).is_err());
            assert!(parse(bad).is_err());
        }
    }

    #[test]
    fn overview_counts_distinct_active_links_and_addresses_without_picking_a_route() {
        let (stats, rows) = parse(concat!(
            "lo UNKNOWN 127.0.0.1/8\n",
            "gone DOWN 198.51.100.8/24\n",
            "tun0 UNKNOWN 198.51.100.9/32\n",
            "wifi0 UP 192.0.2.1/24 192.0.2.2/24\n",
            "nic0 UP 192.0.2.1/24 192.0.2.3/24\n",
        ))
        .unwrap();
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0].english().detail, "198.51.100.8/24");
        assert_eq!(stats[0].label, "Active interfaces");
        assert_eq!(stats[0].value.render(Language::Turkish), "2");
        assert_eq!(stats[1].label, "Active IPv4 addresses");
        assert_eq!(stats[1].value.render(Language::German), "3");
    }

    #[test]
    fn missing_or_uncertain_readings_never_guess_an_active_ipv4_address() {
        for (reading, expected) in [
            ("eth0 DOWN 192.0.2.1/24", "0"),
            ("vpn0 UNKNOWN 192.0.2.2/24", "Not reported"),
            ("eth0 DORMANT", "Not reported"),
            ("eth1 UP 2001:db8::1/64", "eth1"),
            ("Display UP 127.0.0.1/8 0.0.0.0/8 224.0.0.1/32", "Display"),
        ] {
            let (stats, _) = parse(reading).unwrap();
            assert_eq!(stats[0].value.render(Language::English), expected);
            assert_eq!(stats[1].value, Cell::Label("Not reported"));
        }
        let (stats, _) = parse("Display UP 169.254.1.5/16").unwrap();
        assert_eq!(stats[0].value.render(Language::German), "Display");
        assert_eq!(stats[1].value.render(Language::German), "169.254.1.5");
    }

    #[test]
    fn the_overview_yields_to_notices_errors_and_empty_states() {
        let input = "eth0 UP 192.0.2.1/24";
        let (summary, rows) = overview(parse(input), std::convert::identity);
        assert!(summary.is_some());
        assert_eq!(rows.unwrap().len(), 1);
        let (summary, rows) = overview(parse(input), |rows| {
            rows.map(|mut rows| {
                rows.insert(
                    0,
                    Row {
                        title: "Sign in to the network".into(),
                        state: "".into(),
                        detail: "Unavailable".into(),
                    },
                );
                rows
            })
        });
        assert!(summary.is_none());
        assert_eq!(rows.unwrap()[1].english().title, "eth0");
        for text in [
            "",
            "lo UNKNOWN ::1/128",
            "eth0 UP 192.0.2.1/24\nbad UP ::1/129",
        ] {
            let (summary, rows) = overview(parse(text), std::convert::identity);
            assert!(summary.is_none());
            assert!(rows.is_err() || rows.unwrap().is_empty());
        }
    }

    #[test]
    fn addresses_and_link_state_are_independent() {
        let (stats, rows) = parse(concat!(
            "lo UNKNOWN 127.0.0.1/8 ::1/128\n",
            "eth0 UP 192.0.2.1/24 metric 200 2001:db8::1/64\n",
            "wlan0 DOWN\n",
        ))
        .unwrap();
        assert_eq!(stats[0].value, Cell::Literal("eth0".into()));
        assert_eq!(stats[1].value, Cell::Literal("192.0.2.1".into()));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].english().detail, "2001:db8::1/64");
        assert_eq!(rows[2].english().detail, "No address assigned");
        assert_eq!(rows[2].english().state, "DOWN");
        assert!(parse("lo UNKNOWN ::1/128").unwrap().1.is_empty());
        for text in [
            "eth0",
            "eth0 UP malformed",
            "eth0 UP ::1/129",
            "eth0 UP 192.0.2.1/33",
            "eth0 UP metric",
        ] {
            assert!(parse(text).is_err());
        }
    }
}
