//! Only the Audio/Sinks section of wpctl is a source of output targets.
use super::{command, parse, Output, LOWER, MUTE, RAISE, REFRESH, SINK};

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

fn read() -> Reading {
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

fn change(id: usize, target: Option<&Sink>) -> Result<(), &'static str> {
    let mut device = SINK.to_owned();
    if let Some(last) = target {
        // PipeWire can reuse a numeric id after hot-unplug. Compare it with
        // the visible output again, including its default role, before use.
        if !inventory()?.contains(last) {
            return Err("Outputs changed. Choose an output again.");
        }
        device = last.id.to_string();
        if !last.selected {
            command(&["set-default", &device])?;
            // WirePlumber applies the new default asynchronously.
            std::thread::sleep(std::time::Duration::from_millis(150));
            return Ok(());
        }
    }
    match id {
        LOWER => command(&["set-volume", &device, "5%-"])?,
        RAISE => command(&["set-volume", "--limit", "1.0", &device, "5%+"])?,
        MUTE => command(&["set-mute", &device, "toggle"])?,
        _ => return Err("Unknown audio control"),
    };
    Ok(())
}

pub(super) fn request(id: usize, target: Option<Sink>) -> Reading {
    if id == REFRESH {
        return read();
    }
    let result = change(id, target.as_ref());
    let mut observed = read();
    observed.message = match result {
        Err(message) => Some(message),
        Ok(())
            if target.as_ref().is_some_and(|expected| {
                !current(&observed.sinks)
                    .is_some_and(|s| s.id == expected.id && s.label == expected.label)
            }) =>
        {
            Some("Output change could not be confirmed")
        }
        _ => None,
    };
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
