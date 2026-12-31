//! Reveal whole rows for keyboard navigation. A touchpad can stop
//! between rows without moving the search field or detail pane.
use super::{
    i18n::{exact_label, label_center, matches_label, normalized, Language},
    is_native, ABOUT, GENERAL, PAGES,
};
use finn_native::{tokens::*, window::Action, Area, Frame};

const TOP: f32 = 114.;
pub(super) const HEIGHT: f32 = 36.;
const STEP: f32 = HEIGHT + 5.;
const LEADING: f32 = BODY + 2.;

pub struct Results {
    pub pages: Vec<usize>,
    pub captions: [Option<&'static str>; PAGES.len()],
}

#[cfg(feature = "sdk-preferences")]
impl Results {
    // Only navigate to an existing editor. A query never identifies a
    // device or file, sets a preference or invokes a confirmation.
    pub(super) fn editor(&self, page: usize) -> Option<usize> {
        use super::{network, proxy, schedules, security, wallpaper, APPEARANCE, NETWORK};
        match (page, self.captions.get(page).copied().flatten()?) {
            (super::DISPLAY, "Size of text and apps" | "Screen zoom") => Some(super::scale::OPEN),
            (super::DISPLAY, "Display mode" | "Resolution" | "Refresh rate") => {
                Some(super::modes::OPEN)
            }
            (super::DISPLAY, "Brightness") | (super::LANGUAGE, "Keyboard brightness") => {
                Some(super::brightness::OPEN)
            }
            (super::LANGUAGE, caption) => super::language::editor_for(caption),
            (super::WIFI, "Saved networks") => Some(network::SAVED),
            (NETWORK, "Network Details") => Some(network::DETAILS),
            (NETWORK, "Handshake" | "Nearby sharing" | "Quick Share" | "AirDrop" | "LocalSend") => {
                Some(network::sharing::OPEN)
            }
            (NETWORK, "Proxy") => Some(proxy::OPEN),
            (NETWORK, "VPN") => Some(network::VPN),
            (super::SOUND, "Output device") => Some(super::sound::SELECT),
            (super::SOUND, "Output volume") => Some(super::sound::LEVEL),
            (super::MOUSE, "Pointer size") => Some(super::mouse::SIZE),
            (APPEARANCE, "Wallpaper" | "Dim wallpaper in Dark Mode") => Some(wallpaper::OPEN),
            (APPEARANCE, "Eye Care" | "Schedule Eye Care" | "Schedule Dark Mode") => {
                Some(schedules::OPEN)
            }
            (GENERAL, "Hostname" | "Current hostname" | "Static hostname") => {
                Some(super::hostname::OPEN)
            }
            (GENERAL, "Operating system" | "Kernel" | "Uptime" | "Load average") => {
                Some(super::general::system::OPEN)
            }
            (super::USERS, "Filter accounts") => Some(super::users::directory::FILTER),
            (GENERAL, "Security" | "Auto-lock after inactivity" | "Lock screen wallpaper") => {
                Some(security::OPEN)
            }
            _ => None,
        }
    }
}

// Route using only static labels. In particular, searching never reads
// account names, paired devices or network profiles.
pub fn filter(text: &str, labels: Language) -> Results {
    let mut results = Results {
        pages: Vec::with_capacity(PAGES.len()),
        captions: [None; PAGES.len()],
    };
    let text = text.trim();
    let query = normalized(text);
    let multi = query.chars().nth(1).is_some();
    for (id, &(label, key, ..)) in PAGES.iter().enumerate() {
        let listed = id <= ABOUT || cfg!(feature = "sdk-preferences") && is_native(id);
        // Single characters only search visible page titles. A literal
        // separator (as in Wi-Fi) would otherwise match every page.
        if !multi && !listed {
            continue;
        }
        let title = labels.text(label);
        if query.is_empty() {
            if text.is_empty() || label.contains(text) || title.contains(text) {
                results.pages.push(id);
            }
            continue;
        }
        if matches_label(label, &query)
            || title != label && matches_label(title, &query)
            || multi && key.contains(&query)
        {
            results.pages.push(id);
            continue;
        }
        if !multi {
            continue;
        }
        if let Some(caption) = labels.setting(key, &query) {
            results.captions[id] = Some(caption);
            results.pages.push(id);
            continue;
        }
        let related = match key {
            "wifi" => "wireless wlan saved ssid",
            "bluetooth" => "paired headphones",
            "sound" => "volume audio mute speaker",
            "network" => "ethernet interface activeinterface activeipv4address ipaddress proxy http https socks5 vpn wireguard import dns ipv4 ipv6",
            "appearance" => "theme dark darkmode light lightmode color colour accent motion schedule eyecare wallpaper background contrast highcontrast accessibility",
            "displays" => "screen resolution brightness scale zoom screenzoom sizeoftextandapps refresh rate mode",
            "about" => "storage memory ram cpu gpu system",
            #[cfg(feature = "sdk-preferences")]
            "general" => "hostname device security autolock lockscreen inactivity",
            #[cfg(not(feature = "sdk-preferences"))]
            "general" => "hostname device",
            "power" => "battery charging energy",
            "users" => "accounts profile avatar avatarcolor avatarcolour filteraccounts username",
            "deepsystem" => "assistant profile models ondevice providers api apiproviders",
            "compat" => "runtime windows linux android wine flatpak macos darwin openharmony appimage xwayland",
            "language" => "layout region locale variant",
            "mouse" => "pointer trackpad",
            _ => "",
        };
        if related.split_whitespace().any(|s| s.starts_with(&query)) {
            results.pages.push(id);
        }
    }
    // "Hintergrundbild" names the wallpaper and also starts the German
    // label for the lock screen. Put full names above partial matches
    // while preserving sidebar order among results of equal rank.
    if multi && results.pages.len() > 1 {
        let exact = |name| exact_label(name, &query) || exact_label(labels.text(name), &query);
        results.pages.sort_by_key(|&id| {
            let (title, key, ..) = PAGES[id];
            if key == query || exact(title) {
                0
            } else if results.captions[id].is_some_and(exact) {
                1
            } else {
                2
            }
        });
    }
    results
}

// Only static, translated phrases reach the sidebar. Keep their original
// word and hyphen boundaries even when a search result needs a third line.
#[derive(Default)]
struct Lines {
    text: [&'static str; 3],
    size: f32,
}

impl Lines {
    fn fit(f: &Frame, text: &'static str, width: f32, caption: bool) -> Self {
        let sizes = if caption {
            [LABEL, LABEL_SM]
        } else {
            [BODY, LABEL]
        };
        for size in sizes {
            if let Some((a, b)) = super::i18n::try_lines(f, text, size, width) {
                return Self {
                    text: [a, b.unwrap_or_default(), ""],
                    size,
                };
            }
            if caption {
                // Use the longest prefix that leaves a two-line suffix.
                for (at, _) in text.rmatch_indices([' ', '-']) {
                    let (first, rest) = text.split_at(at + 1);
                    let first = first.trim_end();
                    if first.is_empty() || f.measure(first, size) > width {
                        continue;
                    }
                    if let Some((b, Some(c))) =
                        super::i18n::try_lines(f, rest.trim_start(), size, width)
                    {
                        return Self {
                            text: [first, b, c],
                            size,
                        };
                    }
                }
            }
        }
        // Future unbreakable translations still get the SDK ellipsis.
        Self {
            text: [text, "", ""],
            size: sizes[1],
        }
    }

