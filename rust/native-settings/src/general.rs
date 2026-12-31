//! The compact sidebar keeps its original destinations. Less common pages
//! are available from General and through search in the same window.
use crate::{ABOUT, PAGES};
use finn_native::{
    tokens::*,
    window::{Action, Input},
    Area, Frame,
};

#[cfg(feature = "sdk-preferences")]
pub mod system;

pub const MORE: usize = 40;
// Keep row focus independent from a matching sidebar search result.
const FIRST_LINK: usize = MORE + 1;

pub fn target(id: usize) -> Option<usize> {
    let index = id.checked_sub(FIRST_LINK)?;
    (index < PAGES.len() - ABOUT - 1).then(|| ABOUT + 1 + index)
}

#[derive(Default)]
pub struct Overview {
    product: Option<String>,
    name: Option<String>,
    #[cfg(feature = "sdk-preferences")]
    keyboard: Option<finn_native::preferences::language::Keyboard>,
}

#[cfg(feature = "sdk-preferences")]
impl Overview {
    pub fn observe_keyboard(
        &mut self,
        saved: finn_native::preferences::language::Keyboard,
    ) -> bool {
        if self.keyboard.as_ref() == Some(&saved) {
            return false;
        }
        self.keyboard = Some(saved);
        true
    }
}

pub fn read() -> Overview {
    Overview {
        product: std::fs::read_to_string(finn_system::hardware::DMI_PRODUCT_NAME)
            .ok()
            .and_then(|text| product_name(&text).map(str::to_owned)),
        name: hostname(),
        #[cfg(feature = "sdk-preferences")]
        keyboard: finn_native::preferences::language::Keyboard::load().ok(),
    }
}

// Match the Device row in Settings. Neither the hostname nor the CPU
// identifies the machine model when firmware does not supply a name.
fn product_name(text: &str) -> Option<&str> {
    let product = text.lines().next()?.trim();
    let lower = product.to_ascii_lowercase();
    if product.is_empty()
        || product.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        || ["standard pc", "to be filled", "unknown"]
            .iter()
            .any(|s| lower.contains(s))
    {
        return None;
    }
    Some(product)
}

pub fn hostname() -> Option<String> {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|value| !value.is_empty() && value != "(none)")
}

