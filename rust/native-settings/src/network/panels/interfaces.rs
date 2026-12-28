//! Manage a single Wi-Fi interface without changing the radio or a profile.
//! Bind every request to the reviewed service instance and device object.
use super::{
    manager::{bus, object, owner},
    options::{CANCEL, SAVE},
    profile::{self, CHANGED, INVALID, UNAVAILABLE},
};
use crate::{
    details::{Cell, Row, Snapshot},
    i18n::{self, Language},
    probe,
};
use finn_native::{tokens::*, window::Input, Area, Frame};
use std::{
    collections::BTreeSet,
    sync::mpsc::{self, Receiver},
};

const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const FIELDS: &str = concat!(
    "GENERAL.DEVICE,GENERAL.TYPE,GENERAL.DBUS-PATH,GENERAL.NM-MANAGED,",
    "GENERAL.STATE,GENERAL.CON-UUID,GENERAL.CON-PATH,GENERAL.HWADDR"
);
const REFUSED: &str = "Could not change Wi-Fi management. Refresh to check.";
const UNCERTAIN: &str = "Wi-Fi management unconfirmed. Refresh to check.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    owner: String,
    path: String,
    name: String,
    pub managed: bool,
    state: u32,
    uuid: String,
    active: String,
    pub mac: String,
}

fn parse(text: &str, instance: &str) -> Result<Vec<Interface>, &'static str> {
    let mut names = BTreeSet::new();
    let mut paths = BTreeSet::new();
    let mut devices = Vec::new();
    for block in text
        .trim_matches('\n')
        .split("\n\n")
        .filter(|s| !s.is_empty())
    {
        let fields = profile::parse(block)?;
        let get = |key: &str| fields.get(key).copied().ok_or(INVALID);
        let name = get("GENERAL.DEVICE")?;
        let path = get("GENERAL.DBUS-PATH")?;
        if name.is_empty() || !names.insert(name) || !paths.insert(path) {
            return Err(INVALID);
        }
        if get("GENERAL.TYPE")? != "wifi" {
            continue;
        }
        if !object(path, "/Devices/") || fields.len() != FIELDS.split(',').count() {
            return Err(INVALID);
        }
        let managed = match get("GENERAL.NM-MANAGED")? {
            "yes" => true,
            "no" => false,
            _ => return Err(INVALID),
        };
        let code = get("GENERAL.STATE")?
            .split_ascii_whitespace()
            .next()
            .ok_or(INVALID)?;
        if !code.bytes().all(|b| b.is_ascii_digit()) {
            return Err(INVALID);
        }
        devices.push(Interface {
            owner: instance.into(),
            path: path.into(),
            name: name.into(),
            managed,
            state: code.parse().map_err(|_| INVALID)?,
            uuid: get("GENERAL.CON-UUID")?.into(),
            active: get("GENERAL.CON-PATH")?.into(),
            mac: get("GENERAL.HWADDR")?.into(),
        });
    }
    Ok(devices)
}

fn inventory() -> Result<Vec<Interface>, &'static str> {
    let instance = owner()?;
    let text = probe::run(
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
        ],
        UNAVAILABLE,
    )?;
    if owner()? != instance {
        return Err(CHANGED);
    }
    parse(&text, &instance)
}

pub(super) fn rows() -> Snapshot {
    Ok(inventory()?.into_iter().map(Interface::row).collect())
}

impl Interface {
    pub fn key(&self) -> String {
        format!("{}:{}:{}", self.owner, self.path, self.name)
    }

    pub fn editable(&self) -> bool {
        // A short, unambiguous name also has an exact busctl string spelling.
        if self.name.is_empty()
            || self.name.len() >= 16
            || self.name.starts_with('-')
            || matches!(self.name.as_str(), "." | "..")
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || !profile::hardware_address(&self.mac)
        {
            return false;
        }
        match (self.managed, self.state) {
            (false, 10) | (true, 20 | 30) => self.uuid.is_empty() && self.active.is_empty(),
            (true, 100) => profile::uuid(&self.uuid) && object(&self.active, "/ActiveConnection/"),
            _ => false,
        }
    }

