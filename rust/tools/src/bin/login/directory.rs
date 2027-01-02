//! Pinned identities for the optional school greeter. Listing an enrolled
//! name must not block local login on a network or NSS lookup.
use super::*;
use finn_system::accounts::{AccountList, DEFAULT_GROUP_PATH, DEFAULT_PASSWD_PATH};
use std::{collections::HashSet, env, process::Output};

use finn_tools_rs::pam::{authenticate_directory, AuthOutcome, DIRECTORY_SERVICE};

fn id(s: &str) -> Option<u32> {
    let value = s.parse().ok()?;
    (matches!(value, 3000..=59999 | 65536..=2147483647) && s == value.to_string()).then_some(value)
}

fn parse(text: &str) -> Option<Vec<Account>> {
    if text.len() > 8192 {
        return None;
    }
    let mut names = HashSet::new();
    let mut ids = HashSet::new();
    let mut users = Vec::new();
    for row in text.split(',') {
        let mut fields = row.split(':');
        let name = fields.next()?;
        let uid = id(fields.next()?)?;
        let gid = id(fields.next()?)?;
        if fields.next().is_some()
            || users.len() == 128
            || !is_valid_username(name)
            || matches!(name, "root" | "finn" | "greeter" | "nobody")
            || !names.insert(name)
            || !ids.insert(uid)
        {
            return None;
        }
        users.push(Account {
            username: name.into(),
            full_name: name.into(),
            uid,
            gid,
            home: format!("/home/{name}"),
            ..Default::default()
        });
    }
    Some(users)
}

fn collision(user: &Account, passwd: &str, groups: &str) -> bool {
    passwd.lines().any(|line| {
        let mut f = line.split(':');
        f.next() == Some(&user.username)
            || f.nth(1).and_then(|v| v.parse().ok()) == Some(user.uid)
            || f.next().and_then(|v| v.parse().ok()) == Some(user.gid)
    }) || groups
        .lines()
        .any(|line| line.split(':').nth(2).and_then(|v| v.parse().ok()) == Some(user.gid))
}

pub fn roster(local: &AccountList) -> Vec<Account> {
    if !local.admin_known || !local.error.is_empty() {
        return vec![];
    }
    let Some(mut rows) = env::var("FINN_DIRECTORY_ACCOUNTS")
        .ok()
        .and_then(|s| parse(&s))
    else {
        return vec![];
    };
    let (Ok(passwd), Ok(groups)) = (
        fs::read_to_string(DEFAULT_PASSWD_PATH),
        fs::read_to_string(DEFAULT_GROUP_PATH),
    ) else {
        return vec![];
    };
    rows.retain(|a| !local.used_uids.contains(&a.uid) && !collision(a, &passwd, &groups));
    rows
}

pub fn resolve(mut account: Account) -> Option<Account> {
    // Missing PAM service files can select the host's fallback stack.
    let config = fs::symlink_metadata(format!("/etc/pam.d/{DIRECTORY_SERVICE}")).ok()?;
    if !config.is_file() || config.uid() != 0 || config.mode() & 0o022 != 0 {
        return None;
    }
    let name = CString::new(account.username.as_bytes()).ok()?;
    // The daemon is single threaded. Copy all fields before the reverse lookup
    // because libc may reuse the same storage for both calls.
    unsafe {
        let p = libc::getpwnam(name.as_ptr()).as_ref()?;
        if p.pw_uid != account.uid
            || p.pw_gid != account.gid
            || p.pw_dir.is_null()
            || p.pw_shell.is_null()
            || p.pw_name.is_null()
            || CStr::from_ptr(p.pw_name) != name.as_c_str()
            || CStr::from_ptr(p.pw_dir).to_bytes() != account.home.as_bytes()
        {
            return None;
        }
        account.shell = CStr::from_ptr(p.pw_shell).to_str().ok()?.to_owned();
        let reverse = libc::getpwuid(account.uid).as_ref()?;
        if reverse.pw_name.is_null() || CStr::from_ptr(reverse.pw_name) != name.as_c_str() {
            return None;
        }
    }
    let home = fs::symlink_metadata(&account.home).ok()?;
    (home.is_dir()
        && home.uid() == account.uid
        && home.mode() & 0o7777 == 0o700
        && AccountPolicy::default()
            .allowed_shells
            .contains(&account.shell))
    .then_some(account)
}

pub fn confirm(user: &Account) -> io::Result<()> {
    let local = list_accounts(&AccountPolicy::default(), "");
    let current = roster(&local)
        .into_iter()
        .find(|a| a.username == user.username)
        .and_then(resolve);
    if current.as_ref() != Some(user) {
        return Err(io::Error::other("directory identity changed"));
    }
    Ok(())
}

// An unprivileged shell child cannot read shadow. The daemon already checked
// the roster at login; read its single pin from the root-owned shell override
// and recheck all public identities without trusting the caller's environment.
fn session_identity() -> Option<Account> {
    let path = unit_dir("finn-shell").join("10-login-user.conf");
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
        return None;
    }
    let body = fs::read_to_string(path).ok()?;
    let mut pins = body
        .lines()
        .filter_map(|line| line.strip_prefix("Environment=FINN_DIRECTORY_SESSION="));
    let mut rows = parse(pins.next()?)?;
    if rows.len() != 1 || pins.next().is_some() {
        return None;
    }
    let user = rows.pop()?;
    if user.uid != unsafe { libc::geteuid() }
        || user.gid != unsafe { libc::getegid() }
        || marker().ok()?? != (user.username.clone(), user.uid)
        || collision(
            &user,
            &fs::read_to_string(DEFAULT_PASSWD_PATH).ok()?,
            &fs::read_to_string(DEFAULT_GROUP_PATH).ok()?,
        )
    {
        return None;
    }
    resolve(user)
}

