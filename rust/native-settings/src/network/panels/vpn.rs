//! Let the signed-in user's NetworkManager policy govern VPN requests.
//! The list helper reports names. Match a unique, stable UUID independently
//! before exposing an action and again just before sending it.
mod editor;
mod import;
use super::profile;
use crate::{
    details::{Cell, Row, Snapshot},
    network::terse,
    probe,
};
pub use editor::{Editor as Import, OPEN as IMPORT};
use std::{
    collections::{BTreeMap, BTreeSet},
    process::Command,
    sync::mpsc::{self, Receiver},
    time::Duration,
};

const BAD: &str = "Invalid VPN response";
const FIELDS: [&str; 5] = [
    "-t",
    "-f",
    "NAME,UUID,TYPE,ACTIVE,STATE",
    "connection",
    "show",
];
const FAILED: &str = "Could not change the VPN connection.";
const UNCONFIRMED: &str = "Connection change unconfirmed. Refresh to check.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tunnel {
    pub uuid: String,
    name: String,
    pub label: &'static str,
    pub active: bool,
}

pub(super) fn profiles() -> Snapshot {
    let brief = probe::run("finn-vpn", &["list"], "Cannot read VPN profiles.")?;
    if brief.is_empty() {
        return Ok(Vec::new());
    }
    let report = probe::run("nmcli", &FIELDS, profile::UNAVAILABLE);
    inventory(&brief, report.as_deref().ok())
}

struct Status {
    uuid: String,
    kind: String,
    active: String,
    state: String,
}

fn identities(report: &str) -> Result<BTreeMap<String, Option<Status>>, &'static str> {
    let mut by_name = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for line in report.lines().filter(|l| !l.is_empty()) {
        let [name, uuid, kind, active, state] = terse(line, BAD)?;
        if !profile::uuid(&uuid) || !ids.insert(uuid.to_ascii_lowercase()) {
            return Err(BAD);
        }
        // A non-VPN profile can also share a name with one of the rows.
        by_name
            .entry(name)
            .and_modify(|s| *s = None)
            .or_insert(Some(Status {
                uuid,
                kind,
                active,
                state,
            }));
    }
    Ok(by_name)
}

pub(super) fn inventory(brief: &str, report: Option<&str>) -> Snapshot {
    // Old clients may lack the STATE column. Missing or inconsistent
    // metadata must leave the existing list readable.
    let mut by_name = report.and_then(|s| identities(s).ok()).unwrap_or_default();
    let mut seen = BTreeSet::new();
    for (name, _) in brief.lines().filter_map(|l| l.split_once('\t')) {
        if !seen.insert(name) {
            by_name.remove(name);
        }
    }
    let mut rows = Vec::new();
    for line in brief.lines().filter(|s| !s.is_empty()) {
        let mut fields = line.split('\t');
        let name = fields.next().ok_or(BAD)?;
        let kind = fields.next().ok_or(BAD)?;
        let active = fields.next().ok_or(BAD)?;
        if fields.next().is_some()
            || name.trim().is_empty()
            || name.chars().chain(kind.chars()).any(char::is_control)
        {
            return Err(BAD);
        }
        let label = match kind.split('-').next() {
            Some("vpn") => "VPN",
            Some("wireguard") => "WireGuard",
            _ => return Err(BAD),
        };
        let mut state = match active {
            "yes" => "Active",
            "no" => "Inactive",
            _ => return Err(BAD),
        };
        let mut detail = Cell::Label(label);
        if let Some(status) = by_name
            .remove(name)
            .flatten()
            .filter(|s| s.kind == kind && s.active == active && matches!(kind, "vpn" | "wireguard"))
        {
            match (active, status.state.as_str()) {
                ("yes", "activated") | ("no", "") => {
                    detail = Cell::Tunnel(Box::new(Tunnel {
                        uuid: status.uuid,
                        name: name.to_owned(),
                        label,
                        active: active == "yes",
                    }));
                }
                (_, "activating") => state = "Connecting…",
                (_, "deactivating") => state = "Disconnecting…",
                _ => state = "Unknown",
            }
        }
        rows.push(Row {
            title: name.to_owned().into(),
            state: state.into(),
            detail,
        });
    }
    Ok(rows)
}

