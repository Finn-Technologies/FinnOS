//! Appearance edits are saved for the signed-in user only.
mod accents;
mod presets;
#[cfg(feature = "sdk-preferences")]
mod scheme;
use finn_native::{
    preferences::Preference,
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};

const LIGHT: usize = 20;
const DARK: usize = 21;
const FULL: usize = 22;
const REDUCED: usize = 23;
pub const MORE: usize = 28;
#[cfg(feature = "sdk-preferences")]
pub const INCREASE_CONTRAST: usize = 34;
#[cfg(feature = "sdk-preferences")]
pub const NORMAL_CONTRAST: usize = 35;

pub fn navigate(key: NamedKey, i: &mut Input) -> bool {
    if i.shift || i.shortcut {
        return false;
    }
    let (first, last) = match i.focus {
        Action::Control(LIGHT | DARK) => (LIGHT, DARK),
        Action::Control(FULL | REDUCED) => (FULL, REDUCED),
        _ => {
            if !accents::navigate(key, i) {
                return false;
            }
            i.pressed = Action::None;
            return true;
        }
    };
    i.focus = Action::Control(match key {
        NamedKey::ArrowLeft | NamedKey::Home => first,
        NamedKey::ArrowRight | NamedKey::End => last,
        _ => return false,
    });
    i.pressed = Action::None;
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Accent([u8; 3]),
    #[cfg(feature = "sdk-preferences")]
    Wallpaper(crate::wallpaper::Notice),
}

#[cfg(feature = "sdk-preferences")]
impl Saved {
    pub fn message(
        self,
        labels: crate::i18n::Language,
    ) -> (String, finn_native::window::ToastKind) {
        match self {
            Self::Accent(value) => (
                accent_message(value, labels),
                finn_native::window::ToastKind::Success,
            ),
            Self::Wallpaper(notice) => notice.message(labels),
        }
    }
}

#[cfg(feature = "sdk-preferences")]
fn accent_message([r, g, b]: [u8; 3], labels: crate::i18n::Language) -> String {
    let name = presets::PRESETS
        .iter()
        .find(|(_, value)| *value == [r, g, b])
        .map_or_else(
            || format!("#{r:02X}{g:02X}{b:02X}"),
            |(key, _)| labels.text(key).to_owned(),
        );
    labels.text("Accent color set to %1").replace("%1", &name)
}

#[cfg(all(test, feature = "sdk-preferences"))]
#[test]
fn accent_confirmations_use_the_saved_name_or_literal_swatch() {
    use crate::i18n::Language::{English, German, Turkish};
    assert_eq!(
        accent_message([168, 85, 247], English),
        "Accent color set to Purple"
    );
    assert_eq!(
        accent_message([107, 114, 128], German),
        "Akzentfarbe auf Graphit gesetzt"
    );
    assert_eq!(
        accent_message([249, 115, 22], Turkish),
        "Vurgu rengi Turuncu olarak ayarlandı"
    );
    assert_eq!(
        accent_message([0, 1, 171], German),
        "Akzentfarbe auf #0001AB gesetzt"
    );
}

pub fn preference(id: usize) -> Option<Preference> {
    Some(match id {
        LIGHT | DARK => Preference::Dark(id == DARK),
        FULL | REDUCED => Preference::ReducedMotion(id == REDUCED),
        #[cfg(feature = "sdk-preferences")]
        INCREASE_CONTRAST | NORMAL_CONTRAST => Preference::HighContrast(id == INCREASE_CONTRAST),
        _ => Preference::Accent(accents::preference(id)?),
    })
}

#[cfg(feature = "sdk-preferences")]
fn interval(
    daily: finn_native::preferences::display::Daily,
    labels: crate::i18n::Language,
) -> String {
    let title = labels.text("Dark Mode");
    if !daily.valid() {
        return title.into();
    }
    let (start, end) = (daily.start, daily.end);
    format!(
        "{title}   {:02}:{:02} – {:02}:{:02}",
        start / 60,
        start % 60,
        end / 60,
        end % 60
    )
}

