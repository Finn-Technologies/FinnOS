//! GTK-free live hardware and OS facts for the native About view.

use crate::i18n::Language;
use finn_system::{
    display,
    telemetry::{self, MemoryInfo, OsRelease},
};
use std::{fs, path::Path};

const UNAVAILABLE: &str = "Unavailable";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub system: (String, String),
    pub ram: (String, String),
    pub storage: (String, String),
    pub cpu: String,
    pub gpu: String,
}

impl Facts {
    pub fn read() -> Self {
        Self {
            system: read_system(),
            ram: read_ram(),
            storage: read_storage(Path::new("/")),
            cpu: read_cpu(Path::new("/proc/cpuinfo")),
            gpu: read_gpu(Path::new(display::DRM_CLASS_PATH)),
        }
    }

    // Copy only the readings on the five cards. Keep firmware and OS
    // strings from inserting extra fields or reordering nearby text.
    pub fn report(&self, labels: Language) -> Option<String> {
        fn usable(s: &str) -> bool {
            s.len() <= 512
                && !s.trim().is_empty()
                && s != UNAVAILABLE
                && !s.chars().any(|c| {
                    c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                })
        }
        let mut lines = Vec::with_capacity(5);
        let (name, version) = &self.system;
        if usable(name) {
            lines.push(if usable(version) {
                format!("{name} {version}")
            } else {
                name.clone()
            });
        }
        for (label, (value, detail)) in [("RAM", &self.ram), ("Storage", &self.storage)] {
            if usable(value) {
                let mut line = format!("{}\t{}", labels.text(label), labels.capacity(value));
                if usable(detail) {
                    line.push_str(&format!(" ({})", labels.capacity(detail)));
                }
                lines.push(line);
            }
        }
        for (label, value) in [("CPU", &self.cpu), ("GPU", &self.gpu)] {
            if usable(value) {
                lines.push(format!("{}\t{value}", labels.text(label)));
            }
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}

fn non_empty(value: &str) -> Option<&str> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn read_system() -> (String, String) {
    format_os(telemetry::read_os_release().as_ref())
}

fn format_os(os: Option<&OsRelease>) -> (String, String) {
    let Some(info) = os else {
        return (UNAVAILABLE.to_owned(), String::new());
    };
    let version = info
        .fields
        .get("VERSION")
        .and_then(|v| non_empty(v))
        .or_else(|| non_empty(&info.version_id))
        .or_else(|| non_empty(&info.build_id));

    if let Some(name) = non_empty(&info.name) {
        let detail = info
            .fields
            .get("VERSION")
            .and_then(|v| non_empty(v))
            .or_else(|| non_empty(&info.version_id))
            .or_else(|| {
                non_empty(&info.pretty_name)
                    .and_then(|p| p.strip_prefix(name))
                    .and_then(non_empty)
            })
            .or_else(|| non_empty(&info.build_id))
            .unwrap_or("");
        return (name.to_owned(), detail.to_owned());
    }
    if let Some(pretty) = non_empty(&info.pretty_name) {
        return (pretty.to_owned(), version.unwrap_or("").to_owned());
    }
    if let Some(id) = non_empty(&info.id) {
        return (id.to_owned(), version.unwrap_or("").to_owned());
    }
    (UNAVAILABLE.to_owned(), String::new())
}

fn read_ram() -> (String, String) {
    format_memory(telemetry::read_meminfo().as_ref())
}

fn format_memory(mem: Option<&MemoryInfo>) -> (String, String) {
    let Some(info) = mem.filter(|m| m.total_kb > 0) else {
        return (UNAVAILABLE.to_owned(), String::new());
    };
    let total = format_bytes(u128::from(info.total_kb).saturating_mul(1024));
    let detail = if info.available_kb > 0 {
        format!(
            "{} available",
            format_bytes(u128::from(info.available_kb).saturating_mul(1024))
        )
    } else if info.free_kb > 0 {
        format!(
            "{} free",
            format_bytes(u128::from(info.free_kb).saturating_mul(1024))
        )
    } else {
        String::new()
    };
    (total, detail)
}

fn read_storage(path: &Path) -> (String, String) {
    let Ok(st) = rustix::fs::statvfs(path) else {
        return (UNAVAILABLE.to_owned(), String::new());
    };
    format_statvfs(st.f_blocks, st.f_bavail, st.f_frsize, st.f_bsize)
}

fn format_statvfs(blocks: u64, avail_blocks: u64, frsize: u64, bsize: u64) -> (String, String) {
    let unit = if frsize > 0 { frsize } else { bsize };
    let total = u128::from(blocks).saturating_mul(u128::from(unit));
    if total == 0 {
        return (UNAVAILABLE.to_owned(), String::new());
    }
    let avail = u128::from(avail_blocks).saturating_mul(u128::from(unit));
    (format_bytes(total), format!("{} free", format_bytes(avail)))
}

fn format_bytes(bytes: u128) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;

    let value = bytes as f64;
    let format_unit = |scaled: f64, unit: &str| {
        if (scaled - scaled.round()).abs() < 0.05 {
            format!("{:.0} {unit}", scaled.round())
        } else {
            format!("{scaled:.1} {unit}")
        }
    };

    if value >= TIB {
        format_unit(value / TIB, "TiB")
    } else if value >= GIB {
        format_unit(value / GIB, "GiB")
    } else if value >= MIB {
        format!("{:.0} MiB", value / MIB)
    } else if value >= KIB {
        format!("{:.0} KiB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn read_cpu(path: &Path) -> String {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| parse_cpuinfo(&text))
        .unwrap_or_else(|| UNAVAILABLE.to_owned())
}

fn cpu_field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        (name.trim() == key).then(|| non_empty(value)).flatten()
    })
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_hex_u16(text: &str) -> Option<u16> {
    let trimmed = text.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))?;
    u16::from_str_radix(hex, 16).ok()
}

