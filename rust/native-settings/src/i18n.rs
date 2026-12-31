//! Localize application copy only. Page keys, protocol arguments and
//! names supplied by the machine or the user must stay unchanged.
mod messages;
use messages::LABELS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    German,
    Turkish,
}

impl Language {
    fn from_code(code: &str) -> Self {
        match code.split(['_', '-', '.', '@']).next().unwrap_or("") {
            s if s.eq_ignore_ascii_case("de") => Self::German,
            s if s.eq_ignore_ascii_case("tr") => Self::Turkish,
            _ => Self::English,
        }
    }

    pub fn session() -> Self {
        ["LANG", "LC_ALL", "LC_MESSAGES"]
            .into_iter()
            .filter_map(|name| std::env::var(name).ok())
            .find(|value| !value.is_empty())
            .map_or(Self::English, |value| Self::from_code(&value))
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn desktop(locale: &finn_native::preferences::language::Locale) -> Self {
        locale
            .configured()
            .as_deref()
            .map_or_else(Self::session, Self::from_code)
    }

    pub fn text(self, source: &str) -> &str {
        if self == Self::English {
            return source;
        }
        let Ok(index) = LABELS.binary_search_by_key(&source, |row| row.0) else {
            return source;
        };
        match self {
            Self::German => LABELS[index].1,
            Self::Turkish => LABELS[index].2,
            Self::English => source,
        }
    }

    /// Localize our action, preserving the helper or OS detail verbatim.
    pub fn failure(self, message: &str) -> String {
        if let Some((action, detail)) = message.split_once(" — ") {
            // The SDK reports these conflicts locally. Keep the retry
            // instruction visible even in the narrow status area.
            if action == "Cannot save appearance"
                && self != Self::English
                && matches!(
                    detail,
                    "Schedule changed. Refresh and try again."
                        | "Wallpaper changed. Refresh and try again."
                        | "Picture changed. Refresh and try again."
                        | "Cannot create wallpaper library."
                        | "Wallpaper name unavailable."
                )
            {
                return self.text(detail).to_owned();
            }
            if matches!(
                action,
                "Cannot save appearance"
                    | "Cannot open Settings"
                    | "Cannot read schedules"
                    | "Cannot open FinnIntelligence"
                    | "Cannot check FinnIntelligence"
            ) {
                return format!("{} — {detail}", self.text(action));
            }
        } else if matches!(
            message,
            "Session request interrupted"
                | "Schedule read interrupted"
                | "FinnIntelligence unavailable"
                | "Could not change the saved network."
                | "Could not change the VPN connection."
                | "Could not change the Wi-Fi connection."
                | "Browser unavailable"
                | "Could not open the sign-in page."
                | "Sign-in status changed. Refresh to check."
                | "NetworkManager unavailable"
                | "Invalid connection details"
                | "Device query timed out"
                | "Invalid device response"
                | "Connection change unconfirmed. Refresh to check."
                | "Connection changed. Refresh to check."
                | "Change unconfirmed. Refresh to check."
        ) {
            return self.text(message).to_owned();
        }
        message.to_owned()
    }

    /// Visible percentages only. Stored values and commands use their
    /// documented wire formats regardless of the display language.
    pub fn percent(self, value: impl std::fmt::Display) -> String {
        match self {
            Self::English => format!("{value}%"),
            Self::German => format!("{value}\u{a0}%"),
            Self::Turkish => format!("%{value}"),
        }
    }

    // Apply the decimal separator only to the generated capacity labels.
    // Processor names and OS versions may contain unrelated periods.
    pub fn capacity(self, detail: &str) -> String {
        let number = |value: &str| {
            if self != Self::English && (value.ends_with(" GiB") || value.ends_with(" TiB")) {
                return value.replace('.', ",");
            }
            value.to_owned()
        };
        for (suffix, format) in [(" available", "%1 available"), (" free", "%1 free")] {
            if let Some(value) = detail.strip_suffix(suffix) {
                return self.text(format).replace("%1", &number(value));
            }
        }
        number(detail)
    }

    /// Return the source caption so a result found by its English name
    /// can still be displayed in the session language.
    pub fn setting(self, key: &str, query: &str) -> Option<&'static str> {
        // Prefix checks run for every result on every paint. Compare
        // only the needed characters, without allocating folded captions.
        let starts = |s: &str| Match::Prefix.accepts(s, query);
        // The privacy shortcut leads to General. Show the actual control
        // name under the result so the next step is clear.
        #[cfg(feature = "sdk-preferences")]
        if key == "general" && (starts("Privacy") || starts(self.text("Privacy"))) {
            return Some("Security");
        }
        // Accept the full Settings labels as aliases. A partial match
        // like "layout" should still open the overview.
        #[cfg(feature = "sdk-preferences")]
        if key == "language"
            && ["Layout test", "Type to test", "Test keyboard layout"]
                .iter()
                .any(|name| exact_label(name, query) || exact_label(self.text(name), query))
        {
            return Some(super::language::SAMPLE_HINT);
        }
        Self::terms(key)
            .iter()
            .copied()
            .find(|term| starts(term) || self != Self::English && starts(self.text(term)))
    }

