//! Read-only General snapshot. Nothing here is sampled until the panel opens.
use crate::{
    form::{Form, CANCEL, REFRESH},
    i18n::Language,
    search::Search,
};
use finn_native::{
    tokens::*,
    window::{Action, Input},
    Area, Frame,
};
use finn_system::telemetry;
use std::{fs, sync::mpsc::Receiver};

pub const OPEN: usize = 49;

#[derive(Default)]
pub struct Info {
    os: Option<String>,
    kernel: Option<String>,
    minutes: Option<u64>,
    load: Option<[f32; 3]>,
}

fn reading(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.is_empty()
        || text.len() > 512
        || text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    Some(text.to_owned())
}

// /proc/uptime gives elapsed seconds first. The other field is summed
// idle time across CPUs. Discard subsecond precision without rounding up.
fn minutes(raw: &str) -> Option<u64> {
    let seconds = raw.split_whitespace().next()?;
    let whole = match seconds.split_once('.') {
        Some((whole, frac)) if !frac.is_empty() && frac.bytes().all(|c| c.is_ascii_digit()) => {
            whole
        }
        Some(_) => return None,
        None => seconds,
    };
    if !whole.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(whole.parse::<u64>().ok()? / 60)
}

fn duration(minutes: u64, labels: Language) -> String {
    let (days, hours, mins) = (minutes / 1440, minutes / 60 % 24, minutes % 60);
    if days > 0 {
        labels
            .text("%1 d %2 h %3 min")
            .replace("%1", &days.to_string())
            .replace("%2", &hours.to_string())
            .replace("%3", &mins.to_string())
    } else if hours > 0 {
        labels
            .text("%1 h %2 min")
            .replace("%1", &hours.to_string())
            .replace("%2", &mins.to_string())
    } else {
        minutes_label(mins, labels)
    }
}

fn minutes_label(n: u64, labels: Language) -> String {
    labels.text("%1 min").replace("%1", &n.to_string())
}

fn load_label(value: f32, labels: Language) -> String {
    let text = format!("{value:.2}");
    if labels == Language::English {
        text
    } else {
        text.replace('.', ",")
    }
}

impl Info {
    fn snapshot(
        os: Option<telemetry::OsRelease>,
        kernel: Option<&str>,
        uptime: Option<&str>,
        load: Option<telemetry::LoadAverage>,
    ) -> Self {
        Self {
            os: os.and_then(|os| reading(&os.pretty_name).or_else(|| reading(&os.name))),
            kernel: kernel.and_then(reading),
            minutes: uptime.and_then(minutes),
            load: load.map(|v| [v.one, v.five, v.fifteen]).filter(|values| {
                values
                    .iter()
                    .all(|v| v.is_finite() && !v.is_sign_negative())
            }),
        }
    }

    pub fn read() -> Self {
        Self::snapshot(
            telemetry::read_os_release(),
            fs::read_to_string("/proc/sys/kernel/osrelease")
                .ok()
                .as_deref(),
            fs::read_to_string("/proc/uptime").ok().as_deref(),
            telemetry::read_loadavg(),
        )
    }
}

impl Form for Info {
    fn opener(&self) -> usize {
        OPEN
    }

    // Share the editor's Back, Escape and Refresh navigation. There
    // are no editable fields, pending requests or save actions.
    fn pending(&self) -> bool {
        false
    }
    fn poll(&mut self) -> bool {
        false
    }
    fn finished(&mut self, _: Option<String>) {}
    fn field(&mut self, _: usize) -> Option<&mut Search> {
        None
    }
    fn edited(&mut self) {}

    fn activate(&mut self, id: usize, i: &mut Input) -> Option<Receiver<Result<(), String>>> {
        if id == REFRESH {
            i.pressed = Action::None;
            *self = Self::read();
        }
        None
    }