pub fn paint(
    f: &mut Frame,
    i: &mut Input,
    left: f32,
    width: f32,
    busy: bool,
    overview: &Overview,
    language: crate::i18n::Language,
) {
    let x = left + SP_3;
    let w = width - 2. * SP_3;
    f.card(Area(x, 64., w, 54.), false);
    let available = w - SP_6;
    #[cfg(feature = "sdk-preferences")]
    let available = {
        i.button_enabled(
            f,
            Area(x + w - 110., 36., 110., 26.),
            system::OPEN,
            language.text("System"),
            false,
            !busy,
        );
        i.button_enabled(
            f,
            Area(x + w - 110., 74., 100., 34.),
            crate::hostname::OPEN,
            language.text("Details"),
            false,
            !busy,
        );
        available - 106.
    };
    let column = (available - SP_3) * 0.5;
    let unavailable = language.text("Unavailable");
    // Keep both values aligned and the localized fallback legible even in
    // the narrow window. A model change must not resize the hostname.
    let size = if f.measure(unavailable, BODY) > column {
        LABEL
    } else {
        BODY
    };
    for (left, label, value) in [
        (x + SP_3, "Device name", overview.product.as_deref()),
        (x + SP_6 + column, "Hostname", overview.name.as_deref()),
    ] {
        f.label(
            language.text(label),
            left,
            79.,
            LABEL,
            column,
            WINDOW_CAPTION,
        );
        f.label(
            value.unwrap_or(unavailable),
            left,
            101.,
            size,
            column,
            WINDOW_INK,
        );
    }

    let items = &PAGES[ABOUT + 1..];
    let mut y = 128.;
    let row_height = 38.;
    f.card(Area(x, y, w, items.len() as f32 * row_height), false);
    for (index, (title, ..)) in items.iter().enumerate() {
        let row = Area(x + 1., y + 1., w - 2., row_height - 2.);
        let action = Action::Control(FIRST_LINK + index);
        if index != 0 {
            f.rect(Area(x + SP_3, y, w - SP_6, 0.5), 0., WINDOW_DIVIDER, None);
        }
        if !busy {
            i.register(row, action);
            let focus = (i.focus == action).then_some(f.theme.focus());
            if focus.is_some() || i.highlight(action).is_some() {
                f.rect(
                    row,
                    R_NAV,
                    i.highlight(action).unwrap_or(SURFACE_HOVER),
                    focus,
                );
            }
        }
        let ink = if busy { WINDOW_CAPTION } else { WINDOW_INK };
        let title = language.text(title);
        f.label(title, x + SP_3, y + 19., BODY, w - 48., ink);
        #[cfg(feature = "sdk-preferences")]
        if ABOUT + 1 + index == crate::LANGUAGE {
            let caption = match &overview.keyboard {
                Some(kb) => crate::language::keyboard_summary(kb.layout(), kb.variant(), language),
                None => language.text("Unavailable").to_owned(),
            };
            // Keep the whole row clickable and give the title priority at small widths.
            let right = x + w - 36.;
            let room = right - (x + SP_6 + f.measure(title, BODY).ceil());
            let width = f.measure(&caption, LABEL).ceil().min(190.).min(room);
            if width >= 2. * LABEL {
                f.label(
                    &caption,
                    right - width,
                    y + 19.,
                    LABEL,
                    width,
                    WINDOW_CAPTION,
                );
            }
        }
        f.label("›", x + w - 23., y + 19., SECTION, 20., WINDOW_CAPTION);
        y += row_height;
    }
    if !busy {
        #[cfg(feature = "sdk-preferences")]
        let more = w - 110.;
        #[cfg(not(feature = "sdk-preferences"))]
        let more = w;
        i.button(
            f,
            Area(x, y + SP_3, more, 36.),
            MORE,
            language.text("Open full general settings"),
            false,
        );
        #[cfg(feature = "sdk-preferences")]
        i.button(
            f,
            Area(x + more + 8., y + SP_3, 102., 36.),
            crate::security::OPEN,
            language.text("Security"),
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn product_name_uses_the_first_firmware_line_and_cannot_invent_a_model() {
        for text in [
            "",
            "\nOther line",
            "   \t",
            "Standard PC (i440FX, 1996)",
            "Board to BE fiLLED by OEM",
            "UnKnOwN model",
            "A\0B",
            "Review\u{202e}14",
        ] {
            assert_eq!(product_name(text), None);
        }
        assert_eq!(product_name("  İnce 14\nmore\n"), Some("İnce 14"));
    }

    #[test]
    fn long_product_does_not_cover_the_hostname_or_details() {
        use crate::i18n::Language::{English, German, Turkish};
        let mut renderer = Renderer::new().unwrap();
        for (labels, left, width, scale) in [
            (English, 250., 550., 1.),
            (German, 250., 370., 1.25),
            (Turkish, 0., 360., 2.),
            (German, 0., 360., 0.75),
        ] {
            let mut render = |product| {
                let mut frame = renderer
                    .frame(
                        ((left + width) * scale) as u32,
                        (480. * scale) as u32,
                        scale,
                        Theme::default(),
                    )
                    .unwrap();
                let mut input = Input::default();
                let data = Overview {
                    product,
                    name: Some("example-host".into()),
                    #[cfg(feature = "sdk-preferences")]
                    keyboard: None,
                };
                paint(&mut frame, &mut input, left, width, false, &data, labels);
                assert_eq!(input.hit(left + 53., 101.), Action::None);
                #[cfg(feature = "sdk-preferences")]
                assert_eq!(
                    input.hit(left + width - 60., 101.),
                    Action::Control(crate::hostname::OPEN)
                );
                frame.pixels
            };
            let before = render(None);
            let after = render(Some("Teşekkür 東京 ".repeat(24)));
            let split = left
                + (width
                    - if cfg!(feature = "sdk-preferences") {
                        106.
                    } else {
                        0.
                    })
                    / 2.;
            let mut changed = false;
            for (n, (a, b)) in before.pixels().iter().zip(after.pixels()).enumerate() {
                if a != b {
                    let x = (n % before.width() as usize) as f32 / scale;
                    let y = (n / before.width() as usize) as f32 / scale;
                    assert!(x < split && (88.0..118.0).contains(&y));
                    changed = true;
                }
            }
            assert!(changed);
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn observing_the_same_saved_keyboard_does_not_request_another_paint() {
        let mut overview = Overview::default();
        assert!(overview.observe_keyboard(Default::default()));
        assert!(!overview.observe_keyboard(Default::default()));
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn saved_layout_caption_stays_between_the_title_and_chevron() {
        use crate::i18n::Language::{English, German, Turkish};

        let mut renderer = Renderer::new().unwrap();
        for (labels, left, width, scale) in [
            (English, 250., 550., 1.),
            (German, 250., 370., 1.25),
            (Turkish, 0., 360., 2.),
            (English, 0., 360., 0.75),
        ] {
            let mut render = |keyboard| {
                let mut frame = renderer
                    .frame(
                        ((left + width) * scale) as u32,
                        (480. * scale) as u32,
                        scale,
                        Theme::default(),
                    )
                    .unwrap();
                let mut input = Input::default();
                let data = Overview {
                    product: None,
                    name: None,
                    keyboard,
                };
                paint(&mut frame, &mut input, left, width, false, &data, labels);
                let title = labels.text("Language & Keyboard");
                let end = left + 2. * SP_3 + frame.measure(title, BODY);
                let right = left + width - SP_3 - 36.;
                for x in [end, right - 20., right + 16.] {
                    assert_eq!(input.hit(x, 147.), Action::Control(FIRST_LINK));
                }
                (frame.pixels, end, right)
            };
            let (empty, end, right) = render(Some(Default::default()));
            let (failed, ..) = render(None);
            let mut changed = false;
            for (at, (a, b)) in empty.pixels().iter().zip(failed.pixels()).enumerate() {
                if a != b {
                    let x = (at % empty.width() as usize) as f32 / scale;
                    let y = (at / empty.width() as usize) as f32 / scale;
                    assert!(x > end && x < right + 1. && (128.0..166.).contains(&y));
                    changed = true;
                }
            }
            assert!(changed);
        }
    }

    #[test]
    fn compact_and_desktop_links_agree_and_disable_while_pending() {
        let mut renderer = Renderer::new().unwrap();
        for (left, width) in [(0., 360.), (250., 550.)] {
            let mut frame = renderer
                .frame((left + width) as u32, 480, 1., Theme::default())
                .unwrap();
            for busy in [false, true] {
                let mut i = Input::default();
                paint(
                    &mut frame,
                    &mut i,
                    left,
                    width,
                    busy,
                    &Overview {
                        product: Some("A long product name ".repeat(10)),
                        name: Some("long-name-".repeat(15)),
                        #[cfg(feature = "sdk-preferences")]
                        keyboard: Some(Default::default()),
                    },
                    crate::i18n::Language::English,
                );
                for (index, page) in (ABOUT + 1..PAGES.len()).enumerate() {
                    let hit = i.hit(left + 30., 147. + index as f32 * 38.);
                    let id = FIRST_LINK + index;
                    assert_eq!(target(id), Some(page));
                    assert_eq!(
                        hit,
                        if busy {
                            Action::None
                        } else {
                            Action::Control(id)
                        }
                    );
                }
                assert_eq!(
                    i.hit(left + 120., 424.),
                    if busy {
                        Action::None
                    } else {
                        Action::Control(MORE)
                    }
                );
                assert!(target(MORE).is_none());
                assert!(target(usize::MAX).is_none());
            }
        }
    }
}
