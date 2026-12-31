//! Review one Handshake switch and validate the CLI response and fresh read.
//! The CLI has no compare-and-swap operation. Do not retry an uncertain save.
use super::{handoff, parse, Preferences, Reading, INVALID, UNAVAILABLE};
use std::{
    env,
    sync::mpsc::{self, Receiver},
};

use crate::i18n::Language;
use finn_native::{tokens::*, window::Input, Area, Frame};

pub const DISCARD: usize = 464;
pub const APPLY: usize = 465;
pub const METHODS: [Change; 3] = [Change::QuickShare, Change::AirDrop, Change::LocalSend];

pub const STALE: &str = "Sharing settings changed. Refresh to check.";
pub const UNCERTAIN: &str = "Sharing change unconfirmed. Refresh to check.";
pub const REVIEW: &str = "Review sharing change";
pub const RULES: &str = "Your receive rules will still apply.";
pub const LOCK: &str = "Visibility on the lock screen is enabled.";
pub const OFF: &str = "Nearby sharing is off.";
pub const NAME: &str = "Nearby sharing";

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(usize)]
pub enum Change {
    Nearby = 460,
    QuickShare,
    AirDrop,
    LocalSend,
}

impl Change {
    pub fn for_button(id: usize, actions: bool) -> Option<Self> {
        if id == Self::Nearby as usize {
            return Some(Self::Nearby);
        }
        if actions {
            return None;
        }
        METHODS.into_iter().find(|field| *field as usize == id)
    }

    fn flag(self) -> &'static str {
        match self {
            Self::Nearby => "--enabled",
            Self::QuickShare => "--quickshare",
            Self::AirDrop => "--airdrop",
            Self::LocalSend => "--localsend",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Nearby => NAME,
            Self::QuickShare => "Quick Share",
            Self::AirDrop => "AirDrop",
            Self::LocalSend => "LocalSend",
        }
    }

    pub fn current(self, p: &Preferences) -> bool {
        match self {
            Self::Nearby => p.enabled,
            Self::QuickShare => p.quick_share,
            Self::AirDrop => p.airdrop,
            Self::LocalSend => p.local_send,
        }
    }

    pub fn toggle(self, p: &mut Preferences) {
        let value = match self {
            Self::Nearby => &mut p.enabled,
            Self::QuickShare => &mut p.quick_share,
            Self::AirDrop => &mut p.airdrop,
            Self::LocalSend => &mut p.local_send,
        };
        *value = !*value;
    }

    fn apply(
        self,
        mut before: Preferences,
        mut call: impl FnMut(&[&str]) -> Reading,
    ) -> Result<(), &'static str> {
        if call(&["settings"])? != before {
            return Err(STALE);
        }
        self.toggle(&mut before);
        let value = if self.current(&before) { "on" } else { "off" };
        let reply = call(&["settings", self.flag(), value]);
        let after = call(&["settings"]);
        if reply.as_ref().ok() == Some(&before) && after.as_ref().ok() == Some(&before) {
            Ok(())
        } else {
            Err(UNCERTAIN)
        }
    }

    pub fn save(self, before: Preferences) -> Receiver<Result<(), String>> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result =
                helper().and_then(|program| self.apply(before, |args| query(&program, args)));
            let _ = tx.send(result.map_err(String::from));
        });
        rx
    }
}

fn helper() -> Result<String, &'static str> {
    env::var_os("PATH")
        .and_then(|paths| handoff::executable(&paths, "finnshare"))
        .and_then(|p| p.into_os_string().into_string().ok())
        .ok_or(UNAVAILABLE)
}

fn query(program: &str, args: &[&str]) -> Reading {
    crate::probe::run(program, args, UNAVAILABLE).and_then(|s| parse(&s).ok_or(INVALID))
}

pub fn read() -> Reading {
    query(&helper()?, &["settings"])
}

