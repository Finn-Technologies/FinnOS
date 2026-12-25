//! Local wall time for daily appearance changes. The end minute is exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DarkSchedule {
    pub enabled: bool,
    pub start: u16,
    pub end: u16,
}

impl DarkSchedule {
    pub fn parse(text: &str) -> Self {
        // SettingsData defaults. Invalid times leave the prior value intact.
        let mut schedule = Self {
            enabled: false,
            start: 1200,
            end: 420,
        };
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let value = value.trim();
            match key.trim() {
                "dark_schedule" => {
                    schedule.enabled = matches!(value, "true" | "TRUE" | "1" | "yes")
                }
                key @ ("dark_start" | "dark_end") => {
                    if let Ok(minute @ 0..=1439) = value.parse::<u16>() {
                        if key == "dark_start" {
                            schedule.start = minute;
                        } else {
                            schedule.end = minute;
                        }
                    }
                }
                _ => {}
            }
        }
        schedule
    }

    pub fn resolve(self, manual: bool, now: impl FnOnce() -> Option<u16>) -> bool {
        if !self.enabled {
            return manual;
        }
        let Some(minute) = now() else { return manual };
        if self.start <= self.end {
            (self.start..self.end).contains(&minute)
        } else {
            minute >= self.start || minute < self.end
        }
    }
}

pub(crate) fn local_minute() -> Option<u16> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    clock::minute(seconds.try_into().ok()?)
}

#[cfg(not(all(
    target_os = "linux",
    target_pointer_width = "64",
    any(target_arch = "x86_64", target_arch = "aarch64"),
    any(target_env = "gnu", target_env = "musl")
)))]
mod clock {
    pub(super) fn minute(_seconds: i64) -> Option<u16> {
        None
    }
}

// Use the session's timezone and daylight-saving rules. No process spawning,
// stored UTC offset, or mutation of the process-wide timezone.
#[cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    any(target_arch = "x86_64", target_arch = "aarch64"),
    any(target_env = "gnu", target_env = "musl")
))]
mod clock {
    use std::ffi::{c_char, c_int, c_long};

    // Linux LP64 struct tm, including the offset and zone fields.
    #[repr(C)]
    #[derive(Default)]
    struct LocalTime {
        second: c_int,
        minute: c_int,
        hour: c_int,
        day: c_int,
        month: c_int,
        year: c_int,
        weekday: c_int,
        yearday: c_int,
        daylight: c_int,
        offset: c_long,
        zone: *const c_char,
    }

    const _: () = {
        assert!(std::mem::size_of::<LocalTime>() == 56);
        assert!(std::mem::align_of::<LocalTime>() == 8);
        assert!(std::mem::offset_of!(LocalTime, minute) == 4);
        assert!(std::mem::offset_of!(LocalTime, hour) == 8);
    };

    #[allow(unsafe_code)]
    pub(super) fn minute(seconds: c_long) -> Option<u16> {
        unsafe extern "C" {
            fn localtime_r(timestamp: *const c_long, out: *mut LocalTime) -> *mut LocalTime;
        }
        let mut t = LocalTime::default();
        // SAFETY: On these Linux ABIs time_t is a signed 64-bit long. Both
        // arguments are live, disjoint and correctly aligned for the call.
        // The zone pointer is never dereferenced or retained.
        if unsafe { localtime_r(&seconds, &mut t) }.is_null() {
            return None;
        }
        Some((t.hour * 60 + t.minute) as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_daily_windows_across_midnight_and_at_both_edges() {
        let mut s = DarkSchedule::parse("dark_schedule=1");
        let check = |s: DarkSchedule, minute| s.resolve(false, || Some(minute));
        assert!(check(s, 1200) && check(s, 0) && check(s, 419));
        assert!(!check(s, 420) && !check(s, 1199));
        s.start = 360;
        assert!(check(s, 360) && check(s, 400));
        assert!(!check(s, 359) && !check(s, 420));
        s.start = 420;
        assert!(!s.resolve(true, || Some(420)));
    }

    #[test]
    fn invalid_times_and_missing_clocks_preserve_the_last_valid_values() {
        let text = "dark_start = 0\ndark_end=1439\ndark_start=-1\ndark_end=1440\ndark_end=x\ndark_schedule=TRUE\n";
        let s = DarkSchedule::parse(text);
        assert_eq!((s.start, s.end), (0, 1439));
        for manual in [false, true] {
            assert_eq!(s.resolve(manual, || None), manual);
            let off = DarkSchedule::parse(&format!("{text}dark_schedule=0"));
            assert_eq!(
                off.resolve(manual, || panic!("unneeded clock read")),
                manual
            );
        }
    }
}
