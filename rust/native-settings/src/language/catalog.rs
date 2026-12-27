//! Match the installed Settings catalog. Only offer language codes found
//! on this host. Validate a layout and variant as a pair before saving.
use crate::i18n::Language;
use crate::probe::run;
use finn_native::preferences::language::{Keyboard, Locale};

pub type Choice = (&'static str, &'static str);

const LANGUAGES: &[Choice] = &[
    ("en_US.UTF-8", "English (United States)"),
    ("en_GB.UTF-8", "English (United Kingdom)"),
    ("es_ES.UTF-8", "Spanish"),
    ("fr_FR.UTF-8", "French"),
    ("de_DE.UTF-8", "German"),
    ("it_IT.UTF-8", "Italian"),
    ("pt_BR.UTF-8", "Portuguese (Brazil)"),
    ("pt_PT.UTF-8", "Portuguese (Portugal)"),
    ("nl_NL.UTF-8", "Dutch"),
    ("sv_SE.UTF-8", "Swedish"),
    ("nb_NO.UTF-8", "Norwegian"),
    ("da_DK.UTF-8", "Danish"),
    ("fi_FI.UTF-8", "Finnish"),
    ("pl_PL.UTF-8", "Polish"),
    ("tr_TR.UTF-8", "Turkish"),
    ("ru_RU.UTF-8", "Russian"),
    ("uk_UA.UTF-8", "Ukrainian"),
    ("ar_SA.UTF-8", "Arabic"),
    ("hi_IN.UTF-8", "Hindi"),
    ("ja_JP.UTF-8", "Japanese"),
    ("ko_KR.UTF-8", "Korean"),
    ("zh_CN.UTF-8", "Chinese (Simplified)"),
];

const LAYOUTS: &[Choice] = &[
    ("us", "English (US)"),
    ("gb", "English (UK)"),
    ("de", "German"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("br", "Portuguese (Brazil)"),
    ("nl", "Dutch"),
    ("se", "Swedish"),
    ("no", "Norwegian"),
    ("dk", "Danish"),
    ("fi", "Finnish"),
    ("ch", "Swiss"),
    ("ca", "Canadian"),
    ("pl", "Polish"),
    ("tr", "Turkish"),
    ("ru", "Russian"),
    ("ua", "Ukrainian"),
    ("gr", "Greek"),
    ("ar", "Arabic"),
    ("il", "Hebrew"),
    ("in", "Indian"),
    ("jp", "Japanese"),
    ("kr", "Korean"),
];

const VARIANTS: &[Choice] = &[
    ("", "Standard"),
    ("intl", "International (dead keys)"),
    ("dvorak", "Dvorak"),
    ("colemak", "Colemak"),
    ("nodeadkeys", "No dead keys"),
    ("mac", "Macintosh"),
    ("f", "Turkish F"),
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
        .find(|(c, _)| c.eq_ignore_ascii_case(layout))
        .map_or_else(
            || layout.to_ascii_uppercase(),
            |&(_, name)| labels.text(name).into(),
        );
    if variant.is_empty() {
        return base;
    }
    if variant.eq_ignore_ascii_case("f") {
        if layout.eq_ignore_ascii_case("tr") {
            return labels.text("Turkish F").into();
        }
    } else if let Some(&(_, name)) = VARIANTS
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(variant))
    {
        return format!("{base} — {}", labels.text(name));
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
        .filter(|&(code, _)| {
            list.lines()
                .any(|s| Field::Language.matches(code, s.trim()))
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
    if !LAYOUTS.iter().any(|&(c, _)| c == layout) || !available(layout, "") {
        return Vec::new();
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    VARIANTS
        .iter()
        .copied()
        .take_while(|_| std::time::Instant::now() < deadline)
        .filter(|&(code, _)| {
            code.is_empty() || ((code != "f" || layout == "tr") && available(layout, code))
        })
        .collect()
}

#[derive(Clone)]
pub struct Snapshot {
    locale: Result<Locale, &'static str>,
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
        if let Ok(Some(layout)) = self.code(Field::Layout) {
            self.variants = variants(layout, |map, variant| check_keymap(map, variant).is_ok());
        }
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
                .find(|(c, _)| field.matches(c, code))
                .map(|&(_, name)| labels.text(name))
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
        if !LAYOUTS.iter().any(|&(c, _)| c == layout) {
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
        let code = choice.0;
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
            Err("No languages")
        },
        xkb: available,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incompatible_keymaps_are_not_offered() {
        let tr = variants("tr", |_, v| matches!(v, "" | "intl" | "f"));
        assert_eq!(
            tr.iter().map(|c| c.0).collect::<Vec<_>>(),
            ["", "intl", "f"]
        );
        assert!(!variants("de", |_, _| true).iter().any(|&(c, _)| c == "f"));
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
            [("de_DE.UTF-8", "German"), ("tr_TR.UTF-8", "Turkish")]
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
        assert!(data.save(Field::Layout, ("arbitrary", "Unknown")).is_err());
        assert!(fixture(false).options(Field::Layout).is_err());
        assert!(fixture(false).options(Field::Language).is_err());
    }
}
