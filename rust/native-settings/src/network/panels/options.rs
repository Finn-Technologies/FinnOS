//! Saved infrastructure profiles. The network service decides whether
//! the current user can modify a connection. Never ask for a password,
//! run sudo, change a device or activate a profile here.
use super::{
    profile,
    saved::{FIELDS, WIFI},
};
use crate::i18n::{self, Language};
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};
use std::{
    collections::BTreeMap,
    sync::mpsc::{self, Receiver},
};

pub const OPEN: usize = 310;
pub(super) const CANCEL: usize = OPEN + 1;
pub(super) const SAVE: usize = OPEN + 2;
pub(super) const AUTO: usize = OPEN + 3;
pub(super) const MAC_ROW: usize = FIRST + 6;
const FIRST: usize = AUTO + 1;
const SETTINGS: [&str; 4] = [
    "connection.autoconnect",
    "connection.autoconnect-priority",
    "connection.metered",
    "802-11-wireless.cloned-mac-address",
];
const VALUES: [[&str; 3]; 3] = [
    ["-10", "0", "10"],
    ["unknown", "yes", "no"],
    ["preserve", "random", "stable"],
];
const LABELS: [[&str; 3]; 3] = [
    ["Low", "Normal", "High"],
    ["Automatic", "Metered", "Not metered"],
    ["Keep current", "Random", "Stable"],
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile(BTreeMap<String, String>);

impl Profile {
    pub(super) fn parse(fields: &BTreeMap<&str, &str>) -> Option<Self> {
        if !profile::uuid(fields.get("connection.uuid")?)
            || fields.get("connection.id")?.trim().is_empty()
            || *fields.get("connection.type")? != WIFI
            || *fields.get("802-11-wireless.mode")? != "infrastructure"
            || fields.get("802-11-wireless.ssid")?.is_empty()
            || !matches!(*fields.get("802-11-wireless.hidden")?, "yes" | "no")
            || !matches!(*fields.get(SETTINGS[0])?, "yes" | "no")
            || !(-999..=999).contains(&fields.get(SETTINGS[1])?.parse::<i32>().ok()?)
            || !VALUES[1].contains(fields.get(SETTINGS[2])?)
            || !fields.contains_key(SETTINGS[3])
            || fields
                .keys()
                .any(|k| !FIELDS.split(',').any(|field| &field == k))
        {
            return None;
        }
        Some(Self(
            fields
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        ))
    }

    pub fn name(&self) -> &str {
        &self.0["connection.id"]
    }

    pub(super) fn uuid(&self) -> &str {
        &self.0["connection.uuid"]
    }

    pub(super) fn ssid(&self) -> &str {
        &self.0["802-11-wireless.ssid"]
    }

    pub(super) fn live(&self) -> Option<(&str, &str, &str)> {
        let get = |k: &str| self.0.get(k).map_or("", String::as_str);
        let fields = (
            get("GENERAL.STATE"),
            get("GENERAL.DEVICES"),
            get("GENERAL.UUID"),
        );
        (fields != ("", "", "")).then_some(fields)
    }

    pub(super) fn same_settings(&self, other: &Self) -> bool {
        // Association changes the live fields. A saved policy edit or
        // profile replacement still invalidates the user's selection.
        FIELDS
            .split(',')
            .filter(|k| !k.starts_with("GENERAL."))
            .all(|k| self.0.get(k) == other.0.get(k))
    }

    pub fn automatic(&self) -> bool {
        self.0[SETTINGS[0]] == "yes"
    }

    fn choices(&self) -> Draft {
        // Other programs may have assigned any priority in -999..=999.
        // Keep the exact number until the user picks a different rank.
        let priority = self.0[SETTINGS[1]].parse::<i32>().unwrap();
        let selected = |index: usize| {
            VALUES[index]
                .iter()
                .position(|s| *s == self.0[SETTINGS[index + 1]])
        };
        Draft {
            automatic: self.automatic(),
            selected: [
                Some((priority.signum() + 1) as usize),
                selected(1),
                selected(2),
            ],
        }
    }

    pub(super) fn reread(&self) -> Option<Self> {
        let id = &self.0["connection.uuid"];
        let text = profile::query(id, FIELDS, profile::FAILED).ok()?;
        Self::parse(&profile::fields(&text, id, self.name(), WIFI).ok()?)
    }

    fn changes(&self, draft: Draft) -> (Vec<&str>, Self) {
        let before = self.choices();
        let mut next = self.clone();
        let mut args = vec![
            "--wait",
            "8",
            "connection",
            "modify",
            "uuid",
            &self.0["connection.uuid"],
        ];
        let mut change = |key: &'static str, value: &'static str| {
            args.extend([key, value]);
            next.0.insert(key.to_owned(), value.to_owned());
        };
        if before.automatic != draft.automatic {
            change(SETTINGS[0], if draft.automatic { "yes" } else { "no" });
        }
        for (n, selection) in draft.selected.iter().enumerate() {
            if before.selected[n] != *selection {
                if let Some(value) = selection.and_then(|j| VALUES[n].get(j)) {
                    change(SETTINGS[n + 1], value);
                }
            }
        }
        (args, next)
    }

    fn save(&self, draft: Draft) -> Result<(), &'static str> {
        let (args, next) = self.changes(draft);
        profile::confirm(self, &next, args, || self.reread())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Draft {
    automatic: bool,
    selected: [Option<usize>; 3],
}

pub struct Editor {
    profile: Profile,
    draft: Draft,
}

impl Editor {
    pub fn new(profile: &Profile) -> Self {
        Self {
            profile: profile.clone(),
            draft: profile.choices(),
        }
    }

    pub fn automatic(&self) -> bool {
        self.draft.automatic
    }

    pub(super) fn removable(&self) -> Option<&Profile> {
        let visible = |value: &str| {
            value.len() <= 256
                && value.trim() == value
                && !value.chars().any(|ch| {
                    ch.is_control()
                        || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                })
        };
        (self.profile.live().is_none()
            && self.draft == self.profile.choices()
            && visible(self.profile.name())
            && visible(self.profile.ssid()))
        .then_some(&self.profile)
    }

    pub fn cancel(id: usize) -> bool {
        matches!(id, CANCEL | crate::navigation::BACK | super::BACK)
    }

    pub fn space(i: &Input) -> Option<usize> {
        match i.focus {
            Action::Control(id) if (AUTO..FIRST + 9).contains(&id) => Some(id),
            _ => None,
        }
    }

    pub fn key(key: NamedKey, i: &mut Input) -> bool {
        let Action::Control(id) = i.focus else {
            return false;
        };
        if !(FIRST..FIRST + 9).contains(&id) {
            return false;
        }
        let col = (id - FIRST) % 3;
        let target = match key {
            NamedKey::ArrowLeft => id - col + (col + 2) % 3,
            NamedKey::ArrowRight => id - col + (col + 1) % 3,
            _ => return false,
        };
        i.focus = Action::Control(target);
        true
    }

    pub fn activate(&mut self, id: usize) -> Option<Receiver<Result<(), String>>> {
        match id {
            AUTO => self.draft.automatic = !self.draft.automatic,
            SAVE if self.profile.choices() != self.draft => {
                let (tx, rx) = mpsc::channel();
                let profile = self.profile.clone();
                let draft = self.draft;
                std::thread::spawn(move || {
                    let _ = tx.send(profile.save(draft).map_err(str::to_owned));
                });
                return Some(rx);
            }
            _ if (FIRST..FIRST + 9).contains(&id) => {
                self.draft.selected[(id - FIRST) / 3] = Some((id - FIRST) % 3)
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
        let available = if self.removable().is_some() {
            i.button_enabled(
                f,
                Area(x + w - 116., 71., 104., 30.),
                super::forget::OPEN,
                labels.text("Forget…"),
                false,
                !busy,
            );
            inner - 112.
        } else {
            inner
        };
        f.label(self.profile.name(), start, 78., BODY, available, WINDOW_INK);
        f.label(
            &self.profile.0["802-11-wireless.ssid"],
            start,
            95.,
            LABEL,
            available,
            WINDOW_CAPTION,
        );
        i.switch(
            f,
            Area(x + 4., 103., w - 8., 40.),
            AUTO,
            labels.text("Connect automatically"),
            self.draft.automatic,
            !busy,
        );
        for (n, label) in ["Priority", "Metered network", "MAC address"]
            .iter()
            .enumerate()
        {
            let y = 152. + n as f32 * 78.;
            f.card(Area(x, y, w, 72.), false);
            f.label(labels.text(label), start, y + 17., BODY, inner, WINDOW_INK);
            if self.draft.selected[n].is_none() {
                let text = labels.text("Unchanged");
                let len = f.measure(text, LABEL);
                f.label(
                    text,
                    start + inner - len,
                    y + 17.,
                    LABEL,
                    len,
                    WINDOW_CAPTION,
                );
            }
            let cell = (inner - 12.) / 3.;
            for (j, caption) in LABELS[n].iter().enumerate() {
                i.button_enabled(
                    f,
                    Area(start + j as f32 * (cell + 6.), y + 30., cell, 33.),
                    FIRST + n * 3 + j,
                    labels.text(caption),
                    self.draft.selected[n] == Some(j),
                    !busy,
                );
            }
        }
        footer(
            f,
            i,
            Area(x, 395., w, 36.),
            busy,
            self.draft != self.profile.choices(),
            labels,
        );
    }
}

pub(super) fn footer(
    f: &mut Frame,
    i: &mut Input,
    Area(x, y, w, h): Area,
    busy: bool,
    changed: bool,
    labels: Language,
) {
    let cell = (w - SP_2) / 2.;
    i.button_enabled(
        f,
        Area(x, y, cell, h),
        CANCEL,
        labels.text("Cancel"),
        false,
        !busy,
    );
    let save = !busy && changed;
    i.button_enabled(
        f,
        Area(x + cell + SP_2, y, cell, h),
        SAVE,
        labels.text("Save"),
        save,
        save,
    );
    if busy {
        i18n::wrapped(
            f,
            labels.text("Saving…"),
            x + SP_3,
            y + h + 20.,
            LABEL,
            w - SP_6,
            WINDOW_HINT,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    fn fields() -> BTreeMap<&'static str, &'static str> {
        BTreeMap::from([
            ("connection.uuid", "e1285c26-4f23-4514-8a01-113d374bef77"),
            ("connection.id", "--not-an-option"),
            ("connection.type", WIFI),
            ("802-11-wireless.ssid", "Private: café"),
            ("802-11-wireless.mode", "infrastructure"),
            ("802-11-wireless.hidden", "no"),
            (SETTINGS[0], "yes"),
            (SETTINGS[1], "20"),
            (SETTINGS[2], "unknown"),
            (SETTINGS[3], "02:11:22:33:44:55"),
        ])
    }

    #[test]
    fn only_explicit_changes_to_known_options_are_passed_by_uuid() {
        let saved = Profile::parse(&fields()).unwrap();
        let mut editor = Editor::new(&saved);
        assert!(editor.activate(SAVE).is_none());
        assert_eq!(editor.draft.selected, [Some(2), Some(0), None]);
        for id in [FIRST, FIRST + 2, FIRST + 4, AUTO, FIRST + 9] {
            assert!(editor.activate(id).is_none());
        }
        let (args, next) = saved.changes(editor.draft);
        assert_eq!(
            args,
            [
                "--wait",
                "8",
                "connection",
                "modify",
                "uuid",
                fields()["connection.uuid"],
                "connection.autoconnect",
                "no",
                "connection.metered",
                "yes"
            ]
        );
        assert_eq!(next.0[SETTINGS[1]], "20");
        assert_eq!(next.0[SETTINGS[3]], "02:11:22:33:44:55");
        editor.activate(FIRST);
        editor.activate(FIRST + 6);
        let (args, next) = saved.changes(editor.draft);
        assert_eq!(
            &args[6..],
            &[
                SETTINGS[0],
                "no",
                SETTINGS[1],
                "-10",
                SETTINGS[2],
                "yes",
                SETTINGS[3],
                "preserve"
            ]
        );
        assert_eq!(next.choices(), editor.draft);
    }

    #[test]
    fn ambiguous_or_non_infrastructure_profiles_remain_read_only() {
        for (key, value) in [
            ("connection.uuid", "--help"),
            ("connection.type", "vpn"),
            ("802-11-wireless.mode", "ap"),
            ("802-11-wireless.ssid", ""),
            (SETTINGS[0], "maybe"),
            (SETTINGS[1], "1000"),
            (SETTINGS[2], "auto"),
            ("unexpected", "value"),
        ] {
            let mut changed = fields();
            changed.insert(key, value);
            assert!(Profile::parse(&changed).is_none(), "{key}");
        }
        for key in fields().keys() {
            let mut partial = fields();
            partial.remove(key);
            assert!(Profile::parse(&partial).is_none(), "{key}");
        }
    }

    #[test]
    fn only_unchanged_inactive_options_offer_review() {
        let build = |values| Editor::new(&Profile::parse(&values).unwrap());
        let mut editor = build(fields());
        assert!(editor.removable().is_some());
        editor.activate(AUTO);
        assert!(editor.removable().is_none());
        for (key, value) in [
            ("GENERAL.STATE", "activating"),
            ("GENERAL.DEVICES", "wlan0"),
            ("GENERAL.UUID", fields()["connection.uuid"]),
            ("connection.id", "Same\u{202e}name"),
            ("802-11-wireless.ssid", " Leading space"),
        ] {
            let mut map = fields();
            map.insert(key, value);
            assert!(build(map).removable().is_none());
        }
    }

    #[test]
    fn compact_controls_require_edits_and_disable_during_save() {
        let mut editor = Editor::new(&Profile::parse(&fields()).unwrap());
        let mut renderer = Renderer::new().unwrap();
        let mut input = Input::default();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut paint = |editor: &Editor, busy: bool| {
            input.chrome(&mut frame, 360.);
            editor.paint(&mut frame, &mut input, 0., 360., busy, Language::German);
            [
                input.hit(299., 120.),
                input.hit(175., 355.),
                input.hit(238., 413.),
            ]
        };
        assert_eq!(
            paint(&editor, false),
            [
                Action::Control(AUTO),
                Action::Control(FIRST + 7),
                Action::None
            ]
        );
        editor.activate(AUTO);
        assert_eq!(paint(&editor, false)[2], Action::Control(SAVE));
        assert_eq!(paint(&editor, true), [Action::None; 3]);
        input.focus = Action::Control(FIRST + 2);
        assert!(Editor::key(NamedKey::ArrowRight, &mut input));
        assert_eq!(Editor::space(&input), Some(FIRST));
        assert!(Editor::key(NamedKey::ArrowLeft, &mut input));
        assert_eq!(Editor::space(&input), Some(FIRST + 2));
    }
}
