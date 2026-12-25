//! Read-only kernel interface snapshot. Link state alone cannot establish
//! Internet access or whether a connection is managed by NetworkManager.
use crate::details::{Row, Snapshot};
use std::{net::IpAddr, process::Command};

pub const SOURCE: crate::details::Source = crate::details::Source {
    read: snapshot,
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
            title: name.to_owned(),
            state: state.to_owned(),
            detail: address.unwrap_or_else(|| "No address assigned".into()),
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
    let output = Command::new("ip")
        .args(["-brief", "address", "show"])
        .env("LC_ALL", "C")
        .output()
        .map_err(|_| "Cannot run ip")?;
    if !output.status.success() {
        return Err("Cannot list network interfaces");
    }
    parse(std::str::from_utf8(&output.stdout).map_err(|_| "Invalid interface response")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_link_state_are_independent() {
        let rows=parse("lo UNKNOWN 127.0.0.1/8 ::1/128\neth0 UP 192.0.2.1/24 metric 200 2001:db8::1/64\nwlan0 DOWN\n").unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].detail, "2001:db8::1/64");
        assert_eq!(rows[2].detail, "No address assigned");
        assert_eq!(rows[2].state, "DOWN");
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
