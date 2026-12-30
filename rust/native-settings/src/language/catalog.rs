//! Match the installed Settings catalog. Only offer language codes found
//! on this host. Validate a layout and variant as a pair before saving.
use crate::i18n::Language;
use crate::probe::run;
use finn_native::preferences::language::{Keyboard, Locale};

/// The hint is the native language name or keyboard sample in
/// SettingsController. Keep its original spelling across UI languages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub code: &'static str,
    pub name: &'static str,
    pub hint: &'static str,
}

const fn choice(code: &'static str, name: &'static str, hint: &'static str) -> Choice {
    Choice { code, name, hint }
}

const LANGUAGES: &[Choice] = &[
    choice("en_US.UTF-8", "English (United States)", "English (US)"),
    choice("en_GB.UTF-8", "English (United Kingdom)", "English (UK)"),
    choice("es_ES.UTF-8", "Spanish", "Español"),
    choice("fr_FR.UTF-8", "French", "Français"),
    choice("de_DE.UTF-8", "German", "Deutsch"),
    choice("it_IT.UTF-8", "Italian", "Italiano"),
    choice("pt_BR.UTF-8", "Portuguese (Brazil)", "Português (Brasil)"),
    choice("pt_PT.UTF-8", "Portuguese (Portugal)", "Português"),
    choice("nl_NL.UTF-8", "Dutch", "Nederlands"),
    choice("sv_SE.UTF-8", "Swedish", "Svenska"),
    choice("nb_NO.UTF-8", "Norwegian", "Norsk"),
    choice("da_DK.UTF-8", "Danish", "Dansk"),
    choice("fi_FI.UTF-8", "Finnish", "Suomi"),
    choice("pl_PL.UTF-8", "Polish", "Polski"),
    choice("tr_TR.UTF-8", "Turkish", "Türkçe"),
    choice("ru_RU.UTF-8", "Russian", "Русский"),
    choice("uk_UA.UTF-8", "Ukrainian", "Українська"),
    choice("ar_SA.UTF-8", "Arabic", "العربية"),
    choice("hi_IN.UTF-8", "Hindi", "हिन्दी"),
    choice("ja_JP.UTF-8", "Japanese", "日本語"),
    choice("ko_KR.UTF-8", "Korean", "한국어"),
    choice("zh_CN.UTF-8", "Chinese (Simplified)", "简体中文"),
];

const LAYOUTS: &[Choice] = &[
    choice("us", "English (US)", "QWERTY"),
    choice("gb", "English (UK)", "QWERTY (£)"),
    choice("de", "German", "QWERTZ"),
    choice("fr", "French", "AZERTY"),
    choice("es", "Spanish", "QWERTY (Ñ)"),
    choice("it", "Italian", "QWERTY"),
    choice("pt", "Portuguese", "QWERTY"),
    choice("br", "Portuguese (Brazil)", "ABNT2"),
    choice("nl", "Dutch", "QWERTY"),
    choice("se", "Swedish", "QWERTY (ÅÄÖ)"),
    choice("no", "Norwegian", "QWERTY (ÆØÅ)"),
    choice("dk", "Danish", "QWERTY (ÆØÅ)"),
    choice("fi", "Finnish", "QWERTY (ÄÖ)"),
    choice("ch", "Swiss", "QWERTZ"),
    choice("ca", "Canadian", "QWERTY"),
    choice("pl", "Polish", "QWERTY"),
    choice("tr", "Turkish", "QWERTY"),
    choice("ru", "Russian", "ЙЦУКЕН"),
    choice("ua", "Ukrainian", "ЙЦУКЕН"),
    choice("gr", "Greek", "Ελληνικά"),
    choice("ar", "Arabic", "العربية"),
    choice("il", "Hebrew", "עברית"),
    choice("in", "Indian", "InScript"),
    choice("jp", "Japanese", "JIS"),
    choice("kr", "Korean", "2-Bulsik"),
];

const VARIANTS: &[Choice] = &[
    choice("", "Standard", ""),
    choice("intl", "International (dead keys)", ""),
    choice("dvorak", "Dvorak", ""),
    choice("colemak", "Colemak", ""),
    choice("nodeadkeys", "No dead keys", ""),
    choice("mac", "Macintosh", ""),
    choice("f", "Turkish F", ""),
];