    fn paint(
        &self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    ) {
        let x = left + SP_3;
        let w = width - SP_6;
        let start = x + SP_3;
        let inner = w - SP_6;
        let unavailable = labels.text("Unavailable");
        f.label(labels.text("System"), x, 78., SECTION, w - 116., WINDOW_INK);
        i.button_enabled(
            f,
            Area(x + w - 110., 61., 110., 34.),
            REFRESH,
            labels.text("Refresh"),
            false,
            !busy,
        );
        let uptime = self.minutes.map(|n| duration(n, labels));
        for (y, title, value) in [
            (106., "Operating system", self.os.as_deref()),
            (175., "Kernel", self.kernel.as_deref()),
            (244., "Uptime", uptime.as_deref()),
        ] {
            f.card(Area(x, y, w, 59.), false);
            f.label(
                labels.text(title),
                start,
                y + 16.,
                LABEL,
                inner,
                WINDOW_CAPTION,
            );
            f.label(
                value.unwrap_or(unavailable),
                start,
                y + 40.,
                BODY,
                inner,
                WINDOW_INK,
            );
        }

        f.card(Area(x, 313., w, 83.), false);
        f.label(
            labels.text("Load average"),
            start,
            329.,
            LABEL,
            inner,
            WINDOW_CAPTION,
        );
        if let Some(load) = self.load {
            let column = inner / 3.;
            for (n, (value, span)) in load.into_iter().zip([1, 5, 15]).enumerate() {
                let left = start + n as f32 * column;
                f.label(
                    &load_label(value, labels),
                    left,
                    353.,
                    SECTION,
                    column - SP_2,
                    WINDOW_INK,
                );
                f.label(
                    &minutes_label(span, labels),
                    left,
                    377.,
                    LABEL,
                    column - SP_2,
                    WINDOW_CAPTION,
                );
            }
        } else {
            f.label(unavailable, start, 353., BODY, inner, WINDOW_INK);
        }
        i.button_enabled(
            f,
            Area(x, 408., w, 36.),
            CANCEL,
            labels.text("Back"),
            false,
            !busy,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};
    use Language::{English, German, Turkish};

    fn sample() -> Info {
        Info::snapshot(
            Some(telemetry::parse_os_release(
                "NAME=FinnOS\nPRETTY_NAME=\"FinnOS One Preview\"\n",
            )),
            Some("6.8.1-review\n"),
            Some("93784.96 818422.00\n"),
            telemetry::parse_loadavg("1.25 2.50 8.00 1/4 55"),
        )
    }

    #[test]
    fn system_info_keeps_the_three_load_windows_and_machine_names() {
        let info = sample();
        assert_eq!(info.os.as_deref(), Some("FinnOS One Preview"));
        assert_eq!(info.kernel.as_deref(), Some("6.8.1-review"));
        assert_eq!(info.minutes, Some(1563));
        assert_eq!(info.load, Some([1.25, 2.5, 8.]));
        assert_eq!(load_label(1.25, English), "1.25");
        assert_eq!(load_label(2.5, German), "2,50");
        assert_eq!(load_label(8., Turkish), "8,00");
        let other = Info::snapshot(
            Some(telemetry::parse_os_release("NAME=Debian")),
            None,
            None,
            None,
        );
        assert_eq!(other.os.as_deref(), Some("Debian"));
        assert!(other.kernel.is_none() && other.minutes.is_none() && other.load.is_none());
    }

    #[test]
    fn system_info_uptime_truncates_at_each_boundary_and_rejects_malformed_values() {
        for (raw, expected) in [
            ("59.99 11", 0),
            ("60.01", 1),
            ("3599", 59),
            ("3600", 60),
            ("86400.00", 1440),
        ] {
            assert_eq!(minutes(raw), Some(expected));
        }
        for invalid in [
            "",
            "inf",
            "-1",
            "+120",
            "NaN",
            "60.",
            ".25",
            "200.1.1",
            "0x3c",
            "18446744073709551616",
        ] {
            assert_eq!(minutes(invalid), None, "{invalid}");
        }
        assert_eq!(duration(0, English), "0 min");
        assert_eq!(duration(59, Turkish), "59 dk.");
        assert_eq!(duration(65, German), "1 Std. 5 Min.");
        assert_eq!(duration(1563, English), "1 d 2 h 3 min");
        assert_eq!(duration(1563, Turkish), "1 gün 2 sa. 3 dk.");
    }

    #[test]
    fn system_info_drops_invalid_readings_independently() {
        for raw in [
            "",
            "\n",
            "name\nmore",
            "a\u{202e}b",
            "a\u{2067}b",
            &"k".repeat(513),
        ] {
            let info = Info::snapshot(None, Some(raw), Some("3600.25"), None);
            assert!(info.kernel.is_none());
            assert_eq!(info.minutes, Some(60));
        }
        for raw in ["1 2 -1", "nan 0 0", "1 inf 3", "1 2", "1e9999 2 3"] {
            let info = Info::snapshot(None, Some("6.8"), None, telemetry::parse_loadavg(raw));
            assert_eq!(info.kernel.as_deref(), Some("6.8"));
            assert!(info.load.is_none(), "{raw}");
        }
    }

    #[test]
    fn system_info_only_registers_refresh_and_back() {
        let mut renderer = Renderer::new().unwrap();
        for (width, scale, dark) in [(360, 1., false), (336, 1.25, true), (526, 2., false)] {
            let mut frame = renderer
                .frame(
                    (width as f32 * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme {
                        dark,
                        ..Theme::default()
                    },
                )
                .unwrap();
            for labels in [English, German, Turkish] {
                for mut info in [sample(), Info::default()] {
                    let mut input = Input::default();
                    info.paint(&mut frame, &mut input, 0., width as f32, false, labels);
                    assert_eq!(input.hit(width as f32 - 62., 75.), Action::Control(REFRESH));
                    assert_eq!(input.hit(72., 423.), Action::Control(CANCEL));
                    assert_eq!(input.hit(100., 350.), Action::None);
                    assert!(!info.pending() && !info.poll());
                    assert_eq!(info.opener(), OPEN);
                    for id in [OPEN, CANCEL, crate::general::MORE] {
                        assert!(info.field(id).is_none());
                        assert!(info.activate(id, &mut input).is_none());
                    }
                    let mut busy = Input::default();
                    info.paint(&mut frame, &mut busy, 0., width as f32, true, labels);
                    assert_eq!(busy.hit(72., 423.), Action::None);
                    assert_eq!(busy.hit(width as f32 - 62., 75.), Action::None);
                }
            }
        }
    }
}
