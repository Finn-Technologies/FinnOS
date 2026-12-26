//! Public account information only. Management stays in the installed app.
#[cfg(feature = "sdk-preferences")]
pub mod avatar;
#[cfg(feature = "sdk-preferences")]
pub mod directory;
use crate::details::{Cell, Row, Source, Visible};
use finn_native::{tokens::*, Area, Frame};
use finn_system::accounts::{
    parse_accounts_from_texts, AccountPolicy, DEFAULT_GROUP_PATH, DEFAULT_PASSWD_PATH,
    DEFAULT_PRIMARY_USER_PATH,
};
use std::{fs, path::Path};

pub const SOURCE: Source = Source {
    read: crate::details::Reader::Accounts(|| {
        let passwd = fs::read_to_string(DEFAULT_PASSWD_PATH)
            .map_err(|_| "Could not read the account list")?;
        let groups = fs::read_to_string(DEFAULT_GROUP_PATH).ok();
        let primary = fs::read_to_string(DEFAULT_PRIMARY_USER_PATH).ok();
        let defs = fs::read_to_string(Path::new(DEFAULT_PASSWD_PATH).with_file_name("login.defs"))
            .unwrap_or_default();
        Ok(rows(
            &passwd,
            groups.as_deref(),
            primary.as_deref(),
            &defs,
            rustix::process::geteuid().as_raw(),
        ))
    }),
    loading: "Reading users…",
    empty: "No local user accounts found",
    more: "Open full user settings",
};

fn policy(defs: &str) -> AccountPolicy {
    let mut policy = AccountPolicy::default();
    let (mut min, mut max) = (policy.local_uid_min, policy.managed_uid_max);
    for line in defs.lines() {
        let Some((key, value)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        if let Ok(id) = value.trim().parse::<u32>() {
            match key {
                "UID_MIN" => min = id,
                "UID_MAX" => max = id,
                _ => {}
            }
        }
    }
    // Host limits may narrow, but must never expand, either FinnOS range.
    policy.local_uid_min = policy.local_uid_min.max(min);
    policy.local_uid_max = policy.local_uid_max.min(max);
    policy.managed_uid_min = policy.managed_uid_min.max(min);
    policy.managed_uid_max = policy.managed_uid_max.min(max);
    policy
}

/// Read-only facts from the public account snapshot. Keep the login and
/// numeric ID separate from localized captions and derived group badges.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    username: String,
    uid: u32,
    kind: &'static str,
    admin_group: bool,
    primary: bool,
}

impl Identity {
    pub fn summary(&self, labels: crate::i18n::Language) -> String {
        let mut parts = vec![self.username.as_str(), labels.text(self.kind)];
        if self.admin_group {
            parts.push(labels.text("Admin group"));
        }
        if self.primary {
            parts.push(labels.text("Primary"));
        }
        parts.join(" · ")
    }
}

fn rows(
    passwd: &str,
    groups: Option<&str>,
    primary: Option<&str>,
    defs: &str,
    uid: u32,
) -> Vec<Row> {
    let policy = policy(defs);
    // Never consult password state or privileged status helpers. Group
    // membership alone cannot establish a user's effective permissions.
    let list = parse_accounts_from_texts(passwd, groups, None, primary, "", &policy);
    let admin_gids: Vec<u32> = groups
        .unwrap_or_default()
        .lines()
        .filter_map(|line| {
            let mut columns = line.split(':');
            let name = columns.next()?;
            if name != policy.admin_group && name != policy.sudo_group {
                return None;
            }
            columns.nth(1)?.parse().ok()
        })
        .collect();
    let unique = list.accounts.iter().filter(|a| a.uid == uid).count() == 1;
    let mut accounts = list.accounts;
    accounts.sort_by_key(|a| (a.uid != uid, a.uid));
    accounts
        .into_iter()
        .filter_map(|a| {
            let current = unique && a.uid == uid;
            let shell = Path::new(&a.shell).file_name()?;
            if a.username.is_empty()
                || matches!(a.username.as_str(), "root" | "nobody")
                || a.username.chars().any(char::is_control)
                || (a.username == "finn" && !current && !a.is_primary)
                || a.home.is_empty()
                || a.home == "/"
                || !policy
                    .allowed_shells
                    .iter()
                    .any(|s| Path::new(s).file_name() == Some(shell))
            {
                return None;
            }
            let title = if a.full_name.is_empty() {
                a.username.clone()
            } else {
                a.full_name
            };
            let state = if current {
                Cell::CurrentUser
            } else {
                Cell::Label("")
            };
            Some(Row {
                title: title.into(),
                state,
                detail: Cell::Account(Identity {
                    username: a.username,
                    uid: a.uid,
                    kind: if a.is_managed { "Managed" } else { "Local" },
                    admin_group: a.is_admin || admin_gids.contains(&a.gid),
                    primary: a.is_primary,
                }),
            })
        })
        .collect()
}