pub fn unlock() -> bool {
    use finn_system::login_protocol::MAX_PASSWORD_BYTES;
    let mut secret = String::new();
    if io::stdin()
        .take(MAX_PASSWORD_BYTES as u64 + 1)
        .read_to_string(&mut secret)
        .is_err()
        || secret.is_empty()
        || secret.len() > MAX_PASSWORD_BYTES
        || secret.contains('\0')
    {
        return false;
    }
    let Some(user) = session_identity() else {
        return false;
    };
    matches!(
        authenticate_directory(&user.username, &secret, &mut || {}),
        Ok(AuthOutcome::Success)
    ) && session_identity().as_ref() == Some(&user)
}

const HEADER: &str =
    "Principal name                 Cache name\n--------------                 ----------\n";

fn session_cache(list: &str, user: &Account) -> Option<String> {
    let row = list.strip_prefix(HEADER)?.strip_suffix('\n')?;
    let (principal, cache) = row.split_once(' ')?;
    let realm = principal.strip_prefix(&user.username)?.strip_prefix('@')?;
    let cache = cache.trim_start_matches(' ');
    let suffix = cache.strip_prefix(&format!("KCM:{}:", user.uid))?;
    (!realm.is_empty()
        && realm
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
        && (1..=10).contains(&suffix.len())
        && suffix.bytes().all(|c| c.is_ascii_digit()))
    .then(|| cache.into())
}

pub struct Ticket<'a> {
    user: &'a Account,
    empty: bool,
    cache: Option<String>,
}

impl<'a> Ticket<'a> {
    fn command(&self, args: &[&str]) -> io::Result<Output> {
        Command::new("/usr/bin/timeout")
            .env_clear()
            .args(["2s", "/usr/bin/setpriv"])
            .arg(format!("--reuid={}", self.user.uid))
            .arg(format!("--regid={}", self.user.gid))
            .args([
                "--clear-groups",
                "--no-new-privs",
                "/usr/bin/env",
                "-i",
                "LC_ALL=C",
                "KRB5CCNAME=KCM:",
            ])
            .args(args)
            .output()
    }

    pub fn new(user: &'a Account, directory: bool) -> Self {
        let mut ticket = Self {
            user,
            empty: false,
            cache: None,
        };
        if directory && env::var("FINN_DIRECTORY_KCM").as_deref() == Ok("1") {
            ticket.empty = ticket.command(&["/usr/bin/klist", "-l"]).is_ok_and(|o| {
                o.status.code() == Some(1) && o.stderr.is_empty() && o.stdout == HEADER.as_bytes()
            });
        }
        ticket
    }

    pub fn issued(&mut self) {
        if !self.empty {
            return;
        }
        if let Ok(o) = self.command(&["/usr/bin/klist", "-l"]) {
            if o.status.success() && o.stderr.is_empty() && o.stdout.len() < 8192 {
                self.cache = std::str::from_utf8(&o.stdout)
                    .ok()
                    .and_then(|s| session_cache(s, self.user));
            }
        }
    }

    pub fn cache(&self) -> Option<&str> {
        self.cache.as_deref()
    }
    pub fn handed_off(&mut self) {
        self.cache = None;
    }
}

impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        if let Some(name) = &self.cache {
            let _ = self.command(&["/usr/bin/kdestroy", "-c", name]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roster_rejects_ambiguous_or_reserved_entries() {
        for bad in [
            "",
            "a:3000:3000,",
            "a:3000:3000,a:3001:3000",
            "a:3000:3000,b:3000:3001",
            "finn:3000:3000",
            "root:3000:3000",
            "a:03000:3000",
            "a:+3000:3000",
            "a:3000:65535",
            "a:60000:3000",
            "a:2999:3000",
            "a:2147483648:3000",
            "a:3000:3000:x",
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        assert_eq!(parse("a:3000:65536,b:2147483647:65536").unwrap().len(), 2);
    }
    #[test]
    fn local_ids_and_names_are_reserved() {
        let a = &parse("ada:4000:4200").unwrap()[0];
        assert!(collision(a, "ada:x:12:34", ""));
        assert!(collision(a, "other:x:4000:34", ""));
        assert!(collision(a, "other:x:12:4200", ""));
        assert!(collision(a, "", "staff:x:4200:"));
        assert!(!collision(a, "other:x:12:34", "staff:x:35:"));
    }
    #[test]
    fn only_a_single_owned_numeric_cache_is_eligible() {
        let a = &parse("ada:4000:4200").unwrap()[0];
        let parse_row = |row: &str| session_cache(&format!("{HEADER}{row}\n"), a);
        assert_eq!(
            parse_row("ada@SCHOOL.TEST  KCM:4000:12").as_deref(),
            Some("KCM:4000:12")
        );
        for bad in [
            "eve@SCHOOL KCM:4000:1",
            "ada@SCHOOL KCM:4001:1",
            "ada@SCHOOL KCM:4000:1%u",
            "ada@SCHOOL KCM:4000:1\nada@SCHOOL KCM:4000:2",
            "ada@SCHOOL FILE:/tmp/cache",
        ] {
            assert!(parse_row(bad).is_none());
        }
    }
}