fn parse_cpuinfo(text: &str) -> Option<String> {
    if let Some(model) = cpu_field(text, "model name").or_else(|| cpu_field(text, "cpu model")) {
        return Some(collapse_whitespace(model));
    }

    if let (Some(implementer), Some(part)) = (
        cpu_field(text, "CPU implementer").and_then(parse_hex_u16),
        cpu_field(text, "CPU part").and_then(parse_hex_u16),
    ) {
        let vendor = match implementer {
            0x41 => "ARM".to_owned(),
            0x42 => "Broadcom".to_owned(),
            0x43 => "Cavium".to_owned(),
            0x4e => "NVIDIA".to_owned(),
            0x51 => "Qualcomm".to_owned(),
            0x61 => "Apple Silicon".to_owned(),
            _ => format!("ARM 0x{implementer:02x}"),
        };
        let cores = text
            .lines()
            .filter(|line| {
                line.split_once(':')
                    .is_some_and(|(k, _)| k.trim() == "processor")
            })
            .count();
        let base = format!("{vendor} (0x{part:03x})");
        return Some(match cores {
            0 => base,
            1 => format!("{base} (1 core)"),
            n => format!("{base} ({n} cores)"),
        });
    }

    cpu_field(text, "Model")
        .or_else(|| cpu_field(text, "Hardware"))
        .map(collapse_whitespace)
}

