//! Use the installed user helper. Its ordinary "get" hides unknown keys
//! and conflicting uppercase values, so check its complete dry-run output
//! before offering edits. Never surface raw helper output or credentials.
use crate::{probe, search::LIMIT};
use std::{
    fs, io,
    net::{IpAddr, Ipv6Addr},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

const UNAVAILABLE: &str = "Cannot read proxy settings.";
const CUSTOM: &str = "Use full Settings for this proxy configuration.";
const STALE: &str = "Proxy settings changed. Refresh to check.";
const FAILED: &str = "Cannot confirm proxy settings. Refresh to check.";
const BAD_URL: &str = "Enter a proxy URL without credentials, paths or spaces.";
const BAD_LIST: &str = "Use comma-separated hosts, domains or CIDRs.";

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn host(text: &str) -> bool {
    if text.parse::<IpAddr>().is_ok() {
        return true;
    }
    let text = text.strip_suffix('.').unwrap_or(text);
    text.bytes().any(|b| b.is_ascii_alphabetic())
        && text.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn port(text: &str) -> bool {
    digits(text) && text.parse::<u16>().is_ok_and(|n| n > 0)
}

fn authority(text: &str) -> bool {
    if let Some(after) = text.strip_prefix('[') {
        return after.split_once(']').is_some_and(|(ip, tail)| {
            ip.parse::<Ipv6Addr>().is_ok()
                && (tail.is_empty() || tail.strip_prefix(':').is_some_and(port))
        });
    }
    match text.split_once(':') {
        Some((name, number)) => host(name) && port(number),
        None => host(text),
    }
}

fn url(value: &str) -> bool {
    value.split_once("://").is_some_and(|(scheme, rest)| {
        matches!(scheme, "http" | "https" | "socks5")
            && authority(rest.strip_suffix('/').unwrap_or(rest))
    })
}

fn bypass(value: &str) -> bool {
    if let Some((address, bits)) = value.split_once('/') {
        return digits(bits)
            && address.parse::<IpAddr>().is_ok_and(|ip| {
                bits.parse::<u8>()
                    .is_ok_and(|n| n <= if ip.is_ipv4() { 32 } else { 128 })
            });
    }
    value == "*"
        || value.parse::<Ipv6Addr>().is_ok()
        || authority(value.strip_prefix('.').unwrap_or(value))
}

#[derive(Clone, PartialEq, Eq, Default)]
pub(super) enum Config {
    #[default]
    Off,
    Manual([String; 3]),
}

impl Config {
    pub(super) fn manual(fields: [&str; 3]) -> Result<Self, &'static str> {
        let [http, https, no] = fields.map(str::trim);
        if http.is_empty() {
            return Err("Enter the HTTP proxy.");
        }
        let https = if https.is_empty() { http } else { https };
        if [http, https].iter().any(|s| s.len() > LIMIT || !url(s)) {
            return Err(BAD_URL);
        }
        if no.len() > LIMIT || (!no.is_empty() && !no.split(',').map(str::trim).all(bypass)) {
            return Err(BAD_LIST);
        }
        let no = no.split(',').map(str::trim).collect::<Vec<_>>().join(",");
        Ok(Self::Manual([http.into(), https.into(), no]))
    }

    fn parse(raw: &str) -> Result<Self, &'static str> {
        // Accept only the exact format written by finn-proxy. Preserve
        // comments, custom entries, duplicates and unrepresentable fields
        // by leaving the whole configuration untouched.
        let mut lines = raw.lines();
        let http = lines
            .next()
            .and_then(|s| s.strip_prefix("http_proxy="))
            .ok_or(CUSTOM)?;
        let https = lines
            .next()
            .and_then(|s| s.strip_prefix("https_proxy="))
            .ok_or(CUSTOM)?;
        let no = lines
            .nth(2)
            .and_then(|s| s.strip_prefix("no_proxy="))
            .unwrap_or("");
        let config = Self::manual([http, https, no]).map_err(|_| CUSTOM)?;
        let Self::Manual([http, https, no]) = &config else {
            return Err(CUSTOM);
        };
        let mut expected = format!(
            "http_proxy={http}\nhttps_proxy={https}\nHTTP_PROXY={http}\nHTTPS_PROXY={https}\n"
        );
        if !no.is_empty() {
            expected.push_str(&format!("no_proxy={no}\nNO_PROXY={no}\n"));
        }
        (raw == expected).then_some(config).ok_or(CUSTOM)
    }

    fn arguments(&self) -> Vec<&str> {
        match self {
            Self::Off => vec!["clear"],
            Self::Manual([http, https, no]) => {
                let mut args = vec!["set", "--http", http.as_str(), "--https", https.as_str()];
                if !no.is_empty() {
                    args.extend(["--no-proxy", no.as_str()]);
                }
                args
            }
        }
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Snapshot {
    pub config: Config,
    path: PathBuf,
    identity: Option<(u64, u64, i64, i64)>,
}

fn helper(args: &[&str]) -> Result<String, &'static str> {
    let data = probe::bytes(
        Command::new("finn-proxy").args(args),
        Duration::from_secs(3),
    )
    .map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => "The proxy helper is missing.",
        _ => UNAVAILABLE,
    })?;
    String::from_utf8(data).map_err(|_| CUSTOM)
}

