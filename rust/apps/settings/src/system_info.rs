//! Live hardware, network, audio, and preference helpers. Missing values remain `None` or explicit errors.

use finn_system::{display, telemetry};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AboutFacts {
    pub os_title: String,
    pub os_detail: String,
    pub ram_primary: Option<String>,
    pub ram_detail: Option<String>,
    pub storage_primary: Option<String>,
    pub storage_detail: Option<String>,
    pub cpu: Option<String>,
    pub gpu: Option<String>,
}

pub fn read_about_facts() -> AboutFacts {
    let os = telemetry::read_os_release();
    let (os_title, os_detail) = match os {
        Some(ref info) if !info.version_id.is_empty() => ("FinnOS".to_owned(), info.version_id.clone()),
        Some(ref info) if !info.pretty_name.is_empty() => {
            if let Some(rest) = info.pretty_name.strip_prefix("FinnOS ") {
                ("FinnOS".to_owned(), rest.to_owned())
            } else {
                (info.pretty_name.clone(), String::new())
            }
        }
        Some(ref info) if !info.name.is_empty() => (info.name.clone(), String::new()),
        _ => ("FinnOS".to_owned(), "Version unavailable".to_owned()),
    };

    let (ram_primary, ram_detail) = match telemetry::read_meminfo() {
        Some(mem) if mem.total_kb > 0 => {
            let total = format_gib(mem.total_kb);
            let avail = format_gib(mem.available_kb);
            (Some(total), Some(format!("{avail} available")))
        }
        _ => (None, None),
    };

    let (storage_primary, storage_detail) = read_root_storage();
    let cpu = fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|t| parse_cpu_model(&t));
    let gpu = read_gpu_summary();

    AboutFacts {
        os_title,
        os_detail,
        ram_primary,
        ram_detail,
        storage_primary,
        storage_detail,
        cpu,
        gpu,
    }
}

pub fn format_gib(kib: u64) -> String {
    if kib >= 1_048_576 {
        let gib = kib as f64 / 1_048_576.0;
        if (gib - gib.round()).abs() < 0.08 {
            format!("{:.0} GB", gib.round())
        } else {
            format!("{gib:.1} GB")
        }
    } else if kib >= 1024 {
        format!("{:.0} MB", kib as f64 / 1024.0)
    } else {
        format!("{kib} KB")
    }
}

