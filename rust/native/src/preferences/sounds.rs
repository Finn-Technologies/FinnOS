//! Values displayed by the Sound panel. Interface playback is not available.
use super::{assignments, settings};
use std::io;

/// The saved choices are independent of the live output device and its volume.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InterfaceSounds {
    /// An unrecognized alert is neither the default nor a filename to open.
    pub alert: Option<&'static str>,
    pub volume: u8,
    pub startup: bool,
    pub effects: bool,
    pub feedback: bool,
}

impl Default for InterfaceSounds {
    fn default() -> Self {
        Self {
            alert: Some("Default"),
            volume: 75,
            startup: true,
            effects: true,
            feedback: true,
        }
    }
}

impl InterfaceSounds {
    pub fn load() -> io::Result<Self> {
        settings().map(|text| Self::parse(&text))
    }

    fn parse(text: &str) -> Self {
        let mut saved = Self::default();
        for (key, value) in assignments(text) {
            // Match SettingsData in sys_files.cpp, including case and duplicate keys.
            let enabled = matches!(value, "1" | "true" | "TRUE" | "yes");
            match key {
                "alert_sound" if !value.is_empty() => {
                    saved.alert = ["Default", "Crystal", "Glass", "Pulse", "Subtle"]
                        .into_iter()
                        .find(|name| *name == value);
                }
                "alert_volume" => {
                    if let Ok(percent) = value.parse::<i32>() {
                        saved.volume = percent.clamp(0, 100) as u8;
                    }
                }
                "startup_sound" => saved.startup = enabled,
                "ui_sounds" => saved.effects = enabled,
                "volume_feedback" => saved.feedback = enabled,
                _ => {}
            }
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_overrides_match_desktop_settings() {
        let defaults = InterfaceSounds::parse("dark=1\n");
        assert_eq!(defaults.alert, Some("Default"));
        assert_eq!(defaults.volume, 75);
        assert!(defaults.startup && defaults.effects && defaults.feedback);
        let saved = InterfaceSounds::parse(
            "alert_sound=Glass\nalert_sound=\nalert_volume=102\nalert_volume = +32 \r\n\
             alert_volume=3.2\nstartup_sound=TRUE\nui_sounds=1\nui_sounds=0\nvolume_feedback=yes\n",
        );
        assert_eq!(saved.alert, Some("Glass"));
        assert_eq!(saved.volume, 32);
        assert!(saved.startup && !saved.effects && saved.feedback);
        for (raw, expected) in [("-14", 0), ("201", 100), ("2147483648", 75)] {
            assert_eq!(
                InterfaceSounds::parse(&format!("alert_volume={raw}")).volume,
                expected
            );
        }
    }

    #[test]
    fn only_known_alerts_are_visible_and_switches_use_the_desktop_boolean_set() {
        for name in ["Default", "Crystal", "Glass", "Pulse", "Subtle"] {
            assert_eq!(
                InterfaceSounds::parse(&format!("alert_sound={name}")).alert,
                Some(name)
            );
        }
        let saved = InterfaceSounds::parse(
            "alert_sound=Glass\nalert_sound=/custom/alert.wav\nstartup_sound=on\n\
             ui_sounds=True\nvolume_feedback=0\n\u{a0}volume_feedback=1",
        );
        assert_eq!(saved.alert, None);
        assert!(!saved.startup && !saved.effects && !saved.feedback);
    }
}
