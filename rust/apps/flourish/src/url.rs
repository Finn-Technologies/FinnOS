//! URL normalization, scheme allow-list validation, and quick-link pin persistence.
//! Uses a strict pure-Rust HTTP(S) authority parser so it compiles with zero extra deps.

use std::{fmt, fs, path::PathBuf};

pub const ABOUT_BLANK: &str = "about:blank";
pub const MAX_PIN_SLOTS: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UrlError {
    Empty,
    InvalidCharacters,
    UnsafeScheme(String),
    CredentialsNotAllowed,
    InvalidHostOrPort,
}

impl fmt::Display for UrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UrlError::Empty => f.write_str("Enter a web address."),
            UrlError::InvalidCharacters => f.write_str(
                "Address cannot contain whitespace, backslashes, or control characters.",
            ),
            UrlError::UnsafeScheme(scheme) => {
                write!(
                    f,
                    "Scheme '{scheme}' is blocked. Only http, https, and about:blank are allowed."
                )
            }
            UrlError::CredentialsNotAllowed => {
                f.write_str("Embedded user credentials in URLs are not allowed.")
            }
            UrlError::InvalidHostOrPort => f.write_str("Enter a valid hostname or port."),
        }
    }
}

/// Validates and normalizes user-entered addresses:
/// - Allows `http://`, `https://`, and `about:blank`.
/// - Auto-prepends `https://` for bare domains (`example.org`, `localhost:8080`, `[::1]:8080`).
/// - Rejects empty input, control chars, whitespace, backslashes, userinfo credentials, and unsafe schemes.
pub fn normalize_url(input: &str) -> Result<String, UrlError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(UrlError::Empty);
    }
    if trimmed.contains('\\') || trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(UrlError::InvalidCharacters);
    }
    if trimmed.eq_ignore_ascii_case(ABOUT_BLANK) {
        return Ok(ABOUT_BLANK.to_owned());
    }

    // Reject explicit non-HTTP(S) schemes before attempting bare-domain normalization.
    if let Some((scheme, rest)) = trimmed.split_once(':') {
        let lower_scheme = scheme.to_ascii_lowercase();
        let valid_scheme_chars = !lower_scheme.is_empty()
            && lower_scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
            && lower_scheme.as_bytes()[0].is_ascii_alphabetic();
        let is_port = rest
            .split('/')
            .next()
            .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
        if valid_scheme_chars && !rest.starts_with("//") && !is_port {
            return Err(UrlError::UnsafeScheme(lower_scheme));
        }
    }

    let candidate = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    };

    let (scheme, after_scheme) = candidate
        .split_once("://")
        .ok_or(UrlError::InvalidHostOrPort)?;
    let lower_scheme = scheme.to_ascii_lowercase();
    if !matches!(lower_scheme.as_str(), "http" | "https") {
        return Err(UrlError::UnsafeScheme(lower_scheme));
    }

    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    if authority.is_empty() {
        return Err(UrlError::InvalidHostOrPort);
    }
    if authority.contains('@') {
        return Err(UrlError::CredentialsNotAllowed);
    }
    let host = parse_host_and_port(authority)?;
    if host.is_empty() {
        return Err(UrlError::InvalidHostOrPort);
    }
    Ok(candidate)
}

fn parse_host_and_port(authority: &str) -> Result<&str, UrlError> {
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((ipv6, after_bracket)) = rest.split_once(']') else {
            return Err(UrlError::InvalidHostOrPort);
        };
        if ipv6.is_empty()
            || !ipv6
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
        {
            return Err(UrlError::InvalidHostOrPort);
        }
        if !after_bracket.is_empty() {
            let port_str = after_bracket
                .strip_prefix(':')
                .ok_or(UrlError::InvalidHostOrPort)?;
            validate_port(port_str)?;
        }
        return Ok(&authority[..ipv6.len() + 2]);
    }

    let (host, port_opt) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(UrlError::InvalidHostOrPort);
    }
    if let Some(port_str) = port_opt {
        validate_port(port_str)?;
    }
    Ok(host)
}