pub fn parse_cpu_model(text: &str) -> Option<String> {
    let field = |key: &str| {
        text.lines().find_map(|line| {
            let (k, v) = line.split_once(':')?;
            let v = v.trim();
            (k.trim() == key && !v.is_empty()).then_some(v)
        })
    };
    if let Some(model) = field("model name").or_else(|| field("cpu model")) {
        return Some(model.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    let implementer = parse_hex_id(field("CPU implementer")?)?;
    let part = parse_hex_id(field("CPU part")?)?;
    let cores = text
        .lines()
        .filter(|l| l.starts_with("processor"))
        .count();
    let base = match (implementer, part) {
        (0x61, _) => format!("Apple Silicon (0x{part:03x})"),
        (0x41, _) => format!("ARM Cortex (0x{part:03x})"),
        _ => format!("ARM 0x{implementer:02x} / 0x{part:03x}"),
    };
    if cores > 0 {
        Some(format!("{base} ({cores} cores)"))
    } else {
        Some(base)
    }
}

pub fn parse_hex_id(text: &str) -> Option<u16> {
    u16::from_str_radix(text.trim().strip_prefix("0x")?, 16).ok()
}

fn read_root_storage() -> (Option<String>, Option<String>) {
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let root = std::ffi::CString::new("/").expect("static path");
    let cap = if unsafe { libc::statvfs(root.as_ptr(), &mut stat) } == 0 && stat.f_blocks > 0 {
        let total_bytes = (stat.f_blocks as u128).saturating_mul(stat.f_frsize as u128);
        let free_bytes = (stat.f_bavail as u128).saturating_mul(stat.f_frsize as u128);
        let total_gib = total_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        let free_gib = free_bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        Some((format!("{total_gib:.0} GB"), format!("{free_gib:.1} GB free")))
    } else {
        None
    };

    let model = Command::new("lsblk")
        .env("LC_ALL", "C")
        .args(["-ndo", "MODEL,ROTA,TRAN", "/dev/root"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    match (cap, model) {
        (Some((total, free)), Some(desc)) => (Some(total), Some(format!("{free} · {desc}"))),
        (Some((total, free)), None) => (Some(total), Some(free)),
        (None, Some(desc)) => (Some(desc), None),
        (None, None) => (None, None),
    }
}

fn read_gpu_summary() -> Option<String> {
    let mut cards = fs::read_dir(display::DRM_CLASS_PATH)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let index = name.strip_prefix("card")?.parse::<u32>().ok()?;
            let dev = entry.path().join("device");
            let read_id = |f: &str| parse_hex_id(&fs::read_to_string(dev.join(f)).ok()?);
            let label = match read_id("vendor") {
                Some(vendor) => {
                    let vname = match vendor {
                        0x8086 => "Intel".to_owned(),
                        0x1002 => "AMD".to_owned(),
                        0x10de => "NVIDIA".to_owned(),
                        0x1af4 => "VirtIO GPU".to_owned(),
                        0x106b => "Apple GPU".to_owned(),
                        _ => format!("GPU PCI {vendor:04x}"),
                    };
                    match read_id("device") {
                        Some(id) => format!("{vname} ({id:04x})"),
                        None => vname,
                    }
                }
                None => {
                    let compat = fs::read_to_string(dev.join("of_node/compatible")).ok()?;
                    compat.split('\0').find(|s| !s.is_empty())?.to_owned()
                }
            };
            Some((index, label))
        })
        .collect::<Vec<_>>();
    cards.sort_unstable();
    (!cards.is_empty()).then(|| {
        cards
            .into_iter()
            .map(|(_, l)| l)
            .collect::<Vec<_>>()
            .join(", ")
    })
}

/// Parses `wpctl get-volume @DEFAULT_AUDIO_SINK@` output strictly.
pub fn parse_wpctl_volume(text: &str) -> Result<(f64, bool), &'static str> {
    let err = "Unknown audio output state";
    let mut fields = text.split_whitespace();
    if fields.next() != Some("Volume:") {
        return Err(err);
    }
    let level = fields
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .ok_or(err)?;
    let muted = match fields.next() {
        Some("[MUTED]") => true,
        None => false,
        _ => return Err(err),
    };
    if fields.next().is_some() || !(level * 100.0).is_finite() {
        return Err(err);
    }
    Ok(((level * 100.0).clamp(0.0, 150.0), muted))
}

pub fn run_cmd(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .env("LC_ALL", "C")
        .args(args)
        .output()
        .map_err(|e| format!("{program} unavailable: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        if stderr.is_empty() {
            return Err(format!("{program} exited with {}", out.status));
        }
        return Err(stderr);
    }
    String::from_utf8(out.stdout).map_err(|e| format!("Invalid UTF-8 from {program}: {e}"))
}

pub fn wpctl_get_volume() -> Result<(f64, bool), String> {
    let out = run_cmd("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?;
    parse_wpctl_volume(&out).map_err(|e| e.to_owned())
}

pub fn wpctl_set_volume(percent: f64) -> Result<(), String> {
    let p = percent.clamp(0.0, 100.0).round() as u32;
    run_cmd("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{p}%")]).map(|_| ())
}

