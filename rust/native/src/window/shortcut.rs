//! Keep shortcuts on the active layout for Latin letters (including
//! AZERTY and QWERTZ). On other scripts use the letter's physical
//! position so the user can issue commands without switching layouts.
use super::{Key, ModifiersState, NamedKey};
use rustybuzz::script;
use winit::keyboard::{KeyCode, PhysicalKey};

pub(super) fn ask(key: &Key, modifiers: ModifiersState) -> bool {
    // Ctrl and Super are interchangeable for editing, but only Ctrl
    // participates in FinnOS's app-level assistant shortcut.
    modifiers == (ModifiersState::CONTROL | ModifiersState::SHIFT)
        && (matches!(key, Key::Named(NamedKey::Space))
            || matches!(key, Key::Character(text) if text == " "))
}

pub(super) fn resolve(logical: &mut Key, physical: PhysicalKey, modifiers: ModifiersState) {
    if modifiers.alt_key() || !(modifiers.control_key() || modifiers.super_key()) {
        return;
    }
    let (Key::Character(text), PhysicalKey::Code(code)) = (logical, physical) else {
        return;
    };
    // Don't turn punctuation, composed sequences or a Latin layout's
    // accented letters into commands like Cut or Paste.
    let mut chars = text.chars();
    let Some(ch) = chars.next() else { return };
    if ch.is_ascii() || !ch.is_alphabetic() || chars.next().is_some() {
        return;
    }
    if matches!(
        crate::font::buffer(text).script(),
        script::LATIN | script::COMMON | script::INHERITED | script::UNKNOWN
    ) {
        return;
    }
    let letter = match code {
        KeyCode::KeyA => "a",
        KeyCode::KeyB => "b",
        KeyCode::KeyC => "c",
        KeyCode::KeyD => "d",
        KeyCode::KeyE => "e",
        KeyCode::KeyF => "f",
        KeyCode::KeyG => "g",
        KeyCode::KeyH => "h",
        KeyCode::KeyI => "i",
        KeyCode::KeyJ => "j",
        KeyCode::KeyK => "k",
        KeyCode::KeyL => "l",
        KeyCode::KeyM => "m",
        KeyCode::KeyN => "n",
        KeyCode::KeyO => "o",
        KeyCode::KeyP => "p",
        KeyCode::KeyQ => "q",
        KeyCode::KeyR => "r",
        KeyCode::KeyS => "s",
        KeyCode::KeyT => "t",
        KeyCode::KeyU => "u",
        KeyCode::KeyV => "v",
        KeyCode::KeyW => "w",
        KeyCode::KeyX => "x",
        KeyCode::KeyY => "y",
        KeyCode::KeyZ => "z",
        _ => return,
    };
    *text = letter.into();
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;

    #[test]
    fn only_control_shift_space_asks_the_current_app() {
        let ctrl = ModifiersState::CONTROL;
        let shift = ModifiersState::SHIFT;
        let chord = ctrl | shift;
        for key in [Key::Named(NamedKey::Space), Key::Character(" ".into())] {
            assert!(ask(&key, chord));
            for other in [
                ModifiersState::empty(),
                ctrl,
                shift,
                ModifiersState::SUPER | shift,
                chord | ModifiersState::ALT,
                chord | ModifiersState::SUPER,
            ] {
                assert!(!ask(&key, other));
            }
        }
        assert!(!ask(&Key::Named(NamedKey::Enter), chord));
        assert!(!ask(&Key::Character("\u{a0}".into()), chord));
    }

    fn translated(s: &str, code: KeyCode, mods: ModifiersState) -> Key {
        let mut key = Key::Character(s.into());
        resolve(&mut key, PhysicalKey::Code(code), mods);
        key
    }

    #[test]
    fn fallback_requires_a_shortcut_and_one_non_latin_letter() {
        for (ch, code, expected) in [
            ("ф", KeyA, "a"),
            ("Ψ", KeyC, "c"),
            ("ש", KeyA, "a"),
            ("ر", KeyV, "v"),
            ("Я", KeyZ, "z"),
        ] {
            for modifier in [
                ModifiersState::CONTROL,
                ModifiersState::SUPER | ModifiersState::SHIFT,
            ] {
                assert_eq!(
                    translated(ch, code, modifier),
                    Key::Character(expected.into())
                );
            }
            for modifier in [
                ModifiersState::empty(),
                ModifiersState::SHIFT,
                ModifiersState::ALT,
                ModifiersState::CONTROL | ModifiersState::ALT,
            ] {
                assert_eq!(translated(ch, code, modifier), Key::Character(ch.into()));
            }
        }
    }

    #[test]
    fn logical_layout_and_non_letter_keys_win() {
        for (ch, code) in [
            ("a", KeyQ),
            ("q", KeyA),
            ("z", KeyY),
            ("é", KeyX),
            ("İ", KeyF),
            ("…", KeyC),
            ("аі", KeyV),
            ("ז", Digit1),
            ("[", BracketLeft),
        ] {
            assert_eq!(
                translated(ch, code, ModifiersState::CONTROL),
                Key::Character(ch.into())
            );
        }
        for mut key in [
            Key::Named(super::super::NamedKey::Tab),
            Key::Dead(Some('^')),
        ] {
            let original = key.clone();
            resolve(&mut key, PhysicalKey::Code(KeyA), ModifiersState::CONTROL);
            assert_eq!(key, original);
        }
    }
}
