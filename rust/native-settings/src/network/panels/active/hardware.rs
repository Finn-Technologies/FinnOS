//! These are device readings. A stored MTU or address policy may
//! differ from the link that NetworkManager is currently using.
use super::{profile, Profile, CHANGED, INVALID};
use crate::{
    details::{Cell, Row, Snapshot},
    probe,
};

const FIELDS: &str = concat!(
    "GENERAL.DEVICE,GENERAL.TYPE,GENERAL.CONNECTION,GENERAL.CON-UUID,",
    "GENERAL.HWADDR,GENERAL.DRIVER,GENERAL.MTU,CAPABILITIES.SPEED"
);

pub(super) fn read(connection: &Profile) -> Snapshot {
    if !interface(&connection.device) {
        return Err(INVALID);
    }
    let data = probe::run(
        "nmcli",
        &[
            "-t",
            "-e",
            "no",
            "-m",
            "multiline",
            "-f",
            FIELDS,
            "device",
            "show",
            &connection.device,
        ],
        profile::UNAVAILABLE,
    );
    match data {
        Ok(text) if !text.is_empty() => rows(connection, &text),
        // Keep the profile information visible on older nmcli versions.
        _ => Ok(vec![row("Hardware", "Not reported".into())]),
    }
}

// Only pass an interface name as a positional argument. Names can
// contain dots (VLANs) and may include non-ASCII characters.
pub(super) fn interface(name: &str) -> bool {
    !name.is_empty()
        && name.len() < 16
        && !matches!(name, "." | "..")
        && !name.starts_with('-')
        && !name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | ':'))
}

fn row(title: &'static str, detail: Cell) -> Row {
    Row {
        title: title.into(),
        state: "".into(),
        detail,
    }
}

fn speed(text: &str) -> Cell {
    let Some(rate) = text
        .strip_suffix(" Mb/s")
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|n| *n != 0)
    else {
        return "Not reported".into();
    };
    if rate % 1000 == 0 {
        Cell::Format("%1 Gb/s", (rate / 1000).to_string())
    } else if rate >= 1000 && rate % 100 == 0 {
        Cell::Measures("%1 Gb/s", vec![f64::from(rate) / 1000.])
    } else {
        // Keep the exact rate for links that need more than one decimal.
        Cell::Format("%1 Mb/s", rate.to_string())
    }
}

fn address(text: &str) -> Cell {
    if text.len() == 17
        && text
            .split(':')
            .all(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        && text != "00:00:00:00:00:00"
        && !text.eq_ignore_ascii_case("ff:ff:ff:ff:ff:ff")
    {
        text.to_ascii_uppercase().into()
    } else {
        "Not reported".into()
    }
}

fn rows(connection: &Profile, text: &str) -> Snapshot {
    let details = profile::parse(text)?;
    let get = |key: &str| details.get(key).copied().unwrap_or("");
    let kind = if connection.kind == "802-3-ethernet" {
        "ethernet"
    } else {
        "wifi"
    };
    if get("GENERAL.DEVICE") != connection.device
        || get("GENERAL.TYPE") != kind
        || get("GENERAL.CONNECTION") != connection.name
        || get("GENERAL.CON-UUID") != connection.uuid
    {
        return Err(CHANGED);
    }
    let driver = match get("GENERAL.DRIVER") {
        "" | "--" => "Not reported".into(),
        name => name.to_owned().into(),
    };
    let mtu = match get("GENERAL.MTU").parse::<u32>() {
        Ok(value) if value > 0 => value.to_string().into(),
        _ => "Not reported".into(),
    };
    Ok(vec![
        row("Driver", driver),
        row("MAC address", address(get("GENERAL.HWADDR"))),
        row("Link speed", speed(get("CAPABILITIES.SPEED"))),
        row("Current MTU", mtu),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    const REPORT: &str =
        "GENERAL.DEVICE:en1.6\nGENERAL.TYPE:ethernet\nGENERAL.CONNECTION:Café: Nord\\West\n\
        GENERAL.CON-UUID:ce253b94-06d3-48ba-9cac-6714cd596ef4\nGENERAL.HWADDR:02:aa:23:45:67:89\n\
        GENERAL.DRIVER:Display\nGENERAL.MTU:1500\nCAPABILITIES.SPEED:2500 Mb/s\n";

    #[test]
    fn hardware_belongs_to_the_selected_device_and_profile() {
        let connection = Profile {
            name: r"Café: Nord\West".into(),
            kind: "802-3-ethernet".into(),
            device: "en1.6".into(),
            uuid: "ce253b94-06d3-48ba-9cac-6714cd596ef4".into(),
        };
        let data = rows(&connection, REPORT).unwrap();
        assert_eq!(data[0].visible(Language::German).detail, "Display");
        assert_eq!(data[1].english().detail, "02:AA:23:45:67:89");
        assert_eq!(data[2].english().detail, "2.5 Gb/s");
        assert_eq!(data[2].visible(Language::German).detail, "2,5 Gbit/s");
        assert_eq!(data[3].english().detail, "1500");
        for old in ["en1.6", "ethernet", "Nord", "ce253b94"] {
            assert_eq!(
                rows(&connection, &REPORT.replace(old, "other")),
                Err(CHANGED)
            );
        }
        assert_eq!(
            rows(&connection, &format!("{REPORT}GENERAL.MTU:9000")),
            Err(INVALID)
        );
        let sparse = rows(&connection, REPORT.split_once("GENERAL.HWADDR").unwrap().0).unwrap();
        assert!(sparse
            .iter()
            .all(|row| row.detail == Cell::Label("Not reported")));
    }

    #[test]
    fn exact_speeds_and_missing_hardware() {
        for name in [
            "",
            "--help",
            "w:0",
            "a/b",
            "..",
            "1234567890123456",
            "dev name",
            "device\t0",
        ] {
            assert!(!interface(name));
        }
        assert!(interface("enp2s0.12"));
        for value in ["0 Mb/s", "unknown", "-1 Mb/s", "12.5 Mb/s"] {
            assert_eq!(speed(value), Cell::Label("Not reported"));
        }
        for value in ["", "00:00:00:00:00:00", "02:00:aa", "FF:FF:FF:FF:FF:FF"] {
            assert_eq!(address(value), Cell::Label("Not reported"));
        }
        for (input, expected) in [
            ("1000 Mb/s", "1 Gb/s"),
            ("866 Mb/s", "866 Mb/s"),
            ("1234 Mb/s", "1234 Mb/s"),
        ] {
            assert_eq!(speed(input).render(Language::English), expected);
        }
    }
}