impl Snapshot {
    #[cfg(test)]
    pub(super) fn example(config: Config) -> Self {
        Self {
            path: "/example".into(),
            identity: None,
            config,
        }
    }

    pub fn load() -> Result<Self, &'static str> {
        Self::read(&helper(&["get", "--dry-run"])?)
    }

    fn read(reply: &str) -> Result<Self, &'static str> {
        let (path, raw) = reply
            .strip_prefix("path=")
            .and_then(|s| s.split_once('\n'))
            .ok_or(UNAVAILABLE)?;
        if path.chars().any(char::is_control) || !Path::new(path).is_absolute() {
            return Err(UNAVAILABLE);
        }
        let (config, identity) = match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound && raw.is_empty() => (Config::Off, None),
            Err(_) => return Err(UNAVAILABLE),
            Ok(info)
                if info.is_file()
                    && info.nlink() == 1
                    && info.len() == raw.len() as u64
                    && info.uid() == rustix::process::geteuid().as_raw()
                    && info.mode() & 0o077 == 0 =>
            {
                (
                    Config::parse(raw)?,
                    Some((info.dev(), info.ino(), info.ctime(), info.ctime_nsec())),
                )
            }
            Ok(_) => return Err(CUSTOM),
        };
        Ok(Self {
            path: path.into(),
            config,
            identity,
        })
    }

    pub fn apply(self, next: Config) -> Result<(), &'static str> {
        self.change(next, Self::load, helper)
    }

    fn change(
        self,
        next: Config,
        read: impl Fn() -> Result<Self, &'static str>,
        run: impl FnOnce(&[&str]) -> Result<String, &'static str>,
    ) -> Result<(), &'static str> {
        if next == self.config {
            return Ok(());
        }
        if read()? != self {
            return Err(STALE);
        }
        run(&next.arguments()).map_err(|_| FAILED)?;
        let current = read().map_err(|_| FAILED)?;
        if current.path != self.path || current.config != next {
            return Err(FAILED);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::os::unix::fs::{symlink, PermissionsExt};

    const HTTP: &str = "http://gateway.invalid:8080";
    const HTTPS: &str = "socks5://[2001:db8::9]:1080";
    const RAW: &str = "http_proxy=http://gateway.invalid:8080\nhttps_proxy=http://gateway.invalid:8080\nHTTP_PROXY=http://gateway.invalid:8080\nHTTPS_PROXY=http://gateway.invalid:8080\n";

    #[test]
    fn proxy_urls_have_only_a_host_and_optional_port() {
        for good in [
            HTTP,
            HTTPS,
            "https://192.0.2.1:65535",
            "http://gateway/",
            "http://[::1]",
        ] {
            assert!(url(good));
        }
        for bad in [
            "https://",
            "http:///bad",
            "http://demo@host",
            "socks://host",
            "http://a.b:0",
            "https://a:65536",
            "http://a:+1",
            "http://a:",
            "http://[::1",
            "http://::1",
            "https://999.1.2.3",
            "http://a..b",
            "http://-host",
            "http://host-",
            "https://a/a",
            "http://a?a",
            "http://a#q",
            "http://a\nb",
            "http://a b",
            "http://a$b",
            "http://a\\b",
            "http://host%40bad",
        ] {
            assert!(!url(bad));
        }
        assert!(Config::manual(["", HTTPS, ""]).is_err());
        assert!(Config::manual([HTTP, "http://bad:port", ""]).is_err());
    }

    #[test]
    fn fallback_https_and_bypass_are_passed_as_distinct_arguments() {
        let draft = Config::manual([HTTP, "", " localhost, .local, 192.0.2.0/24, ::1 "]).unwrap();
        assert_eq!(
            draft.arguments(),
            [
                "set",
                "--http",
                HTTP,
                "--https",
                HTTP,
                "--no-proxy",
                "localhost,.local,192.0.2.0/24,::1"
            ]
        );
        assert_eq!(
            Config::manual([HTTP, HTTPS, ""]).unwrap().arguments(),
            ["set", "--http", HTTP, "--https", HTTPS]
        );
        for good in [
            "*",
            "[::1]:80",
            "2001:db8::/32",
            "localhost:9090",
            "127.0.0.1",
        ] {
            assert!(bypass(good));
        }
        for bad in [
            "--dry-run",
            ".",
            "a,,b",
            "host,",
            "user@host",
            "bad host",
            "a/$b",
            "10.0.0.1/33",
            "::1/129",
            "bad\\host",
            "domain.com/0",
            "host\nno_proxy=*",
        ] {
            assert!(Config::manual([HTTP, "", bad]).is_err());
        }
        assert!(Config::manual([HTTP, "", &"a,".repeat(LIMIT)]).is_err());
    }

    #[test]
    fn preserve_unknown_details_instead_of_normalizing_existing_files() {
        assert!(Config::parse(RAW).unwrap() == Config::manual([HTTP, "", ""]).unwrap());
        let with_list = format!("{RAW}no_proxy=localhost\nNO_PROXY=localhost\n");
        assert!(
            Config::parse(&with_list).unwrap() == Config::manual([HTTP, "", "localhost"]).unwrap()
        );
        for raw in [
            String::new(),
            format!("{RAW}other=x\n"),
            format!("# keep\n{RAW}"),
            format!("{RAW}http_proxy={HTTPS}\n"),
            RAW.replacen(HTTP, HTTPS, 1),
            RAW.replace("gateway", "user@gateway"),
            format!("{RAW}no_proxy=localhost\n"),
        ] {
            assert!(matches!(Config::parse(&raw), Err(CUSTOM)));
        }
    }

    #[test]
    fn only_missing_or_private_single_link_files_can_be_edited() {
        let root = std::env::temp_dir().join(format!("proxy-identity-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("settings");
        let reply = format!("path={}\n", path.display());
        assert!(Snapshot::read(&reply).unwrap().config == Config::Off);
        assert!(Snapshot::read("path=relative\n").is_err());
        let reply = format!("{reply}{RAW}");
        fs::write(&path, RAW).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let once = Snapshot::read(&reply).unwrap();
        assert!(once == Snapshot::read(&reply).unwrap());
        let new = root.join("other");
        fs::copy(&path, &new).unwrap();
        fs::rename(&new, &path).unwrap();
        assert!(once != Snapshot::read(&reply).unwrap());
        fs::hard_link(&path, &new).unwrap();
        assert!(Snapshot::read(&reply).is_err());
        fs::remove_file(&new).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(Snapshot::read(&reply).is_err());
        fs::rename(&path, &new).unwrap();
        symlink(&new, &path).unwrap();
        assert!(Snapshot::read(&reply).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stale_changed_and_unconfirmed_requests_cannot_report_success() {
        let off = || Snapshot::example(Config::Off);
        let manual = || Snapshot::example(Config::manual([HTTP, "", ""]).unwrap());
        assert_eq!(off().change(Config::Off, || panic!(), |_| panic!()), Ok(()));
        assert_eq!(
            manual().change(Config::Off, || Ok(off()), |_| panic!()),
            Err(STALE)
        );
        assert_eq!(
            manual().change(Config::Off, || Ok(manual()), |_| Ok(String::new())),
            Err(FAILED)
        );
        assert_eq!(
            manual().change(Config::Off, || Ok(manual()), |_| Err("helper error")),
            Err(FAILED)
        );
        let changed = Cell::new(false);
        let result = manual().change(
            Config::Off,
            || Ok(if changed.get() { off() } else { manual() }),
            |args| {
                assert_eq!(args, ["clear"]);
                assert!(!changed.replace(true));
                Ok(String::new())
            },
        );
        assert_eq!(result, Ok(()));
        assert!(changed.get());
    }
}
