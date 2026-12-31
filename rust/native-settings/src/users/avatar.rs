//! The installed user's eight immediate choices. No account editing,
//! file picker or access to other users' settings is needed.
use crate::i18n::Language;
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Avatar, Frame,
};

const FIRST: usize = 380;
const COUNT: usize = Avatar::CHOICES.len();

pub fn choice(id: usize) -> Option<Avatar> {
    Avatar::CHOICES.get(id.checked_sub(FIRST)?).copied()
}

fn preview(action: Action) -> Option<Avatar> {
    match action {
        Action::Control(id) => choice(id),
        _ => None,
    }
}

pub fn navigate(key: NamedKey, i: &mut Input) -> bool {
    let Action::Control(id) = i.focus else {
        return false;
    };
    if choice(id).is_none() || i.shift || i.shortcut {
        return false;
    }
    let last = FIRST + COUNT - 1;
    i.focus = Action::Control(match key {
        NamedKey::ArrowLeft => (id - 1).max(FIRST),
        NamedKey::ArrowRight => (id + 1).min(last),
        NamedKey::Home => FIRST,
        NamedKey::End => last,
        _ => return false,
    });
    i.pressed = Action::None;
    true
}

pub fn paint(f: &mut Frame, i: &mut Input, Area(x, y, w, h): Area, busy: bool, labels: Language) {
    let active = f.avatar();
    let candidate = if busy {
        None
    } else {
        preview(i.hover).or_else(|| preview(i.focus))
    };
    let selected = labels.text(candidate.unwrap_or(active).name());
    let title = labels.text("Avatar color");
    let wide = w >= 420.;
    let step = ((w - SP_6) / COUNT as f32)
        .floor()
        .min(if wide { 32. } else { 40. });
    let row = step * COUNT as f32;
    f.rect(Area(x + 1., y, w - 2., 1.), 0., WINDOW_DIVIDER, None);
    let (start, cy) = if wide {
        let width = w - row - SP_6;
        f.label(title, x + SP_3, y + 19., LABEL, width, WINDOW_INK);
        f.label(selected, x + SP_3, y + 40., LABEL, width, WINDOW_CAPTION);
        (x + w - row - SP_3, y + h / 2.)
    } else {
        let width = f.measure(selected, LABEL).ceil().min(w / 2. - SP_3);
        f.label(
            title,
            x + SP_3,
            y + 13.,
            LABEL,
            w - width - SP_6 - SP_2,
            WINDOW_INK,
        );
        f.label(
            selected,
            x + w - SP_3 - width,
            y + 13.,
            LABEL,
            width,
            WINDOW_CAPTION,
        );
        (x + (w - row) / 2., y + h - 20.)
    };
    for (n, color) in Avatar::CHOICES.iter().copied().enumerate() {
        let action = Action::Control(FIRST + n);
        let left = start + step * n as f32;
        let circle = |d: f32| Area(left + (step - d) / 2., cy - d / 2., d, d);
        if !busy {
            i.register(Area(left, cy - 18., step, 36.), action);
            if i.focus == action {
                f.rect(circle(30.), R_PILL, f.theme.focus_ring(), None);
                f.rect(circle(26.), R_PILL, TILE, None);
            } else if let Some(fill) = i.highlight(action) {
                f.rect(circle(30.), R_PILL, fill, None);
            }
        }
        if color == active {
            f.rect(circle(24.), R_PILL, WINDOW_INK, None);
            f.rect(circle(20.), R_PILL, TILE, None);
        }
        f.avatar_swatch(circle(18.), color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_space_modified_navigation_does_not_change_the_preview() {
        let mut i = Input::default();
        let current = Action::Control(FIRST + 2);
        i.focus = current;
        i.pressed = current;
        for (shift, shortcut) in [(true, false), (false, true), (true, true)] {
            i.shift = shift;
            i.shortcut = shortcut;
            for key in [
                NamedKey::ArrowRight,
                NamedKey::ArrowLeft,
                NamedKey::Home,
                NamedKey::End,
            ] {
                assert!(!navigate(key, &mut i));
                assert_eq!(i.focus, current);
                assert_eq!(i.pressed, current);
            }
        }
        i.shift = false;
        i.shortcut = false;
        assert!(navigate(NamedKey::Home, &mut i));
        assert_eq!(i.focus, Action::Control(FIRST));
        assert_eq!(i.pressed, Action::None);
    }

    #[test]
    fn focus_stays_inside_the_palette_without_consuming_page_navigation() {
        let mut input = Input::default();
        assert!(!navigate(NamedKey::Home, &mut input));
        assert_eq!(choice(FIRST - 1), None);
        assert_eq!(choice(usize::MAX), None);
        input.focus = Action::Control(FIRST);
        for (k, n) in [
            (NamedKey::ArrowLeft, 0),
            (NamedKey::End, COUNT - 1),
            (NamedKey::ArrowRight, COUNT - 1),
            (NamedKey::ArrowLeft, COUNT - 2),
            (NamedKey::Home, 0),
            (NamedKey::ArrowRight, 1),
        ] {
            assert!(navigate(k, &mut input));
            assert_eq!(preview(input.focus), Some(Avatar::CHOICES[n]));
        }
        assert!(!navigate(NamedKey::PageDown, &mut input));
        assert!(!navigate(NamedKey::Enter, &mut input));
    }
}
