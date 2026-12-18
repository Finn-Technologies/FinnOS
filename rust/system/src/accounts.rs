//! Local account reading, policy checks, and argv-only command builders
//! matching `src/system/accounts.hpp`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

pub const DEFAULT_PASSWD_PATH: &str = "/etc/passwd";
pub const DEFAULT_GROUP_PATH: &str = "/etc/group";
pub const DEFAULT_SHADOW_PATH: &str = "/etc/shadow";
pub const DEFAULT_PRIMARY_USER_PATH: &str = "/var/lib/finn/primary_user";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountPolicy {
    pub local_uid_min: u32,
    pub local_uid_max: u32,
    pub managed_uid_min: u32,
    pub managed_uid_max: u32,
    pub allowed_shells: Vec<String>,
    pub base_groups: Vec<String>,
    pub admin_group: String,
    pub sudo_group: String,
}

impl Default for AccountPolicy {
    fn default() -> Self {
        Self {
            local_uid_min: 1000,
            local_uid_max: 1999,
            managed_uid_min: 2000,
            managed_uid_max: 2999,
            allowed_shells: vec!["/bin/bash".into(), "/bin/zsh".into(), "/bin/sh".into()],
            base_groups: vec![
                "input".into(),
                "video".into(),
                "render".into(),
                "seat".into(),
                "finn".into(),
                "audio".into(),
            ],
            admin_group: "wheel".into(),
            sudo_group: "sudo".into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub username: String,
    pub full_name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    pub shell: String,
    pub is_admin: bool,
    pub is_primary: bool,
    pub is_current: bool,
    pub is_managed: bool,
    pub enabled: bool,
    pub enabled_known: bool,
    pub passwordless: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AccountList {
    pub accounts: Vec<Account>,
    pub used_uids: BTreeSet<u32>,
    pub admin_known: bool,
    pub error: String,
}

pub fn is_valid_username(username: &str) -> bool {
    let bytes = username.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 {
        return false;
    }
    if !(bytes[0].is_ascii_lowercase() || bytes[0] == b'_') {
        return false;
    }
    bytes
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

pub fn sanitize_full_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control() && *c != ':' && *c != '\t')
        .take(128)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn parse_admin_members(group_text: &str, admin_group: &str, sudo_group: &str) -> BTreeSet<String> {
    let mut admins = BTreeSet::new();
    for line in group_text.lines() {
        let cols: Vec<&str> = line.split(':').collect();
        if cols.len() >= 4 && (cols[0] == admin_group || cols[0] == sudo_group) {
            for member in cols[3].split(',').map(str::trim).filter(|m| !m.is_empty()) {
                admins.insert(member.to_owned());
            }
        }
    }
    admins
}

pub fn parse_shadow_flags(shadow_text: &str) -> std::collections::BTreeMap<String, (bool, bool)> {
    // Returns username -> (enabled, passwordless)
    let mut map = std::collections::BTreeMap::new();
    for line in shadow_text.lines() {
        let cols: Vec<&str> = line.split(':').collect();
        if cols.len() < 2 {
            continue;
        }
        let user = cols[0];
        let hash = cols[1];
        let locked = hash.starts_with('!') || hash.starts_with('*');
        let expired = cols.get(7).is_some_and(|e| e.trim() == "0");
        let passwordless = hash.is_empty();
        map.insert(user.to_owned(), (!locked && !expired, passwordless));
    }
    map
}

pub fn parse_accounts_from_texts(
    passwd_text: &str,
    group_text: Option<&str>,
    shadow_text: Option<&str>,
    primary_user: Option<&str>,
    current_user: &str,
    policy: &AccountPolicy,
) -> AccountList {
    let mut list = AccountList {
        admin_known: group_text.is_some(),
        ..Default::default()
    };
    let admins = group_text
        .map(|g| parse_admin_members(g, &policy.admin_group, &policy.sudo_group))
        .unwrap_or_default();
    let shadow = shadow_text.map(parse_shadow_flags);
    let primary = primary_user.map(str::trim).unwrap_or("");

    for line in passwd_text.lines() {
        let cols: Vec<&str> = line.split(':').collect();
        if cols.len() < 7 {
            continue;
        }
        let Ok(uid) = cols[2].parse::<u32>() else {
            continue;
        };
        let Ok(gid) = cols[3].parse::<u32>() else {
            continue;
        };
        list.used_uids.insert(uid);

        let is_local = uid >= policy.local_uid_min && uid <= policy.local_uid_max;
        let is_managed = uid >= policy.managed_uid_min && uid <= policy.managed_uid_max;
        if !is_local && !is_managed {
            continue;
        }

        let username = cols[0].to_owned();
        let gecos = cols[4].split(',').next().unwrap_or("");
        let full_name = if gecos.is_empty() {
            username.clone()
        } else {
            sanitize_full_name(gecos)
        };
        let (enabled, enabled_known, passwordless) = match &shadow {
            Some(map) => match map.get(&username) {
                Some(&(en, pwless)) => (en, true, pwless),
                None => (false, false, false),
            },
            None => (true, false, false),
        };

        list.accounts.push(Account {
            is_admin: admins.contains(&username),
            is_primary: !primary.is_empty() && username == primary,
            is_current: !current_user.is_empty() && username == current_user,
            is_managed,
            enabled,
            enabled_known,
            passwordless,
            username,
            full_name,
            uid,
            gid,
            home: cols[5].to_owned(),
            shell: cols[6].to_owned(),
        });
    }
    list.accounts.sort_by_key(|a| a.uid);
    list
}

pub fn list_accounts(policy: &AccountPolicy, current_user: &str) -> AccountList {
    let passwd = match fs::read_to_string(DEFAULT_PASSWD_PATH) {
        Ok(t) => t,
        Err(e) => {
            return AccountList {
                admin_known: false,
                error: format!("cannot read {DEFAULT_PASSWD_PATH}: {e}"),
                ..Default::default()
            };
        }
    };
    let group = fs::read_to_string(DEFAULT_GROUP_PATH).ok();
    let shadow = fs::read_to_string(DEFAULT_SHADOW_PATH).ok();
    let primary = fs::read_to_string(Path::new(DEFAULT_PRIMARY_USER_PATH)).ok();
    parse_accounts_from_texts(
        &passwd,
        group.as_deref(),
        shadow.as_deref(),
        primary.as_deref(),
        current_user,
        policy,
    )
}

pub fn next_local_uid(list: &AccountList, policy: &AccountPolicy) -> Option<u32> {
    (policy.local_uid_min..=policy.local_uid_max).find(|u| !list.used_uids.contains(u))
}

pub fn is_last_enabled_admin(list: &AccountList, username: &str) -> bool {
    let enabled_admins: Vec<&Account> = list
        .accounts
        .iter()
        .filter(|a| a.is_admin && a.enabled)
        .collect();
    enabled_admins.len() == 1 && enabled_admins[0].username == username
}

pub fn account_offered_to_greeter(account: &Account) -> bool {
    account.enabled_known && account.enabled && !account.passwordless
}

pub fn useradd_argv(
    username: &str,
    full_name: &str,
    uid: u32,
    is_admin: bool,
    policy: &AccountPolicy,
) -> Result<Vec<String>, String> {
    if !is_valid_username(username) {
        return Err("invalid username".into());
    }
    let mut groups = policy.base_groups.clone();
    if is_admin {
        groups.push(policy.admin_group.clone());
    }
    Ok(vec![
        "useradd".into(),
        "-m".into(),
        "-u".into(),
        uid.to_string(),
        "-c".into(),
        sanitize_full_name(full_name),
        "-G".into(),
        groups.join(","),
        "-s".into(),
        "/bin/bash".into(),
        username.into(),
    ])
}

pub fn usermod_role_argv(
    username: &str,
    is_admin: bool,
    policy: &AccountPolicy,
) -> Result<Vec<String>, String> {
    if !is_valid_username(username) {
        return Err("invalid username".into());
    }
    let mut groups = policy.base_groups.clone();
    if is_admin {
        groups.push(policy.admin_group.clone());
    }
    Ok(vec![
        "usermod".into(),
        "-G".into(),
        groups.join(","),
        username.into(),
    ])
}

pub fn delete_argv(username: &str, remove_home: bool) -> Result<Vec<String>, String> {
    if !is_valid_username(username) {
        return Err("invalid username".into());
    }
    let mut args = vec!["userdel".into()];
    if remove_home {
        args.push("-r".into());
    }
    args.push(username.into());
    Ok(args)
}
