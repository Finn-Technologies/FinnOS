//! Separate, cancel-first review for forgetting one inactive Wi-Fi profile.
//! Do not include credentials in either the query or the command.
use super::{
    manager::{bus, object, owner},
    options::{Profile, CANCEL},
    profile::{self, CHANGED, INVALID, UNAVAILABLE},
    saved::WIFI,
};
use crate::{
    i18n::{self, Language},
    network::terse,
    probe,
};
use finn_native::{tokens::*, window::Input, Area, Frame};
use std::{
    collections::BTreeSet,
    sync::mpsc::{self, Receiver, TryRecvError},
};

pub(super) const OPEN: usize = 323;
pub(super) const CONFIRM: usize = OPEN + 1;
const BLOCKED: &str = "Only inactive, writable Wi-Fi profiles can be forgotten.";
const FAILED: &str = "Could not forget this network.";
const UNSURE: &str = "Removal unconfirmed. Refresh the saved networks.";
const FIELDS: &str = "UUID,TYPE,ACTIVE,READONLY,DBUS-PATH";

#[derive(Debug, PartialEq)]
struct Inventory {
    selected: Option<String>,
    others: BTreeSet<String>,
}

impl Inventory {
    fn read(id: &str) -> Result<Self, &'static str> {
        let text = probe::run(
            "nmcli",
            &["-t", "-f", FIELDS, "connection", "show"],
            UNAVAILABLE,
        )?;
        Self::parse(&text, id)
    }

    fn parse(text: &str, id: &str) -> Result<Self, &'static str> {
        let mut selected = None;
        let mut others = BTreeSet::new();
        let mut paths = BTreeSet::new();
        for line in text.lines().filter(|s| !s.is_empty()) {
            let [uuid, kind, active, readonly, path] = terse(line, INVALID)?;
            if !profile::uuid(&uuid)
                || kind.is_empty()
                || !matches!(active.as_str(), "yes" | "no")
                || !matches!(readonly.as_str(), "yes" | "no")
                || !object(&path, "/Settings/")
            {
                return Err(INVALID);
            }
            if uuid.eq_ignore_ascii_case(id) {
                if kind != WIFI || active != "no" || readonly != "no" {
                    return Err(BLOCKED);
                }
                if selected.replace(path.clone()).is_some() {
                    return Err(INVALID);
                }
            } else {
                others.insert(uuid.to_ascii_lowercase());
            }
            if !paths.insert(path) {
                return Err(INVALID);
            }
        }
        if paths.len() != others.len() + usize::from(selected.is_some()) {
            return Err(INVALID);
        }
        Ok(Self { selected, others })
    }
}

#[derive(PartialEq)]
struct Target {
    owner: String,
    path: String,
}

fn inspect(profile: &Profile) -> Result<(Target, Inventory), &'static str> {
    let service = owner()?;
    if profile.live().is_some() || profile.reread().as_ref() != Some(profile) {
        return Err(CHANGED);
    }
    let inventory = Inventory::read(profile.uuid())?;
    let path = inventory.selected.clone().ok_or(CHANGED)?;
    if owner()? != service {
        return Err(CHANGED);
    }
    Ok((
        Target {
            owner: service,
            path,
        },
        inventory,
    ))
}

fn verify(
    before: &Inventory,
    sent: bool,
    after: Result<Inventory, &'static str>,
) -> Result<(), &'static str> {
    match after {
        Ok(after) if sent && after.selected.is_none() && before.others.is_subset(&after.others) => {
            Ok(())
        }
        Ok(after) if !sent && before.selected == after.selected => Err(FAILED),
        _ => Err(UNSURE),
    }
}

fn submit(profile: Profile, reviewed: Target) -> Result<(), &'static str> {
    let (current, before) = inspect(&profile)?;
    if current != reviewed {
        return Err(CHANGED);
    }
    // Send once, only to the reviewed object on that exact bus owner.
    // No retry or fallback to a profile name, even after a timeout.
    let sent = bus(&[
        "call",
        &reviewed.owner,
        &reviewed.path,
        "org.freedesktop.NetworkManager.Settings.Connection",
        "Delete",
    ])
    .is_ok_and(|reply| reply.trim().is_empty());
    let after = Inventory::read(profile.uuid());
    if owner().as_ref() != Ok(&reviewed.owner) {
        return Err(UNSURE);
    }
    verify(&before, sent, after)
}

pub(super) struct Review {
    pub(super) profile: Profile,
    pending: Option<Receiver<Result<Target, &'static str>>>,
    status: Option<Result<Target, &'static str>>,
    ready: bool,
}

