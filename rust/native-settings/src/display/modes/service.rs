//! The existing display helper is the only authority for requests.
//! Its tabular --list includes verified virtual timings absent from sysfs.
use crate::probe;
use finn_native::preferences::display::mode_preferences_path;
use finn_system::display::{format_mode, parse_mode_string, DisplayMode};
use rustix::{fs::OFlags, process::geteuid};
use std::{
    fs::OpenOptions,
    io::{self, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    process::Command,
    time::Duration,
};

const BAD: &str = "Invalid display modes";
const UNAVAILABLE: &str = "No display modes available";
const STALE: &str = "Display or preferences changed. Refresh to try again.";
const FAILED: &str = "Could not request this mode. Refresh to check.";
const UNKNOWN: &str = "Mode request unconfirmed. Refresh to check.";
const LIMIT: u64 = 128 * 1024;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Debug, Eq, PartialEq)]
pub struct Resolution {
    pub width: i32,
    pub height: i32,
    pub native: bool,
    // Zero delegates rate selection to the display service.
    pub rates: Vec<i32>,
}

impl Resolution {
    pub fn mode(&self, rate: i32) -> DisplayMode {
        DisplayMode {
            width: self.width,
            height: self.height,
            refresh_hz: rate,
            ..Default::default()
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct Catalog {
    pub connector: String,
    pub choices: Vec<Resolution>,
    // Include the full report in the comparison before saving. A connector
    // can move to another card without changing its public name or modes.
    report: String,
}

fn mode(raw: &str) -> Result<DisplayMode> {
    parse_mode_string(raw)
        .filter(|m| format_mode(*m) == raw)
        .ok_or(BAD)
}

fn same_size(a: DisplayMode, b: DisplayMode) -> bool {
    (a.width, a.height) == (b.width, b.height)
}

fn aspect(a: DisplayMode, b: DisplayMode) -> bool {
    // Match DisplayModeProbe::matching_aspect_modes, including 1366 × 768.
    let x = f64::from(a.width) * f64::from(b.height);
    let y = f64::from(a.height) * f64::from(b.width);
    (x - y).abs() <= y * 0.005
}

impl Catalog {
    fn parse(text: String) -> Result<Self> {
        let mut lines = text.lines();
        let connector = lines
            .next()
            .and_then(|s| s.strip_prefix("connector\t"))
            .ok_or(BAD)?;
        let device = lines
            .next()
            .and_then(|s| s.strip_prefix("device\t"))
            .ok_or(BAD)?;
        if connector == "none" && device == "none" {
            return Err(UNAVAILABLE);
        }
        if connector.is_empty()
            || connector == "none"
            || connector.len() > 64
            || !connector
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
            || !device
                .strip_prefix("/dev/dri/card")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
        {
            return Err(BAD);
        }
        let mut native = None;
        let mut modes = Vec::new();
        for line in lines {
            if let Some(raw) = line.strip_prefix("native\t") {
                if native.is_some() || !modes.is_empty() {
                    return Err(BAD);
                }
                native = Some(mode(raw)?);
                continue;
            }
            let (raw, origin) = line
                .strip_prefix("mode\t")
                .and_then(|s| s.split_once('\t'))
                .ok_or(BAD)?;
            let m = mode(raw)?;
            match origin {
                "auto" if m.refresh_hz == 0 => {}
                "reported" if m.refresh_hz > 0 => {}
                "verified-virtual" if connector.starts_with("Virtual-") && m.refresh_hz == 60 => {}
                _ => return Err(BAD),
            }
            if modes.len() >= 512 || modes.contains(&m) {
                return Err(BAD);
            }
            modes.push(m);
        }
        let reference = match native {
            Some(m) if modes.contains(&m) => m,
            Some(_) => return Err(BAD),
            None => {
                // The helper sorts modes by area, losing DRM preference
                // order. Without a native timing, avoid guessing among
                // incompatible panel shapes.
                let first = *modes.first().ok_or(UNAVAILABLE)?;
                if !modes.iter().all(|&m| aspect(m, first)) {
                    return Err(UNAVAILABLE);
                }
                first
            }
        };
        let mut choices: Vec<Resolution> = Vec::new();
        for m in modes.into_iter().filter(|&m| aspect(m, reference)) {
            let index = choices
                .iter()
                .position(|r| same_size(r.mode(0), m))
                .unwrap_or_else(|| {
                    choices.push(Resolution {
                        width: m.width,
                        height: m.height,
                        native: native.is_some_and(|n| same_size(m, n)),
                        rates: vec![0],
                    });
                    choices.len() - 1
                });
            if m.refresh_hz != 0 {
                choices[index].rates.push(m.refresh_hz);
            }
        }
        for r in &mut choices {
            r.rates.sort_unstable();
        }
        Ok(Self {
            connector: connector.into(),
            choices,
            report: text,
        })
    }

    fn read() -> Result<Self> {
        Self::parse(probe::run("finn-display", &["--list"], UNAVAILABLE)?)
    }
}

// The helper rewrites the two keys in the user's file after the
// system request. Verify the rest of that file survives byte for byte.
#[derive(Eq, PartialEq)]
struct Preferences {
    inode: Option<(u64, u64)>,
    data: String,
}

impl Preferences {
    fn read(path: &Path) -> io::Result<Self> {
        if let Ok(meta) = path.symlink_metadata() {
            if !meta.is_file() {
                return Err(io::Error::other(BAD));
            }
        }
        let file = match OpenOptions::new()
            .read(true)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
            .open(path)
        {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Self {
                    inode: None,
                    data: String::new(),
                })
            }
            Err(e) => return Err(e),
        };
        let meta = file.metadata()?;
        if !meta.is_file()
            || meta.uid() != geteuid().as_raw()
            || meta.nlink() != 1
            || meta.len() > LIMIT
        {
            return Err(io::Error::other(BAD));
        }
        let mut data = String::new();
        file.take(LIMIT + 1).read_to_string(&mut data)?;
        // The helper strips only keys starting at column zero.
        let ambiguous = data
            .lines()
            .filter_map(|line| line.split_once('='))
            .any(|(key, _)| {
                key.trim() != key && matches!(key.trim(), "resolution" | "refresh_rate")
            });
        if data.len() as u64 > LIMIT || data.contains('\0') || ambiguous {
            return Err(io::Error::other(BAD));
        }
        Ok(Self {
            inode: Some((meta.dev(), meta.ino())),
            data,
        })
    }

    fn expected(&self, value: DisplayMode) -> String {
        let mut text: String = self
            .data
            .split_inclusive('\n')
            .filter(|line| !line.starts_with("resolution=") && !line.starts_with("refresh_rate="))
            .collect();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("resolution={}x{}\n", value.width, value.height));
        if value.refresh_hz > 0 {
            text.push_str(&format!("refresh_rate={}\n", value.refresh_hz));
        }
        text
    }
}