fn validate_port(port_str: &str) -> Result<u16, UrlError> {
    if port_str.is_empty() || !port_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err(UrlError::InvalidHostOrPort);
    }
    port_str
        .parse::<u16>()
        .ok()
        .filter(|p| *p > 0)
        .ok_or(UrlError::InvalidHostOrPort)
}

pub fn is_secure(url: &str) -> bool {
    url.trim().to_ascii_lowercase().starts_with("https://")
}

pub fn display_host(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case(ABOUT_BLANK) {
        return "New Tab".to_owned();
    }
    if let Some((_, after)) = trimmed.split_once("://") {
        let authority_end = after.find(['/', '?', '#']).unwrap_or(after.len());
        let authority = &after[..authority_end];
        if let Ok(host) = parse_host_and_port(authority) {
            return host.strip_prefix("www.").unwrap_or(host).to_owned();
        }
    }
    trimmed.to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedLink {
    pub label: String,
    pub url: String,
}

fn pins_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let p = PathBuf::from(home);
    p.is_absolute()
        .then(|| p.join(".config").join("finn").join("flourish-pins.tsv"))
}

pub fn load_pins() -> Vec<Option<PinnedLink>> {
    let mut slots = vec![None; MAX_PIN_SLOTS];
    let Some(path) = pins_path() else {
        return slots;
    };
    let Ok(text) = fs::read_to_string(path) else {
        return slots;
    };
    for (idx, line) in text.lines().take(MAX_PIN_SLOTS).enumerate() {
        let Some((label, url)) = line.split_once('\t') else {
            continue;
        };
        if let Ok(valid_url) = normalize_url(url) {
            if !label.trim().is_empty() && valid_url != ABOUT_BLANK {
                slots[idx] = Some(PinnedLink {
                    label: label.trim().to_owned(),
                    url: valid_url,
                });
            }
        }
    }
    slots
}

pub fn save_pins(slots: &[Option<PinnedLink>]) -> std::io::Result<()> {
    let Some(path) = pins_path() else {
        return Err(std::io::Error::other("Home directory unavailable"));
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut body = String::new();
    for slot in slots.iter().take(MAX_PIN_SLOTS) {
        if let Some(pin) = slot {
            body.push_str(&format!(
                "{}\t{}\n",
                pin.label.replace(['\t', '\n'], " "),
                pin.url
            ));
        } else {
            body.push('\n');
        }
    }
    fs::write(path, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_valid_urls_and_bare_domains() {
        assert_eq!(normalize_url("about:blank").unwrap(), "about:blank");
        assert_eq!(normalize_url(" ABOUT:BLANK ").unwrap(), "about:blank");
        assert_eq!(
            normalize_url(" example.org/docs?q=1 ").unwrap(),
            "https://example.org/docs?q=1"
        );
        assert_eq!(
            normalize_url("http://[::1]:8080/").unwrap(),
            "http://[::1]:8080/"
        );
        assert_eq!(
            normalize_url("localhost:9000").unwrap(),
            "https://localhost:9000"
        );
        assert!(is_secure("https://example.org"));
        assert!(!is_secure("http://127.0.0.1:8080"));
        assert!(!is_secure("about:blank"));
    }

    #[test]
    fn rejects_unsafe_schemes_credentials_and_bad_hosts() {
        for bad in [
            "",
            "   ",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,<h1>hi</h1>",
            "vbscript:msgbox(1)",
            "ftp://example.com/file",
            "https://user:pass@example.com",
            "https://",
            "https://host:99999",
            "example.org\n/path",
            "example.org\\path",
            "foo bar",
        ] {
            assert!(normalize_url(bad).is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn derives_clean_display_hosts() {
        assert_eq!(display_host("about:blank"), "New Tab");
        assert_eq!(display_host("https://www.example.org/page"), "example.org");
        assert_eq!(display_host("http://127.0.0.1:8080/api"), "127.0.0.1");
    }
}
