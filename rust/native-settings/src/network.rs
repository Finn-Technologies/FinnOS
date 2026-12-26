//! Keep the kernel interface snapshot independent of the NetworkManager
//! and VPN subpages. Neither link nor profile activity proves Internet access.
use crate::details::{Row, Snapshot};
use std::net::IpAddr;
#[cfg(feature = "sdk-preferences")]
mod apple;
#[cfg(feature = "sdk-preferences")]
pub use apple::APPLE_WIFI;
#[cfg(feature = "sdk-preferences")]
mod panels;
#[cfg(feature = "sdk-preferences")]
mod portal;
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
    read: crate::details::Reader::Rows(snapshot),
    loading: "Reading network interfaces…",
    empty: "No non-loopback interfaces",
    more: "Open full network settings",
};

fn parse(text: &str) -> Snapshot {
    let bad = "Cannot read interface details";
    let mut rows = Vec::new();
    for line in text.lines().filter(|s| !s.trim().is_empty()) {
        let mut fields = line.split_whitespace();
        let name = fields.next().ok_or(bad)?;
        let state = fields.next().ok_or(bad)?;
        if name == "lo" {
            continue;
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
        let before = rows.len();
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
            rows.push(row(Some(format!("{ip}/{bits}"))));
        }
        if rows.len() == before {
            rows.push(row(None));
        }
    }
    Ok(rows)
}

fn snapshot() -> Snapshot {
    let rows = crate::probe::run(
        "ip",
        &["-brief", "address", "show"],
        "Cannot list network interfaces",
    )
    .and_then(|text| parse(&text));
    #[cfg(feature = "sdk-preferences")]
    let rows = apple::prepend(rows).map(portal::prepend);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_link_state_are_independent() {
        let rows=parse("lo UNKNOWN 127.0.0.1/8 ::1/128\neth0 UP 192.0.2.1/24 metric 200 2001:db8::1/64\nwlan0 DOWN\n").unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].english().detail, "2001:db8::1/64");
        assert_eq!(rows[2].english().detail, "No address assigned");
        assert_eq!(rows[2].english().state, "DOWN");
        assert!(parse("lo UNKNOWN ::1/128").unwrap().is_empty());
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