// Missing optional settings must never imply that every transfer prompts.
const PROMPT: &str = "Ask before receiving files.";
const ANY: &str = "All files can be accepted automatically.";
const TRUSTED: &str = "Paired devices can send without asking.";
const UNSURE: &str = "Check receive rules in Handshake.";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Receive {
    accept_all: Option<bool>,
    paired: Option<bool>,
}

impl Receive {
    pub(super) fn read(lines: std::str::Lines<'_>) -> Option<Self> {
        let mut rules = Self::default();
        let (mut policy, mut paired) = (false, false);
        for line in lines {
            if let Some(value) = line.strip_prefix("accept:") {
                if policy {
                    return None;
                }
                policy = true;
                rules.accept_all = match value.split(',').next()?.trim() {
                    "all" => Some(true),
                    "ask" => Some(false),
                    _ => None,
                };
            }
            if let Some(value) = line.strip_prefix("internet-p2p:") {
                if paired {
                    return None;
                }
                paired = true;
                for item in value.split(',') {
                    if let Some(v) = item.trim().strip_prefix("auto_accept_paired=") {
                        if rules.paired.is_some() {
                            return None;
                        }
                        rules.paired = Some(super::setting(v)?);
                    }
                }
            }
        }
        Some(rules)
    }
    fn label(self) -> &'static str {
        match (self.accept_all, self.paired) {
            (Some(true), _) => ANY,
            (Some(false), Some(true)) => TRUSTED,
            (Some(false), Some(false)) => PROMPT,
            _ => UNSURE,
        }
    }
}