    pub(super) fn terms(key: &str) -> &'static [&'static str] {
        match key {
            "sound" => &[
                "Output device",
                "Output volume",
                "Mute",
                "Alert sound",
                "Alert volume",
                #[cfg(feature = "sdk-preferences")]
                "Play sound on startup",
                "Play UI sound effects",
                #[cfg(feature = "sdk-preferences")]
                "Play feedback when volume is changed",
            ],
            "displays" => &[
                "Brightness",
                "Size of text and apps",
                "Screen zoom",
                "Display mode",
                "Resolution",
                "Refresh rate",
            ],
            "appearance" => &[
                "Color scheme",
                "Light",
                "Dark",
                "High contrast",
                "Wallpaper",
                "Motion",
                "Accent color",
                "Eye Care",
                #[cfg(feature = "sdk-preferences")]
                "Schedule Dark Mode",
                #[cfg(feature = "sdk-preferences")]
                "Schedule Eye Care",
                #[cfg(feature = "sdk-preferences")]
                "Dim wallpaper in Dark Mode",
            ],
            "about" => &["Storage", "Memory", "About this device"],
            "power" => &["Battery", "Battery level"],
            "users" => &["Avatar color", "Accounts", "Filter accounts"],
            #[cfg(not(feature = "sdk-preferences"))]
            "network" => &["Active interface", "Active IPv4 address"],
            #[cfg(feature = "sdk-preferences")]
            "network" => &[
                "Active interface",
                "Active IPv4 address",
                "Network Details",
                "Handshake",
                "Nearby sharing",
                "Quick Share",
                "AirDrop",
                "LocalSend",
                "Apple Wi-Fi",
                "Wi-Fi driver",
                "Firmware files",
                "DNS",
                "VPN",
                "Proxy",
                "Ethernet",
                "WireGuard file",
                "Import",
            ],
            #[cfg(feature = "sdk-preferences")]
            "wifi" => &[
                "Saved networks",
                "Wi-Fi devices",
                "SSID",
                "Metered network",
                "Hidden network",
            ],
            #[cfg(feature = "sdk-preferences")]
            "general" => &[
                "Device name",
                "Hostname",
                "Current hostname",
                "Static hostname",
                "Operating system",
                "Kernel",
                "Uptime",
                "Load average",
                "Security",
                "Auto-lock after inactivity",
                "Lock screen wallpaper",
            ],
            #[cfg(not(feature = "sdk-preferences"))]
            "general" => &["Device name", "Hostname"],
            "deepsystem" => &["Assistant", "On-device models", "API providers", "Profile"],
            "mouse" => &[
                #[cfg(feature = "sdk-preferences")]
                "Pointer size",
                "Mouse speed",
                "Natural scrolling",
                "Trackpad speed",
                "Two-finger scroll speed",
                "Wheel scroll speed",
                "Tap to click",
            ],
            "language" => &[
                "System language",
                "Preferred language",
                "Keyboard layout",
                "Variant",
                "Keyboard brightness",
                #[cfg(feature = "sdk-preferences")]
                super::language::SAMPLE_HINT,
            ],
            _ => &[],
        }
    }
}

pub fn normalized(text: &str) -> String {
    folded(text).collect()
}