/// Describe the saved pair without probing the seat or starting XKB helpers.
pub(crate) fn keyboard_summary(layout: Option<&str>, variant: &str, labels: Language) -> String {
    let Some(layout) = layout else {
        return labels.text("No preference set").into();
    };
    // A preference written by another client need not be a short XKB code.
    let code = |s: &str| {
        (1..=24).contains(&s.len())
            && s.as_bytes()[0].is_ascii_alphanumeric()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    };
    if !code(layout) || (!variant.is_empty() && !code(variant)) {
        return labels.text("Unavailable").into();
    }
    let base = LAYOUTS
        .iter()
        .find(|item| item.code.eq_ignore_ascii_case(layout))
        .map_or_else(
            || layout.to_ascii_uppercase(),
            |item| labels.text(item.name).into(),
        );
    if variant.is_empty() {
        return base;
    }
    if variant.eq_ignore_ascii_case("f") {
        if layout.eq_ignore_ascii_case("tr") {
            return labels.text("Turkish F").into();
        }
    } else if let Some(item) = VARIANTS
        .iter()
        .find(|item| item.code.eq_ignore_ascii_case(variant))
    {
        return format!("{base} — {}", labels.text(item.name));
    }
    format!("{base} ({variant})")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Language,
    Layout,
    Variant,
}

impl Field {
    pub fn title(self) -> &'static str {
        match self {
            Self::Language => "Preferred language",
            Self::Layout => "Keyboard layout",
            Self::Variant => "Variant",
        }
    }

    fn all(self) -> &'static [Choice] {
        match self {
            Self::Language => LANGUAGES,
            Self::Layout => LAYOUTS,
            Self::Variant => VARIANTS,
        }
    }

    pub fn matches(self, code: &str, other: &str) -> bool {
        if self == Self::Language {
            fn utf8_name(code: &str) -> Option<&str> {
                let (name, encoding) = code.split_once('.')?;
                (encoding.eq_ignore_ascii_case("utf8") || encoding.eq_ignore_ascii_case("utf-8"))
                    .then_some(name)
            }
            if let (Some(a), Some(b)) = (utf8_name(code), utf8_name(other)) {
                return a.eq_ignore_ascii_case(b);
            }
        }
        code == other
    }
}

fn installed_locales(list: &str) -> Vec<Choice> {
    LANGUAGES
        .iter()
        .copied()
        .filter(|item| {
            list.lines()
                .any(|s| Field::Language.matches(item.code, s.trim()))
        })
        .collect()
}

fn languages() -> Result<Vec<Choice>, &'static str> {
    let output = run("locale", &["-a"], "Cannot list installed languages")?;
    let choices = installed_locales(&output);
    if choices.is_empty() {
        return Err("No supported languages installed");
    }
    Ok(choices)
}

fn check_keymap(layout: &str, variant: &str) -> Result<(), &'static str> {
    let keymap = run(
        "xkbcli",
        &["compile-keymap", "--layout", layout, "--variant", variant],
        "Cannot compile this layout and variant",
    )?;
    if !keymap.trim_start().starts_with("xkb_keymap {") {
        return Err("Could not verify the keymap");
    }
    Ok(())
}