impl Change {
    pub fn review(
        self,
        f: &mut Frame,
        i: &mut Input,
        p: &Preferences,
        labels: Language,
        area: Area,
        busy: bool,
    ) {
        let Area(x, y, w, h) = area;
        let inner = w - SP_6;
        let left = x + SP_3;
        let heading = labels.text(self.label());
        let was = self.current(p);
        let value = labels.text(if was { "Off" } else { "On" });
        f.card(area, false);
        f.label(
            labels.text(REVIEW),
            left,
            y + 26.,
            SECTION,
            inner,
            WINDOW_INK,
        );
        f.label(&p.name, left, y + 60., BODY, inner, WINDOW_CAPTION);
        let length = f.measure(value, BODY).ceil();
        f.label(
            heading,
            left,
            y + 108.,
            BODY,
            inner - length - SP_3,
            WINDOW_INK,
        );
        f.label(
            value,
            left + inner - length,
            y + 108.,
            BODY,
            length,
            WINDOW_INK,
        );
        let notes = [
            Some(if was { RULES } else { p.receive.label() }),
            (!was && p.lock).then_some(LOCK),
            (self != Self::Nearby && !p.enabled).then_some(OFF),
        ];
        let mut top = y + 135.;
        for note in notes.into_iter().flatten() {
            let (line, extra) = crate::i18n::lines(f, labels.text(note), LABEL, inner);
            f.label(line, left, top, LABEL, inner, WINDOW_CAPTION);
            if let Some(more) = extra {
                top += 16.;
                f.label(more, left, top, LABEL, inner, WINDOW_CAPTION);
            }
            top += 20.;
        }
        let half = (inner - SP_3) * 0.5;
        i.button_enabled(
            f,
            Area(left, y + h - 48., half, 36.),
            DISCARD,
            labels.text("Cancel"),
            false,
            !busy,
        );
        i.button_enabled(
            f,
            Area(left + half + SP_3, y + h - 48., half, 36.),
            APPLY,
            labels.text("Apply"),
            !busy,
            !busy,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn initial() -> Preferences {
        Preferences {
            enabled: true,
            receive: Receive::default(),
            lock: false,
            quick_share: false,
            airdrop: true,
            local_send: false,
            name: "Office --enabled".into(),
            folder: "/home/test/My Downloads".into(),
        }
    }
    #[test]
    fn share_preference_distinguishes_automatic_receipt_from_unknown_policy() {
        let base = super::super::tests::SAMPLE;
        assert_eq!(parse(base).unwrap().receive.label(), UNSURE);
        let ask = format!("{base}internet-p2p: on, relay=never, auto_accept_paired=off\n");
        let paired = ask.replace("paired=off", "paired=on");
        let all = paired.replace("ask", "all");
        let mut active = parse(&ask).unwrap();
        assert_eq!(active.receive.label(), PROMPT);
        assert_eq!(parse(&paired).unwrap().receive.label(), TRUSTED);
        assert_eq!(parse(&all).unwrap().receive.label(), ANY);
        assert_eq!(
            parse(&all.replace("all", "other")).unwrap().receive.label(),
            UNSURE
        );
        assert!(parse(&format!("{ask}accept: all\n")).is_none());
        assert!(parse(&format!("{ask}internet-p2p: on\n")).is_none());
        assert!(parse(&paired.replace("paired=on", "paired=off, auto_accept_paired=on")).is_none());
        assert!(parse(&paired.replace("paired=on", "paired=yes")).is_none());
        for state in [&paired, &all] {
            let result = Change::Nearby.apply(active.clone(), |args| {
                assert_eq!(args, ["settings"]);
                Ok(parse(state).unwrap())
            });
            assert_eq!(result, Err(STALE));
            active = parse(state).unwrap();
        }
    }
    #[test]
    fn share_preference_applies_one_fixed_switch_and_checks_again() {
        for (field, flag) in [
            (Change::Nearby, "--enabled"),
            (Change::AirDrop, "--airdrop"),
            (Change::LocalSend, "--localsend"),
            (Change::QuickShare, "--quickshare"),
        ] {
            for lock in [false, true] {
                let mut prefs = initial();
                prefs.lock = lock;
                for _ in 0..2 {
                    let value = if field.current(&prefs) { "off" } else { "on" };
                    let mut calls = Vec::new();
                    let result = field.apply(prefs.clone(), |args| {
                        calls.push(args.join(" "));
                        if args.len() == 3 {
                            field.toggle(&mut prefs)
                        }
                        Ok(prefs.clone())
                    });
                    assert_eq!(result, Ok(()));
                    assert_eq!(
                        calls,
                        [
                            "settings".to_owned(),
                            format!("settings {flag} {value}"),
                            "settings".to_owned()
                        ]
                    );
                    assert_eq!(prefs.lock, lock);
                }
                assert_eq!(prefs, Preferences { lock, ..initial() });
            }
        }
    }

    #[test]
    fn share_preference_refuses_stale_or_missing_readings() {
        for response in [
            Err(UNAVAILABLE),
            Err(INVALID),
            Ok(Preferences {
                lock: true,
                ..initial()
            }),
            Ok(Preferences {
                name: "new".into(),
                ..initial()
            }),
            Ok(Preferences {
                enabled: false,
                ..initial()
            }),
        ] {
            let mut requests = 0;
            let result = Change::QuickShare.apply(initial(), |args| {
                requests += 1;
                assert_eq!(args, ["settings"]);
                response.clone()
            });
            assert_eq!(requests, 1);
            assert_eq!(result, Err(response.err().unwrap_or(STALE)));
        }
    }

    #[test]
    fn share_preference_requires_both_confirmations_and_never_retries() {
        let expected = Preferences {
            enabled: false,
            ..initial()
        };
        for bad in [
            Err(UNAVAILABLE),
            Err(INVALID),
            Ok(initial()),
            Ok(Preferences {
                enabled: false,
                lock: true,
                ..initial()
            }),
        ] {
            for attempt in [2, 3] {
                let mut requests = 0;
                let result = Change::Nearby.apply(initial(), |args| {
                    requests += 1;
                    if requests == 2 {
                        assert_eq!(args, ["settings", "--enabled", "off"]);
                    } else {
                        assert_eq!(args, ["settings"]);
                    }
                    if requests == 1 {
                        Ok(initial())
                    } else if requests == attempt {
                        bad.clone()
                    } else {
                        Ok(expected.clone())
                    }
                });
                assert_eq!(requests, 3);
                assert_eq!(result, Err(UNCERTAIN));
            }
        }
    }
}
