//! Live hardware probes and controls for the dock and Control Center.
//! Every missing tool, device, or permission failure is surfaced honestly as unavailable.

use std::{fs, path::{Path, PathBuf}, process::Command};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VolumeState {
    pub level: f64, // 0.0..=1.0
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WifiState {
    pub enabled: bool,
    pub ssid: Option<String>,
    pub device: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BluetoothState {
    pub enabled: bool,
    pub connected_device: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BatteryState {
    pub capacity: u8,
    pub charging: bool,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BacklightState {
    pub device: PathBuf,
    pub fraction: f64,
    pub max: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaState {
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub length_us: u64,
    pub position_us: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub volume: Option<VolumeState>,
    pub wifi: Option<WifiState>,
    pub bluetooth: Option<BluetoothState>,
    pub battery: Option<BatteryState>,
    pub backlight: Option<BacklightState>,
    pub media: Option<MediaState>,
}

fn run_cmd(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new("timeout")
        .args(["-k", "1", "2", program])
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn parse_wpctl_volume(text: &str) -> Option<VolumeState> {
    let mut parts = text.strip_prefix("Volume:")?.split_whitespace();
    let raw = parts.next()?.parse::<f64>().ok()?;
    if !raw.is_finite() || raw < 0.0 {
        return None;
    }
    let muted = match (parts.next(), parts.next()) {
        (None, None) => false,
        (Some("[MUTED]"), None) => true,
        _ => return None,
    };
    Some(VolumeState {
        level: raw.clamp(0.0, 1.0),
        muted,
    })
}

pub fn parse_nmcli_wifi(radio_out: Option<&str>, status_out: Option<&str>) -> Option<WifiState> {
    let mut device = String::new();
    let mut ssid = None;
    let mut found_wifi_hw = false;
    if let Some(status) = status_out {
        for line in status.lines() {
            let mut fields = line.splitn(4, ':');
            let dev = fields.next().unwrap_or("");
            let kind = fields.next().unwrap_or("");
            let state = fields.next().unwrap_or("");
            let conn = fields.next().unwrap_or("");
            if kind == "wifi" && !dev.is_empty() {
                found_wifi_hw = true;
                if device.is_empty() {
                    device = dev.to_owned();
                }
                if state == "connected" && !conn.is_empty() {
                    ssid = Some(conn.to_owned());
                    device = dev.to_owned();
                    break;
                }
            }
        }
    }
    let enabled = match radio_out.map(str::trim) {
        Some("enabled") => true,
        Some("disabled") => false,
        _ if found_wifi_hw => ssid.is_some(),
        _ => return None,
    };
    if !found_wifi_hw && radio_out.is_none() {
        return None;
    }
    Some(WifiState {
        enabled,
        ssid,
        device,
    })
}

pub fn parse_bluetoothctl(show_out: &str) -> Option<BluetoothState> {
    if show_out.contains("No default controller") || show_out.is_empty() {
        return None;
    }
    let mut powered = None;
    for line in show_out.lines() {
        if let Some(val) = line.trim().strip_prefix("Powered:") {
            powered = Some(val.trim().eq_ignore_ascii_case("yes"));
        }
    }
    Some(BluetoothState {
        enabled: powered?,
        connected_device: None,
    })
}

pub fn read_battery(root: &Path) -> Option<BatteryState> {
    let mut entries: Vec<_> = fs::read_dir(root).ok()?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let read = |name: &str| {
            fs::read_to_string(entry.path().join(name))
                .ok()
                .map(|s| s.trim().to_owned())
        };
        if read("type").as_deref() != Some("Battery")
            || read("present").as_deref() == Some("0")
            || read("scope").as_deref() == Some("Device")
        {
            continue;
        }
        let capacity = read("capacity")
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|n| *n <= 100)?;
        let status = read("status").unwrap_or_else(|| "Unknown".to_owned());
        let charging = matches!(status.as_str(), "Charging" | "Full");
        return Some(BatteryState {
            capacity,
            charging,
            status,
        });
    }
    None
}

pub fn read_backlight(root: &Path) -> Option<BacklightState> {
    let mut entries: Vec<_> = fs::read_dir(root).ok()?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let dir = entry.path();
        let Ok(max_raw) = fs::read_to_string(dir.join("max_brightness")) else {
            continue;
        };
        let Ok(max) = max_raw.trim().parse::<u64>() else {
            continue;
        };
        if max == 0 {
            continue;
        }
        let Ok(cur_raw) = fs::read_to_string(dir.join("brightness")) else {
            continue;
        };
        let Ok(cur) = cur_raw.trim().parse::<u64>() else {
            continue;
        };
        return Some(BacklightState {
            device: dir,
            fraction: (cur as f64 / max as f64).clamp(0.0, 1.0),
            max,
        });
    }
    None
}

pub fn parse_playerctl_metadata(text: &str) -> Option<MediaState> {
    let fields: Vec<&str> = text.split('\t').collect();
    if fields.len() < 3 {
        return None;
    }
    let status = fields[0].trim();
    if status.is_empty() || status.eq_ignore_ascii_case("Stopped") {
        return None;
    }
    let title = fields[1].trim();
    if title.is_empty() {
        return None;
    }
    let artist = fields[2].trim().to_owned();
    let length_us = fields
        .get(3)
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let position_us = fields
        .get(4)
        .and_then(|s| s.trim().parse::<f64>().ok())
        .map(|secs| (secs.max(0.0) * 1_000_000.0) as u64)
        .unwrap_or(0);
    Some(MediaState {
        playing: status.eq_ignore_ascii_case("Playing"),
        title: title.to_owned(),
        artist,
        length_us,
        position_us,
    })
}

pub fn probe_all() -> Snapshot {
    let volume = run_cmd("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .as_deref()
        .and_then(parse_wpctl_volume);
    let wifi_radio = run_cmd("nmcli", &["-w", "2", "radio", "wifi"]);
    let wifi_status = run_cmd(
        "nmcli",
        &[
            "-w",
            "2",
            "-t",
            "-e",
            "no",
            "-f",
            "DEVICE,TYPE,STATE,CONNECTION",
            "device",
            "status",
        ],
    );
    let wifi = parse_nmcli_wifi(wifi_radio.as_deref(), wifi_status.as_deref());
    let bluetooth = run_cmd("bluetoothctl", &["show"])
        .as_deref()
        .and_then(parse_bluetoothctl);
    let battery = read_battery(Path::new("/sys/class/power_supply"));
    let backlight = read_backlight(Path::new("/sys/class/backlight"));
    let media = run_cmd(
        "playerctl",
        &[
            "metadata",
            "--format",
            "{{status}}\t{{title}}\t{{artist}}\t{{mpris:length}}\t{{position}}",
        ],
    )
    .as_deref()
    .and_then(parse_playerctl_metadata);
    Snapshot {
        volume,
        wifi,
        bluetooth,
        battery,
        backlight,
        media,
    }
}

pub fn set_volume(fraction: f64) -> Result<(), String> {
    let clamped = fraction.clamp(0.0, 1.0);
    let arg = format!("{clamped:.2}");
    let out = Command::new("wpctl")
        .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &arg])
        .output()
        .map_err(|e| format!("wpctl unavailable: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

pub fn set_wifi_enabled(enabled: bool) -> Result<(), String> {
    let state = if enabled { "on" } else { "off" };
    let out = Command::new("nmcli")
        .args(["radio", "wifi", state])
        .output()
        .map_err(|e| format!("nmcli unavailable: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

pub fn set_bluetooth_enabled(enabled: bool) -> Result<(), String> {
    let state = if enabled { "on" } else { "off" };
    let out = Command::new("bluetoothctl")
        .args(["power", state])
        .output()
        .map_err(|e| format!("bluetoothctl unavailable: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

pub fn set_backlight(dev: &BacklightState, fraction: f64) -> Result<(), String> {
    let target = (fraction.clamp(0.02, 1.0) * dev.max as f64).round() as u64;
    fs::write(dev.device.join("brightness"), format!("{target}\n"))
        .map_err(|e| format!("Cannot adjust brightness: {e}"))
}

pub fn media_action(verb: &str) -> Result<(), String> {
    if !matches!(verb, "previous" | "play-pause" | "next") {
        return Err("Unsupported media action".into());
    }
    let out = Command::new("playerctl")
        .arg(verb)
        .output()
        .map_err(|e| format!("playerctl unavailable: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hardware_outputs() {
        assert_eq!(
            parse_wpctl_volume("Volume: 0.65 [MUTED]"),
            Some(VolumeState {
                level: 0.65,
                muted: true
            })
        );
        assert!(parse_wpctl_volume("Volume: NaN").is_none());

        let wifi = parse_nmcli_wifi(
            Some("enabled"),
            Some("wlan0:wifi:connected:Home Wi-Fi\neth0:ethernet:connected:Wired\n"),
        )
        .unwrap();
        assert!(wifi.enabled);
        assert_eq!(wifi.ssid.as_deref(), Some("Home Wi-Fi"));
        assert!(parse_nmcli_wifi(None, Some("eth0:ethernet:connected:Wired")).is_none());

        let bt = parse_bluetoothctl("Controller AA:BB\n\tPowered: yes\n").unwrap();
        assert!(bt.enabled);
        assert!(parse_bluetoothctl("No default controller available").is_none());

        let media =
            parse_playerctl_metadata("Playing\tTrack One\tArtist\t180000000\t56.2\n").unwrap();
        assert!(media.playing);
        assert_eq!(media.title, "Track One");
        assert_eq!(media.length_us, 180_000_000);
        assert_eq!(media.position_us, 56_200_000);
        assert!(parse_playerctl_metadata("Stopped\t\t\t0\t0").is_none());
    }

    #[test]
    fn reads_synthetic_battery_and_backlight() {
        let dir = std::env::temp_dir().join(format!("finn-shell-hw-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let bat = dir.join("BAT0");
        let bl = dir.join("intel_backlight");
        fs::create_dir_all(&bat).unwrap();
        fs::create_dir_all(&bl).unwrap();
        fs::write(bat.join("type"), "Battery\n").unwrap();
        fs::write(bat.join("present"), "1\n").unwrap();
        fs::write(bat.join("capacity"), "84\n").unwrap();
        fs::write(bat.join("status"), "Charging\n").unwrap();
        let b = read_battery(&dir).unwrap();
        assert_eq!(b.capacity, 84);
        assert!(b.charging);

        fs::write(bl.join("max_brightness"), "500\n").unwrap();
        fs::write(bl.join("brightness"), "250\n").unwrap();
        let l = read_backlight(&dir).unwrap();
        assert!((l.fraction - 0.5).abs() < 1e-6);
        let _ = fs::remove_dir_all(&dir);
    }
}
