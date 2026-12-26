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
    let (first, last) = match i.focus {
        Action::Control(LIGHT | DARK) => (LIGHT, DARK),
        Action::Control(FULL | REDUCED) => (FULL, REDUCED),
        _ => return accents::navigate(key, i),
    };
    i.focus = Action::Control(match key {
        NamedKey::ArrowLeft | NamedKey::Home => first,
        NamedKey::ArrowRight | NamedKey::End => last,
        _ => return false,
    });
    true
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
            let schedule = (w - SP_2) * 0.6;
            i.button(
                f,
                Area(x, 412., schedule, 36.),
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
                Area(x + schedule + SP_2, 412., w - schedule - SP_2, 36.),
                crate::wallpaper::OPEN,
                &format!("{}…", language.text("Wallpaper")),
                false,
            );
        }
    }
}
