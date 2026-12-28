//! A machine without a Wi-Fi adapter can still reach the Network page.
//! Prefer NetworkManager's explicit link state. Fall back to the kernel
//! only for unmanaged Ethernet or if the service itself is unavailable.
use super::{Cell, Row, OPEN_NETWORK, SOURCE, UNAVAILABLE};
use crate::{details::Snapshot, network};
use std::collections::BTreeMap;

enum Link {
    Connected(String),
    Unmanaged,
    Inactive,
}

#[derive(Default)]
pub(super) struct Links(BTreeMap<String, Link>);

impl Links {
    pub fn insert(&mut self, name: String, state: &str, profile: String) {
        if matches!(name.as_str(), "" | "--") {
            return;
        }
        let link = match state {
            "connected" | "connected (externally)" => Link::Connected(profile),
            "unmanaged" => Link::Unmanaged,
            _ => Link::Inactive,
        };
        // Conflicting reports for the same device cannot establish a link.
        self.0
            .entry(name)
            .and_modify(|old| *old = Link::Inactive)
            .or_insert(link);
    }

    pub fn rows(self, read: impl FnOnce() -> Result<String, &'static str>) -> Vec<Row> {
        let mut rows = Vec::new();
        for (name, link) in &self.0 {
            if let Link::Connected(profile) = link {
                let detail = if matches!(profile.as_str(), "" | "--") || profile == name {
                    name.clone()
                } else {
                    format!("{name}  ·  {profile}")
                };
                push(&mut rows, "Ethernet", "connected", detail, SOURCE.empty);
            }
        }
        if !rows.is_empty() || !self.0.values().any(|l| matches!(l, Link::Unmanaged)) {
            return rows;
        }
        let Ok(output) = read() else { return rows };
        let Ok(states) = network::addressed_links(&output) else {
            return rows;
        };
        for (name, link) in self.0 {
            if matches!(link, Link::Unmanaged) && states.get(name.as_str()) == Some(&true) {
                push(&mut rows, "Ethernet", "UP", name, SOURCE.empty);
            }
        }
        rows
    }
}

// An interface name by itself does not establish the link type. Keep
// the service error visible and report only what the kernel can verify.
pub(super) fn without_service(output: &str) -> Snapshot {
    let states = network::addressed_links(output).map_err(|_| UNAVAILABLE)?;
    if states.keys().any(|name| name.starts_with("wl")) {
        return Err(UNAVAILABLE);
    }
    let mut rows = Vec::new();
    for (name, active) in states {
        if active && conventional_name(name) {
            push(
                &mut rows,
                "Active interface",
                "UP",
                name.into(),
                UNAVAILABLE,
            );
        }
    }
    if rows.is_empty() {
        return Err(UNAVAILABLE);
    }
    Ok(rows)
}

fn conventional_name(name: &str) -> bool {
    if let Some(mac) = name.strip_prefix("enx") {
        return mac.len() == 12 && mac.bytes().all(|c| c.is_ascii_hexdigit());
    }
    ["eth", "en", "eno", "enp", "ens", "end"]
        .iter()
        .any(|prefix| {
            name.strip_prefix(prefix).is_some_and(|suffix| {
                suffix.as_bytes().first().is_some_and(u8::is_ascii_digit)
                    && suffix.bytes().all(|c| c.is_ascii_alphanumeric())
            })
        })
}

fn push(
    rows: &mut Vec<Row>,
    label: &'static str,
    state: &'static str,
    detail: String,
    notice: &'static str,
) {
    let title = if rows.is_empty() {
        rows.push(Row {
            title: "Wi-Fi".into(),
            state: "".into(),
            detail: notice.into(),
        });
        Cell::Button(label, OPEN_NETWORK, "Network")
    } else {
        Cell::Label(label)
    };
    rows.push(Row {
        title,
        state: state.into(),
        detail: detail.into(),
    });
}
