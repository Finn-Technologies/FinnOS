//! The original four FinnUI swatches and the installed app's eight
//! preference values share navigation and save through the same API.
use super::presets::PRESETS;
use crate::i18n::Language;
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};

const THEME: [Pair; 4] = [ACCENT, SUCCESS, WARNING, DANGER];
const FIRST_THEME: usize = 24;
const FIRST_PRESET: usize = 280;
const COUNT: usize = THEME.len() + PRESETS.len();

fn id(index: usize) -> usize {
    if index < THEME.len() {
        FIRST_THEME + index
    } else {
        FIRST_PRESET + index - THEME.len()
    }
}

fn index(action: Action) -> Option<usize> {
    let Action::Control(target) = action else {
        return None;
    };
    (0..COUNT).find(|&n| id(n) == target)
}

fn color(n: usize) -> u32 {
    if let Some(token) = THEME.get(n) {
        return token.0;
    }
    let [r, g, b] = PRESETS[n - THEME.len()].1;
    u32::from_be_bytes([255, r, g, b])
}

pub(super) fn preference(target: usize) -> Option<[u8; 3]> {
    let [_, r, g, b] = color(index(Action::Control(target))?).to_be_bytes();
    Some([r, g, b])
}

pub fn navigate(key: NamedKey, i: &mut Input) -> bool {
    let Some(current) = index(i.focus) else {
        return false;
    };
    let next = match key {
        NamedKey::ArrowLeft => current.saturating_sub(1),
        NamedKey::ArrowRight => (current + 1).min(COUNT - 1),
        NamedKey::Home => 0,
        NamedKey::End => COUNT - 1,
        _ => return false,
    };
    i.focus = Action::Control(id(next));
    true
}

fn name(value: u32, language: Language) -> String {
    let rgb = format!("#{:06X}", value & 0xffffff);
    let [_, r, g, b] = value.to_be_bytes();
    match PRESETS.iter().find(|(_, v)| *v == [r, g, b]) {
        Some((key, _)) => format!("{}  {rgb}", language.text(key)),
        None => rgb,
    }
}

fn target(x: f32, w: f32, n: usize) -> Area {
    // Leave the original desktop hit areas intact. At smaller widths
    // move the smaller group beside the caption to retain full targets.
    let wide = w >= 472.;
    let right = x + w - SP_3;
    if n < THEME.len() {
        if wide {
            Area(x + SP_3 + n as f32 * 46., 303., 38., 38.)
        } else {
            Area(right - (THEME.len() - n) as f32 * 36., 269., 36., 36.)
        }
    } else {
        let step = if wide {
            32.
        } else {
            ((w - SP_6) / PRESETS.len() as f32).floor().min(42.)
        };
        let end = if wide {
            right
        } else {
            x + (w + step * PRESETS.len() as f32) / 2.
        };
        Area(
            end - (COUNT - n) as f32 * step,
            if wide { 303. } else { 308. },
            step,
            38.,
        )
    }
}

