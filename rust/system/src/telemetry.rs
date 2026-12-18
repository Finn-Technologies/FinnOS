//! Pure-Rust system telemetry reading `/proc`, `/sys`, and `/etc/os-release`.
//! Missing sensors, batteries, or backlights are returned as absent/empty — never fabricated.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryInfo {
    pub total_kb: u64,
    pub available_kb: u64,
    pub free_kb: u64,
    pub swap_total_kb: u64,
    pub swap_free_kb: u64,
}

impl MemoryInfo {
    pub fn used_kb(&self) -> u64 {
        self.total_kb.saturating_sub(self.available_kb)
    }

    pub fn used_percent(&self) -> Option<f32> {
        if self.total_kb == 0 {
            return None;
        }
        Some((self.used_kb() as f32 / self.total_kb as f32) * 100.0)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuCounters {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl CpuCounters {
    pub fn total(&self) -> u64 {
        self.user
            .saturating_add(self.nice)
            .saturating_add(self.system)
            .saturating_add(self.idle)
            .saturating_add(self.iowait)
            .saturating_add(self.irq)
            .saturating_add(self.softirq)
            .saturating_add(self.steal)
    }

    pub fn busy(&self) -> u64 {
        self.total()
            .saturating_sub(self.idle)
            .saturating_sub(self.iowait)
    }

    /// Compute CPU utilization percentage between two `/proc/stat` snapshots.
    pub fn utilization_since(prev: CpuCounters, curr: CpuCounters) -> Option<f32> {
        let dt = curr.total().saturating_sub(prev.total());
        if dt == 0 {
            return None;
        }
        let db = curr.busy().saturating_sub(prev.busy());
        Some(((db as f32 / dt as f32) * 100.0).clamp(0.0, 100.0))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct LoadAverage {
    pub one: f32,
    pub five: f32,
    pub fifteen: f32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatteryInfo {
    pub name: String,
    pub status: String,
    pub capacity_percent: Option<u8>,
    pub power_now_uw: Option<u64>,
    pub energy_now_uwh: Option<u64>,
    pub energy_full_uwh: Option<u64>,
    pub cycle_count: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BacklightInfo {
    pub name: String,
    pub brightness: u32,
    pub max_brightness: u32,
}

impl BacklightInfo {
    pub fn percent(&self) -> Option<f32> {
        if self.max_brightness == 0 {
            return None;
        }
        Some(((self.brightness as f32 / self.max_brightness as f32) * 100.0).clamp(0.0, 100.0))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsRelease {
    pub id: String,
    pub name: String,
    pub pretty_name: String,
    pub version_id: String,
    pub build_id: String,
    pub fields: BTreeMap<String, String>,
}

pub fn parse_meminfo(text: &str) -> MemoryInfo {
    let mut info = MemoryInfo::default();
    for line in text.lines() {
        let Some((k, rest)) = line.split_once(':') else {
            continue;
        };
        let Some(val) = rest
            .split_whitespace()
            .next()
            .and_then(|s| s.parse::<u64>().ok())
        else {
            continue;
        };
        match k.trim() {
            "MemTotal" => info.total_kb = val,
            "MemAvailable" => info.available_kb = val,
            "MemFree" => info.free_kb = val,
            "SwapTotal" => info.swap_total_kb = val,
            "SwapFree" => info.swap_free_kb = val,
            _ => {}
        }
    }
    info
}

pub fn read_meminfo() -> Option<MemoryInfo> {
    fs::read_to_string("/proc/meminfo")
        .ok()
        .map(|t| parse_meminfo(&t))
}

pub fn parse_proc_stat_cpu(text: &str) -> Option<CpuCounters> {
    let line = text.lines().find(|l| l.starts_with("cpu "))?;
    let mut nums = line
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse::<u64>().ok());
    Some(CpuCounters {
        user: nums.next()?,
        nice: nums.next()?,
        system: nums.next()?,
        idle: nums.next()?,
        iowait: nums.next().unwrap_or(0),
        irq: nums.next().unwrap_or(0),
        softirq: nums.next().unwrap_or(0),
        steal: nums.next().unwrap_or(0),
    })
}

pub fn read_cpu_counters() -> Option<CpuCounters> {
    fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|t| parse_proc_stat_cpu(&t))
}

pub fn parse_loadavg(text: &str) -> Option<LoadAverage> {
    let mut it = text.split_whitespace();
    Some(LoadAverage {
        one: it.next()?.parse().ok()?,
        five: it.next()?.parse().ok()?,
        fifteen: it.next()?.parse().ok()?,
    })
}

pub fn read_loadavg() -> Option<LoadAverage> {
    fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|t| parse_loadavg(&t))
}

pub fn parse_os_release(text: &str) -> OsRelease {
    let mut os = OsRelease::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let val = v.trim().trim_matches('"').trim_matches('\'').to_owned();
        match k.trim() {
            "ID" => os.id = val.clone(),
            "NAME" => os.name = val.clone(),
            "PRETTY_NAME" => os.pretty_name = val.clone(),
            "VERSION_ID" => os.version_id = val.clone(),
            "BUILD_ID" => os.build_id = val.clone(),
            _ => {}
        }
        os.fields.insert(k.trim().to_owned(), val);
    }
    os
}

pub fn read_os_release() -> Option<OsRelease> {
    for path in ["/etc/os-release", "/usr/lib/os-release"] {
        if let Ok(text) = fs::read_to_string(path) {
            return Some(parse_os_release(&text));
        }
    }
    None
}

fn read_trim(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

pub fn read_batteries_from(root: &Path) -> Vec<BatteryInfo> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if read_trim(&path.join("type")).as_deref() != Some("Battery") {
            continue;
        }
        out.push(BatteryInfo {
            name: entry.file_name().to_string_lossy().into_owned(),
            status: read_trim(&path.join("status")).unwrap_or_default(),
            capacity_percent: read_trim(&path.join("capacity"))
                .and_then(|s| s.parse::<u8>().ok())
                .filter(|c| *c <= 100),
            power_now_uw: read_trim(&path.join("power_now")).and_then(|s| s.parse().ok()),
            energy_now_uwh: read_trim(&path.join("energy_now")).and_then(|s| s.parse().ok()),
            energy_full_uwh: read_trim(&path.join("energy_full")).and_then(|s| s.parse().ok()),
            cycle_count: read_trim(&path.join("cycle_count")).and_then(|s| s.parse().ok()),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn read_batteries() -> Vec<BatteryInfo> {
    read_batteries_from(Path::new("/sys/class/power_supply"))
}

pub fn read_backlights_from(root: &Path) -> Vec<BacklightInfo> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(brightness) =
            read_trim(&path.join("brightness")).and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        let Some(max_brightness) =
            read_trim(&path.join("max_brightness")).and_then(|s| s.parse::<u32>().ok())
        else {
            continue;
        };
        if max_brightness == 0 {
            continue;
        }
        out.push(BacklightInfo {
            name: entry.file_name().to_string_lossy().into_owned(),
            brightness,
            max_brightness,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn read_backlights() -> Vec<BacklightInfo> {
    read_backlights_from(Path::new("/sys/class/backlight"))
}