// A variant name accepted for one layout can fail for another. Only
// probe known layouts and retain combinations this host can compile.
fn variants(layout: &str, mut available: impl FnMut(&str, &str) -> bool) -> Vec<Choice> {
    if !LAYOUTS.iter().any(|item| item.code == layout) || !available(layout, "") {
        return Vec::new();
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    VARIANTS
        .iter()
        .copied()
        .take_while(|_| std::time::Instant::now() < deadline)
        .filter(|item| {
            let code = item.code;
            code.is_empty() || ((code != "f" || layout == "tr") && available(layout, code))
        })
        .collect()
}

pub(super) enum KeyboardChange {
    Unchanged,
    Applied,
    Check(Keyboard),
}

pub(super) fn checked_variants(keyboard: &Keyboard) -> Vec<Choice> {
    keyboard.layout().map_or_else(Vec::new, |layout| {
        variants(layout, |map, variant| check_keymap(map, variant).is_ok())
    })
}

#[derive(Clone)]
pub struct Snapshot {
    pub(super) locale: Result<Locale, &'static str>,
    keyboard: Result<Keyboard, &'static str>,
    languages: Result<Vec<Choice>, &'static str>,
    variants: Vec<Choice>,
    xkb: bool,
}

impl Snapshot {
    pub fn load() -> Self {
        let mut data = Self {
            locale: Locale::load().map_err(|_| "Cannot read language preferences"),
            keyboard: Keyboard::load().map_err(|_| "Cannot read keyboard preferences"),
            languages: languages(),
            variants: Vec::new(),
            xkb: run("xkbcli", &["compile-keymap", "--help"], "XKB unavailable")
                .is_ok_and(|s| !s.trim().is_empty()),
        };
        if data.xkb {
            data.probe_variants();
        }
        data
    }

    fn probe_variants(&mut self) {
        self.variants = self
            .keyboard
            .as_ref()
            .map_or_else(|_| Vec::new(), checked_variants);
    }

    pub(super) fn observe_keyboard(&mut self, saved: Keyboard) -> KeyboardChange {
        let old = self.keyboard.as_ref().ok();
        if old == Some(&saved) {
            return KeyboardChange::Unchanged;
        }
        // A different variant of the same layout reuses the verified list.
        if old.and_then(Keyboard::layout) != saved.layout() {
            if self.xkb && saved.layout().is_some() {
                return KeyboardChange::Check(saved);
            }
            self.variants.clear();
        }
        self.keyboard = Ok(saved);
        KeyboardChange::Applied
    }

    pub(super) fn apply_keyboard(&mut self, saved: Keyboard, choices: Vec<Choice>) {
        self.keyboard = Ok(saved);
        self.variants = choices;
    }

    pub fn code(&self, field: Field) -> Result<Option<&str>, &'static str> {
        Ok(match field {
            Field::Language => self.locale.as_ref().map_err(|e| *e)?.preference(),
            Field::Layout => self.keyboard.as_ref().map_err(|e| *e)?.layout(),
            Field::Variant => {
                let kb = self.keyboard.as_ref().map_err(|e| *e)?;
                kb.layout().map(|_| kb.variant())
            }
        })
    }

    pub fn label(&self, field: Field, labels: Language) -> String {
        match self.code(field) {
            Ok(Some(code)) => field
                .all()
                .iter()
                .find(|item| field.matches(item.code, code))
                .map(|item| labels.text(item.name))
                .unwrap_or(code)
                .chars()
                .filter(|c| !c.is_control())
                .collect(),
            Ok(None) => labels.text("No preference set").into(),
            Err(msg) => labels.text(msg).into(),
        }
    }

    pub fn options(&self, field: Field) -> Result<&[Choice], &'static str> {
        self.code(field)?;
        if field == Field::Language {
            return self.languages.as_deref().map_err(|e| *e);
        }
        if !self.xkb {
            return Err("XKB tools unavailable");
        }
        if field == Field::Layout {
            return Ok(LAYOUTS);
        }
        let layout = self.code(Field::Layout)?.ok_or("Choose a layout first")?;
        if !LAYOUTS.iter().any(|item| item.code == layout) {
            return Err("Use full Settings for this layout");
        }
        if self.variants.is_empty() {
            return Err("No verified variants");
        }
        Ok(&self.variants)
    }

    pub fn save(&self, field: Field, choice: Choice) -> Result<Self, String> {
        if !self.options(field)?.contains(&choice) {
            return Err("Choice unavailable".into());
        }
        let code = choice.code;
        let mut next = self.clone();
        match field {
            Field::Language => {
                if !languages()?.contains(&choice) {
                    return Err("Language unavailable. Refresh and try again.".into());
                }
                let old = self.locale.as_ref().map_err(|e| *e)?;
                next.locale = Ok(old.save(code).map_err(|e| e.to_string())?);
            }
            Field::Layout | Field::Variant => {
                let old = self.keyboard.as_ref().map_err(|e| *e)?;
                let (layout, variant) = if field == Field::Layout {
                    (code, "")
                } else {
                    (old.layout().ok_or("Choose a layout first")?, code)
                };
                check_keymap(layout, variant)?;
                next.keyboard = Ok(old.save(layout, variant).map_err(|e| e.to_string())?);
                if field == Field::Layout {
                    next.probe_variants();
                }
            }
        }
        Ok(next)
    }
}