#[cfg(feature = "sdk-preferences")]
pub(super) fn confirmation_in_heading(
    f: &Frame,
    input: &mut Input,
    left: f32,
    width: f32,
    height: f32,
    heading: &str,
) -> bool {
    // A daily schedule needs both footer lines through y=492. Below
    // 552 px a bottom toast and its shadow can reach that warning.
    if height >= 552. || f.dark_schedule().is_none() {
        return false;
    }
    let (slot, replace) = heading_slot(left, width, f.measure(heading, SECTION));
    input.toast_in(f, slot) && replace
}

#[cfg(feature = "sdk-preferences")]
fn heading_slot(left: f32, width: f32, title: f32) -> (Area, bool) {
    // Reserve the same 328 px as the 360 px window with SDK margins.
    // The six-pixel inset leaves the visible card between y=35 and
    // y=63, below navigation and above the Color scheme controls.
    let room = width - SP_6;
    let beside = title.ceil() + SP_3;
    let replace = room - beside < 328.;
    let offset = if replace { 0. } else { beside };
    (Area(left + SP_3 + offset, 29., room - offset, 40.), replace)
}

#[cfg(feature = "sdk-preferences")]
pub(super) fn schedule_notice(
    f: &mut Frame,
    left: f32,
    width: f32,
    h: f32,
    labels: crate::i18n::Language,
) {
    let Some(daily) = f.dark_schedule() else {
        return;
    };
    // Either appearance button overrides an enabled daily switch.
    // Leave its timing visible alongside the warning, even at 360×480.
    let center = 448. + (h - 448.).min(56.) / 2.;
    let available = width - SP_6;
    let hint = labels.text("Choosing a mode manually turns off its schedule.");
    let size = if f.measure(hint, LABEL) <= available {
        LABEL
    } else {
        LABEL_SM
    };
    f.label(
        &interval(daily, labels),
        left + SP_3,
        center - SP_2,
        LABEL,
        available,
        WINDOW_INK,
    );
    f.label(
        hint,
        left + SP_3,
        center + SP_2,
        size,
        available,
        WINDOW_HINT,
    );
}

#[cfg(all(feature = "sdk-preferences", test))]
#[test]
fn scheduled_confirmations_keep_the_controls_and_daily_warning_clear() {
    use crate::i18n::Language::*;
    use finn_native::{Renderer, Theme};
    let mut r = Renderer::new().unwrap();
    for (left, width) in [(0., 360.), (194., 426.), (250., 550.)] {
        let f = r
            .frame((left + width) as u32, 480, 1., Theme::default())
            .unwrap();
        for lang in [English, German, Turkish] {
            let title = f.measure(lang.text("Appearance"), SECTION);
            let (Area(x, y, w, h), replace) = heading_slot(left, width, title);
            assert!(x >= left + SP_3 && x + w <= left + width - SP_3 && w >= 328.);
            assert!(y + 6. > 34. && y + h - 6. < 64.);
            if width == 360. {
                assert!(replace);
            }
            if width == 550. {
                assert!(!replace);
            }
            if !replace {
                assert!(x >= left + SP_3 + title + SP_3);
            }
            for (_, rgb) in presets::PRESETS {
                assert!(
                    f.measure(&accent_message(rgb, lang), (BODY + LABEL) * 0.5)
                        .ceil()
                        <= w - 48.
                );
            }
        }
    }
}