// Only the Latin combinations in our translated captions and language
// hints. Keep all other marks intact, including those in non-Latin names.
fn joined(letter: char, mark: char) -> Option<char> {
    Some(match (letter, mark) {
        ('i', '\u{307}') => 'i',
        ('a', '\u{302}') => 'â',
        ('a', '\u{308}') => 'ä',
        ('o', '\u{308}') => 'ö',
        ('u', '\u{308}') => 'ü',
        ('c', '\u{327}') => 'ç',
        ('s', '\u{327}') => 'ş',
        ('g', '\u{306}') => 'ğ',
        ('n', '\u{303}') => 'ñ',
        ('e', '\u{302}') => 'ê',
        ('a', '\u{30a}') => 'å',
        _ => return None,
    })
}

fn folded(text: &str) -> impl Iterator<Item = char> + '_ {
    // Turkish dotted capital I lowercases to i + combining dot in Unicode.
    // Keep both physical keyboard spellings searchable.
    let mut letters = text.chars().flat_map(char::to_lowercase).peekable();
    std::iter::from_fn(move || loop {
        let c = match letters.next()? {
            '-' | ' ' | '&' => continue,
            'ı' => 'i',
            letter => letter,
        };
        if let Some(letter) = letters.peek().and_then(|&next| joined(c, next)) {
            letters.next();
            return Some(letter);
        }
        return Some(c);
    })
}

// Derive alternate spellings only for matching display text. Never
// transform what the user typed, a selected code or a stored value.
fn spelling(text: &str, umlaut_e: bool) -> impl Iterator<Item = char> + '_ {
    folded(text).flat_map(move |letter| {
        let e = umlaut_e.then_some('e');
        let (base, extra) = match letter {
            'ä' => ('a', e),
            'ö' => ('o', e),
            'ü' => ('u', e),
            'ß' => ('s', Some('s')),
            'ç' => ('c', None),
            'ğ' => ('g', None),
            'ş' => ('s', None),
            'ñ' => ('n', None),
            'ê' => ('e', None),
            'å' | 'â' => ('a', None),
            'æ' => ('a', Some('e')),
            'ø' => ('o', None),
            other => (other, None),
        };
        std::iter::once(base).chain(extra)
    })
}

enum Match {
    Contains,
    Prefix,
    Exact,
}

impl Match {
    fn test(&self, mut letters: impl Iterator<Item = char>, query: &str) -> bool {
        match self {
            Self::Contains => letters.collect::<String>().contains(query),
            Self::Prefix => query.chars().all(|c| letters.next() == Some(c)),
            Self::Exact => letters.eq(query.chars()),
        }
    }

    fn accepts(&self, label: &str, query: &str) -> bool {
        self.test(folded(label), query)
            || (query.len() > 1
                && query.is_ascii()
                && !label.is_ascii()
                && (self.test(spelling(label, false), query)
                    || self.test(spelling(label, true), query)))
    }
}

pub fn matches_label(label: &str, query: &str) -> bool {
    Match::Contains.accepts(label, query)
}

pub(super) fn exact_label(label: &str, query: &str) -> bool {
    Match::Exact.accepts(label, query)
}

/// Fit a translated control name without moving its input area. Prefer
/// an intact phrase, then split on a space or keep a hyphen on line one.
pub fn lines<'a>(
    frame: &finn_native::Frame,
    text: &'a str,
    size: f32,
    width: f32,
) -> (&'a str, Option<&'a str>) {
    try_lines(frame, text, size, width).unwrap_or((text, None))
}

pub(super) fn try_lines<'a>(
    frame: &finn_native::Frame,
    text: &'a str,
    size: f32,
    width: f32,
) -> Option<(&'a str, Option<&'a str>)> {
    if frame.measure(text, size) <= width {
        return Some((text, None));
    }
    text.match_indices([' ', '-'])
        .map(|(at, _)| text.split_at(at + 1))
        .map(|(left, right)| (left.trim_end(), right.trim_start()))
        .filter(|(left, right)| !left.is_empty() && !right.is_empty())
        .map(|(a, b)| (a, b, frame.measure(a, size).max(frame.measure(b, size))))
        .filter(|(_, _, w)| *w <= width)
        .min_by(|a, b| a.2.total_cmp(&b.2))
        .map(|(left, right, _)| (left, Some(right)))
}

/// The Settings reference uses whole logical baselines. The SDK places
/// text by the center of the capitals in Fixel Display (700 units per
/// 1,000). Round the offset alone so a scrolling row still moves smoothly.
pub(super) fn label_center(y: f32, size: f32) -> f32 {
    let half_cap = size * 0.35;
    y + (half_cap.round() - half_cap)
}

