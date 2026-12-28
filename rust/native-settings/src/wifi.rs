//! NetworkManager adapters and cached observations. Only an explicit Scan
//! asks a specific adapter to refresh. Never request credentials.
use crate::{
    details::{Cell, Reader, Row, Source, Visible},
    probe,
    radio::{Kind, Power, Reading, Scan},
};
use finn_native::{tokens::*, Area, Frame};
use std::{collections::BTreeMap, process::Command, time::Duration};

pub const SOURCE: Source = Source {
    read: Reader::Radio(Kind::Wifi),
    loading: "Reading Wi-Fi status…",
    empty: "No Wi-Fi adapter reported",
    more: "Open full Wi-Fi settings",
};

mod wired;

const UNAVAILABLE: &str = "NetworkManager unavailable";
const INVALID: &str = "Invalid Wi-Fi response";
pub const OPEN_NETWORK: usize = 376;

fn fields<const N: usize>(line: &str) -> Result<[String; N], &'static str> {
    crate::network::terse(line, INVALID)
}

enum Devices {
    Wifi(Vec<Row>),
    NoWifi(wired::Links),
}

fn devices(text: &str) -> Result<Devices, &'static str> {
    let mut rows = Vec::new();
    let mut wired = wired::Links::default();
    for line in text.lines().filter(|s| !s.is_empty()) {
        let [title, kind, state, profile] = fields(line)?;
        if kind == "ethernet" {
            wired.insert(title, &state, profile);
            continue;
        }
        if kind != "wifi" {
            continue;
        }
        if title.is_empty() || state.is_empty() {
            return Err(INVALID);
        }
        rows.push(Row {
            title: title.into(),
            state: match state.as_str() {
                "connected" => "connected".into(),
                "disconnected" => "disconnected".into(),
                "unavailable" => "unavailable".into(),
                "unmanaged" => "unmanaged".into(),
                _ => state.into(),
            },
            detail: if profile.is_empty() || profile == "--" {
                "Wi-Fi adapter".into()
            } else {
                Cell::Format("Profile  %1", profile)
            },
        });
    }
    if rows.is_empty() {
        Ok(Devices::NoWifi(wired))
    } else {
        Ok(Devices::Wifi(rows))
    }
}

struct Networks {
    rows: Vec<Row>,
    current: Option<String>,
}

fn networks(text: &str) -> Result<Networks, &'static str> {
    // Several access points can advertise one name. Prefer the active one
    // over stronger neighbours but keep different security modes separate.
    let mut seen = BTreeMap::new();
    let mut in_use = 0;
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
        // Count before collapsing repeaters or dropping hidden names.
        // An additional, unnamed connection still makes the summary ambiguous.
        in_use += usize::from(active);
        if !name.is_empty() {
            let value = seen.entry((name, security)).or_insert((active, signal));
            *value = (*value).max((active, signal));
        }
    }
    let mut items: Vec<_> = seen.into_iter().collect();
    items.sort_by_key(|(_, state)| std::cmp::Reverse(*state));
    let current = match items.first() {
        Some(((ssid, _), (true, _))) if in_use == 1 => Some(ssid.clone()),
        _ => None,
    };
    let rows = items
        .into_iter()
        .map(|((title, security), (active, signal))| {
            let status = if active { "Connected" } else { "Cached" };
            Row {
                title: title.into(),
                state: status.into(),
                detail: Cell::Joined(
                    "  ·  ",
                    vec![
                        if security.is_empty() || security == "--" {
                            "No security reported".into()
                        } else {
                            security.into()
                        },
                        Cell::Format("%1% signal", signal.to_string()),
                    ],
                ),
            }
        })
        .collect();
    Ok(Networks { rows, current })
}

