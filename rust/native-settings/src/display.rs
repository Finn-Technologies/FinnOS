//! Physical display capabilities are independent of the Wayland window size.
#[cfg(feature = "sdk-preferences")]
pub mod modes;
use crate::details::{Cell, Row, Snapshot, Source};
use finn_system::{
    display,
    telemetry::{self, BacklightInfo},
};
use std::{fs, path::Path};

pub const SOURCE: Source = Source {
    read: crate::details::Reader::Rows(|| {
        snapshot(
            Path::new(display::DRM_CLASS_PATH),
            telemetry::read_backlights(),
        )
    }),
    loading: "Reading displays…",
    empty: "No connected displays reported",
    more: "Open full display settings",
};

#[cfg(feature = "sdk-preferences")]
pub fn summary(
    mode: finn_native::window::OutputMode,
    labels: crate::i18n::Language,
) -> crate::details::Summary {
    use crate::{details::Stat, i18n::Language};
    let rate = match mode.refresh_millihertz {
        Some(rate) if rate > 0 => {
            let mut value = (rate / 1000).to_string();
            if rate % 1000 != 0 {
                value.push(if labels == Language::English {
                    '.'
                } else {
                    ','
                });
                value.push_str(format!("{:03}", rate % 1000).trim_end_matches('0'));
            }
            format!("{value} Hz").into()
        }
        _ => "Unavailable".into(),
    };
    [
        Stat {
            label: "Resolution",
            value: format!("{} × {}", mode.width, mode.height).into(),
            alert: false,
        },
        Stat {
            label: "Refresh rate",
            value: rate,
            alert: false,
        },
    ]
}

fn backlight(info: BacklightInfo) -> Option<Row> {
    if info.max_brightness == 0 || info.brightness > info.max_brightness {
        return None;
    }
    let level = 100. * f64::from(info.brightness) / f64::from(info.max_brightness);
    Some(Row {
        title: "Backlight setting".into(),
        state: Cell::Percent(level.round_ties_even() as u32),
        detail: info.name.into(),
    })
}

fn snapshot(root: &Path, lights: Vec<BacklightInfo>) -> Snapshot {
    let mut rows: Vec<_> = lights.into_iter().filter_map(backlight).collect();
    let Ok(entries) = fs::read_dir(root) else {
        if rows.is_empty() {
            return Err("Cannot read display connectors");
        }
        rows.push(Row {
            title: "Displays".into(),
            state: "Unavailable".into(),
            detail: "Cannot read display connectors".into(),
        });
        return Ok(rows);
    };
    let mut connectors: Vec<_> = entries.filter_map(Result::ok).collect();
    connectors.sort_by_key(|e| e.file_name());
    let mut capabilities = Vec::new();
    for entry in connectors {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if !name.starts_with("card") || !name.contains('-') {
            continue;
        }
        let status = fs::read_to_string(path.join("status")).unwrap_or_default();
        if status.trim() == "disconnected" {
            continue;
        }
        if status.trim() != "connected" {
            rows.push(Row {
                title: name.into(),
                state: "Unknown".into(),
                detail: "Connection status unavailable".into(),
            });
            continue;
        }
        let reported: Vec<_> = fs::read_to_string(path.join("modes"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect();
        let edid = fs::read(path.join("edid")).unwrap_or_default();
        let modes = display::intersect_modes(&reported, &display::parse_edid(&edid));
        rows.push(Row {
            title: name.clone().into(),
            state: "Connected".into(),
            detail: match modes.len() {
                0 => "No modes reported".into(),
                1 => "1 available mode".into(),
                n => Cell::Format("%1 available modes", n.to_string()),
            },
        });
        // Neither the DRM list order nor the first EDID timing tells us the
        // current resolution. Leave changes to the existing display service.
        for mode in modes {
            capabilities.push(Row {
                title: format!("{} × {}", mode.width, mode.height).into(),
                state: if mode.refresh_hz > 0 {
                    format!("{} Hz", mode.refresh_hz)
                } else {
                    String::new()
                }
                .into(),
                detail: Cell::Format("Available on %1", name.clone()),
            });
        }
    }
    rows.extend(capabilities);
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn live_output_keeps_physical_pixels_and_localizes_only_the_frequency() {
        use crate::i18n::Language::{English, German, Turkish};
        use finn_native::window::OutputMode;
        for (rate, labels, expected) in [
            (None, English, "Unavailable"),
            (Some(0), English, "Unavailable"),
            (Some(60_000), German, "60 Hz"),
            (Some(59_940), English, "59.94 Hz"),
            (Some(59_940), German, "59,94 Hz"),
            (Some(60_001), Turkish, "60,001 Hz"),
        ] {
            let mode = OutputMode {
                width: 2560,
                height: 1664,
                refresh_millihertz: rate,
            };
            let [resolution, hz] = summary(mode, labels);
            assert_eq!(resolution.value.render(labels), "2560 × 1664");
            assert_eq!(hz.value.render(labels), expected);
        }
    }

    #[test]
    fn only_reported_backlight_levels_are_displayed() {
        let info = |brightness, max_brightness| BacklightInfo {
            name: "panel".into(),
            brightness,
            max_brightness,
        };
        assert!(backlight(info(0, 0)).is_none());
        assert!(backlight(info(11, 10)).is_none());
        assert_eq!(backlight(info(0, 10)).unwrap().english().state, "0%");
        assert_eq!(backlight(info(2, 3)).unwrap().english().state, "67%");
    }

    #[test]
    fn connector_snapshot_keeps_each_display_and_never_invents_a_current_mode() {
        let root = std::env::temp_dir().join(format!("settings-displays-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        assert!(snapshot(&root, vec![]).unwrap().is_empty());
        for (name, status, modes) in [
            ("card1-HDMI-A-1", "connected", "bad\n"),
            (
                "card0-eDP-1",
                "connected",
                "1920x1080\n1920x1080\n1280x720@60\n",
            ),
            ("card0-DP-1", "disconnected", "800x600\n"),
            ("card0-DP-2", "unknown", "800x600\n"),
        ] {
            let dir = root.join(name);
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("status"), status).unwrap();
            fs::write(dir.join("modes"), modes).unwrap();
        }
        let rows = snapshot(&root, vec![]).unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert!(snapshot(&root, vec![]).is_err());
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0].english().state, "Unknown");
        assert_eq!(rows[1].english().detail, "2 available modes");
        assert_eq!(rows[2].english().detail, "No modes reported");
        assert_eq!(rows[3].english().title, "1920 × 1080");
        assert!(rows[3].english().state.is_empty());
        assert_eq!(rows[4].english().state, "60 Hz");
        assert_eq!(rows[4].english().detail, "Available on card0-eDP-1");
    }
}