fn monogram(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|s| s.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .take(2)
        .collect()
}

fn initials(f: &mut Frame, row: &Visible, x: f32, y: f32) {
    // Keep other users' profile directories private. The monogram is
    // derived from the displayed name, independent of any avatar file.
    let text = monogram(&row.title);
    let mw = f.measure(&text, BODY);
    f.rect(
        Area(x + 10., y + 9., 36., 36.),
        R_PILL,
        WINDOW_SELECTION,
        None,
    );
    f.label(&text, x + 28. - mw * 0.5, y + 27., BODY, 36., WINDOW_INK);
}

pub fn paint(f: &mut Frame, row: &Visible, Area(x, y, w, _): Area) {
    #[cfg(feature = "sdk-preferences")]
    if !row.state.is_empty() {
        f.profile(x + 8., y + 7., 40.);
    } else {
        initials(f, row, x, y);
    }
    #[cfg(not(feature = "sdk-preferences"))]
    initials(f, row, x, y);
    let mut width = w - 68.;
    if !row.state.is_empty() {
        let sw = f.measure(&row.state, LABEL).ceil();
        let badge = Area(x + w - sw - 28., y + 5., sw + 16., 22.);
        f.rect(badge, R_PILL, WINDOW_SELECTION, None);
        f.label(&row.state, badge.0 + 8., y + 16., LABEL, sw, WINDOW_INK);
        width -= sw + 24.;
    }
    f.label(&row.title, x + 56., y + 16., BODY, width, WINDOW_INK);
    f.label(
        &row.detail,
        x + 56.,
        y + 38.,
        LABEL,
        w - 68.,
        WINDOW_CAPTION,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    const USERS: &str = "finn:x:1000:1000::/home/finn:/bin/bash\n\
                         sam:x:1100:200:Sam,Office:/home/sam:/usr/bin/zsh\n\
                         lee:x:2010:500:Lee:/home/lee:/bin/sh\n";

    #[test]
    fn monograms_use_only_the_displayed_name() {
        assert_eq!(monogram("  Jane   Example Lynn"), "JE");
        assert_eq!(monogram("åsa"), "Å");
        assert_eq!(monogram(""), "");
    }

    #[test]
    fn account_names_remain_verbatim_while_roles_follow_the_window() {
        let entries = rows(
            "Local:x:1100:1100:Unknown:/home/Local:/bin/bash\n",
            None,
            None,
            "",
            1100,
        );
        let row = entries[0].visible(crate::i18n::Language::German);
        assert_eq!(row.title, "Unknown");
        assert_eq!(row.detail, "Local · Lokal");
        assert_eq!(row.state, "Du");
    }

    #[test]
    fn current_first_and_group_labels_are_positive_evidence_only() {
        let groups = "wheel:x:200:\nsudo:x:300:lee\n";
        let list = rows(USERS, Some(groups), Some("sam\n"), "", 2010);
        assert_eq!(list.len(), 2);
        assert_eq!(
            (
                list[0].english().title.as_ref(),
                list[0].english().state.as_ref()
            ),
            ("Lee", "You")
        );
        assert_eq!(list[0].english().detail, "lee · Managed · Admin group");
        assert_eq!(list[1].english().title, "Sam");
        assert_eq!(
            list[1].english().detail,
            "sam · Local · Admin group · Primary"
        );
        let unknown = rows(USERS, None, None, "", 1000);
        assert_eq!(unknown.len(), 3);
        assert_eq!(unknown[0].english().state, "You");
        assert!(unknown
            .iter()
            .all(|row| !row.english().detail.contains("Admin")));
        let duplicate = format!("{USERS}another:x:1100:100::/home/a:/bin/bash\n");
        assert!(rows(&duplicate, None, None, "", 1100)
            .iter()
            .all(|r| r.english().state.is_empty()));
    }

    #[test]
    fn excludes_system_accounts_and_applies_tighter_host_limits() {
        let system = "service:x:999:9::/home/service:/bin/sh\n\
                      root:x:1001:10::/home/root:/bin/sh\n\
                      nobody:x:1002:10::/home/nobody:/bin/sh\n\
                      nohome:x:1003:10::/:/bin/sh\n\
                      headless:x:1004:10::/home/headless:/usr/sbin/nologin\n\
                      other:x:3000:10::/home/other:/bin/bash\n";
        assert!(rows(system, None, None, "UID_MIN 0\nUID_MAX 99999", 999).is_empty());
        assert!(rows(USERS, None, None, "UID_MIN 1101\nUID_MAX 2009", 1100).is_empty());
        assert_eq!(
            rows(USERS, None, Some("finn"), "UID_MAX\t1000", 1100).len(),
            1
        );
    }
}