/// Use at most two lines inside a fixed-height row. Short translations
/// keep the same baseline as the original single-line label.
pub fn wrapped(
    frame: &mut finn_native::Frame,
    text: &str,
    x: f32,
    y: f32,
    size: f32,
    width: f32,
    color: finn_native::tokens::Pair,
) {
    let (first, second) = lines(frame, text, size, width);
    if let Some(second) = second {
        let shift = (size + 2.) * 0.5;
        frame.label(first, x, y - shift, size, width, color);
        frame.label(second, x, y + shift, size, width, color);
    } else {
        frame.label(first, x, y, size, width, color);
    }
}

/// Align the titles of adjacent switches, including a row whose
/// description still fits on one line in the compact layout.
#[cfg(feature = "sdk-preferences")]
pub fn switch_sizes(frame: &finn_native::Frame, width: f32, labels: &[(&str, &str)]) -> (f32, f32) {
    use finn_native::tokens::{BODY, LABEL, LABEL_SM};
    let (title, detail) = if labels
        .iter()
        .all(|&(_, text)| frame.measure(text, LABEL) <= width)
    {
        (BODY, LABEL)
    } else {
        (LABEL, LABEL_SM)
    };
    // The long German wallpaper title needs the small label at 360 px.
    if labels
        .iter()
        .all(|&(text, _)| frame.measure(text, title) <= width)
    {
        (title, detail)
    } else {
        (LABEL_SM, detail)
    }
}

/// Draw the copy inside the same row as the switch, clear of its knob.
#[cfg(feature = "sdk-preferences")]
pub fn switch_labels(
    frame: &mut finn_native::Frame,
    row: finn_native::Area,
    title: &str,
    detail: &str,
    sizes: (f32, f32),
) {
    use finn_native::tokens::*;
    let finn_native::Area(x, top, w, h) = row;
    let (x, y, width) = (x + SP_3, top + h * 0.5, w - 86.);
    let (title_size, size) = sizes;
    let (first, last) = lines(frame, detail, size, width);
    if let Some(second) = last {
        frame.label(title, x, y - 14., title_size, width, WINDOW_INK);
        frame.label(first, x, y, size, width, WINDOW_CAPTION);
        frame.label(second, x, y + 13., size, width, WINDOW_CAPTION);
    } else {
        frame.label(title, x, y - 9., title_size, width, WINDOW_INK);
        frame.label(first, x, y + 9., size, width, WINDOW_CAPTION);
    }
}