impl Review {
    pub(super) fn open(profile: &Profile) -> Self {
        let selected = profile.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(inspect(&selected).map(|(target, _)| target));
        });
        Self {
            profile: profile.clone(),
            pending: Some(rx),
            status: None,
            ready: false,
        }
    }

    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        self.status = Some(match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(UNAVAILABLE),
            Ok(result) => result,
        });
        self.pending = None;
        true
    }

    pub(super) fn confirm(&mut self) -> Option<Receiver<Result<(), String>>> {
        if !self.ready {
            return None;
        }
        self.ready = false;
        let target = self.status.take()?.ok()?;
        let profile = self.profile.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(submit(profile, target).map_err(String::from));
        });
        Some(rx)
    }

    pub(super) fn paint(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        Area(x, y, w, _): Area,
        busy: bool,
        labels: Language,
    ) {
        f.label(
            labels.text("Forget this network"),
            x,
            y + 14.,
            SECTION,
            w,
            WINDOW_INK,
        );
        i18n::wrapped(
            f,
            labels.text("NetworkManager deletes the saved profile."),
            x,
            y + 44.,
            LABEL,
            w,
            WINDOW_CAPTION,
        );
        let mut readable = true;
        for (n, (title, value)) in [
            (labels.text("Profile"), self.profile.name()),
            (labels.text("SSID"), self.profile.ssid()),
            ("UUID", self.profile.uuid()),
        ]
        .into_iter()
        .enumerate()
        {
            let top = y + 68. + 73. * n as f32;
            f.card(Area(x, top, w, 67.), false);
            let width = w - SP_6;
            f.label(title, x + SP_3, top + 15., BODY, width, WINDOW_INK);
            let lines = i18n::path_lines(f, value, width);
            if lines.len() > 2
                || lines.iter().any(|s| {
                    let len = f.measure(s, LABEL);
                    len <= 0. || len > width
                })
            {
                readable = false;
            }
            for (line, text) in lines.iter().take(2).enumerate() {
                f.label(
                    text,
                    x + SP_3,
                    top + 36. + 16. * line as f32,
                    LABEL,
                    width,
                    WINDOW_INK,
                );
            }
        }
        self.ready = readable && !busy && matches!(self.status, Some(Ok(_)));
        let (message, ink) = match &self.status {
            _ if busy => ("Forgetting network…", WINDOW_CAPTION),
            _ if !readable => ("Profile name or SSID too long to review.", DANGER),
            None => ("Reading profile…", WINDOW_CAPTION),
            Some(Err(error)) => (*error, DANGER),
            Some(Ok(_)) => ("Joining again may require a password.", WINDOW_CAPTION),
        };
        i18n::wrapped(f, labels.text(message), x, y + 307., LABEL, w, ink);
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
            CONFIRM,
            labels.text("Forget"),
            false,
            self.ready,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "e1285c26-4f23-4514-8a01-113d374bef77";
    const OTHER: &str = "ce253b94-06d3-48ba-9cac-6714cd596ef4";

    #[test]
    fn confirmation_needs_a_finished_check_and_visible_identity() {
        use finn_native::{window::Action, Renderer, Theme};
        use std::collections::BTreeMap;
        let profile = |name| {
            Profile::parse(&BTreeMap::from([
                ("connection.uuid", ID),
                ("connection.id", name),
                ("connection.type", WIFI),
                ("connection.autoconnect", "no"),
                ("connection.autoconnect-priority", "0"),
                ("connection.metered", "unknown"),
                ("802-11-wireless.cloned-mac-address", "stable"),
                ("802-11-wireless.ssid", "Review café"),
                ("802-11-wireless.mode", "infrastructure"),
                ("802-11-wireless.hidden", "no"),
            ]))
            .unwrap()
        };
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut review = Review {
            profile: profile("Office"),
            pending: None,
            status: None,
            ready: false,
        };
        let mut paint = |review: &mut Review, busy| {
            let mut input = Input::default();
            review.paint(
                &mut frame,
                &mut input,
                Area(12., 64., 336., 372.),
                busy,
                Language::Turkish,
            );
            (input.hit(65., 418.), input.hit(279., 418.))
        };
        let inactive = (Action::Control(CANCEL), Action::None);
        assert_eq!(paint(&mut review, false), inactive);
        review.status = Some(Err(BLOCKED));
        assert_eq!(paint(&mut review, false), inactive);
        review.status = Some(Ok(Target {
            owner: ":1.2".into(),
            path: "/org/freedesktop/NetworkManager/Settings/3".into(),
        }));
        assert_eq!(paint(&mut review, false).1, Action::Control(CONFIRM));
        assert_eq!(paint(&mut review, true), (Action::None, Action::None));
        let long = "Wide ".repeat(40);
        review.profile = profile(long.trim());
        assert_eq!(paint(&mut review, false), inactive);
        assert!(review.confirm().is_none());
    }

    fn line(id: &str, path: usize) -> String {
        format!("{id}:{WIFI}:no:no:/org/freedesktop/NetworkManager/Settings/{path}\n")
    }

    #[test]
    fn only_an_unambiguous_inactive_writable_wifi_profile_is_eligible() {
        let text = line(ID, 4);
        let parse = |s: &str| Inventory::parse(s, ID);
        assert!(parse(&text).unwrap().selected.is_some());
        for bad in [
            text.replace(":no:no:", ":no:yes:"),
            text.replace(":no:no:", ":yes:no:"),
            text.replace(WIFI, "vpn"),
            text.replace(":no:no:", ":no::"),
            text.replace("/Settings/4", "/Settings/X"),
            text.replace("/Settings/4", "/Settings/4:"),
            text.clone() + &line(ID, 5),
            text.clone() + &line(OTHER, 4),
            text.clone() + &line(&ID.to_ascii_uppercase(), 8),
            text.clone() + &line("", 8),
        ] {
            assert!(parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn both_command_success_and_consistent_readback_are_required() {
        let before = Inventory::parse(&(line(ID, 3) + &line(OTHER, 4)), ID).unwrap();
        let after = || Inventory::parse(&line(OTHER, 4), ID);
        assert_eq!(verify(&before, true, after()), Ok(()));
        assert_eq!(verify(&before, false, after()), Err(UNSURE));
        assert_eq!(verify(&before, true, Err(INVALID)), Err(UNSURE));
        assert_eq!(verify(&before, true, Inventory::parse("", ID)), Err(UNSURE));
        assert_eq!(
            verify(&before, false, Inventory::parse(&line(ID, 3), ID)),
            Err(FAILED)
        );
        assert_eq!(
            verify(&before, false, Inventory::parse(&line(ID, 7), ID)),
            Err(UNSURE)
        );
        assert_eq!(
            verify(&before, true, Inventory::parse(&line(ID, 3), ID)),
            Err(UNSURE)
        );
    }
}
