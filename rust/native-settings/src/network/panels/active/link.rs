//! Edit only the saved profile of the selected link. The running
//! interface stays up, including when the user saves a different MTU.
pub mod address;
use super::{profile, Profile};
use crate::details::Cell;
use std::collections::BTreeMap;

const AUTO: &str = "connection.autoconnect";
const WIRED: [&str; 2] = ["802-3-ethernet.mtu", "802-3-ethernet.cloned-mac-address"];
const WIRELESS: [&str; 2] = ["802-11-wireless.mtu", "802-11-wireless.cloned-mac-address"];
const BAD_MTU: &str = "Enter an MTU from 576 to 9000 or clear the field.";
const BAD_MAC: &str = "Use a unicast address like 02:00:00:00:00:01.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    profile: Profile,
    // Compare saved settings across reads. Ignore live DHCP updates.
    stored: BTreeMap<String, String>,
}

fn mtu(value: &str) -> Result<String, &'static str> {
    match value.trim() {
        "" | "auto" => Ok("auto".to_owned()),
        text if text.bytes().all(|b| b.is_ascii_digit()) && text.len() <= 4 => text
            .parse::<u16>()
            .ok()
            .filter(|n| (576..=9000).contains(n))
            .map(|n| n.to_string())
            .ok_or(BAD_MTU),
        _ => Err(BAD_MTU),
    }
}

fn mac(value: &str, wireless: bool) -> Result<String, &'static str> {
    let text = value.trim();
    match text {
        "" | "preserve" | "random" | "stable" | "permanent" => Ok(text.to_owned()),
        "stable-ssid" if wireless => Ok(text.to_owned()),
        _ => {
            let bytes = text
                .split(':')
                .map(|part| {
                    if part.len() != 2 || !part.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err(BAD_MAC);
                    }
                    u8::from_str_radix(part, 16).map_err(|_| BAD_MAC)
                })
                .collect::<Result<Vec<_>, _>>()?;
            if bytes.len() != 6 || bytes[0] & 1 != 0 || bytes == [0; 6] {
                Err(BAD_MAC)
            } else {
                Ok(text.to_ascii_uppercase())
            }
        }
    }
}

impl Link {
    pub fn device(&self) -> &str {
        &self.profile.device
    }

    fn properties(&self) -> [&'static str; 2] {
        if self.profile.kind == "802-3-ethernet" {
            WIRED
        } else {
            WIRELESS
        }
    }

    pub(super) fn parse(profile: &Profile, fields: &BTreeMap<&str, &str>) -> Option<Self> {
        let mut stored = BTreeMap::new();
        for (&key, &value) in fields {
            if key.starts_with("IP4.") || key.starts_with("IP6.") {
                continue;
            }
            if !super::FIELDS.split(',').any(|k| k == key) {
                return None;
            }
            stored.insert(key.to_owned(), value.to_owned());
        }
        let result = Self {
            profile: profile.clone(),
            stored,
        };
        let [size, policy] = result.properties();
        let n = result.stored.get(size)?;
        let p = result.stored.get(policy)?;
        if !matches!(result.stored.get(AUTO)?.as_str(), "yes" | "no")
            || mtu(n).ok()?.as_str() != n
            || !mac(p, policy == WIRELESS[1]).ok()?.eq_ignore_ascii_case(p)
        {
            return None;
        }
        Some(result)
    }

    fn reread() -> Option<Self> {
        let first = super::snapshot().ok()?.into_iter().next()?;
        match first.detail {
            Cell::Link(link) => Some(*link),
            _ => None,
        }
    }

    fn updated(&self, automatic: bool, size: &str, policy: &str) -> Result<Self, &'static str> {
        let [mtu_key, mac_key] = self.properties();
        let mut next = self.clone();
        let mut set = |k: &str, v: String| {
            if !self.stored[k].eq_ignore_ascii_case(&v) {
                next.stored.insert(k.to_owned(), v);
            }
        };
        set(AUTO, if automatic { "yes" } else { "no" }.to_owned());
        set(mtu_key, mtu(size)?);
        set(mac_key, mac(policy, mac_key == WIRELESS[1])?);
        Ok(next)
    }

    fn changes<'a>(&'a self, next: &'a Self) -> Vec<&'a str> {
        let [size, policy] = self.properties();
        let mut args = vec![
            "--wait",
            "8",
            "connection",
            "modify",
            "uuid",
            self.profile.uuid.as_str(),
        ];
        for key in [AUTO, size, policy].into_iter().chain(address::KEYS) {
            let Some(value) = next.stored.get(key).map(String::as_str) else {
                continue;
            };
            if self.stored.get(key).map(String::as_str) != Some(value) {
                args.extend([
                    key,
                    if key == size && value == "auto" {
                        "0"
                    } else {
                        value
                    },
                ]);
            }
        }
        args
    }

    fn save(&self, next: Self) -> Result<(), &'static str> {
        profile::confirm(self, &next, self.changes(&next), Self::reread)
    }

    fn submit(&self, next: Self) -> Option<Receiver<Result<(), String>>> {
        if next == *self {
            return None;
        }
        let original = self.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(original.save(next).map_err(str::to_owned));
        });
        Some(rx)
    }
}