#[cfg(test)]
pub fn fixture(available: bool) -> Snapshot {
    Snapshot {
        locale: Ok(Locale::default()),
        keyboard: Ok(Keyboard::default()),
        variants: Vec::new(),
        languages: if available {
            Ok(LANGUAGES.to_vec())
        } else {
            Err("No supported languages installed")
        },
        xkb: available,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unavailable_keyboard_can_recover_without_reloading_languages() {
        let mut data = fixture(true);
        data.keyboard = Err("Cannot read keyboard preferences");
        let languages = data.options(Field::Language).unwrap().to_owned();
        assert!(matches!(
            data.observe_keyboard(Keyboard::default()),
            KeyboardChange::Applied
        ));
        assert!(matches!(
            data.observe_keyboard(Keyboard::default()),
            KeyboardChange::Unchanged
        ));
        assert_eq!(data.code(Field::Layout), Ok(None));
        assert_eq!(data.options(Field::Language).unwrap(), languages);
    }

    #[test]
    fn incompatible_keymaps_are_not_offered() {
        let tr = variants("tr", |_, v| matches!(v, "" | "intl" | "f"));
        assert_eq!(
            tr.iter().map(|c| c.code).collect::<Vec<_>>(),
            ["", "intl", "f"]
        );
        assert!(!variants("de", |_, _| true)
            .iter()
            .any(|item| item.code == "f"));
        assert!(variants("us", |_, _| false).is_empty());
        assert!(variants("unknown", |_, _| panic!("custom layout probed")).is_empty());
    }

    #[test]
    fn only_installed_utf8_locales_are_selectable() {
        let entries = installed_locales(
            "C\nPOSIX\nfr_FR\ntr_TR.utf8\nDE_de.UTF-8\nde_DE.utf8\nfr_FR.utf8@euro\n",
        );
        assert_eq!(
            entries,
            [
                choice("de_DE.UTF-8", "German", "Deutsch"),
                choice("tr_TR.UTF-8", "Turkish", "Türkçe")
            ]
        );
        assert!(installed_locales("C.UTF-8\nes_ES.iso88591").is_empty());
    }

    #[test]
    fn keyboard_summary_describes_saved_codes_without_guessing_the_active_layout() {
        use Language::{English, German, Turkish};
        for (layout, variant, labels, expected) in [
            (None, "intl", English, "No preference set"),
            (Some("us"), "", German, "Englisch (USA)"),
            (Some("US"), "DvOrAk", English, "English (US) — Dvorak"),
            (Some("de"), "nodeadkeys", German, "Deutsch — Ohne Tottasten"),
            (Some("tr"), "f", Turkish, "Türkçe F"),
            (Some("tr"), "f", German, "Türkisch F"),
            (Some("us"), "f", English, "English (US) (f)"),
            (
                Some("latam"),
                "vendor-map_2",
                English,
                "LATAM (vendor-map_2)",
            ),
            (Some("us"), "hidden\u{202e}text", English, "Unavailable"),
            (Some("de\ntr"), "", German, "Nicht verfügbar"),
            (
                Some("us"),
                "very-very-long-variant-code",
                English,
                "Unavailable",
            ),
        ] {
            assert_eq!(keyboard_summary(layout, variant, labels), expected);
        }
    }

    #[test]
    fn no_keyboard_variant_until_a_supported_layout_is_known() {
        let data = fixture(true);
        assert!(data.options(Field::Layout).is_ok());
        assert!(data.options(Field::Variant).is_err());
        assert_eq!(
            data.label(Field::Layout, Language::English),
            "No preference set"
        );
        assert_eq!(
            data.label(Field::Language, Language::English),
            "No preference set"
        );
        assert!(data
            .save(Field::Layout, choice("arbitrary", "Unknown", ""))
            .is_err());
        assert!(fixture(false).options(Field::Layout).is_err());
        assert!(fixture(false).options(Field::Language).is_err());
    }
}