impl Tunnel {
    fn matches(&self, rows: &[Row], after: bool) -> bool {
        rows.iter().any(|row| {
            matches!(&row.detail,Cell::Tunnel(current)
            if self.uuid==current.uuid && self.name==current.name && self.label==current.label
            && (self.active != current.active)==after)
        })
    }

    fn request(&self) -> Result<(), &'static str> {
        if !self.matches(&profiles().map_err(|_| profile::CHANGED)?, false) {
            return Err(profile::CHANGED);
        }
        // The helper's up/down verbs accept only a name. Never allow a
        // replacement with the same name to redirect this operation.
        let verb = if self.active { "down" } else { "up" };
        let result = probe::bytes(
            Command::new("nmcli").args(["--wait", "15", "connection", verb, "uuid", &self.uuid]),
            Duration::from_secs(20),
        );
        let observed = profiles().map_err(|_| UNCONFIRMED)?;
        if result.is_ok() && self.matches(&observed, true) {
            Ok(())
        } else if result.is_err() && self.matches(&observed, false) {
            Err(FAILED)
        } else {
            Err(UNCONFIRMED)
        }
    }

    pub(super) fn start(self) -> Receiver<Result<(), String>> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(self.request().map_err(str::to_owned));
        });
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BRIEF: &str = "Review: North\\West\twireguard\tno\nCampus\tvpn\tyes";
    const REPORT:&str="Campus:b33a78f4-c01a-4ef2-9296-501e21912530:vpn:yes:activated\nReview\\: North\\\\West:b33a78f4-c01a-4ef2-9296-501e21912534:wireguard:no:";

    fn read(brief: &str, report: &str) -> Vec<Row> {
        inventory(brief, Some(report)).unwrap()
    }

    #[test]
    fn action_needs_stable_identity_type_and_a_confirmed_change() {
        let rows = read(BRIEF, REPORT);
        let Cell::Tunnel(profile) = &rows[1].detail else {
            panic!()
        };
        assert!(profile.active);
        assert!(profile.matches(&rows, false));
        assert!(!profile.matches(&rows, true));
        let off = REPORT.replace("vpn:yes:activated", "vpn:no:");
        let inactive = BRIEF.replace("vpn\tyes", "vpn\tno");
        assert!(profile.matches(&read(&inactive, &off), true));
        for report in [
            off.replace("530:", "535:"),
            off.replace("Campus", "Other"),
            off.replace("vpn:", "wireguard:"),
        ] {
            assert!(!profile.matches(&read(&inactive, &report), true));
        }
        assert!(
            matches!(&rows[0].detail,Cell::Tunnel(t) if t.name==r"Review: North\West" && !t.active)
        );
    }

    #[test]
    fn retain_descriptions_but_no_action_on_unsafe_or_transitional_rows() {
        for (phase, caption) in [
            ("activating", "Connecting…"),
            ("deactivating", "Disconnecting…"),
            ("pending", "Unknown"),
        ] {
            let transitional = read(BRIEF, &REPORT.replace("activated", phase));
            assert_eq!(transitional[1].detail, Cell::Label("VPN"));
            assert_eq!(transitional[1].state, Cell::Label(caption));
        }
        for report in [
            REPORT.replace("530:", "534:"),
            REPORT.replace("b33a78f4", "--help"),
            REPORT.replace("activated", "activating"),
            REPORT.replace("yes:activated", "no:"),
            format!("{REPORT}\nCampus:b33a78f4-c01a-4ef2-9296-501e21912535:ethernet:no:"),
            format!("{REPORT}\ntruncated"),
            String::new(),
        ] {
            let rows = read(BRIEF, &report);
            assert_eq!(rows[1].detail, Cell::Label("VPN"));
        }
        let rows = read(&format!("{BRIEF}\nCampus\tvpn\tno"), REPORT);
        assert_eq!(rows[1].detail, Cell::Label("VPN"));
        assert_eq!(rows[2].detail, Cell::Label("VPN"));
    }
}