    fn count(&self) -> usize {
        self.text.iter().take_while(|line| !line.is_empty()).count()
    }
}

#[derive(Default)]
struct RowText {
    source: (&'static str, Option<&'static str>),
    width: f32,
    title: Lines,
    caption: Lines,
}

impl RowText {
    fn height(&self) -> f32 {
        HEIGHT + (self.title.count() + self.caption.count()).saturating_sub(2) as f32 * LEADING
    }

    fn paint(&self, f: &mut Frame, top: f32) {
        let count = self.title.count() + self.caption.count();
        let mut y = top + (self.height() - count.saturating_sub(1) as f32 * LEADING) * 0.5;
        for (lines, ink) in [(&self.title, WINDOW_INK), (&self.caption, WINDOW_CAPTION)] {
            for text in &lines.text[..lines.count()] {
                f.label(
                    text,
                    53.,
                    label_center(y, lines.size),
                    lines.size,
                    self.width,
                    ink,
                );
                y += LEADING;
            }
        }
    }
}

pub struct Row {
    pub id: usize,
    pub area: Area,
    pub hit: Area,
}

#[derive(Default)]
pub struct Sidebar {
    rows: Vec<usize>,
    text: [RowText; PAGES.len()],
    offset: f32,
    grouped: bool,
    bounds: Option<Area>,
    selected: Option<usize>,
}

impl Sidebar {
    pub fn measure(&mut self, f: &Frame, labels: Language, results: &Results, width: f32) {
        // Scrolling and hover redraw the same labels many times. Shape
        // line breaks again only when a translation, match or width changes.
        for &id in &results.pages {
            let title = labels.text(PAGES[id].0);
            let caption = results.captions[id].map(|text| labels.text(text));
            let source = (title, caption);
            let old = &mut self.text[id];
            if old.source != source || old.width != width {
                let next = RowText {
                    source,
                    width,
                    title: Lines::fit(f, title, width, false),
                    caption: caption
                        .map(|s| Lines::fit(f, s, width, true))
                        .unwrap_or_default(),
                };
                if old.height() != next.height() {
                    self.offset = 0.;
                }
                *old = next;
            }
        }
    }

    pub fn paint_text(&self, f: &mut Frame, id: usize, y: f32) {
        self.text[id].paint(f, y);
    }

    pub fn hide(&mut self) {
        self.bounds = None;
    }

    fn positions(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        self.rows.iter().copied().scan(TOP, move |next, id| {
            if *next > TOP && self.grouped && matches!(id, GENERAL | ABOUT) {
                *next += 15.;
            }
            let y = *next;
            *next += STEP + self.text[id].height() - HEIGHT;
            Some((id, y))
        })
    }