/// Preserve all components of a reviewed path, splitting only between
/// graphemes. Prefer a nearby slash or space to a mid-word break.
#[cfg(feature = "sdk-preferences")]
pub fn path_lines<'a>(f: &finn_native::Frame, text: &'a str, width: f32) -> Vec<&'a str> {
    use finn_native::tokens::LABEL;
    let mut rest = text;
    let mut lines = Vec::new();
    while !rest.is_empty() {
        let stops: Vec<_> = finn_native::grapheme::boundaries(rest).skip(1).collect();
        let count = stops.partition_point(|&n| f.measure(&rest[..n], LABEL) <= width);
        let mut end = stops[count.saturating_sub(1)];
        if end != rest.len() {
            if let Some(&at) = stops[count * 3 / 4..count]
                .iter()
                .rev()
                .find(|&&at| rest[..at].ends_with(['/', ' ']))
            {
                end = at;
            }
        }
        let (line, tail) = rest.split_at(end);
        lines.push(line);
        rest = tail;
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PAGES;

    #[test]
    fn settings_labels_keep_the_reference_baseline_while_scrolling() {
        use finn_native::{tokens::*, Renderer, Theme};
        let mut renderer = Renderer::new().unwrap();
        for (size, center, baseline) in [(SECTION, 43., 49), (BODY, 18., 23), (LABEL, 16., 20)] {
            let y = label_center(center, size);
            assert_eq!(label_center(center + 0.25, size), y + 0.25);
            for scale in [1, 2] {
                let mut frame = renderer
                    .frame(80, 128, scale as f32, Theme::default())
                    .unwrap();
                frame.label("H", 1., y, size, 32., WINDOW_INK);
                // The flat feet of H end on the baseline. Check the bundled
                // face with the same renderer the window uses.
                let coverage = |row| -> [u8; 80] {
                    std::array::from_fn(|x| frame.pixels.pixel(x as u32, row).unwrap().alpha())
                };
                let bottom = baseline * scale;
                assert_ne!(coverage(bottom - 1), [0; 80]);
                assert_eq!(coverage(bottom - 1), coverage(bottom - 2));
                assert_eq!(coverage(bottom), [0; 80]);
            }
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn appearance_switches_fit_above_their_footers() {
        use finn_native::{tokens::*, Renderer, Theme};
        let mut renderer = Renderer::new().unwrap();
        for (width, scale) in [(360., 1.), (360., 2.), (404., 1.25), (550., 1.)] {
            let frame = renderer
                .frame(
                    (width * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            let available = width - SP_6 - 86.;
            for lang in [Language::English, Language::German, Language::Turkish] {
                for (label, source) in [
                    ("Eye Care", "Give the screen a warmer tint."),
                    (
                        "Dim wallpaper in Dark Mode",
                        "The wallpaper follows the appearance of the system.",
                    ),
                ] {
                    let title = lang.text(label);
                    let detail = lang.text(source);
                    if lang != Language::English {
                        assert_ne!(detail, source);
                    }
                    let (title_size, size) = switch_sizes(&frame, available, &[(title, detail)]);
                    assert!(frame.measure(title, title_size) <= available);
                    let (first, second) = lines(&frame, detail, size, available);
                    assert!(frame.measure(first, size) <= available);
                    if let Some(last) = second {
                        assert!(frame.measure(last, size) <= available);
                        assert_eq!(format!("{first} {last}"), detail);
                    }
                    if width == 550. {
                        assert_eq!((title_size, size), (BODY, LABEL));
                        assert!(second.is_none());
                    }
                }
            }
        }
    }

    #[test]
    fn regional_codes_use_existing_finnui_titles_and_unknown_languages_fall_back() {
        for (code, expected) in [
            ("de_DE.UTF-8", "Einstellungen"),
            ("de_AT@euro", "Einstellungen"),
            ("tr-TR", "Ayarlar"),
            ("TR_tr.utf8", "Ayarlar"),
            ("C", "Settings"),
            ("fr_FR", "Settings"),
            ("trick", "Settings"),
        ] {
            assert_eq!(Language::from_code(code).text("Settings"), expected);
        }
        assert_eq!(Language::German.text("Unknown message"), "Unknown message");
        assert_eq!(Language::German.capacity("8 GiB free"), "8 GiB frei");
        assert_eq!(Language::Turkish.capacity("1 GiB available"), "1 GiB boş");
        assert_eq!(
            Language::English.capacity("2 GiB available"),
            "2 GiB available"
        );
    }

    #[test]
    fn only_the_failure_heading_is_translated() {
        assert_eq!(
            Language::German.failure("Cannot open Settings — Display — Profile"),
            "Einstellungen konnten nicht geöffnet werden — Display — Profile"
        );
        assert_eq!(
            Language::Turkish.failure("Session request interrupted"),
            "Oturum isteği kesildi"
        );
        assert_eq!(
            Language::German.failure("Unknown — Power"),
            "Unknown — Power"
        );
        assert_eq!(Language::German.failure("Power"), "Power");
        for message in [
            "Could not change the saved network.",
            "Could not change the Wi-Fi connection.",
            "Could not change the VPN connection.",
            "Browser unavailable",
            "Could not open the sign-in page.",
            "Sign-in status changed. Refresh to check.",
            "NetworkManager unavailable",
            "Invalid connection details",
            "Device query timed out",
            "Invalid device response",
            "Connection change unconfirmed. Refresh to check.",
            "Connection changed. Refresh to check.",
            "Change unconfirmed. Refresh to check.",
        ] {
            for language in [Language::German, Language::Turkish] {
                assert_ne!(language.failure(message), message);
                assert_eq!(language.failure(message), language.text(message));
            }
        }
        let conflict = "Cannot save appearance — Wallpaper changed. Refresh and try again.";
        assert_eq!(Language::English.failure(conflict), conflict);
        assert!(Language::German.failure(conflict).contains("Aktualisieren"));
        assert!(Language::Turkish.failure(conflict).contains("Yenileyip"));
    }

    #[test]
    fn storage_and_ram_use_the_same_localized_capacity_format() {
        assert_eq!(Language::Turkish.text("Storage"), "Depolama");
        assert_ne!(
            Language::Turkish.text("Storage"),
            Language::Turkish.text("Memory")
        );
        assert_eq!(
            Language::German.capacity("16.5 GiB available"),
            "16,5 GiB verfügbar"
        );
        assert_eq!(Language::Turkish.capacity("31.5 GiB"), "31,5 GiB");
        assert_eq!(Language::German.capacity("1.2 TiB free"), "1,2 TiB frei");
        assert_eq!(Language::English.capacity("1.2 TiB free"), "1.2 TiB free");
        assert_eq!(Language::Turkish.capacity("840 MiB"), "840 MiB");
    }

    #[test]
    fn search_keeps_explicit_accents_and_non_latin_marks() {
        assert!(matches_label("Größe", "groesse"));
        assert!(matches_label("QWERTY (ÆØÅ)", "aeoa"));
        assert_eq!(normalized("a\u{307}"), "a\u{307}");
        assert_eq!(normalized("I\u{307}zmir"), "izmir");
        assert!(matches_label("Gro\u{308}ße", "grosse"));
        assert!(!matches_label("Türkçe", "u"));
        assert!(!matches_label("Fur", "für"));
        assert!(!matches_label("Ağ", "äğ"));
        assert_eq!(normalized("Українська"), "українська");
        assert_eq!(normalized("हिन्दी"), "हिन्दी");
        assert_eq!(normalized("العَرَبِيَّة"), "العَرَبِيَّة");
        assert_eq!(normalized("e\u{301}"), "e\u{301}");
        assert!(!Match::Prefix.accepts("Klavye düzeni", "duzeni"));
        assert!(Match::Prefix.accepts("Klavye düzeni", "klavyeduz"));
    }

    #[test]
    fn catalogs_are_sorted_complete_and_searchable() {
        assert!(LABELS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for &(source, german, turkish) in LABELS {
            assert!(!german.is_empty() && !turkish.is_empty());
            assert_eq!(Language::German.text(source), german);
            assert_eq!(Language::Turkish.text(source), turkish);
        }
        for (id, &(label, ..)) in PAGES.iter().enumerate() {
            assert!(LABELS.iter().any(|row| row.0 == label), "{label}");
            for lang in [Language::German, Language::Turkish] {
                assert!(crate::sidebar::filter(lang.text(label), lang)
                    .pages
                    .contains(&id));
            }
        }
        assert_eq!(Language::German.text("Copy details"), "Details kopieren");
        assert_eq!(
            Language::Turkish.text("Copy details"),
            "Ayrıntıları kopyala"
        );
        assert_eq!(normalized("DİL ve KLAVYE"), normalized("Dil ve Klavye"));
        assert_eq!(normalized("HAKKINDA"), normalized("Hakkında"));
        assert_eq!(normalized("Wi-Fi"), "wifi");
    }

    #[test]
    fn turkish_network_labels_leave_matching_profile_names_alone() {
        use crate::details::Cell;

        for key in ["Hardware", "Applying…"] {
            assert_ne!(Cell::Label(key).render(Language::Turkish), key);
            assert_eq!(Cell::Literal(key.into()).render(Language::Turkish), key);
        }
        assert_eq!(Language::German.text("Hardware"), "Hardware");
    }

    #[test]
    fn privacy_search_names_the_available_security_button() {
        use Language::{English, German, Turkish};
        for (language, query) in [
            (English, "Privacy"),
            (German, "Datenschutz"),
            (Turkish, "GİZLİLİK"),
            (Turkish, "privac"),
        ] {
            let results = crate::sidebar::filter(query, language);
            if cfg!(feature = "sdk-preferences") {
                assert_eq!(results.pages, [crate::GENERAL], "{query}");
                assert_eq!(results.captions[crate::GENERAL], Some("Security"));
            } else {
                assert!(results.pages.is_empty(), "{query}");
            }
        }
    }

    #[test]
    fn every_setting_caption_is_localized_and_routes_in_all_three_languages() {
        for (id, &(_, key, ..)) in PAGES.iter().enumerate() {
            for &term in Language::terms(key) {
                assert!(LABELS.iter().any(|row| row.0 == term), "{term}");
                for lang in [Language::English, Language::German, Language::Turkish] {
                    for query in [term, lang.text(term)] {
                        let results = crate::sidebar::filter(query, lang);
                        assert!(results.pages.contains(&id), "{query} missing {key}");
                        assert_eq!(results.pages.iter().filter(|&&page| page == id).count(), 1);
                    }
                }
            }
        }
    }
}