#[cfg(all(feature = "sdk-preferences", test))]
#[test]
fn appearance_warning_and_overnight_times_fit_the_smallest_window() {
    use crate::i18n::Language::*;
    use finn_native::{preferences::display::Daily, Renderer, Theme};
    let mut renderer = Renderer::new().unwrap();
    let f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
    let night = Daily {
        manual: false,
        enabled: true,
        start: 1335,
        end: 345,
    };
    for label in [English, German, Turkish] {
        let title = interval(night, label);
        assert!(title.ends_with("22:15 – 05:45"));
        assert!(f.measure(&title, LABEL) <= 360. - SP_6);
        assert!(
            f.measure(
                label.text("Choosing a mode manually turns off its schedule."),
                LABEL_SM
            ) <= 360. - SP_6
        );
        assert_eq!(
            interval(
                Daily {
                    end: night.start,
                    ..night
                },
                label
            ),
            label.text("Dark Mode")
        );
    }
}

pub fn paint(
    f: &mut Frame,
    i: &mut Input,
    left: f32,
    width: f32,
    busy: bool,
    language: crate::i18n::Language,
) {
    let x = left + SP_3;
    let w = width - 2. * SP_3;
    let button = (w - 30.) / 2.;
    for (y, title, first, labels, selected) in [
        (64., "Color scheme", LIGHT, ["Light", "Dark"], f.theme.dark),
        (
            164.,
            "Motion",
            FULL,
            ["Standard", "Reduced"],
            f.theme.reduced,
        ),
    ] {
        f.card(Area(x, y, w, 90.), false);
        f.label(
            language.text(title),
            x + SP_3,
            y + 20.,
            LABEL,
            w - 24.,
            WINDOW_CAPTION,
        );
        #[cfg(feature = "sdk-preferences")]
        if first == LIGHT {
            // Encode the requested value, so a second click on a stale
            // frame cannot invert an unrelated change.
            let on = f.theme.high_contrast;
            let id = if on {
                NORMAL_CONTRAST
            } else {
                INCREASE_CONTRAST
            };
            if matches!(
                i.focus,
                Action::Control(INCREASE_CONTRAST | NORMAL_CONTRAST)
            ) {
                i.focus = Action::Control(id);
            }
            i.switch(
                f,
                Area(x + w - 196., y + 2., 196., 36.),
                id,
                language.text("High contrast"),
                on,
                !busy,
            );
        }
        for (index, label) in labels.into_iter().enumerate() {
            let label = language.text(label);
            let a = Area(
                x + SP_3 + index as f32 * (button + 6.),
                y + 40.,
                button,
                36.,
            );
            #[cfg(feature = "sdk-preferences")]
            if first == LIGHT {
                let target = Area(a.0, a.1 - SP_HALF, a.2, 44.);
                scheme::button(f, i, target, index == 1, label, busy);
                continue;
            }
            if busy {
                let tw = f.measure(label, BODY);
                f.label(
                    label,
                    a.0 + (button - tw) * 0.5,
                    a.1 + 18.,
                    BODY,
                    button,
                    WINDOW_CAPTION,
                );
            } else {
                i.button(f, a, first + index, label, (index == 1) == selected);
            }
        }
    }
    accents::paint(f, i, x, w, busy, language);
    if !busy {
        i.button(
            f,
            Area(x, 368., w, 36.),
            MORE,
            language.text("Open full appearance settings"),
            false,
        );
        #[cfg(feature = "sdk-preferences")]
        {
            let actions_y = 412.;
            i.toast_below(actions_y + 36.);
            let schedule = (w - SP_2) * 0.6;
            i.button(
                f,
                Area(x, actions_y, schedule, 36.),
                crate::schedules::OPEN,
                if schedule < 208.
                    || f.measure(language.text("Eye Care and Dark Mode…"), LABEL) > schedule - 8.
                {
                    language.text("Schedules…")
                } else {
                    language.text("Eye Care and Dark Mode…")
                },
                false,
            );
            i.button(
                f,
                Area(x + schedule + SP_2, actions_y, w - schedule - SP_2, 36.),
                crate::wallpaper::OPEN,
                &format!("{}…", language.text("Wallpaper")),
                false,
            );
        }
    }
}