    fn status(&self) -> &'static str {
        if !self.managed {
            return "unmanaged";
        }
        match self.state {
            10 => "Managed",
            20 => "unavailable",
            30 => "disconnected",
            40 | 50 | 60 | 70 | 80 | 90 => "Connecting…",
            100 => "connected",
            110 => "Disconnecting…",
            120 => "Connection failed",
            _ => "Unknown",
        }
    }

    fn row(self) -> Row {
        Row {
            title: Cell::Literal(self.name.clone()).with_icon("wifi", false),
            state: Cell::InterfaceState(self.status()),
            detail: if self.editable() {
                Cell::Interface(Box::new(self))
            } else if self.mac.is_empty() {
                "Wi-Fi adapter".into()
            } else {
                self.mac.into()
            },
        }
    }

    fn check(&self, before: bool) -> Result<(), &'static str> {
        let mut args = vec![
            "get-property",
            &self.owner,
            &self.path,
            DEVICE,
            "DeviceType",
            "Interface",
            "Managed",
        ];
        let mut expected = format!(
            "u 2\ns \"{}\"\nb {}",
            self.name,
            if before { self.managed } else { !self.managed }
        );
        if before {
            let active = if self.active.is_empty() {
                "/"
            } else {
                &self.active
            };
            args.extend(["State", "ActiveConnection"]);
            expected.push_str(&format!("\nu {}\no \"{active}\"", self.state));
        }
        if bus(&args)?.trim_end_matches('\n') != expected || owner()? != self.owner {
            return Err(CHANGED);
        }
        Ok(())
    }

    fn submit(&self) -> Result<(), &'static str> {
        if !self.editable() || !inventory()?.contains(self) {
            return Err(CHANGED);
        }
        self.check(true)?;
        let value = if self.managed { "false" } else { "true" };
        let reply = bus(&[
            "set-property",
            &self.owner,
            &self.path,
            DEVICE,
            "Managed",
            "b",
            value,
        ])
        .map_err(|_| REFUSED)?;
        if !reply.is_empty() {
            return Err(UNCERTAIN);
        }
        // Changing management may itself change address, connection or state.
        // Confirm the property, leaving the new link status to a fresh read.
        self.check(false).map_err(|_| UNCERTAIN)
    }

    pub(super) fn start(&self) -> Receiver<Result<(), String>> {
        let target = self.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(target.submit().map_err(String::from));
        });
        rx
    }

    fn prompts(&self) -> (&'static str, &'static str, &'static str) {
        if self.managed {
            (
                "Stop managing this interface?",
                "NetworkManager will stop scanning and connecting on this interface. Its current connection may drop.",
                "Stop managing",
            )
        } else {
            (
                "Manage this interface?",
                "NetworkManager may scan and connect to a saved network automatically.",
                "Manage",
            )
        }
    }

    pub(super) fn paint(
        &self,
        f: &mut Frame,
        i: &mut Input,
        Area(x, y, w, _): Area,
        busy: bool,
        labels: Language,
    ) {
        let (heading, warning, action) = self.prompts();
        i18n::wrapped(f, labels.text(heading), x, y + 16., SECTION, w, WINDOW_INK);
        for (n, (label, value)) in [
            ("Wi-Fi adapter", self.name.as_str()),
            ("MAC address", self.mac.as_str()),
            ("Status", labels.text(self.status())),
        ]
        .into_iter()
        .enumerate()
        {
            let top = y + 44. + n as f32 * 62.;
            f.card(Area(x, top, w, 56.), false);
            f.label(
                labels.text(label),
                x + SP_3,
                top + 16.,
                LABEL,
                w - SP_6,
                WINDOW_CAPTION,
            );
            f.label(value, x + SP_3, top + 38., BODY, w - SP_6, WINDOW_INK);
        }
        let message = labels.text(if busy {
            "Changing Wi-Fi management…"
        } else {
            warning
        });
        // Leave room for the disconnect warning in the compact layout.
        for (n, line) in i18n::path_lines(f, message, w).into_iter().enumerate() {
            f.label(line, x, y + 246. + n as f32 * 16., LABEL, w, WINDOW_CAPTION);
        }
        let half = (w - SP_2) / 2.;
        i.button_enabled(
            f,
            Area(x, 400., half, 36.),
            CANCEL,
            labels.text("Cancel"),
            false,
            !busy,
        );
        i.button_enabled(
            f,
            Area(x + half + SP_2, 400., half, 36.),
            SAVE,
            labels.text(action),
            true,
            !busy,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = "GENERAL.DEVICE:wifi0\nGENERAL.TYPE:wifi\n\
        GENERAL.DBUS-PATH:/org/freedesktop/NetworkManager/Devices/102\n\
        GENERAL.NM-MANAGED:yes\nGENERAL.STATE:30 (disconnected)\nGENERAL.CON-UUID:\n\
        GENERAL.CON-PATH:\nGENERAL.HWADDR:02:00:00:00:00:02\n";
    const ID: &str = "ce253b94-06d3-48ba-9cac-6714cd596ef4";

    fn wifi() -> Interface {
        parse(SAMPLE, ":1.22").unwrap().remove(0)
    }

    #[test]
    fn wifi_titles_preserve_literal_names_and_switch_eligibility() {
        let mut adapter = wifi();
        adapter.name = "Display".into();
        let row = adapter.clone().row();
        assert!(matches!(row.state, Cell::InterfaceState("disconnected")));
        assert_eq!(row.visible(Language::German).state, "Getrennt");
        assert_eq!(row.visible(Language::German).title, "Display");
        assert!(matches!(
            row.title,
            Cell::Icon {
                name: "wifi",
                alert: false,
                ..
            }
        ));
        assert!(matches!(row.detail, Cell::Interface(_)));
        adapter.mac.clear();
        adapter.name = "connected".into();
        adapter.state = 70;
        let connecting = adapter.clone().row();
        assert!(matches!(
            connecting.state,
            Cell::InterfaceState("Connecting…")
        ));
        adapter.state = 100;
        let row = adapter.row();
        assert!(matches!(row.state, Cell::InterfaceState("connected")));
        assert_eq!(row.visible(Language::Turkish).state, "Bağlı");
        assert!(matches!(row.title, Cell::Icon { name: "wifi", .. }));
        assert!(!matches!(row.detail, Cell::Interface(_)));
        assert_eq!(row.english().detail, "Wi-Fi adapter");
    }

    #[test]
    fn only_distinct_wifi_devices_can_offer_switches() {
        let lan = SAMPLE
            .replace("wifi0", "lan0")
            .replace("TYPE:wifi", "TYPE:ethernet")
            .replace("102", "100");
        let second = SAMPLE
            .replace("wifi0", "wifi1")
            .replace("102", "103")
            .replace("yes", "no")
            .replace("30 (disconnected)", "10 (unmanaged)");
        let all = parse(&format!("{lan}\n{second}\n{SAMPLE}"), ":1.22").unwrap();
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(Interface::editable));
        assert_eq!(all[0].clone().row().english().state, "unmanaged");
        assert_eq!(all[1], wifi());
        assert!(parse(
            &format!("{SAMPLE}\n{}", second.replace("103", "102")),
            ":1.22"
        )
        .is_err());
        assert!(parse(
            &format!("{SAMPLE}\n{}", second.replace("wifi1", "wifi0")),
            ":1.22"
        )
        .is_err());
        assert!(parse(&format!("{SAMPLE}GENERAL.DEVICE:x"), ":1.22").is_err());
        for bad in [
            SAMPLE.replace("yes", ""),
            SAMPLE.replace("30 (", "+30 ("),
            SAMPLE.replace("/Devices/102", "/Settings/23"),
            SAMPLE.replace("102", "2/3"),
        ] {
            assert!(parse(&bad, ":1.22").is_err());
        }
    }

    #[test]
    fn changes_during_review_invalidate_the_snapshot() {
        let selected = wifi();
        let mut device = selected.clone();
        assert!(device.editable());
        for name in [
            "-opt",
            "a b",
            "ab\u{202e}cd",
            "a%2",
            "1234567890123456",
            "..",
        ] {
            device.name = name.into();
            assert!(!device.editable());
            assert!(!matches!(device.clone().row().detail, Cell::Interface(_)));
        }
        device = selected.clone();
        for invalid in ["00:00:00:00:00:00", "01:00:00:00:00:01", "", "random", "ab"] {
            device.mac = invalid.into();
            assert!(!device.editable());
        }
        for other in [
            parse(SAMPLE, ":1.23").unwrap().remove(0),
            Interface {
                name: "wifi2".into(),
                ..selected.clone()
            },
            Interface {
                path: format!("{}4", selected.path),
                ..selected.clone()
            },
            Interface {
                mac: "02:00:00:00:00:01".into(),
                ..selected.clone()
            },
            Interface {
                state: 20,
                ..selected.clone()
            },
        ] {
            assert!(other.editable());
            assert_ne!(other, selected);
        }
    }

    #[test]
    fn compact_review_shows_the_full_warning_and_blocks_repeated_requests() {
        use finn_native::{window::Action, Renderer, Theme};
        let mut renderer = Renderer::new().unwrap();
        for scale in [1, 2] {
            let mut frame = renderer
                .frame(360 * scale, 480 * scale, scale as f32, Theme::default())
                .unwrap();
            for labels in [Language::English, Language::German, Language::Turkish] {
                for managed in [false, true] {
                    let device = Interface {
                        managed,
                        state: if managed { 30 } else { 10 },
                        ..wifi()
                    };
                    let (heading, warning, action) = device.prompts();
                    let lines = i18n::path_lines(&frame, labels.text(warning), 336.);
                    assert_eq!(lines.concat(), labels.text(warning));
                    assert!(lines.len() <= 5);
                    assert!(lines.iter().all(|line| frame.measure(line, LABEL) <= 336.));
                    let (first, last) = i18n::lines(&frame, labels.text(heading), SECTION, 336.);
                    assert!(frame.measure(first, SECTION) <= 336.);
                    assert!(frame.measure(last.unwrap_or(""), SECTION) <= 336.);
                    assert!(frame.measure(labels.text(action), LABEL) <= 156.);
                    for busy in [false, true] {
                        let mut input = Input::default();
                        device.paint(
                            &mut frame,
                            &mut input,
                            Area(12., 64., 336., 372.),
                            busy,
                            labels,
                        );
                        for (x, id) in [(80., CANCEL), (280., SAVE)] {
                            assert_eq!(
                                input.hit(x, 418.),
                                if busy {
                                    Action::None
                                } else {
                                    Action::Control(id)
                                }
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn verify_active_and_idle_identity_separately() {
        let mut d = wifi();
        for value in [0, 10, 40, 60, 90, 100, 110, 120, u32::MAX] {
            d.state = value;
            assert!(!d.editable());
        }
        d.state = 100;
        d.uuid = ID.into();
        assert!(!d.editable());
        d.active = "/org/freedesktop/NetworkManager/ActiveConnection/1".into();
        assert!(d.editable());
        assert_eq!(d.status(), "connected");
        d.state = 30;
        assert!(!d.editable());
        d.managed = false;
        d.state = 10;
        assert!(!d.editable());
        d.active.clear();
        d.uuid.clear();
        assert!(d.editable());
        d.state = 30;
        assert!(!d.editable());
    }
}