use super::super::options;
use crate::{
    i18n::{self, Language},
    search::Search,
};
use finn_native::{
    tokens::*,
    window::{Action, Input},
    Area, Frame,
};
use std::sync::mpsc::{self, Receiver};

const POLICIES: [(&str, &str); 3] = [
    ("preserve", "Keep current"),
    ("random", "Random"),
    ("stable", "Stable"),
];
const SIZE: usize = 330;
const MAC: usize = SIZE + 1;
const CLEAR: usize = MAC + 1;
const PRESET: usize = options::MAC_ROW;

pub struct Editor {
    link: Link,
    automatic: bool,
    fields: [Search; 2],
}

impl Editor {
    pub fn new(link: &Link) -> Self {
        let [size, policy] = link.properties();
        let mut fields: [Search; 2] = Default::default();
        if link.stored[size] != "auto" {
            fields[0].paste(&link.stored[size]);
        }
        fields[1].paste(&link.stored[policy]);
        Self {
            link: link.clone(),
            automatic: link.stored[AUTO] == "yes",
            fields,
        }
    }

    pub fn field(&mut self, id: usize) -> Option<&mut Search> {
        self.fields.get_mut(id.checked_sub(SIZE)?)
    }

    fn draft(&self) -> Result<Link, &'static str> {
        self.link
            .updated(self.automatic, self.fields[0].text(), self.fields[1].text())
    }

    pub fn activate(&mut self, id: usize, i: &mut Input) -> Option<Receiver<Result<(), String>>> {
        match id {
            options::AUTO => self.automatic = !self.automatic,
            options::SAVE => return self.link.submit(self.draft().ok()?),
            n if (CLEAR..CLEAR + 2).contains(&n) => {
                self.fields[n - CLEAR].clear();
                i.focus = Action::Control(SIZE + n - CLEAR);
            }
            n if (PRESET..PRESET + 3).contains(&n) => {
                self.fields[1].clear();
                self.fields[1].paste(POLICIES[n - PRESET].0);
            }
            _ => {}
        }
        None
    }

    pub fn paint(
        &self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    ) {
        let x = left + SP_3;
        let w = width - SP_6;
        let start = x + SP_3;
        let inner = w - SP_6;
        f.card(Area(x, 64., w, 82.), false);
        f.label(&self.link.profile.name, start, 78., BODY, inner, WINDOW_INK);
        f.label(self.link.device(), start, 95., LABEL, inner, WINDOW_CAPTION);
        i.switch(
            f,
            Area(x + 4., 103., w - 8., 40.),
            options::AUTO,
            labels.text("Connect automatically"),
            self.automatic,
            !busy,
        );
        f.card(Area(x, 152., w, 66.), false);
        f.card(Area(x, 224., w, 110.), false);
        for (n, (y, title, hint)) in [(152., "MTU", "Automatic"), (224., "Cloned MAC", "Default")]
            .into_iter()
            .enumerate()
        {
            f.label(labels.text(title), start, y + 15., BODY, inner, WINDOW_INK);
            if busy {
                let text = self.fields[n].text();
                f.label(
                    if text.is_empty() {
                        labels.text(hint)
                    } else {
                        text
                    },
                    start,
                    y + 43.,
                    LABEL,
                    inner,
                    WINDOW_CAPTION,
                );
            } else {
                self.fields[n].field(
                    f,
                    i,
                    Area(start, y + 26., inner, 32.),
                    (SIZE + n, CLEAR + n),
                    labels.text(hint),
                    false,
                );
            }
        }
        let cell = (inner - 12.) / 3.;
        for (n, (value, caption)) in POLICIES.into_iter().enumerate() {
            i.button_enabled(
                f,
                Area(start + n as f32 * (cell + 6.), 291., cell, 33.),
                PRESET + n,
                labels.text(caption),
                self.fields[1].text() == value,
                !busy,
            );
        }
        let next = self.draft();
        let (message, color) = match next {
            Err(error) => (error, DANGER),
            Ok(_) => ("Saved settings apply on reconnect.", WINDOW_CAPTION),
        };
        i18n::wrapped(f, labels.text(message), start, 352., LABEL, inner, color);
        options::footer(
            f,
            i,
            Area(x, 395., w, 36.),
            busy,
            next.is_ok_and(|next| next != self.link),
            labels,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    pub(super) fn link(wired: bool) -> Link {
        let (kind, [size, policy]) = if wired {
            ("802-3-ethernet", WIRED)
        } else {
            ("802-11-wireless", WIRELESS)
        };
        let selected = Profile {
            name: "Display".into(),
            kind: kind.into(),
            uuid: "ce253b94-06d3-48ba-9cac-6714cd596ef4".into(),
            device: "en1.1".into(),
        };
        Link::parse(
            &selected,
            &BTreeMap::from([
                (size, "1432"),
                (policy, "random"),
                (AUTO, "no"),
                ("ipv4.dns", "192.0.2.2"),
                ("IP4.DNS[1]", "192.0.2.53"),
            ]),
        )
        .unwrap()
    }

    #[test]
    fn edit_only_the_named_properties_of_the_right_device_kind() {
        for (wired, [size, policy]) in [(true, WIRED), (false, WIRELESS)] {
            let old = link(wired);
            assert!(!old.stored.contains_key("IP4.DNS[1]"));
            let next = old.updated(true, "1489", "02:ab:12:cd:34:ef").unwrap();
            assert_eq!(
                old.changes(&next),
                [
                    "--wait",
                    "8",
                    "connection",
                    "modify",
                    "uuid",
                    &old.profile.uuid,
                    AUTO,
                    "yes",
                    size,
                    "1489",
                    policy,
                    "02:AB:12:CD:34:EF"
                ]
            );
            assert_eq!(next.stored["ipv4.dns"], "192.0.2.2");
            let cleared = old.updated(false, "", "").unwrap();
            assert_eq!(&old.changes(&cleared)[6..], [size, "0", policy, ""]);
            assert_eq!(Editor::new(&cleared).draft().unwrap(), cleared);
            let auto = old.updated(true, "1432", "random").unwrap();
            assert_eq!(&old.changes(&auto)[6..], [AUTO, "yes"]);
            assert_eq!(old.updated(false, "1432", "stable-ssid").is_ok(), !wired);
            for policy in ["preserve", "stable", "permanent"] {
                assert!(old.updated(false, "1432", policy).is_ok());
            }
        }
    }

    #[test]
    fn only_supported_profiles_and_complete_unicast_addresses_are_editable() {
        let link = link(true);
        for value in [
            "0",
            "575",
            "9001",
            "65535",
            "-999",
            "+576",
            "1.50",
            "1256!",
            "5760k",
            "１０００",
        ] {
            assert_eq!(mtu(value), Err(BAD_MTU));
        }
        for value in ["576", "9000", "auto"] {
            assert_eq!(mtu(value).unwrap(), value);
        }
        for value in [
            "--help",
            "02:00:00:00:00",
            "00:00:00:00:00:00",
            "ff:ff:ff:ff:ff:ff",
            "01:00:00:00:00:01",
            "02:00:00:00:00:+1",
            "02:00:00:00:00:é",
            "random blah",
        ] {
            assert_eq!(mac(value, false), Err(BAD_MAC));
        }
        let mut fields = BTreeMap::from([(WIRED[0], "1234"), (AUTO, "yes")]);
        assert!(Link::parse(&link.profile, &fields).is_none());
        fields.insert(WIRED[1], "");
        assert!(Link::parse(&link.profile, &fields).is_some());
        fields.insert("unexpected", "test");
        assert!(Link::parse(&link.profile, &fields).is_none());
        assert_eq!(
            profile::confirm(&link, &link, vec![], || panic!("no-op read")),
            Err(profile::CHANGED)
        );
        let changed = link.updated(false, "1440", "stable").unwrap();
        assert_eq!(
            profile::confirm(&link, &changed, vec![], || Some(changed.clone())),
            Err(profile::CHANGED)
        );
    }

    #[test]
    fn no_save_target_until_valid_and_no_edit_targets_while_saving() {
        let mut editor = Editor::new(&link(true));
        let mut renderer = Renderer::new().unwrap();
        for (width, left) in [(360., 0.), (800., 250.)] {
            let mut paint = |e: &Editor, busy| {
                let mut frame = renderer
                    .frame(width as u32, 480, 1., Theme::default())
                    .unwrap();
                let mut i = Input::default();
                i.chrome(&mut frame, width);
                e.paint(
                    &mut frame,
                    &mut i,
                    left,
                    width - left,
                    busy,
                    Language::German,
                );
                [
                    (55., 194.),
                    (55., 266.),
                    (70., 305.),
                    ((width - left) * 0.75, 410.),
                ]
                .map(|(x, y)| i.hit(left + x, y))
            };
            editor = Editor::new(&editor.link);
            assert_eq!(
                paint(&editor, false),
                [
                    Action::Control(SIZE),
                    Action::Control(MAC),
                    Action::Control(PRESET),
                    Action::None
                ]
            );
            editor.fields[0].select_all();
            editor.fields[0].paste("100");
            assert_eq!(paint(&editor, false)[3], Action::None);
            assert!(editor
                .activate(options::SAVE, &mut Input::default())
                .is_none());
            editor.activate(CLEAR, &mut Input::default());
            assert_eq!(paint(&editor, false)[3], Action::Control(options::SAVE));
            assert_eq!(paint(&editor, true), [Action::None; 4]);
        }
    }
}
