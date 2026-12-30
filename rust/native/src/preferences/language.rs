//! User preferences only. Locale installation and system-wide keyboard
//! configuration belong to the installed system tools.
use super::{home_file, location, read, setting_part, settings, system, update};
use std::{
    borrow::Cow,
    io,
    path::{Path, PathBuf},
};

fn changed() -> io::Error {
    io::Error::other("Preferences changed. Refresh and try again.")
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "Invalid preference code")
}

fn locale_file() -> io::Result<PathBuf> {
    home_file(env!("kUserLocaleRel")).ok_or_else(|| io::Error::other("Home directory unavailable"))
}

fn valid_locale(code: &str) -> bool {
    (2..=32).contains(&code.len())
        && code.as_bytes()[0].is_ascii_alphabetic()
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.@-".contains(&b))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Locale {
    // Keep the exact entries so a concurrent LC_ALL change or a duplicate
    // assignment cannot be silently replaced by a stale edit.
    entries: Vec<String>,
}

impl Locale {
    fn parse(source: &str) -> Self {
        let entries = source
            .lines()
            .filter(|line| {
                line.split_once('=')
                    .is_some_and(|(k, _)| matches!(setting_part(k), "LANG" | "LC_ALL"))
            })
            .map(str::to_owned)
            .collect();
        Self { entries }
    }

    pub fn load() -> io::Result<Self> {
        Ok(Self::parse(&read(&locale_file()?)?.unwrap_or_default()))
    }

    /// The installed desktop reads the first valid LANG in this file.
    /// No override is different from an English language selection.
    pub fn preference(&self) -> Option<&str> {
        self.entries.iter().find_map(|line| {
            let raw = setting_part(setting_part(line).strip_prefix("LANG=")?);
            let code = raw
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(raw);
            (valid_locale(code) || code == "C").then_some(code)
        })
    }

    /// Select labels from the user's LANG, then the system default.
    /// None means the caller should use the session language. A system
    /// value is never part of an edit or the saved user preference.
    pub fn configured(&self) -> Option<Cow<'_, str>> {
        self.with_system(Path::new(env!("kSystemLocalePath")))
    }

    fn with_system(&self, path: &Path) -> Option<Cow<'_, str>> {
        if let Some(code) = self.preference() {
            return Some(Cow::Borrowed(code));
        }
        if !path.is_absolute() {
            return None;
        }
        let source = read(path).ok()??;
        let locale = Self::parse(&source);
        locale.preference().map(|s| Cow::Owned(s.to_owned()))
    }

    /// The caller is responsible for checking which locales are installed.
    pub fn save(&self, code: &str) -> io::Result<Self> {
        self.write_to(&locale_file()?, code)
    }

    fn write_to(&self, path: &Path, code: &str) -> io::Result<Self> {
        if !valid_locale(code) {
            return Err(invalid());
        }
        update(path, None, |source| {
            if *self != Self::parse(source) {
                return Err(changed());
            }
            Ok(vec![("LANG", code.into()), ("LC_ALL", code.into())])
        })?;
        let saved = Self::parse(&read(path)?.ok_or_else(changed)?);
        if saved.entries != [format!("LANG={code}"), format!("LC_ALL={code}")] {
            return Err(changed());
        }
        Ok(saved)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keyboard {
    layout: Option<String>,
    variant: String,
}

fn valid_keymap(code: &str) -> bool {
    (1..=24).contains(&code.len())
        && code.as_bytes()[0].is_ascii_alphanumeric()
        && code
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b))
}

impl Keyboard {
    fn parse(source: &str) -> Self {
        let mut prefs = Self::default();
        for (key, value) in super::assignments(source) {
            match key {
                "kb_layout" if !value.is_empty() => prefs.layout = Some(value.to_owned()),
                "kb_variant" => prefs.variant = value.to_owned(),
                _ => {}
            }
        }
        prefs
    }

    pub fn load() -> io::Result<Self> {
        Ok(Self::parse(&settings()?))
    }

    /// The saved preference, independent of the current seat's active map.
    pub fn layout(&self) -> Option<&str> {
        self.layout.as_deref()
    }

    pub fn variant(&self) -> &str {
        &self.variant
    }

    /// Validate the pair against XKB before calling this method.
    pub fn save(&self, layout: &str, variant: &str) -> io::Result<Self> {
        self.write_to(&location()?, system(), layout, variant)
    }