    fn bottom(&self) -> f32 {
        let available = self.bounds.map_or(0., |a| a.1 + a.3 - SP_2);
        // Keep the original whole-row layout at the top. The first
        // hidden badge enters gradually as the content moves.
        self.positions()
            .find(|&(id, y)| y + self.text[id].height() > available)
            .map_or(available, |(_, y)| y.min(available))
    }

    fn limit(&self) -> f32 {
        self.positions().last().map_or(0., |(id, y)| {
            (y + self.text[id].height() - self.bottom()).max(0.)
        })
    }

    // Keep the starting row and the destination in one viewport.
    // Count the actual heights of wrapped captions and section gaps.
    pub fn page(&self, pages: &[usize], id: usize, down: bool) -> Option<usize> {
        let index = pages.iter().position(|&page| page == id)?;
        let adjacent = if down {
            pages.get(index + 1)
        } else {
            pages[..index].last()
        };
        let Some(&next) = adjacent else {
            return Some(id);
        };
        // A new search can arrive in the same batch as the key. Take
        // one step through the new results until they have been measured.
        if self.rows != pages || self.bounds.is_none() {
            return Some(next);
        }
        let height = self.bottom() - TOP;
        let (_, top) = self.positions().nth(index)?;
        let target = if down {
            self.positions()
                .skip(index + 1)
                .take_while(|&(row, y)| y + self.text[row].height() <= top + height)
                .last()
        } else {
            let first = top + self.text[id].height() - height;
            self.positions().take(index).find(|&(_, y)| y >= first)
        };
        Some(target.map_or(next, |(row, _)| row))
    }

    pub fn layout(
        &mut self,
        rows: Vec<usize>,
        grouped: bool,
        w: f32,
        h: f32,
        selected: usize,
        focus: Action,
    ) {
        let changed = rows != self.rows || self.grouped != grouped;
        if changed {
            self.offset = 0.;
            self.rows = rows;
            self.grouped = grouped;
        }
        // Like FinnApplicationWindow, reveal selection when the page or
        // viewport changes. Doing this on every paint would undo scrolling.
        let reveal = changed
            || self.selected != Some(selected)
            || self.bounds.is_none_or(|area| area.3 != h - 54.);
        self.selected = Some(selected);
        self.bounds = Some(Area(0., 54., w, h - 54.));
        self.offset = self.offset.min(self.limit());
        // Arrow keys can be exploring a different destination. Never
        // move actual keyboard focus just to show the selected page.
        let target = match focus {
            Action::Control(id) if self.rows.contains(&id) => id,
            _ if reveal && grouped => selected,
            _ => return,
        };
        let row = self.positions().find(|&(id, _)| id == target);
        if let Some((id, y)) = row {
            let end = y + self.text[id].height();
            if y - self.offset < TOP {
                self.offset = y - TOP;
            } else if end - self.offset > self.bottom() {
                self.offset = end - self.bottom();
            }
        }
    }

    #[cfg(any(feature = "sdk-preferences", test))]
    pub(super) fn visible(&self, id: usize) -> bool {
        self.rows().any(|row| row.id == id && row.area == row.hit)
    }

    pub fn rows(&self) -> impl Iterator<Item = Row> + '_ {
        let w = self.bounds.map_or(0., |a| a.2);
        let bottom = self.bottom();
        self.positions().filter_map(move |(id, y)| {
            let y = y - self.offset;
            let top = y.max(TOP);
            let height = self.text[id].height();
            let end = (y + height).min(bottom);
            (end > top).then(|| {
                let row = Area(SP_3, y, w - SP_6, height);
                let hit = if top == y && end == y + height {
                    row
                } else {
                    Area(row.0, top, row.2, end - top)
                };
                Row { id, area: row, hit }
            })
        })
    }

    pub fn targets(&self) -> impl Iterator<Item = (usize, Area)> + '_ {
        self.rows().map(|row| (row.id, row.hit))
    }

    #[cfg(feature = "sdk-preferences")]
    pub(super) fn drag_area(&self) -> Option<Area> {
        let width = self.bounds?.2;
        // Include the gaps between groups, but keep the search field
        // and window resize edges independent of content dragging.
        (self.limit() > 0.).then(|| Area(SP_3, TOP, width - SP_6, self.bottom() - TOP))
    }