pub fn wpctl_toggle_mute() -> Result<(), String> {
    run_cmd("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]).map(|_| ())
}

/// Reads an arbitrary string key from `~/.config/finn/settings`.
pub fn read_user_setting(key: &str) -> Option<String> {
    let path = finn_ui::preferences::user_path()?;
    let text = fs::read_to_string(path).ok()?;
    parse_setting_value(&text, key)
}

pub fn parse_setting_value(text: &str, key: &str) -> Option<String> {
    let mut found = None;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                found = Some(v.trim().to_owned());
            }
        }
    }
    found
}

/// Atomically writes a validated `key=value` entry to `~/.config/finn/settings` (mode `0600`).
pub fn write_user_setting(key: &str, value: &str) -> io::Result<()> {
    if key.is_empty()
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid setting key"));
    }
    if value.contains('\n') || value.contains('\r') || value.contains('\0') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid setting value"));
    }
    let path = finn_ui::preferences::user_path()
        .ok_or_else(|| io::Error::other("Home directory unavailable"))?;
    write_setting_to_path(&path, key, value)
}

pub fn write_setting_to_path(path: &Path, key: &str, value: &str) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Invalid settings path"))?;
    fs::create_dir_all(parent)?;

    let existing = fs::read_to_string(path).unwrap_or_default();
    let mut next = String::new();
    for line in existing.lines() {
        if !line.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            next.push_str(line);
            next.push('\n');
        }
    }
    next.push_str(key);
    next.push('=');
    next.push_str(value);
    next.push('\n');

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = parent.join(format!(".settings.tmp.{}.{}.{}", std::process::id(), nanos, seq));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(next.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path)?;
    Ok(())
}

pub fn read_bool_setting(key: &str) -> Option<bool> {
    match read_user_setting(key)?.as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    }
}