    fn write_to(
        &self,
        path: &Path,
        fallback: &Path,
        layout: &str,
        variant: &str,
    ) -> io::Result<Self> {
        if !valid_keymap(layout) || (!variant.is_empty() && !valid_keymap(variant)) {
            return Err(invalid());
        }
        update(path, Some(fallback), |source| {
            if *self != Self::parse(source) {
                return Err(changed());
            }
            Ok(vec![
                ("kb_layout", layout.into()),
                ("kb_variant", variant.into()),
            ])
        })?;
        let saved = Self::parse(&read(path)?.ok_or_else(changed)?);
        if saved.layout() != Some(layout) || saved.variant() != variant {
            return Err(changed());
        }
        Ok(saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    fn workspace(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("finn-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn accepts_quoted_language_and_keeps_category_overrides() {
        let dir = workspace("language");
        let file = dir.join("prefs");
        let base = "# keep\nLANG=\"tr_TR.UTF-8\"\nLC_TIME=fr_FR.UTF-8\nLC_ALL=C\nLANG=de_DE.utf8";
        fs::write(&file, base).unwrap();
        let old = Locale::parse(base);
        assert_eq!(old.preference(), Some("tr_TR.UTF-8"));
        let saved = old.write_to(&file, "de_DE.UTF-8").unwrap();
        assert_eq!(saved.preference(), Some("de_DE.UTF-8"));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "# keep\nLC_TIME=fr_FR.UTF-8\nLANG=de_DE.UTF-8\nLC_ALL=de_DE.UTF-8\n"
        );
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::write(&file, "LANG=de_DE.UTF-8\nLC_ALL=C\n").unwrap();
        assert!(saved.write_to(&file, "en_GB.UTF-8").is_err());
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "LANG=de_DE.UTF-8\nLC_ALL=C\n"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn locale_uses_desktop_separators_before_selecting_an_assignment() {
        for first in [
            "\u{a0}LANG=tr_TR.UTF-8",
            "LANG='tr_TR.UTF-8'\u{a0}",
            "LANG=\u{202f}tr_TR.UTF-8",
            "\u{3000}LANG=tr_TR.UTF-8",
            "LANG=\u{2003}tr_TR.UTF-8",
            "LANG\u{a0}=tr_TR.UTF-8",
        ] {
            let source = format!("{first}\n \tLANG= \t'de_AT.UTF-8'\t\r\nLANG=C\n");
            assert_eq!(
                Locale::parse(&source).preference(),
                Some("de_AT.UTF-8"),
                "{first:?}"
            );
        }
    }

    #[test]
    fn locale_save_preserves_lookalike_keys_and_latest_unrelated_edits() {
        let dir = workspace("language-keys");
        let file = dir.join("prefs");
        let original = "LANG=en_US.UTF-8\nLC_ALL=C\n";
        let other = "\u{a0}LANG=tr_TR.UTF-8\r\nLC_ALL\u{202f}=fr_FR.UTF-8\nLC_TIME=C\n";
        let source = format!("{other}{original}");
        fs::write(&file, &source).unwrap();
        let old = Locale::parse(&source);
        let saved = old.write_to(&file, "de_DE.UTF-8").unwrap();
        assert_eq!(saved.preference(), Some("de_DE.UTF-8"));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            format!("{other}LANG=de_DE.UTF-8\nLC_ALL=de_DE.UTF-8\n")
        );
        assert_eq!(old, Locale::parse(original));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_override_is_distinct_from_a_locale_and_never_copies_settings() {
        let dir = workspace("no-locale");
        let file = dir.join("prefs");
        let old = Locale::default();
        assert_eq!(old.preference(), None);
        assert_eq!(Locale::parse("LANG='C'").preference(), Some("C"));
        assert_eq!(
            Locale::parse("LANG=de_DE/../\nLANG='it_IT.UTF-8'").preference(),
            Some("it_IT.UTF-8")
        );
        for bad in [
            "",
            "../escape",
            "-x",
            "en_US\nOTHER=1",
            "de de",
            &"a".repeat(33),
        ] {
            assert!(old.write_to(&file, bad).is_err());
        }
        assert!(!file.exists());
        old.write_to(&file, "tr_TR.UTF-8").unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "LANG=tr_TR.UTF-8\nLC_ALL=tr_TR.UTF-8\n"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn system_language_is_live_and_never_becomes_a_user_setting() {
        let dir = workspace("language-system");
        let (system, user) = (dir.join("system"), dir.join("user"));
        let original = "LC_TIME=fr_FR.UTF-8\n";
        fs::write(&user, original).unwrap();
        let prefs = Locale::parse(original);
        assert_eq!(prefs.with_system(&system), None);
        fs::write(
            &system,
            "LANG=bad code\nLANG='tr_TR.UTF-8'\nLANG=de_DE.UTF-8\n",
        )
        .unwrap();
        assert_eq!(prefs.with_system(&system).as_deref(), Some("tr_TR.UTF-8"));
        assert_eq!(prefs.preference(), None);
        assert_eq!(fs::read_to_string(&user).unwrap(), original);
        let changed = "LANG=de_DE.UTF-8\nLC_ALL=tr_TR.UTF-8\n";
        fs::write(&system, changed).unwrap();
        assert_eq!(prefs.with_system(&system).as_deref(), Some("de_DE.UTF-8"));
        assert_eq!(
            Locale::parse("LANG=C").with_system(&system).as_deref(),
            Some("C")
        );
        let saved = prefs.write_to(&user, "en_GB.UTF-8").unwrap();
        assert_eq!(saved.with_system(&system).as_deref(), Some("en_GB.UTF-8"));
        assert_eq!(fs::read_to_string(&system).unwrap(), changed);
        assert_eq!(
            fs::read_to_string(&user).unwrap(),
            format!("{original}LANG=en_GB.UTF-8\nLC_ALL=en_GB.UTF-8\n")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unusable_system_locale_leaves_the_session_in_control() {
        let dir = workspace("language-fallback");
        let prefs = Locale::parse("LANG=unknown locale\nLC_ALL=tr_TR.UTF-8\n");
        assert_eq!(prefs.with_system(Path::new("")), None);
        assert_eq!(prefs.with_system(&dir), None);
        let file = dir.join("system");
        for bad in ["LC_ALL=C\n", "LANG=bad code\n", "\u{a0}LANG=de_AT.UTF-8\n"] {
            fs::write(&file, bad).unwrap();
            assert_eq!(prefs.with_system(&file), None);
        }
        fs::write(&file, "LANG=C\n").unwrap();
        let link = dir.join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert_eq!(prefs.with_system(&link), None);
        assert_eq!(prefs.with_system(&file).as_deref(), Some("C"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn desktop_separators_distinguish_saved_layout_and_variant() {
        let dir = workspace("keyboard-keys");
        let (file, system) = (dir.join("user"), dir.join("system"));
        let unknown = "\u{3000}kb_layout=tr\nkb_variant\u{a0}=f\n";
        let text = format!(" kb_layout = us\t\r\nkb_variant=intl\n{unknown}");
        fs::write(&file, &text).unwrap();
        let old = Keyboard::parse(&text);
        assert_eq!(old.layout(), Some("us"));
        assert_eq!(old.variant(), "intl");
        old.write_to(&file, &system, "fr", "").unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            format!("{unknown}kb_layout=fr\nkb_variant=\n")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saves_and_compares_layout_and_variant_together() {
        let dir = workspace("keys");
        let (user, system) = (dir.join("user"), dir.join("system"));
        let config = "dark=1\nkb_layout=fr\nkb_layout = us\nkb_variant=intl\n";
        fs::write(&system, config).unwrap();
        let old = Keyboard::parse(config);
        assert_eq!(old.layout(), Some("us"));
        assert_eq!(old.variant(), "intl");
        for (layout, variant) in [
            ("", "intl"),
            ("de", "--help"),
            ("tr", "f\ndark=0"),
            ("us,de", ""),
            ("fr", "invalid variant"),
            ("TR", ""),
        ] {
            assert!(old.write_to(&user, &system, layout, variant).is_err());
        }
        assert!(!user.exists());
        let tr = old.write_to(&user, &system, "tr", "").unwrap();
        assert_eq!(fs::read_to_string(&system).unwrap(), config);
        assert_eq!(
            fs::read_to_string(&user).unwrap(),
            "dark=1\nkb_layout=tr\nkb_variant=\n"
        );
        fs::write(&user, "other=keep\nkb_layout=tr\nkb_variant=\n").unwrap();
        let updated = tr.write_to(&user, &system, "tr", "f").unwrap();
        assert_eq!(updated.variant(), "f");
        assert!(tr.write_to(&user, &system, "us", "intl").is_err());
        assert_eq!(
            fs::read_to_string(&user).unwrap(),
            "other=keep\nkb_layout=tr\nkb_variant=f\n"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