pub(super) fn paint(f: &mut Frame, i: &mut Input, x: f32, w: f32, busy: bool, language: Language) {
    let active = f.theme.accent.unwrap_or(ACCENT.0);
    f.card(Area(x, 264., w, 90.), false);
    let title = language.text("Accent color");
    let preview = if busy {
        None
    } else {
        index(i.hover).or_else(|| index(i.focus))
    };
    let caption = name(active, language);
    let candidate = preview
        .map(color)
        .filter(|v| *v != active)
        .map(|v| name(v, language));
    if w >= 472. {
        f.label(
            &format!("{title}   {caption}"),
            x + SP_3,
            284.,
            LABEL,
            w - SP_6 - if candidate.is_some() { 162. } else { 0. },
            WINDOW_CAPTION,
        );
        if let Some(text) = candidate {
            let width = f.measure(&text, LABEL).ceil().min(150.);
            f.label(&text, x + w - SP_3 - width, 284., LABEL, width, WINDOW_INK);
        }
    } else {
        let width = target(x, w, 0).0 - x - SP_6;
        f.label(
            candidate.as_deref().unwrap_or(title),
            x + SP_3,
            278.,
            LABEL,
            width,
            WINDOW_CAPTION,
        );
        f.label(&caption, x + SP_3, 297., LABEL, width, WINDOW_INK);
    }
    for n in 0..COUNT {
        let a = target(x, w, n);
        let action = Action::Control(id(n));
        if !busy {
            i.register(a, action);
        }
        let selected = active == color(n);
        let original = n < THEME.len() && w >= 472.;
        let cx = a.0 + a.2 / 2.;
        let cy = a.1 + a.3 / 2.;
        let circle = |d: f32| Area(cx - d / 2., cy - d / 2., d, d);
        let fill = if selected {
            Some(WINDOW_SELECTION)
        } else if busy {
            None
        } else {
            i.highlight(action)
        };
        let focus = !busy && i.focus == action;
        if original || focus || fill.is_some() {
            let size = if original { 38. } else { 30. };
            if focus {
                f.rect(circle(size), R_PILL, WINDOW_INK, None);
                f.rect(circle(size - 4.), R_PILL, TILE, None);
            }
            f.rect(
                circle(if focus { size - 4. } else { size }),
                R_PILL,
                fill.unwrap_or(TILE),
                None,
            );
        }
        let size = if original { 26. } else { 22. };
        if selected {
            f.rect(circle(size), R_PILL, WINDOW_INK, None);
        }
        f.rect(
            circle(if selected { size - 4. } else { size }),
            R_PILL,
            Pair(color(n), color(n)),
            None,
        );
        if selected {
            f.rect(circle(7.), R_PILL, KNOB, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn keep_every_choice_inside_its_own_click_target() {
        let mut renderer = Renderer::new().unwrap();
        for (left, w) in [
            (0., 336.),
            (0., 361.),
            (199., 471.),
            (200., 472.),
            (250., 526.),
        ] {
            let mut input = Input::default();
            let mut frame = renderer
                .frame((left + w + 24.) as u32, 480, 1., Theme::default())
                .unwrap();
            for busy in [false, true] {
                input.chrome(&mut frame, left + w + 24.);
                paint(
                    &mut frame,
                    &mut input,
                    left + 12.,
                    w,
                    busy,
                    Language::German,
                );
                for n in 0..COUNT {
                    let Area(x, y, width, height) = target(left + 12., w, n);
                    assert!(
                        x >= left + 12.
                            && x + width <= left + w + 12.
                            && y >= 264.
                            && y + height <= 354.
                    );
                    assert!(width >= 32. && height >= 36.);
                    let expected = if busy {
                        Action::None
                    } else {
                        Action::Control(id(n))
                    };
                    for dx in [1., width / 2., width - 1.] {
                        assert_eq!(input.hit(x + dx, y + height / 2.), expected);
                    }
                }
            }
        }
    }

    #[test]
    fn appearance_keys_preserve_the_choice_with_modifiers() {
        use super::super::{navigate as move_focus, DARK, FULL, LIGHT, REDUCED};
        let mut i = Input::default();
        for selected in [DARK, LIGHT, FULL, REDUCED, id(0), id(5), id(COUNT - 1)] {
            for (shift, command) in [(true, false), (false, true), (true, true)] {
                i.shift = shift;
                i.shortcut = command;
                for key in [
                    NamedKey::Home,
                    NamedKey::End,
                    NamedKey::ArrowLeft,
                    NamedKey::ArrowRight,
                ] {
                    i.focus = Action::Control(selected);
                    i.pressed = Action::Control(id(1));
                    assert!(!move_focus(key, &mut i));
                    assert_eq!(i.focus, Action::Control(selected));
                    assert_eq!(i.pressed, Action::Control(id(1)));
                }
            }
        }
    }

    #[test]
    fn appearance_keys_release_a_press_after_keyboard_navigation() {
        use super::super::{navigate as move_focus, DARK, FULL, LIGHT, REDUCED};
        let mut i = Input::default();
        for (from, key, to) in [
            (LIGHT, NamedKey::ArrowRight, DARK),
            (REDUCED, NamedKey::Home, FULL),
            (id(0), NamedKey::End, id(COUNT - 1)),
            (id(4), NamedKey::ArrowLeft, id(3)),
        ] {
            i.focus = Action::Control(from);
            i.pressed = i.focus;
            assert!(move_focus(key, &mut i));
            assert_eq!(i.focus, Action::Control(to));
            assert_eq!(i.pressed, Action::None);
        }
    }

    #[test]
    fn keyboard_traversal_preserves_the_four_theme_values_and_all_user_choices() {
        let mut i = Input::default();
        i.focus = Action::Control(super::super::MORE);
        assert!(!navigate(NamedKey::Home, &mut i));
        i.focus = Action::Control(FIRST_THEME);
        let expected = THEME.map(|p| {
            let [_, r, g, b] = p.0.to_be_bytes();
            [r, g, b]
        });
        for (n, rgb) in expected
            .into_iter()
            .chain(PRESETS.map(|(_, v)| v))
            .enumerate()
        {
            assert_eq!(i.focus, Action::Control(id(n)));
            assert_eq!(preference(id(n)), Some(rgb));
            assert!(navigate(NamedKey::ArrowRight, &mut i));
        }
        assert_eq!(i.focus, Action::Control(id(COUNT - 1)));
        assert!(navigate(NamedKey::Home, &mut i));
        assert!(navigate(NamedKey::ArrowLeft, &mut i));
        assert_eq!(i.focus, Action::Control(FIRST_THEME));
        assert!(navigate(NamedKey::End, &mut i));
        assert_eq!(i.focus, Action::Control(id(COUNT - 1)));
        assert!(preference(id(COUNT)).is_none());
        assert!(preference(FIRST_THEME - 1).is_none());
        assert!(preference(super::super::MORE).is_none());
    }

    #[test]
    fn unknown_accents_remain_literal_and_named_presets_use_the_catalog() {
        assert_eq!(name(0xff010203, Language::German), "#010203");
        for (n, (key, _)) in PRESETS.into_iter().enumerate() {
            let rgb = color(THEME.len() + n);
            for lang in [Language::German, Language::Turkish] {
                assert_eq!(
                    name(rgb, lang),
                    format!("{}  #{:06X}", lang.text(key), rgb & 0xffffff)
                );
            }
        }
    }
}
