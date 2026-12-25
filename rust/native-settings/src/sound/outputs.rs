//! Only the Audio/Sinks section of wpctl is a source of output targets.
use super::{command, parse, Output, SINK};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Sink {
    pub id: u32,
    pub label: String,
    pub selected: bool,
}

type List = Result<Vec<Sink>, &'static str>;

fn sinks(text: &str) -> List {
    let invalid = "Cannot identify audio outputs";
    let mut audio = false;
    let mut reading = false;
    let mut result: Vec<Sink> = Vec::new();
    for line in text.lines() {
        let line = line
            .trim_start_matches(|c: char| c.is_whitespace() || "│├└─".contains(c))
            .trim_end();
        if line.is_empty() {
            continue;
        }
        if line == "Audio" {
            audio = true;
            continue;
        }
        if !audio {
            continue;
        }
        if matches!(line, "Video" | "Settings") {
            break;
        }
        if line == "Sinks:" {
            reading = true;
            continue;
        }
        if !reading {
            continue;
        }
        if matches!(
            line,
            "Sources:"
                | "Filters:"
                | "Streams:"
                | "Devices:"
                | "Sink endpoints:"
                | "Source endpoints:"
        ) {
            break;
        }
        let selected = line.starts_with('*');
        let (number, description) = line
            .strip_prefix('*')
            .unwrap_or(line)
            .trim_start()
            .split_once(". ")
            .ok_or(invalid)?;
        let id = number
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or(invalid)?;
        let label = description
            .rsplit_once(" [vol:")
            .map_or(description, |s| s.0)
            .trim();
        if label.is_empty()
            || label.chars().any(char::is_control)
            || result
                .iter()
                .any(|s| s.id == id || (s.selected && selected))
        {
            return Err(invalid);
        }
        if !matches!(label, "Dummy Output" | "auto_null") {
            result.push(Sink {
                id,
                label: label.into(),
                selected,
            });
        }
    }
    if !reading {
        return Err(invalid);
    }
    Ok(result)
}

fn inventory() -> List {
    sinks(&command(&["status"])?)
}

fn current(list: &[Sink]) -> Option<&Sink> {
    list.iter().find(|sink| sink.selected)
}

pub(super) struct Reading {
    pub volume: Output,
    pub sinks: Vec<Sink>,
    pub message: Option<&'static str>,
}

impl Reading {
    fn warn(mut self, message: &'static str) -> Self {
        self.message = Some(message);
        self
    }

    fn confirms(&self, target: Option<&Sink>, expected: (f32, bool)) -> bool {
        current(&self.sinks) == target
            && self.volume.is_ok_and(|(level, muted)| {
                level.round() == expected.0.round() && muted == expected.1
            })
    }
}

const REPLACED: &str = "Outputs changed. Choose an output again.";
const UNCONFIRMED: &str = "Volume change could not be confirmed";

pub(super) enum Change {
    Lower,
    Raise,
    Mute,
    #[cfg(feature = "sdk-preferences")]
    Level(u8),
}

impl Change {
    fn expected(&self, (level, muted): (f32, bool)) -> (f32, bool) {
        match self {
            Self::Lower => ((level - 5.).max(0.), muted),
            Self::Raise => ((level + 5.).min(100.), muted),
            Self::Mute => (level, !muted),
            #[cfg(feature = "sdk-preferences")]
            Self::Level(percent) => (f32::from((*percent).min(100)), muted),
        }
    }

    pub fn apply(self, target: Option<Sink>, previous: (f32, bool)) -> Reading {
        // wpctl can reuse a numeric ID. Check the name, default role,
        // level and mute state again before replacing the visible value.
        let before = read();
        if current(&before.sinks) != target.as_ref() {
            return before.warn(REPLACED);
        }
        if before.volume != Ok(previous) {
            return before.warn("Output level changed. Try again.");
        }
        let device = target
            .as_ref()
            .map_or_else(|| SINK.to_owned(), |s| s.id.to_string());
        let expected = self.expected(previous);
        let outcome = match self {
            Self::Lower => command(&["set-volume", &device, "5%-"]),
            Self::Raise => command(&["set-volume", "--limit", "1.0", &device, "5%+"]),
            Self::Mute => command(&["set-mute", &device, if expected.1 { "1" } else { "0" }]),
            #[cfg(feature = "sdk-preferences")]
            Self::Level(_) => {
                if target.is_none() {
                    return before.warn(REPLACED);
                }
                let gain = format!("{:.2}", expected.0 / 100.);
                command(&["set-volume", "--limit", "1.0", &device, &gain])
            }
        };
        let changed = read();
        if let Err(error) = outcome {
            return changed.warn(error);
        }
        if !changed.confirms(target.as_ref(), expected) {
            return changed.warn(UNCONFIRMED);
        }
        // Moving the slider above zero restores sound. Never unmute at
        // the old (possibly much higher) gain on a failed or deferred write.
        #[cfg(feature = "sdk-preferences")]
        if matches!(self, Self::Level(_)) && previous.1 && expected.0 > 0. {
            if let Err(error) = command(&["set-mute", &device, "0"]) {
                return read().warn(error);
            }
            let audible = read();
            if !audible.confirms(target.as_ref(), (expected.0, false)) {
                return audible.warn(UNCONFIRMED);
            }
            return audible;
        }
        changed
    }
}