    pub fn indicator(&self, f: &mut Frame, compact: bool, _input: Option<&mut super::Input>) {
        let Some(Area(_, y, w, h)) = self.bounds else {
            return;
        };
        let limit = self.limit();
        if limit > 0. {
            let track = y + h - TOP - SP_2;
            // Keep the original thumb length when the top row moves.
            let bottom = self.bottom();
            let count = self
                .positions()
                .take_while(|&(id, y)| y + self.text[id].height() <= bottom)
                .count();
            let length = track / self.rows.len() as f32 * count as f32;
            let top = TOP + self.offset / limit * (track - length);
            #[cfg(feature = "sdk-preferences")]
            if let Some(input) = _input {
                // Extend the three-pixel thumb across the empty gutter.
                // The SDK keeps window resize edges ahead of this grab.
                let rail = Area(w - SP_3, TOP, SP_3 - 1., track);
                input.drag_scroll_thumb(rail, length, self.offset, limit);
                // The About and Sound references leave the gutter clear
                // at rest. Reveal the thumb across the entire sidebar,
                // including group gaps, before the pointer reaches it.
                if !compact
                    && !f.theme.high_contrast
                    && self.offset == 0.
                    && !matches!(input.focus, Action::Control(id) if id <= super::SEARCH)
                    && !input.pointer_over(Area(0., 0., w, y + h))
                    && input.scroll_thumb_drag(rail).is_none()
                {
                    return;
                }
            }
            // In compact navigation the gutter touches the window edge.
            // Keep the whole mark inside the draggable part of the gutter.
            let inset = if compact { 10. } else { 6. };
            f.rect(
                Area(w - inset, top, 3., length),
                R_PILL,
                TRACK.scale_alpha(0.44),
                None,
            );
        }
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn scroll(&mut self, at: (f32, f32), down: bool, focus: &mut Action) -> bool {
        // Wheel detents land on row boundaries even across a section
        // gap or after a partial finger gesture.
        let next = {
            let mut stops = self.positions().map(|(_, y)| y - TOP);
            if down {
                stops.find(|&y| y > self.offset)
            } else {
                stops.take_while(|&y| y < self.offset).last()
            }
        };
        self.scroll_by(at, next.unwrap_or(self.offset) - self.offset, focus)
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn scroll_by(&mut self, at: (f32, f32), distance: f32, focus: &mut Action) -> bool {
        if !distance.is_finite() || !self.bounds.is_some_and(|area| area.contains(at.0, at.1)) {
            return false;
        }
        // Consume even at the ends. A wheel over the sidebar must never
        // turn a page in an unrelated detail pane.
        self.offset = (self.offset + distance).clamp(0., self.limit());
        if matches!(*focus, Action::Control(id) if id < super::SEARCH && !self.visible(id)) {
            *focus = Action::None;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn language_search_links_only_to_named_preferences() {
        use crate::{language::OPEN, LANGUAGE};
        use Language::{English, German, Turkish};

        for (locale, query, index) in [
            (English, "System language", 0),
            (German, "bevorzugte Sprache", 0),
            (Turkish, "sistem dili", 0),
            (English, "Keyboard layout", 1),
            (German, "Tastaturlayout", 1),
            (Turkish, "klavye duzeni", 1),
            (English, "Variant", 2),
            (German, "Variante", 2),
            (Turkish, "duzen cesidi", 2),
        ] {
            let result = filter(query, locale);
            assert_eq!(result.pages.first(), Some(&LANGUAGE), "{query}");
            assert_eq!(result.editor(LANGUAGE), Some(OPEN + index), "{query}");
        }
        for query in ["language", "keyboard", "layout", "region"] {
            let result = filter(query, English);
            assert!(result.pages.contains(&LANGUAGE), "{query}");
            assert_eq!(result.editor(LANGUAGE), None, "{query}");
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn layout_test_routes_localized_hints_and_existing_settings_labels() {
        use crate::{language::TEST, LANGUAGE};
        use Language::{English, German, Turkish};

        for (labels, query) in [
            (English, "Type to test the active keyboard"),
            (German, "Aktive Tastatur hier testen"),
            (German, "Zum Testen tippen"),
            (German, "Tastaturlayout testen"),
            (Turkish, "Etkin klavyeyi burada deneyin"),
            (Turkish, "Denemek icin yazin"),
            (Turkish, "Klavye düzenini dene"),
            (Turkish, "duzen testi"),
            (Turkish, "Layout test"),
        ] {
            let result = filter(query, labels);
            assert_eq!(result.pages.first(), Some(&LANGUAGE), "{query}");
            assert_eq!(result.editor(LANGUAGE), Some(TEST), "{query}");
            assert_eq!(
                result.captions[LANGUAGE],
                Some("Type to test the active keyboard")
            );
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn display_search_uses_the_named_panel_and_the_right_class_of_light() {
        use crate::{brightness, modes, scale, DISPLAY, LANGUAGE};
        use Language::{English, German, Turkish};

        for (page, target, captions) in [
            (
                DISPLAY,
                scale::OPEN,
                ["Screen zoom", "Bildschirmzoom", "Ekran yakınlaştırma"],
            ),
            (
                DISPLAY,
                scale::OPEN,
                [
                    "Size of text and apps",
                    "Größe von Text und Apps",
                    "Metin ve uygulama boyutu",
                ],
            ),
            (
                DISPLAY,
                brightness::OPEN,
                ["Brightness", "Helligkeit", "Parlaklık"],
            ),
            (
                DISPLAY,
                modes::OPEN,
                ["Display mode", "Anzeigemodus", "Ekran modu"],
            ),
            (
                DISPLAY,
                modes::OPEN,
                ["Resolution", "Auflösung", "Çözünürlük"],
            ),
            (
                DISPLAY,
                modes::OPEN,
                ["Refresh rate", "Bildwiederholrate", "Yenileme hızı"],
            ),
            (
                LANGUAGE,
                brightness::OPEN,
                [
                    "Keyboard brightness",
                    "Tastaturhelligkeit",
                    "Klavye parlaklığı",
                ],
            ),
        ] {
            for (locale, query) in [English, German, Turkish].into_iter().zip(captions) {
                let result = filter(query, locale);
                assert_eq!(result.pages.first(), Some(&page), "{query}");
                assert_eq!(result.editor(page), Some(target), "{query}");
            }
        }
        for query in ["display", "displays", "mode", "scale"] {
            let result = filter(query, English);
            assert!(result.pages.contains(&DISPLAY), "{query}");
            assert_eq!(result.editor(DISPLAY), None, "{query}");
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn sound_search_exposes_the_picker_and_volume_only() {
        use crate::{sound, SOUND};
        for labels in [Language::English, Language::German, Language::Turkish] {
            for (label, action) in [
                ("Output device", sound::SELECT),
                ("Output volume", sound::LEVEL),
            ] {
                for query in [label, labels.text(label)] {
                    let r = filter(query, labels);
                    assert_eq!(r.pages.first(), Some(&SOUND), "{query}");
                    assert_eq!(r.editor(SOUND), Some(action), "{query}");
                }
            }
            for text in [
                "Sound",
                "Mute",
                "Alert sound",
                "Alert volume",
                "Play sound on startup",
            ] {
                let r = filter(labels.text(text), labels);
                assert!(r.pages.contains(&SOUND), "{text}");
                assert_eq!(r.editor(SOUND), None, "{text}");
            }
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn hostname_and_account_search_keep_overviews_separate_from_editors() {
        use crate::{hostname, users::directory, USERS};
        use Language::{English, German, Turkish};
        for lang in [English, German, Turkish] {
            for label in ["Hostname", "Current hostname", "Static hostname"] {
                for query in [label, lang.text(label)] {
                    let result = filter(query, lang);
                    assert_eq!(result.pages.first(), Some(&GENERAL), "{query}");
                    assert_eq!(result.editor(GENERAL), Some(hostname::OPEN), "{query}");
                }
            }
            for query in ["Filter accounts", lang.text("Filter accounts")] {
                let result = filter(query, lang);
                assert_eq!(result.pages.first(), Some(&USERS), "{query}");
                assert_eq!(result.editor(USERS), Some(directory::FILTER), "{query}");
            }
            for (page, label) in [
                (GENERAL, "Device name"),
                (GENERAL, "General"),
                (USERS, "Accounts"),
                (USERS, "Users"),
            ] {
                let query = lang.text(label);
                let result = filter(query, lang);
                assert!(result.pages.contains(&page), "{query}");
                assert_eq!(result.editor(page), None, "{query}");
            }
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn network_search_links_only_to_static_panels() {
        use crate::{network, proxy, NETWORK, WIFI};
        use Language::{English, German, Turkish};

        for (language, text, target) in [
            (English, "Network Details", network::DETAILS),
            (German, "Netzwerk-Details", network::DETAILS),
            (Turkish, "Ağ ayrıntıları", network::DETAILS),
            (Turkish, "ag ayrintilari", network::DETAILS),
            (German, "network det", network::DETAILS),
            (English, "VPN", network::VPN),
            (Turkish, "vp", network::VPN),
            (German, "Proxy", proxy::OPEN),
            (English, "prox", proxy::OPEN),
        ] {
            let results = filter(text, language);
            assert_eq!(results.pages.first(), Some(&NETWORK), "{text}");
            assert_eq!(results.editor(NETWORK), Some(target), "{text}");
        }
        for text in [
            "Network",
            "Active interface",
            "Apple Wi-Fi",
            "DNS",
            "WireGuard file",
            "Import",
            "http",
        ] {
            let results = filter(text, English);
            assert!(results.pages.contains(&NETWORK), "{text}");
            assert_eq!(results.editor(NETWORK), None, "{text}");
        }
        for (labels, text) in [
            (English, "Saved networks"),
            (English, "saved net"),
            (German, "Gespeicherte Netzwerke"),
            (Turkish, "Kayıtlı ağlar"),
            (Turkish, "kayitli aglar"),
        ] {
            let results = filter(text, labels);
            assert_eq!(results.pages.first(), Some(&WIFI), "{text}");
            assert_eq!(results.editor(WIFI), Some(network::SAVED), "{text}");
        }
        for text in [
            "Wi-Fi",
            "Wi-Fi devices",
            "SSID",
            "Metered network",
            "Hidden network",
        ] {
            let results = filter(text, English);
            assert!(results.pages.contains(&WIFI), "{text}");
            assert_eq!(results.editor(WIFI), None, "{text}");
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn drag_area_belongs_only_to_the_overflowing_list() {
        let mut view = Sidebar::default();
        let ids = || (0..14).collect();
        view.layout(ids(), true, 250., 500., GENERAL, Action::None);
        let area = view.drag_area().unwrap();
        assert!(area.contains(126., 245.));
        for (x, y) in [(92., 80.), (3., 300.), (252., 132.), (110., 499.)] {
            assert!(!area.contains(x, y));
        }
        let mut focus = Action::Control(0);
        assert!(view.scroll_by((136., 313.), 136., &mut focus));
        assert_eq!(focus, Action::None);
        assert_eq!(view.offset, 136.);
        assert_eq!(view.drag_area(), Some(area));
        view.layout(ids(), true, 250., 870., GENERAL, Action::None);
        assert!(view.drag_area().is_none());
        view.layout(vec![GENERAL], false, 250., 500., GENERAL, Action::None);
        assert!(view.drag_area().is_none());
        view.hide();
        assert!(view.drag_area().is_none());
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn idle_thumb_stays_visible_for_navigation_and_high_contrast() {
        use crate::{Input, SEARCH};
        use finn_native::{Renderer, Theme};
        let mut renderer = Renderer::new().unwrap();
        let mut view = Sidebar::default();
        view.layout((0..14).collect(), true, 250., 500., ABOUT, Action::None);
        let mut visible = |view: &Sidebar, focus, compact, high_contrast| {
            let mut input = Input::default();
            input.focus = focus;
            let theme = Theme {
                high_contrast,
                ..Theme::default()
            };
            let mut frame = renderer.frame(250, 500, 1., theme).unwrap();
            let at =
                |frame: &Frame| frame.pixels.pixels()[250 * 200 + if compact { 241 } else { 245 }];
            let background = at(&frame);
            view.indicator(&mut frame, compact, Some(&mut input));
            at(&frame) != background
        };
        assert!(!visible(&view, Action::None, false, false));
        assert!(!visible(&view, Action::Control(SEARCH + 1), false, false));
        for id in [ABOUT, SEARCH] {
            assert!(visible(&view, Action::Control(id), false, false));
        }
        assert!(visible(&view, Action::None, false, true));
        assert!(visible(&view, Action::None, true, false));
        let mut focus = Action::None;
        assert!(view.scroll_by((120., 190.), 24., &mut focus));
        assert!(visible(&view, focus, false, false));
        assert!(view.scroll_by((120., 190.), -24., &mut focus));
        assert!(!visible(&view, focus, false, false));
        view.layout(vec![GENERAL], false, 250., 500., GENERAL, Action::None);
        assert!(!visible(&view, Action::Control(GENERAL), true, true));
    }

    #[test]
    fn all_translated_sidebar_labels_fit_the_narrowest_split_view() {
        use finn_native::{Renderer, Theme};
        let mut renderer = Renderer::new().unwrap();
        let f = renderer.frame(620, 480, 1., Theme::default()).unwrap();
        for language in [Language::English, Language::German, Language::Turkish] {
            for &(title, key, ..) in &PAGES {
                let check = |source: &'static str, caption| {
                    let text = language.text(source);
                    let fitted = Lines::fit(&f, text, 120., caption);
                    assert!((1..=if caption { 3 } else { 2 }).contains(&fitted.count()));
                    let mut rest = text;
                    for line in &fitted.text[..fitted.count()] {
                        assert!(f.measure(line, fitted.size) <= 120., "{line}");
                        rest = rest.strip_prefix(line).unwrap().trim_start();
                    }
                    assert!(rest.is_empty(), "{text}");
                };
                check(title, false);
                for &caption in Language::terms(key) {
                    check(caption, true);
                }
            }
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn tall_results_reveal_and_clip_their_full_target_even_after_reflow() {
        use crate::{COMPAT, MOUSE, SEARCH, SOUND};
        use finn_native::{Renderer, Theme};
        let mut renderer = Renderer::new().unwrap();
        let f = renderer.frame(620, 480, 1., Theme::default()).unwrap();
        let mut view = Sidebar::default();
        let mut results = Results {
            pages: (0..=COMPAT).collect(),
            captions: [None; PAGES.len()],
        };
        results.captions[SOUND] = Some("Play feedback when volume is changed");
        results.captions[MOUSE] = Some("Two-finger scroll speed");
        view.measure(&f, Language::German, &results, 120.);
        let mut focus = Action::Control(MOUSE);
        view.layout(results.pages.clone(), false, 194., 480., 0, focus);
        assert!(view.visible(MOUSE));
        let target = |view: &Sidebar, wanted| view.rows().find(|row| row.id == wanted).unwrap();
        let result = target(&view, MOUSE);
        assert_eq!(result.area.3, HEIGHT + 2. * LEADING);
        assert_eq!(result.area.1 + result.area.3, view.bottom());
        assert_eq!(target(&view, SOUND).area.3, HEIGHT + 2. * LEADING);
        assert!(view.scroll_by((90., 182.), -8., &mut focus));
        assert_eq!(focus, Action::None);
        assert_eq!(target(&view, MOUSE).hit.3, result.area.3 - 8.);
        view.layout(
            results.pages.clone(),
            false,
            194.,
            480.,
            0,
            Action::Control(MOUSE),
        );
        assert!(view.visible(MOUSE));
        view.measure(&f, Language::English, &results, 286.);
        view.layout(
            results.pages.clone(),
            false,
            360.,
            480.,
            0,
            Action::Control(SEARCH),
        );
        assert_eq!(view.offset, 0.);
        assert!(view.rows().all(|row| row.area.3 == HEIGHT));
        results.pages = vec![MOUSE];
        results.captions[MOUSE] = None;
        view.measure(&f, Language::Turkish, &results, 120.);
        view.layout(results.pages, false, 194., 480., 0, Action::Control(MOUSE));
        assert_eq!(target(&view, MOUSE).area.3, HEIGHT);
        assert_eq!(view.text[MOUSE].title.count(), 2);
    }

    #[test]
    fn search_keeps_exact_titles_and_shortcuts_on_one_line() {
        use crate::{APPEARANCE, DISPLAY, LANGUAGE, NETWORK, SOUND};
        for (query, page) in [
            ("Sound", SOUND),
            ("audio", SOUND),
            ("displays", DISPLAY),
            ("dark mode", APPEARANCE),
        ] {
            let results = filter(query, Language::English);
            assert_eq!(results.pages, [page]);
            assert_eq!(results.captions[page], None);
        }
        let settings = filter("keyboard layout", Language::German);
        assert_eq!(settings.pages, [LANGUAGE]);
        assert_eq!(settings.captions[LANGUAGE], Some("Keyboard layout"));
        assert_eq!(
            filter("apple wi-fi", Language::English)
                .pages
                .contains(&NETWORK),
            cfg!(feature = "sdk-preferences")
        );
    }

    #[test]
    fn paging_uses_current_order_gaps_and_caption_heights() {
        let mut view = Sidebar::default();
        let ids: Vec<_> = (0..14).collect();
        let layout = |view: &mut Sidebar, height| {
            view.layout(ids.clone(), true, 250., height, ABOUT, Action::None);
        };
        layout(&mut view, 480.);
        assert_eq!(view.page(&ids, 0, true), Some(ABOUT));
        assert_eq!(view.page(&ids, ABOUT, false), Some(0));
        view.text[1].title.text = ["Bluetooth", "", ""];
        view.text[1].caption.text = ["First", "Second", "Third"];
        assert_eq!(view.page(&ids, 0, true), Some(6));
        assert_eq!(view.page(&ids, ABOUT, false), Some(1));
        layout(&mut view, 800.);
        assert_eq!(view.page(&ids, 0, true), Some(13));
        assert_eq!(view.page(&ids, 13, false), Some(0));
        // A reordered filter was just typed. None of the old rows
        // between those two IDs may take focus before the next frame.
        assert_eq!(view.page(&[7, 4, 1], 7, true), Some(4));
        assert_eq!(view.page(&[7, 4, 1], 1, false), Some(4));
        assert_eq!(view.page(&[7, 4, 1], 3, true), None);
        assert_eq!(view.page(&[], 0, true), None);
    }

    #[test]
    fn keyboard_reveals_whole_rows_and_reflows_on_resize_and_filter() {
        let mut view = Sidebar::default();
        let ids = || (0..14).collect();
        for height in [480., 500.] {
            view.layout(ids(), true, 250., height, ABOUT, Action::Control(0));
            let tops = view.targets().map(|(_, a)| a.1).collect::<Vec<_>>();
            assert_eq!(tops, [114., 155., 196., 252., 293., 334., 375., 431.]);
            for id in (0..14).chain((0..14).rev()) {
                view.layout(ids(), true, 250., height, ABOUT, Action::Control(id));
                assert!(view.visible(id));
                assert!(view
                    .targets()
                    .all(|(_, a)| a.1 >= TOP && a.1 + a.3 <= height - SP_2));
            }
        }
        view.layout(ids(), true, 360., 480., ABOUT, Action::Control(13));
        assert!(!view.visible(0));
        view.layout(ids(), true, 360., 800., ABOUT, Action::None);
        assert_eq!(view.targets().count(), 14);
        view.layout(ids(), true, 360., 480., ABOUT, Action::Control(13));
        view.layout(vec![GENERAL, ABOUT], false, 360., 480., ABOUT, Action::None);
        assert_eq!(
            view.targets().map(|(_, a)| a.1).collect::<Vec<_>>(),
            [114., 155.]
        );
        view.layout(vec![], false, 360., 480., ABOUT, Action::None);
        assert!(view.targets().next().is_none());
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn selection_tracks_routes_and_reflow_but_does_not_fight_the_wheel_or_keys() {
        use crate::{COMPAT, POWER, SEARCH, WIFI};
        let mut view = Sidebar::default();
        let pages = || (0..=COMPAT).collect();
        let mut focus = Action::Control(SEARCH);
        view.layout(pages(), true, 250., 500., POWER, focus);
        assert!(view.visible(POWER));
        for _ in 0..10 {
            view.scroll((130., 220.), false, &mut focus);
            view.layout(pages(), true, 250., 500., POWER, focus);
        }
        assert!(view.visible(WIFI));
        assert!(!view.visible(POWER));
        assert_eq!(focus, Action::Control(SEARCH));
        view.layout(pages(), true, 250., 500., COMPAT, focus);
        assert!(view.visible(COMPAT));
        view.layout(pages(), true, 250., 500., POWER, Action::Control(WIFI));
        assert!(view.visible(WIFI));
        view.layout(vec![POWER], false, 250., 500., POWER, focus);
        assert_eq!(view.targets().count(), 1);
        view.layout(pages(), true, 250., 500., POWER, focus);
        assert!(view.visible(POWER));
        view.layout(pages(), true, 250., 760., POWER, focus);
        assert!(view.visible(WIFI) && view.visible(POWER));
        view.layout(
            pages(),
            true,
            250.,
            480.,
            POWER,
            Action::Control(crate::details::REFRESH),
        );
        assert!(view.visible(POWER));
        view.hide();
        view.layout(pages(), true, 360., 480., WIFI, focus);
        assert!(view.visible(WIFI));
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn partial_rows_clip_ink_and_hits_at_the_same_coordinates() {
        use crate::{COMPAT, LANGUAGE, SEARCH, WIFI};
        let ids = || (0..=COMPAT).collect();
        let mut view = Sidebar::default();
        let mut focus = Action::Control(WIFI);
        view.layout(ids(), true, 250., 500., WIFI, focus);
        let at = (110., 207.);
        assert!(!view.scroll_by((305., 207.), 24., &mut focus));
        assert!(view.scroll_by(at, 24., &mut focus));
        assert_eq!(focus, Action::None);
        assert!(!view.visible(WIFI));
        assert!(view.visible(1));
        let row = |view: &Sidebar, id| view.rows().find(|row| row.id == id).unwrap();
        let Row {
            area: first, hit, ..
        } = row(&view, WIFI);
        assert_eq!((first.1, hit.1, hit.3), (90., TOP, 12.));
        let Row {
            area: last, hit, ..
        } = row(&view, LANGUAGE);
        assert_eq!((last.1, hit.1, hit.3), (448., 448., 24.));
        assert!(hit.contains(70., 471.));
        assert!(!hit.contains(70., 472.));
        assert!(view.targets().all(|(_, a)| !a.contains(70., 106.)));
        // Fractions accumulate between paints, even near a section gap.
        focus = Action::Control(GENERAL);
        for _ in 0..3 {
            view.scroll_by(at, 0.25, &mut focus);
            view.layout(ids(), true, 250., 500., WIFI, focus);
        }
        assert_eq!(row(&view, GENERAL).area.1, 227.25);
        assert_eq!(focus, Action::Control(GENERAL));
        assert!(!view.scroll_by(at, f32::NAN, &mut focus));
        for id in 1..=GENERAL {
            assert!(view.scroll(at, true, &mut focus));
            assert_eq!(row(&view, id).area.1, TOP);
        }
        assert!(view.scroll(at, false, &mut focus));
        assert_eq!(row(&view, GENERAL).area.1, TOP + STEP + 15.);
        view.scroll_by(at, 2000., &mut focus);
        assert!(view.visible(COMPAT));
        assert!(view.scroll_by(at, 12.5, &mut focus));
        assert_eq!(row(&view, COMPAT).hit.1 + HEIGHT, view.bottom());
        view.layout(ids(), true, 250., 500., WIFI, Action::Control(WIFI));
        assert_eq!(view.offset, 0.);
        // Search is fixed. Filtering resets the list without losing the field.
        focus = Action::Control(SEARCH);
        view.scroll_by(at, 58., &mut focus);
        view.layout(vec![LANGUAGE], false, 250., 500., WIFI, focus);
        assert_eq!(focus, Action::Control(SEARCH));
        assert_eq!(view.offset, 0.);
        assert!(view.visible(LANGUAGE));
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn wheel_is_local_and_drops_only_focus_that_scrolled_offscreen() {
        let mut view = Sidebar::default();
        let mut focus = Action::Control(1);
        view.layout((0..14).collect(), true, 250., 480., ABOUT, focus);
        for at in [(-1., 150.), (20., 42.), (250., 140.), (90., 480.)] {
            assert!(!view.scroll(at, true, &mut focus));
            assert!(view.visible(0));
        }
        let at = (230., 140.);
        assert!(view.scroll(at, true, &mut focus));
        assert_eq!(focus, Action::Control(1));
        assert!(view.scroll(at, true, &mut focus));
        assert_eq!(focus, Action::None);
        for id in [super::super::SEARCH, 105] {
            focus = Action::Control(id);
            for down in [true, false] {
                for _ in 0..20 {
                    assert!(view.scroll(at, down, &mut focus));
                }
                assert_eq!(focus, Action::Control(id));
                assert!(view.visible(if down { 13 } else { 0 }));
            }
        }
        view.hide();
        assert!(!view.scroll(at, false, &mut focus));
        assert!(view.targets().next().is_none());
    }
}