fn append_networks(rows: &mut Vec<Row>, networks: Networks) {
    // The profile name on the adapter need not match its broadcast SSID.
    // Only replace the radio subtitle when both reads agree on a single link.
    if rows
        .first()
        .is_some_and(|row| row.title == Cell::Label("Wi-Fi"))
        && rows
            .iter()
            .filter(|row| row.state == Cell::Label("connected"))
            .count()
            == 1
    {
        if let Some(ssid) = networks.current {
            rows[0].detail = ssid.into();
        }
    }
    rows.extend(networks.rows);
}

pub fn paint_connected(f: &mut Frame, row: &Visible, Area(x, y, w, h): Area) {
    // Match the account page's read-only badge. It has no input target.
    let text = f.measure(&row.state, LABEL).ceil().min(w * 0.42);
    let width = w - text - 48.;
    // A long security description can use the full second line on phones.
    let compact = f.measure(&row.detail, LABEL).ceil() > width;
    let center = y + if compact { 15. } else { h * 0.5 };
    let badge = Area(x + w - text - 28., center - 11., text + 16., 22.);
    f.label(&row.title, x + 10., y + 15., BODY, width, WINDOW_INK);
    f.label(
        &row.detail,
        x + 10.,
        y + 38.,
        LABEL,
        if compact { w - 20. } else { width },
        WINDOW_HINT,
    );
    f.rect(badge, R_PILL, WINDOW_SELECTION, None);
    f.label(&row.state, badge.0 + 8., center, LABEL, text, WINDOW_INK);
}

fn nm(args: &[&str]) -> Result<String, &'static str> {
    probe::run("nmcli", args, UNAVAILABLE)
}

fn status(rows: &[Row], response: &str) -> (&'static str, Option<Power>) {
    let on = match response.trim() {
        "enabled:enabled" => true,
        "enabled:disabled" => false,
        "disabled:enabled" | "disabled:disabled" => return ("Blocked", None),
        _ => return ("Unknown", None),
    };
    let mut adapters = Vec::with_capacity(rows.len());
    for row in rows {
        let Cell::Literal(name) = &row.title else {
            return ("Unknown", None);
        };
        adapters.push(name.clone());
    }
    adapters.sort();
    if adapters.is_empty() || adapters.windows(2).any(|w| w[0] == w[1]) {
        return ("Unknown", None);
    }
    (if on { "On" } else { "Off" }, Some(Power { adapters, on }))
}

fn inventory() -> Result<Devices, &'static str> {
    let report = nm(&["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "dev", "status"])?;
    devices(&report)
}

// A power or scan preflight needs only the radio itself. A kernel
// address cannot authorize either operation.
fn radio() -> Scan {
    match inventory()? {
        Devices::Wifi(rows) => Ok(with_power(rows)),
        Devices::NoWifi(_) => Ok((Vec::new(), None)),
    }
}

fn with_power(mut rows: Vec<Row>) -> (Vec<Row>, Option<Power>) {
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
    (rows, power)
}

pub fn current() -> Option<Power> {
    radio().ok()?.1
}

pub fn scan_target<'a>(row: &'a Row, power: Option<&Power>) -> Option<&'a str> {
    let (Cell::Literal(name), Cell::Label("connected" | "disconnected")) = (&row.title, &row.state)
    else {
        return None;
    };
    // Only use the interface column from a managed adapter row. A cached
    // SSID or profile can have the same spelling as an interface.
    let power = power?;
    (power.on
        && power.adapters.contains(name)
        && (1..=15).contains(&name.len())
        && !name.starts_with('-')
        && !matches!(name.as_str(), "." | "..")
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)))
    .then_some(name)
}

fn available(scan: &Scan, expected: &Power, device: &str) -> bool {
    scan.as_ref().is_ok_and(|(rows, power)| {
        power.as_ref() == Some(expected)
            && rows
                .iter()
                .any(|row| scan_target(row, power.as_ref()) == Some(device))
    })
}