pub(super) fn read() -> Reading {
    let (devices, target) = match inventory() {
        Ok(devices) => {
            let Some(sink) = current(&devices) else {
                return Reading {
                    volume: Err(if devices.is_empty() {
                        "No audio output available"
                    } else {
                        "No default output"
                    }),
                    sinks: devices,
                    message: None,
                };
            };
            let target = sink.id.to_string();
            (devices, target)
        }
        // Keep the original volume controls usable on versions whose
        // status format is unknown. Do not expose an unverified device list.
        Err(_) => (Vec::new(), SINK.to_owned()),
    };
    Reading {
        volume: command(&["get-volume", &target]).and_then(|s| parse(&s)),
        sinks: devices,
        message: None,
    }
}

pub(super) fn select(mut sink: Sink) -> Reading {
    let devices = match inventory() {
        Ok(list) => list,
        Err(error) => return read().warn(error),
    };
    if sink.selected || !devices.contains(&sink) {
        return read().warn(REPLACED);
    }
    if let Err(error) = command(&["set-default", &sink.id.to_string()]) {
        return read().warn(error);
    }
    // WirePlumber applies the new default asynchronously.
    std::thread::sleep(std::time::Duration::from_millis(150));
    let observed = read();
    sink.selected = true;
    if current(&observed.sinks) != Some(&sink) {
        return observed.warn("Output change could not be confirmed");
    }
    observed
}

#[cfg(test)]
mod tests {
    use super::*;
    const STATUS: &str = "Clients:\n  3. App\nAudio\n ├─ Devices:\n │  8. Card\n ├─ Sinks:\n │   14. Dummy Output [vol: 1.00]\n │ * 28. Desk 2.0 [vol: 0.44 MUTED]\n │   35. Headphones\n ├─ Sources:\n │  4. Microphone\nVideo\n ├─ Sinks:\n │ * 1. Camera";
    #[test]
    fn ignores_sources_video_and_placeholders() {
        let devices = sinks(STATUS).unwrap();
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[1].label, "Headphones");
        let selected = current(&devices).unwrap();
        assert_eq!(selected.id, 28);
        assert_eq!(selected.label, "Desk 2.0");
        assert!(current(&sinks(&STATUS.replace("* 28.", "28.")).unwrap()).is_none());
        assert!(sinks("Audio\nSinks:\n* 3. auto_null").unwrap().is_empty());
    }

    #[test]
    fn steps_are_bounded_and_mute_keeps_the_gain() {
        assert_eq!(Change::Raise.expected((98., true)), (100., true));
        assert_eq!(Change::Lower.expected((2., true)), (0., true));
        assert_eq!(Change::Mute.expected((68., false)), (68., true));
        assert_eq!(Change::Mute.expected((68., true)), (68., false));
        #[cfg(feature = "sdk-preferences")]
        assert_eq!(Change::Level(240).expected((61., true)), (100., true));
    }

    #[test]
    fn readback_requires_the_same_device_level_and_mute_state() {
        let mut reading = Reading {
            volume: parse("Volume: 0.29 [MUTED]"),
            sinks: sinks(STATUS).unwrap(),
            message: None,
        };
        let sink = current(&reading.sinks).unwrap().clone();
        assert!(reading.confirms(Some(&sink), (29., true)));
        assert!(!reading.confirms(Some(&sink), (29., false)));
        assert!(!reading.confirms(Some(&sink), (30., true)));
        assert!(!reading.confirms(None, (29., true)));
        reading.sinks[0].label.push('2');
        assert!(!reading.confirms(Some(&sink), (29., true)));
        reading.sinks.clear();
        assert!(reading.confirms(None, (29., true)));
        reading.volume = Err("Offline");
        assert!(!reading.confirms(None, (29., true)));
    }

    #[test]
    fn ambiguous_targets_are_never_offered() {
        for bad in [
            "Video\nSinks:\n* 2. Camera",
            "Audio\nSinks:\n* 2. A\n* 3. B",
            "Audio\nSinks:\n 2. A\n 2. B",
            "Audio\nSinks:\n* xx. Name",
        ] {
            assert!(sinks(bad).is_err());
        }
    }
}