pub fn list_wallpapers() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from("/usr/share/finn/wallpaper"),
        PathBuf::from("/usr/share/backgrounds"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/backgrounds"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(root) = exe.ancestors().nth(4) {
            dirs.push(root.join("assets/wallpaper"));
        }
    }
    let mut found = Vec::new();
    for dir in dirs {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let ext = p
                .extension()
                .and_then(|s| s.to_str())
                .map(str::to_ascii_lowercase);
            if matches!(ext.as_deref(), Some("png" | "jpg" | "jpeg" | "webp")) {
                found.push(p);
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

pub fn read_hostname() -> Option<String> {
    if let Ok(out) = run_cmd("hostnamectl", &["--static"]) {
        let h = out.trim().to_owned();
        if !h.is_empty() {
            return Some(h);
        }
    }
    fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

pub fn read_uptime_string() -> Option<String> {
    let raw = fs::read_to_string("/proc/uptime").ok()?;
    let secs = raw.split_whitespace().next()?.parse::<f64>().ok()? as u64;
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        Some(format!("{days}d {hours}h {mins}m"))
    } else if hours > 0 {
        Some(format!("{hours}h {mins}m"))
    } else {
        Some(format!("{mins}m"))
    }
}

pub fn read_kernel_release() -> Option<String> {
    fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

pub fn read_wifi_state() -> (Result<bool, String>, Vec<(bool, String, String)>) {
    let radio = run_cmd("nmcli", &["radio", "wifi"]).map(|s| s.trim().eq_ignore_ascii_case("enabled"));
    let nets = run_cmd("nmcli", &["-t", "-f", "IN-USE,SSID,SIGNAL", "device", "wifi", "list"])
        .map(|text| {
            let mut rows = Vec::new();
            for line in text.lines() {
                let mut parts = line.splitn(3, ':');
                let in_use = parts.next().unwrap_or("") == "*";
                let ssid = parts.next().unwrap_or("").trim().to_owned();
                let sig = parts.next().unwrap_or("").trim().to_owned();
                if !ssid.is_empty() {
                    rows.push((in_use, ssid, sig));
                }
            }
            rows
        })
        .unwrap_or_default();
    (radio, nets)
}

pub fn read_bluetooth_state() -> Result<(bool, Vec<String>), String> {
    // bluetoothctl blocks forever when bluetoothd is not running; bound it so
    // the Settings window still starts on machines without a Bluetooth stack.
    let show = run_cmd("timeout", &["-s", "KILL", "2", "bluetoothctl", "show"])?;
    let powered = show.lines().any(|l| l.trim() == "Powered: yes");
    let devices = run_cmd("timeout", &["-s", "KILL", "2", "bluetoothctl", "devices"])
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();
    Ok((powered, devices))
}

pub fn read_network_devices() -> Vec<(String, String, String, String)> {
    if let Ok(text) = run_cmd("nmcli", &["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"]) {
        let mut rows = Vec::new();
        for line in text.lines() {
            let mut p = line.splitn(4, ':');
            let dev = p.next().unwrap_or("").trim().to_owned();
            let kind = p.next().unwrap_or("").trim().to_owned();
            let state = p.next().unwrap_or("").trim().to_owned();
            let conn = p.next().unwrap_or("").trim().to_owned();
            if !dev.is_empty() {
                rows.push((dev, kind, state, conn));
            }
        }
        if !rows.is_empty() {
            return rows;
        }
    }
    let Ok(rd) = fs::read_dir("/sys/class/net") else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    for entry in rd.flatten() {
        let dev = entry.file_name().to_string_lossy().into_owned();
        let state = fs::read_to_string(entry.path().join("operstate"))
            .unwrap_or_else(|_| "unknown".into())
            .trim()
            .to_owned();
        rows.push((dev, "interface".into(), state, String::new()));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    rows
}

pub fn read_ip_addresses() -> Vec<(String, String)> {
    let Ok(text) = run_cmd("ip", &["-br", "addr"]) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let iface = parts.next()?.to_owned();
            let _state = parts.next()?;
            let addrs: Vec<&str> = parts.collect();
            Some((iface, addrs.join(", ")))
        })
        .collect()
}

pub fn write_backlight_percent(name: &str, max_brightness: u32, pct: f64) -> Result<(), String> {
    if name.contains('/') || name.contains("..") {
        return Err("Invalid backlight device".into());
    }
    let raw = ((pct.clamp(1.0, 100.0) / 100.0) * f64::from(max_brightness)).round() as u32;
    let path = Path::new("/sys/class/backlight").join(name).join("brightness");
    fs::write(&path, format!("{raw}\n")).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_volume_strictly() {
        assert_eq!(parse_wpctl_volume("Volume: 0.65\n"), Ok((65.0, false)));
        assert_eq!(parse_wpctl_volume("Volume: 0.40 [MUTED]\n"), Ok((40.0, true)));
        assert!(parse_wpctl_volume("Volume: NaN").is_err());
        assert!(parse_wpctl_volume("Volume: -0.1").is_err());
        assert!(parse_wpctl_volume("Garbage").is_err());
    }

    #[test]
    fn parses_cpu_models_x86_and_arm() {
        assert_eq!(
            parse_cpu_model("processor\t: 0\nmodel name\t: Intel Core  i3-4100\n"),
            Some("Intel Core i3-4100".into())
        );
        assert_eq!(
            parse_cpu_model("processor: 0\nprocessor: 1\nCPU implementer: 0x61\nCPU part: 0x032\n"),
            Some("Apple Silicon (0x032) (2 cores)".into())
        );
        assert_eq!(parse_cpu_model("processor: 0\n"), None);
    }

    #[test]
    fn atomic_setting_write_preserves_other_keys() {
        let dir = std::env::temp_dir().join(format!("finn-settings-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("settings");
        write_setting_to_path(&path, "dark", "1").unwrap();
        write_setting_to_path(&path, "accent", "#0066DB").unwrap();
        write_setting_to_path(&path, "dark", "0").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(parse_setting_value(&text, "dark").as_deref(), Some("0"));
        assert_eq!(
            parse_setting_value(&text, "accent").as_deref(),
            Some("#0066DB")
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