fn read_gpu(drm_root: &Path) -> String {
    let Ok(entries) = fs::read_dir(drm_root) else {
        return UNAVAILABLE.to_owned();
    };
    let mut cards: Vec<(u32, String)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let index = name.strip_prefix("card")?.parse::<u32>().ok()?;
            let label = describe_drm_device(&entry.path().join("device"))?;
            Some((index, label))
        })
        .collect();
    cards.sort_unstable_by_key(|(idx, _)| *idx);
    if cards.is_empty() {
        UNAVAILABLE.to_owned()
    } else {
        cards
            .into_iter()
            .map(|(_, label)| label)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn describe_drm_device(device_dir: &Path) -> Option<String> {
    if let Some(vendor) = fs::read_to_string(device_dir.join("vendor"))
        .ok()
        .and_then(|s| parse_hex_u16(&s))
    {
        let vendor_name = match vendor {
            0x8086 => "Intel".to_owned(),
            0x1002 => "AMD".to_owned(),
            0x10de => "NVIDIA".to_owned(),
            0x1af4 => "VirtIO".to_owned(),
            0x106b => "Apple".to_owned(),
            0x15ad => "VMware".to_owned(),
            0x1234 => "QEMU".to_owned(),
            0x1b36 => "Red Hat".to_owned(),
            _ => format!("PCI {vendor:04x}"),
        };
        let device = fs::read_to_string(device_dir.join("device"))
            .ok()
            .and_then(|s| parse_hex_u16(&s));
        return Some(match device {
            Some(id) => format!("{vendor_name} ({id:04x})"),
            None => vendor_name,
        });
    }

    if let Ok(bytes) = fs::read(device_dir.join("of_node/compatible")) {
        if let Some(compat) = bytes
            .split(|&b| b == 0)
            .filter_map(|part| std::str::from_utf8(part).ok())
            .find_map(non_empty)
        {
            return Some(compat.to_owned());
        }
    }

    if let Ok(uevent) = fs::read_to_string(device_dir.join("uevent")) {
        for line in uevent.lines() {
            if let Some(driver) = line.strip_prefix("DRIVER=").and_then(non_empty) {
                return Some(driver.to_owned());
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("finn-facts-{tag}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn report_uses_the_localized_card_snapshot_without_inventing_missing_data() {
        let mut facts = Facts {
            system: ("Example OS".into(), "4.2".into()),
            ram: ("15.5 GiB".into(), "2.7 GiB available".into()),
            storage: ("100 GiB".into(), "49 GiB free".into()),
            cpu: "Processor 2.4".into(),
            gpu: UNAVAILABLE.into(),
        };
        assert_eq!(facts.report(Language::English).as_deref(), Some(
            "Example OS 4.2\nRAM\t15.5 GiB (2.7 GiB available)\nStorage\t100 GiB (49 GiB free)\nCPU\tProcessor 2.4"));
        assert_eq!(facts.report(Language::German).as_deref(), Some(
            "Example OS 4.2\nRAM\t15,5 GiB (2,7 GiB verfügbar)\nSpeicher\t100 GiB (49 GiB frei)\nCPU\tProcessor 2.4"));
        facts.system.1 = "\nGPU\tExtra row".into();
        facts.gpu = "Graphics 5".into();
        facts.ram.1.clear();
        facts.cpu = "CPU\u{202e}rev".into();
        assert_eq!(
            facts.report(Language::Turkish).as_deref(),
            Some("Example OS\nRAM\t15,5 GiB\nDepolama\t100 GiB (49 GiB boş)\nGPU\tGraphics 5")
        );
        facts.system.0.clear();
        facts.ram.0 = UNAVAILABLE.into();
        facts.storage.0 = " ".into();
        for bad in [
            "a".repeat(513),
            "name\0".into(),
            "a\u{2028}b".into(),
            UNAVAILABLE.into(),
        ] {
            facts.gpu = bad;
            assert!(facts.report(Language::English).is_none());
        }
    }

    #[test]
    fn os_preserves_actual_identity_or_reports_unavailable() {
        let finn =
            telemetry::parse_os_release("NAME=\"FinnOS\"\nPRETTY_NAME=\"FinnOS One Preview\"\n");
        assert_eq!(
            format_os(Some(&finn)),
            ("FinnOS".into(), "One Preview".into())
        );

        let example = telemetry::parse_os_release(
            "ID=example\nNAME=\"Example OS\"\nVERSION=\"24.04 LTS\"\nVERSION_ID=\"24.04\"\n",
        );
        assert_eq!(
            format_os(Some(&example)),
            ("Example OS".into(), "24.04 LTS".into())
        );

        let rolling =
            telemetry::parse_os_release("NAME=\"Rolling OS\"\nPRETTY_NAME=\"Rolling OS\"\n");
        assert_eq!(
            format_os(Some(&rolling)),
            ("Rolling OS".into(), String::new())
        );

        assert_eq!(format_os(None), ("Unavailable".into(), String::new()));
        assert_eq!(
            format_os(Some(&OsRelease::default())),
            ("Unavailable".into(), String::new())
        );
    }

    #[test]
    fn memory_formats_live_totals_and_handles_absent_values() {
        let mem =
            telemetry::parse_meminfo("MemTotal:       16777216 kB\nMemAvailable:   8388608 kB\n");
        assert_eq!(
            format_memory(Some(&mem)),
            ("16 GiB".into(), "8 GiB available".into())
        );

        let zero = MemoryInfo::default();
        assert_eq!(
            format_memory(Some(&zero)),
            ("Unavailable".into(), String::new())
        );
        assert_eq!(format_memory(None), ("Unavailable".into(), String::new()));
    }

    #[test]
    fn storage_formats_statvfs_and_rejects_zero() {
        let (total, free) = format_statvfs(131_072_000, 32_768_000, 4096, 4096);
        assert_eq!(total, "500 GiB");
        assert_eq!(free, "125 GiB free");

        let (fallback_total, fallback_free) = format_statvfs(262_144, 131_072, 0, 4096);
        assert_eq!(fallback_total, "1 GiB");
        assert_eq!(fallback_free, "512 MiB free");

        assert_eq!(
            format_statvfs(0, 0, 4096, 4096),
            ("Unavailable".into(), String::new())
        );
        assert_eq!(
            read_storage(Path::new("/nonexistent-finn-facts-path")),
            ("Unavailable".into(), String::new())
        );
    }

    #[test]
    fn cpu_parses_x86_arm_and_missing_profiles() {
        assert_eq!(
            parse_cpuinfo("processor\t: 0\nmodel name\t: Intel Core   i3-4100\n").as_deref(),
            Some("Intel Core i3-4100")
        );
        assert_eq!(
            parse_cpuinfo("processor: 0\nprocessor: 1\nCPU implementer: 0x61\nCPU part: 0x032\n")
                .as_deref(),
            Some("Apple Silicon (0x032) (2 cores)")
        );
        assert_eq!(
            parse_cpuinfo("processor: 0\nCPU implementer: 0x41\nCPU part: 0xd0b\n").as_deref(),
            Some("ARM (0xd0b) (1 core)")
        );
        assert_eq!(
            parse_cpuinfo("Hardware\t: BCM2835\n").as_deref(),
            Some("BCM2835")
        );
        assert_eq!(parse_cpuinfo("processor: 0\n"), None);
    }

    #[test]
    fn gpu_reads_pci_and_devicetree_cards_and_skips_connectors() {
        let root = unique_temp_dir("drm");
        let card0 = root.join("card0/device");
        let card1 = root.join("card1/device/of_node");
        let conn = root.join("card0-eDP-1");
        fs::create_dir_all(&card0).unwrap();
        fs::create_dir_all(&card1).unwrap();
        fs::create_dir_all(&conn).unwrap();

        fs::write(card0.join("vendor"), "0x8086\n").unwrap();
        fs::write(card0.join("device"), "0x0166\n").unwrap();
        fs::write(card1.join("compatible"), b"apple,agx-t8103\0apple,agx\0").unwrap();

        assert_eq!(read_gpu(&root), "Intel (0166), apple,agx-t8103");
        assert_eq!(read_gpu(&root.join("missing")), "Unavailable");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn live_read_never_panics_and_reports_nonempty_fields() {
        let facts = Facts::read();
        assert!(!facts.system.0.is_empty());
        assert!(!facts.ram.0.is_empty());
        assert!(!facts.storage.0.is_empty());
        assert!(!facts.cpu.is_empty());
        assert!(!facts.gpu.is_empty());
    }
}