pub fn request_scan(expected: Power, device: &str) -> Reading {
    const CHANGED: &str = "Radio changed. Review the latest status.";
    let result = if !available(&radio(), &expected, device) {
        Err(CHANGED)
    } else {
        // 'wifi list --rescan yes' can return cached results and exit 0
        // even when the service rejects RequestScan. Ask separately.
        probe::bytes(
            Command::new("nmcli").args(["--wait", "8", "dev", "wifi", "rescan", "ifname", device]),
            Duration::from_secs(10),
        )
        .map_err(|_| "Wi-Fi scan request failed.")
    };
    if result.is_ok() {
        // Acceptance doesn't mean discovery is complete. Give the cache
        // time to update, then read once. Refresh can show later results.
        std::thread::sleep(Duration::from_millis(1500));
    }
    let scan = snapshot();
    let warning = result
        .err()
        .or_else(|| (!available(&scan, &expected, device)).then_some(CHANGED));
    Reading { scan, warning }
}

pub fn snapshot() -> Scan {
    page(inventory(), crate::network::read_interfaces)
}

fn page(
    inventory: Result<Devices, &'static str>,
    interfaces: impl FnOnce() -> Result<String, &'static str>,
) -> Scan {
    let (mut rows, power) = match inventory {
        Ok(Devices::Wifi(rows)) => with_power(rows),
        Ok(Devices::NoWifi(links)) => return Ok((links.rows(interfaces), None)),
        Err(UNAVAILABLE) => {
            let output = interfaces().map_err(|_| UNAVAILABLE)?;
            return Ok((wired::without_service(&output)?, None));
        }
        Err(error) => return Err(error),
    };
    if rows
        .first()
        .is_some_and(|row| row.state == Cell::Label("On"))
    {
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
            Ok(items) if !items.rows.is_empty() => append_networks(&mut rows, items),
            result => rows.push(Row {
                title: "Cached networks".into(),
                state: "".into(),
                detail: result.err().unwrap_or("No named networks reported").into(),
            }),
        }
    }
    Ok((rows, power))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapters(text: &str) -> crate::details::Snapshot {
        match devices(text)? {
            Devices::Wifi(rows) => Ok(rows),
            Devices::NoWifi(links) => Ok(links.rows(|| panic!("unexpected address query"))),
        }
    }

    fn fallback(text: Result<&str, &'static str>, kernel: &str) -> crate::details::Snapshot {
        let (rows, power) = page(text.and_then(devices), || Ok(kernel.to_owned()))?;
        assert!(power.is_none());
        assert!(rows.iter().all(|row| scan_target(row, None).is_none()));
        Ok(rows)
    }

    #[test]
    fn unmanaged_ethernet_requires_an_exact_running_interface_with_an_address() {
        let unmanaged = Ok("dock0:ethernet:unmanaged:Old profile");
        for kernel in [
            "dock0 UP 192.0.2.11/24 metric 30 fe80::1234/64",
            "dock0 UP 2001:db8::1/64",
        ] {
            let rows = fallback(unmanaged, kernel).unwrap();
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0].english().detail, SOURCE.empty);
            assert_eq!(
                rows[1].title,
                Cell::Button("Ethernet", OPEN_NETWORK, "Network")
            );
            assert_eq!(rows[1].english().state, "UP");
            assert_eq!(rows[1].english().detail, "dock0");
        }
        for kernel in [
            "en0 UP 192.0.2.11/24",
            "dock0 DOWN 192.0.2.11/24",
            "dock0 UP",
            "dock0 UP fe80::1/64",
            "dock0 UP 192.0.2.11/24\ndock0 DOWN",
            "dock0 UP 192.0.2.11/24 broken",
        ] {
            assert!(fallback(unmanaged, kernel).unwrap().is_empty(), "{kernel}");
        }
        let rows = fallback(
            Ok("dock0:ethernet:unmanaged:\ndesk0:ethernet:unmanaged:\neth0:ethernet:disconnected:"),
            "dock0 UP 192.0.2.11/24\ndesk0 UP 2001:db8::1/64\neth0 UP 192.0.2.12/24",
        )
        .unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].english().detail, "desk0");
        assert_eq!(rows[2].english().detail, "dock0");
        assert_eq!(rows[2].title, Cell::Label("Ethernet"));
    }

    #[test]
    fn a_missing_service_keeps_the_error_and_does_not_guess_interface_type() {
        use crate::i18n::Language::{German, Turkish};
        for name in ["enp2s0", "eth0", "ens18", "eno1", "enxabcdef012345"] {
            let rows = fallback(Err(UNAVAILABLE), &format!("{name} UP 192.0.2.8/24")).unwrap();
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0].english().detail, UNAVAILABLE);
            assert_eq!(
                rows[1].title,
                Cell::Button("Active interface", OPEN_NETWORK, "Network")
            );
            assert_eq!(rows[1].visible(German).detail, name);
            assert_eq!(rows[1].visible(Turkish).state, "Etkin");
        }
        for kernel in [
            "wlan0 DOWN\nenp2s0 UP 192.0.2.8/24",
            "lo UNKNOWN 127.0.0.1/8\nveth7@if11 UP 192.0.2.8/24",
            "tun0 UP 192.0.2.8/24\nbr0 UP 2001:db8::1/64",
            "enigma UP 192.0.2.8/24",
            "eth0 DOWN 192.0.2.8/24",
            "en1 UP broken",
        ] {
            assert_eq!(fallback(Err(UNAVAILABLE), kernel).unwrap_err(), UNAVAILABLE);
        }
    }

    #[test]
    fn only_unmanaged_or_unavailable_inventory_can_trigger_an_address_read() {
        for text in [
            "en0:ethernet:disconnected:",
            "en0:ethernet:unavailable:",
            "en0:ethernet:unmanaged:\nen0:ethernet:connected:Conflicting",
            "en0:ethernet:unmanaged:\nen2:ethernet:connected:Active",
            "en0:ethernet:unmanaged:\nwlan0:wifi:unavailable:",
        ] {
            let rows = adapters(text).unwrap();
            assert!(!rows.iter().any(|row| row.english().detail == "en0"));
        }
        for error in [INVALID, "Device query timed out", "Invalid device response"] {
            assert_eq!(
                page(Err(error), || panic!("unexpected query")).unwrap_err(),
                error
            );
        }
        let (rows, power) = page(devices("en0:ethernet:unmanaged:"), || Err("no ip")).unwrap();
        assert!(rows.is_empty() && power.is_none());
        assert_eq!(
            page(Err(UNAVAILABLE), || Err("no ip")).unwrap_err(),
            UNAVAILABLE
        );
    }

    #[test]
    fn ethernet_is_only_an_alternative_when_no_wifi_adapter_is_reported() {
        let wired = r"enp2s0:ethernet:connected:Lab\:A\\B";
        let rows = adapters(wired).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].english().detail, SOURCE.empty);
        assert_eq!(rows[1].english().title, "Ethernet");
        assert_eq!(rows[1].english().state, "connected");
        assert_eq!(rows[1].english().detail, r"enp2s0  ·  Lab:A\B");
        assert!(scan_target(&rows[1], None).is_none());
        assert!(status(&rows, "enabled:enabled").1.is_none());
        for state in ["unavailable", "disconnected", "unmanaged", "connected"] {
            let rows = adapters(&format!("{wired}\nwlan0:wifi:{state}:")).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].english().title, "wlan0");
        }
    }

    #[test]
    fn wired_profiles_have_one_route_and_keep_their_names_across_languages() {
        use crate::i18n::Language::{German, Turkish};
        let rows = adapters(concat!(
            "en2:ethernet:connected (externally):--\n",
            "en1:ethernet:connected:Network %1\n",
            "lo:loopback:connected (externally):lo\n",
            "br0:bridge:connected:Lab\n",
        ))
        .unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].visible(German).detail, "en1  ·  Network %1");
        assert_eq!(rows[1].visible(Turkish).detail, "en1  ·  Network %1");
        assert_eq!(rows[1].visible(German).state, "Verbunden");
        assert_eq!(rows[2].visible(Turkish).state, "Bağlı");
        assert_eq!(rows[2].english().detail, "en2");
        assert_eq!(
            rows[1].title,
            Cell::Button("Ethernet", OPEN_NETWORK, "Network")
        );
        assert_eq!(rows[2].title, Cell::Label("Ethernet"));
    }

    #[test]
    fn inactive_or_ambiguous_links_never_offer_an_ethernet_action() {
        for report in [
            "en1:ethernet:connecting:Lab",
            "en1:ethernet:connected?:Lab",
            "en1:ethernet:unavailable:",
            "en1:ethernet:disconnected:",
            ":ethernet:connected:Lab",
            "--:ethernet:connected:Lab",
            "en1:ethernet:connected:Lab\nen1:ethernet:connected:Other",
            "en1:ethernet:disconnected:\nen1:ethernet:connected:Lab",
        ] {
            assert!(adapters(report).unwrap().is_empty(), "{report}");
        }
        assert!(adapters("en1:ethernet:connected:Lab:Other").is_err());
    }

    #[test]
    fn escapes_profiles_and_ignores_other_interfaces() {
        let rows =
            adapters("en1:ethernet:connected:Work\nwlan0:wifi:connected:My\\:Wi\\\\Fi\n").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].english().detail, "Profile  My:Wi\\Fi");
        assert!(adapters("p2p0:wifi-p2p:disconnected:").unwrap().is_empty());
        assert!(adapters("wlan0:wifi:broken").is_err());
    }

    #[test]
    fn device_names_and_profiles_are_not_messages_or_command_arguments() {
        use crate::i18n::Language;
        let rows = adapters("Power:wifi:connected:Settings %1").unwrap();
        let before = status(&rows, "enabled:enabled").1.unwrap();
        assert_eq!(before.adapters, ["Power"]);
        let german = rows[0].visible(Language::German);
        assert_eq!(german.title, "Power");
        assert_eq!(german.state, "Verbunden");
        assert_eq!(german.detail, "Profil  Settings %1");
        let turkish = rows[0].visible(Language::Turkish);
        assert_eq!(turkish.title, "Power");
        assert_eq!(turkish.state, "Bağlı");
        assert_eq!(turkish.detail, "Profil  Settings %1");
        assert_eq!(status(&rows, "enabled:enabled").1, Some(before));
        let networks = networks("*:Display:42:Unknown").unwrap();
        let network = networks.rows[0].visible(Language::Turkish);
        assert_eq!(network.title, "Display");
        assert_eq!(network.state, "Bağlı");
        assert_eq!(network.detail, "Unknown  ·  Sinyal %42");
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
        rows[1].title = Cell::Literal("wlan1".into());
        assert!(status(&rows, "enabled:enabled").1.is_none());
    }

    #[test]
    fn only_managed_adapter_rows_on_a_known_enabled_radio_can_scan() {
        let mut rows = adapters("wlan0:wifi:connected:Work\nwl-1:wifi:disconnected:\nwlan2:wifi:unavailable:\nwlan3:wifi:unmanaged:").unwrap();
        let power = status(&rows, "enabled:enabled").1.unwrap();
        assert_eq!(scan_target(&rows[0], Some(&power)), Some("wlan0"));
        assert_eq!(scan_target(&rows[1], Some(&power)), Some("wl-1"));
        assert!(scan_target(&rows[2], Some(&power)).is_none());
        assert!(scan_target(&rows[3], Some(&power)).is_none());
        assert!(scan_target(&rows[0], None).is_none());
        let off = status(&rows, "enabled:disabled").1.unwrap();
        assert!(scan_target(&rows[0], Some(&off)).is_none());
        let cached = networks("*:wlan0:95:WPA2").unwrap().rows;
        assert!(scan_target(&cached[0], Some(&power)).is_none());
        rows.extend(cached);
        let scan = Ok((rows, Some(power.clone())));
        assert!(available(&scan, &power, "wl-1"));
        assert!(!available(&scan, &power, "wlan2"));
        assert!(!available(&scan, &off, "wlan0"));
        let mut changed = power.clone();
        changed.adapters.pop();
        assert!(!available(&scan, &changed, "wlan0"));
        assert!(!available(&Err(INVALID), &power, "wlan0"));
    }

    #[test]
    fn ambiguous_or_nonliteral_adapter_names_cannot_be_scan_arguments() {
        for name in ["--all", "a b", "eth/0", ".", "..", "*", "long-device-name"] {
            let rows = adapters(&format!("{name}:wifi:connected:Work")).unwrap();
            let power = status(&rows, "enabled:enabled").1;
            assert!(scan_target(&rows[0], power.as_ref()).is_none());
        }
        let rows = adapters("wlan0:wifi:connected:Work\nwlan0:wifi:disconnected:").unwrap();
        let power = status(&rows, "enabled:enabled").1;
        assert!(scan_target(&rows[0], power.as_ref()).is_none());
    }

    #[test]
    fn summary_uses_the_single_active_ssid_verbatim_and_preserves_the_profile() {
        let mut rows = adapters("w0:wifi:connected:Home\nw1:wifi:disconnected:").unwrap();
        rows.insert(
            0,
            Row {
                title: "Wi-Fi".into(),
                state: "On".into(),
                detail: "NetworkManager radio".into(),
            },
        );
        append_networks(
            &mut rows,
            networks(":Guest:91:WPA3\n*:Display:41:WPA2").unwrap(),
        );
        let tr = crate::i18n::Language::Turkish;
        assert_eq!(rows[0].visible(tr).detail, "Display");
        assert_eq!(rows[1].visible(tr).detail, "Profil  Home");
        assert_eq!(rows[3].visible(tr).state, "Bağlı");
        assert_eq!(rows[3].visible(tr).detail, "WPA2  ·  Sinyal %41");
        assert_eq!(rows[4].english().state, "Cached");
    }

    #[test]
    fn summary_never_guesses_a_network_when_connections_are_ambiguous() {
        for text in [
            ":Visible:84:WPA2",
            "*::54:WPA2\n:Visible:90:WPA2",
            "*:Visible:41:WPA2\n*::81:WPA2",
            "*:Visible:41:WPA2\n*:Visible:82:WPA2",
            "*:One:41:WPA2\n*:Two:84:WPA3",
        ] {
            assert_eq!(networks(text).unwrap().current, None);
        }
        for status in [
            "w0:wifi:disconnected:",
            "w0:wifi:connected:X\nw1:wifi:connected:Y",
        ] {
            let mut rows = adapters(status).unwrap();
            rows.insert(
                0,
                Row {
                    title: "Wi-Fi".into(),
                    state: "On".into(),
                    detail: "NetworkManager radio".into(),
                },
            );
            append_networks(&mut rows, networks("*:One:41:WPA2").unwrap());
            assert_eq!(rows[0].english().detail, "NetworkManager radio");
        }
    }

    #[test]
    fn active_access_point_wins_and_security_is_not_inferred() {
        let rows = networks(":Lab:91:WPA2\n*:Lab:45:WPA2\n:Lab:87:\n::75:WPA3\n:A\\:B:94:WPA3")
            .unwrap()
            .rows;
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].english().state, "Connected");
        assert_eq!(rows[0].english().detail, "WPA2  ·  45% signal");
        assert_eq!(rows[1].english().title, "A:B");
        assert_eq!(rows[2].english().state, "Cached");
        assert_eq!(
            rows[2].english().detail,
            "No security reported  ·  87% signal"
        );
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