pub struct Snapshot {
    pub catalog: Catalog,
    before: Preferences,
}

impl Snapshot {
    pub fn read() -> Result<Self> {
        if geteuid().is_root() {
            return Err(UNAVAILABLE);
        }
        let catalog = Catalog::read()?;
        let path = mode_preferences_path().map_err(|_| UNAVAILABLE)?;
        let before = Preferences::read(&path).map_err(|_| UNAVAILABLE)?;
        Ok(Self { catalog, before })
    }

    pub fn request(self, resolution: usize, rate: usize) -> Result<()> {
        let choice = self.catalog.choices.get(resolution).ok_or(BAD)?;
        let wanted = choice.mode(*choice.rates.get(rate).ok_or(BAD)?);
        let check = Self::read().map_err(|_| STALE)?;
        if check.catalog != self.catalog || check.before != self.before {
            return Err(STALE);
        }
        let arg = format_mode(wanted);
        // Never request custom timings, privilege changes or a restart.
        // Only the installed helper can validate the signed-in session.
        let bytes = probe::bytes(
            Command::new("finn-display").args(["--set", &arg]),
            Duration::from_secs(16),
        )
        .map_err(|_| FAILED)?;
        let name = &self.catalog.connector;
        let expected = if name.starts_with("Virtual-") {
            format!("Requested {arg} on {name}.\n")
        } else {
            format!("Saved {arg} on {name}. Restart FinnOS to apply it.\n")
        };
        let after = Self::read().map_err(|_| UNKNOWN)?;
        if bytes != expected.as_bytes()
            || after.catalog != self.catalog
            || after.before.inode == self.before.inode
            || after.before.data != self.before.expected(wanted)
        {
            return Err(UNKNOWN);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn example() -> Snapshot {
    let text = "connector\teDP-1\ndevice\t/dev/dri/card0\nnative\t1920x1080@60\n\
                mode\t1920x1080@144\treported\nmode\t1920x1080@120\treported\n\
                mode\t1920x1080@75\treported\nmode\t1920x1080@60\treported\n\
                mode\t1366x768\tauto\nmode\t1024x768\tauto\n";
    Snapshot {
        catalog: Catalog::parse(text.into()).unwrap(),
        before: Preferences {
            inode: None,
            data: String::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn native_aspect_groups_sorted_rates_and_keeps_automatic() {
        let choices = example().catalog.choices;
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[0].rates, [0, 60, 75, 120, 144]);
        assert!(choices[0].native);
        assert_eq!(choices[1].rates, [0]);
        assert!(!choices[1].native);
        assert_eq!(format_mode(choices[1].mode(0)), "1366x768");
    }

    #[test]
    fn rejects_malformed_unknown_duplicate_and_ambiguous_reports() {
        let report = example().catalog.report;
        for (from, to) in [
            ("eDP-1", "eDP-1\n"),
            ("/dev/dri/card0", "none"),
            ("1920x1080@144", "1920x1080@120"),
            ("1920x1080@144", "01920x1080@144"),
            ("1920x1080@75", "1920x1080@800"),
            ("1920x1080@60\treported", "1920x1080@60\tverified-virtual"),
            ("1920x1080@75", "1920x1080"),
            ("1366x768", "1366x768@60"),
            ("native\t1920x1080@60", "native\t1600x900@60"),
            ("native\t1920x1080@60\n", ""),
            ("reported", "custom"),
        ] {
            assert!(Catalog::parse(report.replace(from, to)).is_err(), "{to}");
        }
        let virtual_output =
            "connector\tVirtual-1\ndevice\t/dev/dri/card0\nmode\t1280x720@60\tverified-virtual\n";
        assert!(Catalog::parse(virtual_output.into()).is_ok());
        assert!(Catalog::parse(virtual_output.replace("@60", "@120")).is_err());
        assert_eq!(Catalog::parse("connector\tnone\ndevice\tnone\nmodes\tno DRM modes reported by the graphics device\n".into()).unwrap_err(), UNAVAILABLE);
    }

    #[test]
    fn readback_preserves_custom_data_and_rejects_ambiguous_or_linked_files() {
        let dir = std::env::temp_dir().join(format!("finn-modes-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("settings");
        let alias = dir.join("alias");
        assert!(Preferences::read(&file).unwrap().inode.is_none());
        fs::write(
            &file,
            "# keep\r\nresolution=800x600\nrefresh_rate=60\nother=value",
        )
        .unwrap();
        let before = Preferences::read(&file).unwrap();
        assert_eq!(
            before.expected(mode("1920x1080@120").unwrap()),
            "# keep\r\nother=value\nresolution=1920x1080\nrefresh_rate=120\n"
        );
        assert_eq!(
            before.expected(mode("1366x768").unwrap()),
            "# keep\r\nother=value\nresolution=1366x768\n"
        );
        symlink(&file, &alias).unwrap();
        assert!(Preferences::read(&alias).is_err());
        fs::remove_file(&alias).unwrap();
        fs::hard_link(&file, &alias).unwrap();
        assert!(Preferences::read(&file).is_err());
        fs::remove_file(&alias).unwrap();
        for value in [" resolution =800x600", "refresh_rate =120", "abc\0def"] {
            fs::write(&file, value).unwrap();
            assert!(Preferences::read(&file).is_err());
        }
        fs::write(&file, vec![b'a'; LIMIT as usize + 1]).unwrap();
        assert!(Preferences::read(&file).is_err());
        fs::remove_file(&file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
