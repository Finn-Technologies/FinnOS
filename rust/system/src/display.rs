//! DRM sysfs & EDID display mode detection. Never fabricates unsupported modes.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const DRM_CLASS_PATH: &str = "/sys/class/drm";
const EDID_BLOCK_SIZE: usize = 128;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayMode {
    pub width: i32,
    pub height: i32,
    pub refresh_hz: i32,
    pub native: bool,
    pub edid_reported: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayModeProbe {
    pub connector: String,
    pub device: String,
    pub modes: Vec<DisplayMode>,
    pub hardware_detected: bool,
    pub edid_present: bool,
    pub apple_display: bool,
}

fn add_mode(
    modes: &mut Vec<DisplayMode>,
    width: i32,
    height: i32,
    refresh_hz: i32,
    native: bool,
    edid_reported: bool,
) {
    if width < 320 || height < 240 {
        return;
    }
    if refresh_hz != 0 && !(24..=480).contains(&refresh_hz) {
        return;
    }
    if let Some(existing) = modes
        .iter_mut()
        .find(|m| m.width == width && m.height == height && m.refresh_hz == refresh_hz)
    {
        existing.native |= native;
        existing.edid_reported |= edid_reported;
        return;
    }
    modes.push(DisplayMode {
        width,
        height,
        refresh_hz,
        native,
        edid_reported,
    });
}

fn refresh_from_timing(pixel_clock_10khz: i32, h_total: i32, v_total: i32, interlaced: bool) -> i32 {
    if pixel_clock_10khz <= 0 || h_total <= 0 || v_total <= 0 {
        return 0;
    }
    let divisor = (h_total as f64) * (v_total as f64) * if interlaced { 2.0 } else { 1.0 };
    let hz = ((pixel_clock_10khz as f64) * 10_000.0 / divisor).round() as i32;
    if (24..=480).contains(&hz) { hz } else { 0 }
}

fn parse_detailed_timing(block: &[u8], offset: usize, native: bool, modes: &mut Vec<DisplayMode>) {
    if offset + 18 > block.len() {
        return;
    }
    let pixel_clock = (block[offset] as i32) | ((block[offset + 1] as i32) << 8);
    if pixel_clock == 0 {
        return;
    }
    let h_active = (block[offset + 2] as i32) | (((block[offset + 4] as i32) & 0xf0) << 4);
    let h_blank = (block[offset + 3] as i32) | (((block[offset + 4] as i32) & 0x0f) << 8);
    let v_active = (block[offset + 5] as i32) | (((block[offset + 7] as i32) & 0xf0) << 4);
    let v_blank = (block[offset + 6] as i32) | (((block[offset + 7] as i32) & 0x0f) << 8);
    let interlaced = (block[offset + 17] & 0x80) != 0;
    let hz = refresh_from_timing(pixel_clock, h_active + h_blank, v_active + v_blank, interlaced);
    add_mode(modes, h_active, v_active, hz, native, true);
}

const VIC_TABLE: &[(u8, i32, i32, i32)] = &[
    (1, 640, 480, 60),
    (2, 720, 480, 60),
    (4, 1280, 720, 60),
    (11, 1152, 864, 75),
    (12, 1280, 720, 50),
    (14, 1280, 720, 30),
    (15, 1280, 720, 25),
    (16, 1920, 1080, 60),
    (17, 720, 576, 50),
    (31, 1920, 1080, 50),
    (32, 1920, 1080, 24),
    (33, 1920, 1080, 25),
    (34, 1920, 1080, 30),
    (63, 1920, 1080, 120),
    (64, 1920, 1080, 100),
    (89, 2560, 1080, 50),
    (90, 2560, 1080, 60),
    (93, 3840, 2160, 24),
    (94, 3840, 2160, 25),
    (95, 3840, 2160, 30),
    (96, 3840, 2160, 50),
    (97, 3840, 2160, 60),
    (101, 4096, 2160, 50),
    (125, 5120, 2160, 50),
    (126, 5120, 2160, 60),
];

pub fn parse_edid(bytes: &[u8]) -> Vec<DisplayMode> {
    let mut modes = Vec::new();
    if bytes.len() < EDID_BLOCK_SIZE {
        return modes;
    }
    const HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
    if bytes[..8] != HEADER {
        return modes;
    }
    for (idx, off) in [54usize, 72, 90, 108].into_iter().enumerate() {
        parse_detailed_timing(bytes, off, idx == 0, &mut modes);
    }

    // Parse CTA-861 extension blocks for extra refresh rates.
    let mut base = EDID_BLOCK_SIZE;
    while base + EDID_BLOCK_SIZE <= bytes.len() {
        let block = &bytes[base..base + EDID_BLOCK_SIZE];
        if block[0] == 0x02 && block[2] >= 4 {
            let limit = (block[2] as usize).min(EDID_BLOCK_SIZE);
            let mut pos = 4;
            while pos + 1 < limit {
                let tag = block[pos] >> 5;
                let len = (block[pos] & 0x1f) as usize;
                pos += 1;
                if len == 0 || pos + len > limit {
                    break;
                }
                if tag == 2 {
                    for &b in &block[pos..pos + len] {
                        let vic = b & 0x7f;
                        if let Some(&(_, w, h, hz)) = VIC_TABLE.iter().find(|t| t.0 == vic) {
                            add_mode(&mut modes, w, h, hz, false, true);
                        }
                    }
                }
                pos += len;
            }
        }
        base += EDID_BLOCK_SIZE;
    }
    modes
}

pub fn parse_mode_string(text: &str) -> Option<DisplayMode> {
    let s = text.trim();
    let (res, hz_part) = match s.split_once('@') {
        Some((r, h)) => (r, Some(h)),
        None => (s, None),
    };
    let (w_s, h_s) = res.split_once('x').or_else(|| res.split_once('X'))?;
    let width = w_s.trim().parse::<i32>().ok()?;
    let height = h_s.trim().parse::<i32>().ok()?;
    if width < 320 || height < 240 {
        return None;
    }
    let refresh_hz = match hz_part {
        Some(h) => {
            let v = h.trim().parse::<i32>().ok()?;
            if !(24..=480).contains(&v) {
                return None;
            }
            v
        }
        None => 0,
    };
    Some(DisplayMode {
        width,
        height,
        refresh_hz,
        native: false,
        edid_reported: false,
    })
}

pub fn format_mode(mode: DisplayMode) -> String {
    if mode.refresh_hz > 0 {
        format!("{}x{}@{}", mode.width, mode.height, mode.refresh_hz)
    } else {
        format!("{}x{}", mode.width, mode.height)
    }
}

pub fn qt_connector_name(connector: &str) -> String {
    match connector.split_once('-') {
        Some((card, rest)) if card.starts_with("card") => rest.to_owned(),
        _ => connector.to_owned(),
    }
}

pub fn intersect_modes(drm_modes: &[String], edid_modes: &[DisplayMode]) -> Vec<DisplayMode> {
    let mut out = Vec::new();
    for line in drm_modes {
        let Some(parsed) = parse_mode_string(line) else {
            continue;
        };
        let matching_edid: Vec<&DisplayMode> = edid_modes
            .iter()
            .filter(|m| m.width == parsed.width && m.height == parsed.height)
            .collect();
        if matching_edid.is_empty() {
            add_mode(&mut out, parsed.width, parsed.height, parsed.refresh_hz, false, false);
        } else {
            for em in matching_edid {
                let hz = if parsed.refresh_hz > 0 {
                    parsed.refresh_hz
                } else {
                    em.refresh_hz
                };
                add_mode(&mut out, parsed.width, parsed.height, hz, em.native, true);
            }
        }
    }
    out
}

pub fn probe_display_modes(drm_root: &Path) -> DisplayModeProbe {
    let mut probe = DisplayModeProbe::default();
    let Ok(entries) = fs::read_dir(drm_root) else {
        return probe;
    };
    let mut names: Vec<_> = entries.flatten().collect();
    names.sort_by_key(|e| e.file_name());

    for entry in names {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") || !name.contains('-') {
            continue;
        }
        let dir = entry.path();
        let status = fs::read_to_string(dir.join("status"))
            .unwrap_or_default()
            .trim()
            .to_owned();
        if status != "connected" {
            continue;
        }
        let modes_text = fs::read_to_string(dir.join("modes")).unwrap_or_default();
        let drm_modes: Vec<String> = modes_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        if drm_modes.is_empty() {
            continue;
        }
        let edid_bytes = fs::read(dir.join("edid")).unwrap_or_default();
        let edid_modes = parse_edid(&edid_bytes);
        let card = name.split('-').next().unwrap_or("card0");

        probe.connector = name.clone();
        probe.device = format!("/dev/dri/{card}");
        probe.edid_present = !edid_bytes.is_empty();
        probe.apple_display = edid_bytes.len() >= 10 && edid_bytes[8] == 0x06 && edid_bytes[9] == 0x10;
        probe.modes = intersect_modes(&drm_modes, &edid_modes);
        probe.hardware_detected = !probe.modes.is_empty();
        break;
    }
    probe
}
