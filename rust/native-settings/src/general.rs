//! The compact sidebar keeps its original destinations. Less common pages
//! are available from General and through search in the same window.
use crate::{ABOUT, PAGES};
use finn_native::{
    tokens::*,
    window::{Action, Input},
    Area, Frame,
};

pub const MORE: usize = 40;
// Keep row focus independent from a matching sidebar search result.
const FIRST_LINK: usize = MORE + 1;

pub fn target(id: usize) -> Option<usize> {
    let index = id.checked_sub(FIRST_LINK)?;
    (index < PAGES.len() - ABOUT - 1).then(|| ABOUT + 1 + index)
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
    name: Option<&str>,
    language: crate::i18n::Language,
) {
    let x = left + SP_3;
    let w = width - 2. * SP_3;
    f.card(Area(x, 64., w, 54.), false);
    f.label(
        language.text("Hostname"),
        x + SP_3,
        79.,
        LABEL,
        w - SP_6,
        WINDOW_CAPTION,
    );
    let name = name.unwrap_or_else(|| language.text("Unavailable"));
    let available = w - SP_6;
    #[cfg(feature = "sdk-preferences")]
    let available = {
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
    f.label(name, x + SP_3, 101., BODY, available, WINDOW_INK);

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
        f.label(language.text(title), x + SP_3, y + 19., BODY, w - 48., ink);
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
                    Some(&"long-name-".repeat(15)),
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
