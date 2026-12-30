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
    cpu: Cpu,
    gpu: Vec<Graphics>,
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

    pub fn processor(&self, labels: Language) -> (&str, String) {
        self.cpu.card(labels)
    }

    pub fn graphics(&self, labels: Language) -> (String, String) {
        let Some((first, rest)) = self.gpu.split_first() else {
            return (UNAVAILABLE.to_owned(), String::new());
        };
        let others = rest
            .iter()
            .map(|g| g.caption(labels))
            .collect::<Vec<_>>()
            .join(", ");
        (first.caption(labels), others)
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
        let (model, detail) = self.processor(labels);
        let cpu = if detail.is_empty() {
            model.to_owned()
        } else {
            format!("{model} ({detail})")
        };
        let (mut gpu, others) = self.graphics(labels);
        if !others.is_empty() {
            gpu.push_str(", ");
            gpu.push_str(&others);
        }
        for (label, value) in [("CPU", &cpu), ("GPU", &gpu)] {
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

#[derive(Clone, Debug, PartialEq, Eq)]
enum Cpu {
    Model(String),
    Arm { parts: String, logical: usize },
    Unknown(Option<String>),
}

impl Cpu {
    fn fallback() -> Self {
        // The build target can differ from the running machine.
        #[cfg(feature = "sdk-preferences")]
        if let Ok(machine) = rustix::system::uname().machine().to_str() {
            if let Some(name) = non_empty(machine) {
                return Self::Unknown(Some(name.to_owned()));
            }
        }
        Self::Unknown(None)
    }

    fn card(&self, labels: Language) -> (&str, String) {
        match self {
            Self::Model(model) => match model.split_once(" @ ") {
                Some((name, speed)) => (name, speed.to_owned()),
                None => (model, String::new()),
            },
            Self::Arm { parts, logical } => {
                let count = match logical {
                    0 => String::new(),
                    1 => labels.text("1 logical CPU").to_owned(),
                    n => labels.text("%1 logical CPUs").replace("%1", &n.to_string()),
                };
                (parts, count)
            }
            Self::Unknown(Some(arch)) => (arch, labels.text("Model unavailable").to_owned()),
            Self::Unknown(None) => (UNAVAILABLE, String::new()),
        }
    }
}

fn read_cpu(path: &Path) -> Cpu {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| parse_cpuinfo(&text))
        .unwrap_or_else(Cpu::fallback)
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
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(hex, 16).ok()
}

fn arm_parts(text: &str) -> Option<Cpu> {
    use std::collections::{BTreeMap, BTreeSet};

    let mut chips = BTreeMap::<u16, BTreeSet<u16>>::new();
    let mut logical = BTreeSet::new();
    let (mut implementer, mut part) = (None, None);
    // Repeated fields might describe two processors without a separator.
    let mut ambiguous = false;
    // Linux enumerates logical processors. Keep each pair local to its
    // record, even if a field or the blank line separator is missing.
    for line in text.lines().chain(std::iter::once("")) {
        let field = line.split_once(':').map(|(k, v)| (k.trim(), v.trim()));
        if line.trim().is_empty() || matches!(field, Some(("processor", _))) {
            let vendor = implementer
                .take()
                .and_then(parse_hex_u16)
                .filter(|v| *v <= 0xff);
            let id = part.take().and_then(parse_hex_u16).filter(|v| *v <= 0xfff);
            if let (Some(vendor), Some(id), false) = (vendor, id, ambiguous) {
                chips.entry(vendor).or_default().insert(id);
            }
            ambiguous = false;
        }
        match field {
            Some(("processor", value)) => {
                if value.bytes().all(|b| b.is_ascii_digit()) {
                    if let Ok(id) = value.parse::<u32>() {
                        logical.insert(id);
                    }
                }
            }
            Some(("CPU implementer", s)) => ambiguous |= implementer.replace(s).is_some(),
            Some(("CPU part", s)) => ambiguous |= part.replace(s).is_some(),
            _ => {}
        }
    }
    if chips.is_empty() {
        return None;
    }
    let mut names = Vec::new();
    for (implementer, ids) in chips {
        let vendor = match implementer {
            0x41 => "ARM".to_owned(),
            0x42 => "Broadcom".to_owned(),
            0x43 => "Cavium".to_owned(),
            0x4e => "NVIDIA".to_owned(),
            0x51 => "Qualcomm".to_owned(),
            0x61 => "Apple Silicon".to_owned(),
            _ => format!("ARM 0x{implementer:02x}"),
        };
        let ids = ids
            .into_iter()
            .map(|id| format!("0x{id:03x}"))
            .collect::<Vec<_>>()
            .join(", ");
        names.push(format!("{vendor} ({ids})"));
    }
    Some(Cpu::Arm {
        parts: names.join(" / "),
        logical: logical.len(),
    })
}

fn parse_cpuinfo(text: &str) -> Option<Cpu> {
    let model = |field| {
        let raw = cpu_field(text, field)?;
        let name = collapse_whitespace(&raw.replace("(R)", "").replace("(TM)", ""));
        (!name.is_empty()).then_some(Cpu::Model(name))
    };
    model("model name")
        .or_else(|| model("cpu model"))
        .or_else(|| arm_parts(text))
        .or_else(|| model("Model"))
        .or_else(|| model("Hardware"))
}

// Keep identifiers and device-provided text separate from our UI labels.
// A locale change can redraw this snapshot without probing for new cards.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Graphics {
    Adapter { vendor: u16, device: Option<u16> },
    Compatible(String),
    Driver(String),
}

impl Graphics {
    fn caption(&self, labels: Language) -> String {
        let (vendor, device) = match self {
            Self::Compatible(name) => return name.clone(),
            Self::Driver(name) => return format!("{} · {name}", labels.text("Driver")),
            Self::Adapter { vendor, device } => (*vendor, *device),
        };
        // A vendor ID alone doesn't establish the model or GPU in use.
        let name = match vendor {
            0x8086 => labels.text("Intel Graphics"),
            0x1002 => "AMD",
            0x10de => labels.text("NVIDIA Graphics"),
            0x1af4 => "VirtIO GPU",
            0x106b => "Apple",
            0x15ad => "VMware",
            0x1234 => "QEMU",
            0x1b36 => "Red Hat",
            _ => &format!("PCI {vendor:04x}"),
        };
        match device {
            Some(id) => format!("{name} ({id:04x})"),
            None => name.to_owned(),
        }
    }
}

fn read_gpu(drm_root: &Path) -> Vec<Graphics> {
    let Ok(entries) = fs::read_dir(drm_root) else {
        return Vec::new();
    };
    let mut cards: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let number = name.to_str()?.strip_prefix("card")?;
            if !number.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let index = number.parse::<u32>().ok()?;
            let card = describe_drm_device(&entry.path().join("device"))?;
            Some((index, card))
        })
        .collect();
    cards.sort_unstable_by_key(|(idx, _)| *idx);
    cards.into_iter().map(|(_, card)| card).collect()
}

fn describe_drm_device(device_dir: &Path) -> Option<Graphics> {
    let id = |field| {
        fs::read_to_string(device_dir.join(field))
            .ok()
            .and_then(|s| parse_hex_u16(&s))
    };
    if let Some(vendor) = id("vendor") {
        return Some(Graphics::Adapter {
            vendor,
            device: id("device"),
        });
    }

    if let Ok(bytes) = fs::read(device_dir.join("of_node/compatible")) {
        if let Some(compat) = bytes
            .split(|&b| b == 0)
            .filter_map(|part| std::str::from_utf8(part).ok())
            .find_map(non_empty)
        {
            return Some(Graphics::Compatible(compat.to_owned()));
        }
    }

    fs::read_to_string(device_dir.join("uevent"))
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix("DRIVER=").and_then(non_empty))
        .map(|name| Graphics::Driver(name.to_owned()))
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
            cpu: Cpu::Model("Processor 2.4".into()),
            gpu: Vec::new(),
        };
        assert_eq!(facts.report(Language::English).as_deref(), Some(
            "Example OS 4.2\nRAM\t15.5 GiB (2.7 GiB available)\nStorage\t100 GiB (49 GiB free)\nCPU\tProcessor 2.4"));
        assert_eq!(facts.report(Language::German).as_deref(), Some(
            "Example OS 4.2\nRAM\t15,5 GiB (2,7 GiB verfügbar)\nSpeicher\t100 GiB (49 GiB frei)\nCPU\tProcessor 2.4"));
        facts.system.1 = "\nGPU\tExtra row".into();
        facts.gpu = vec![Graphics::Compatible("Graphics 5".into())];
        facts.ram.1.clear();
        facts.cpu = Cpu::Model("CPU\u{202e}rev".into());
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
            facts.gpu = vec![Graphics::Compatible(bad)];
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
        let model =
            parse_cpuinfo("processor\t: 0\nmodel name\t: Intel(R) Core(TM)   i3-4100 @ 2.50GHz\n")
                .unwrap();
        assert_eq!(
            model.card(Language::English),
            ("Intel Core i3-4100", "2.50GHz".into())
        );
        assert_eq!(
            parse_cpuinfo("cpu model: Model 9000")
                .unwrap()
                .card(Language::English),
            ("Model 9000", String::new())
        );
        assert_eq!(
            parse_cpuinfo("Hardware\t: BCM2835\n"),
            Some(Cpu::Model("BCM2835".into()))
        );
        assert_eq!(parse_cpuinfo("processor: 0\n"), None);
        assert_eq!(
            Cpu::Unknown(None).card(Language::English),
            (UNAVAILABLE, String::new())
        );
        assert_eq!(
            Cpu::Unknown(Some("aarch64".into())).card(Language::English),
            ("aarch64", "Model unavailable".into())
        );
    }

    #[test]
    fn arm_ids_stay_in_one_record() {
        let incomplete = "processor: 0\nCPU implementer: 0x41\n";
        for other in ["processor: 1\nCPU part: 0x032", "\nCPU part: 0x032"] {
            assert_eq!(parse_cpuinfo(&format!("{incomplete}{other}")), None);
        }
        for text in [
            "CPU implementer: 0x161\nCPU part: 0x012",
            "CPU part: 0x1111\nCPU implementer: 0x41",
        ] {
            assert_eq!(parse_cpuinfo(text), None);
        }
        let arm = "processor: 0\nCPU implementer: 0x41\nCPU part: 0xd0b\n";
        for extra in [
            "CPU part: 0xd07",
            "CPU part: 0x+032",
            "CPU implementer: 0x61",
        ] {
            assert_eq!(parse_cpuinfo(&format!("{arm}{extra}")), None);
        }
        let bad = "processor: +3\nCPU implementer: 0x+41\nCPU part: 0xd07\n";
        assert_eq!(parse_cpuinfo(bad), None);
        assert_eq!(parse_cpuinfo(&format!("{bad}{arm}")), parse_cpuinfo(arm));
        assert_eq!(
            parse_cpuinfo("Model: (R)\nHardware:  Unit(TM)    One\n"),
            Some(Cpu::Model("Unit One".into()))
        );
        let duplicate = parse_cpuinfo(&arm.repeat(2)).unwrap();
        assert_eq!(
            duplicate.card(Language::English),
            ("ARM (0xd0b)", "1 logical CPU".into())
        );
        let no_index = parse_cpuinfo("CPU part: 0x012\nCPU implementer: 0x61").unwrap();
        assert_eq!(
            no_index.card(Language::English),
            ("Apple Silicon (0x012)", String::new())
        );
    }

    #[test]
    fn mixed_parts_and_logical_counts_follow_the_current_language() {
        let sample = "processor: 0\nCPU implementer: 0x61\nCPU part: 0x033\n\n\
                    processor: 2\nCPU implementer: 0x61\nCPU part: 0x032\n\
                    processor: 3\nCPU implementer: 0x61\nCPU part: 0x032\n";
        let facts = Facts {
            system: (UNAVAILABLE.into(), String::new()),
            ram: (UNAVAILABLE.into(), String::new()),
            storage: (UNAVAILABLE.into(), String::new()),
            cpu: parse_cpuinfo(sample).unwrap(),
            gpu: Vec::new(),
        };
        for (lang, caption) in [
            (Language::English, "3 logical CPUs"),
            (Language::German, "3 logische CPUs"),
            (Language::Turkish, "3 mantıksal işlemci"),
        ] {
            assert_eq!(
                facts.processor(lang),
                ("Apple Silicon (0x032, 0x033)", caption.to_owned())
            );
            assert_eq!(
                facts.report(lang),
                Some(format!("CPU\tApple Silicon (0x032, 0x033) ({caption})"))
            );
        }
        let other = format!("{sample}processor: 4\nCPU implementer: 0x41\nCPU part: 0xd0b");
        assert_eq!(
            parse_cpuinfo(&other).unwrap().card(Language::English),
            (
                "ARM (0xd0b) / Apple Silicon (0x032, 0x033)",
                "4 logical CPUs".into()
            )
        );
    }

    #[test]
    fn processor_card_keeps_the_count_visible_and_short_names_inline() {
        use crate::{Input, Renderer, Settings, Theme};
        let mut renderer = Renderer::new().unwrap();
        let mut settings = Settings::new();
        settings.labels = Language::Turkish;
        // 205 logical pixels at the two-column threshold, then a
        // single-column window on a 2x output.
        for (left, width, top, col, scale) in
            [(200., 444., 224u32, 205u32, 1), (0., 360., 304, 336, 2)]
        {
            for long in [false, true] {
                settings.facts.cpu = if long {
                    Cpu::Arm {
                        parts: "ARM (0xd0b) / Apple Silicon (0x032, 0x033)".into(),
                        logical: 12,
                    }
                } else {
                    Cpu::Model("CPU A @ 2 GHz".into())
                };
                let mut f = renderer
                    .frame(
                        ((left + width) * scale as f32) as u32,
                        480 * scale,
                        scale as f32,
                        Theme::default(),
                    )
                    .unwrap();
                settings.about(&mut f, &mut Input::default(), left, width);
                let x = left as u32 + 12;
                let ink = |start: u32, end: u32, y: u32| {
                    ((x + start) * scale..(x + end) * scale).any(|u| {
                        ((top + y - 6) * scale..(top + y + 6) * scale)
                            .any(|v| f.pixels.pixel(u, v).unwrap().red() < 190)
                    })
                };
                assert_eq!(ink(10, col - 10, 34), long);
                assert!(ink(10, 42, 53));
                assert!(ink(58, 115, 53));
                assert!(!ink(col - 7, col - 3, 53));
            }
        }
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

        assert_eq!(
            read_gpu(&root),
            [
                Graphics::Adapter {
                    vendor: 0x8086,
                    device: Some(0x0166)
                },
                Graphics::Compatible("apple,agx-t8103".into())
            ]
        );
        assert!(read_gpu(&root.join("missing")).is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn graphics_keep_numeric_order_and_identifiers_when_the_language_changes() {
        let root = unique_temp_dir("graphics");
        for (name, vendor, device) in [
            ("card10", "0x10DE", "0x2684"),
            ("card2", "0x8086", "0x0166"),
            ("card+1", "0x1002", "0x73df"),
            ("card2-eDP-1", "0x1002", "0x73df"),
            ("renderD128", "0x1002", "0x73df"),
        ] {
            let p = root.join(name).join("device");
            fs::create_dir_all(&p).unwrap();
            fs::write(p.join("vendor"), vendor).unwrap();
            fs::write(p.join("device"), device).unwrap();
        }
        let mut facts = Facts {
            system: (UNAVAILABLE.into(), String::new()),
            ram: (UNAVAILABLE.into(), String::new()),
            storage: (UNAVAILABLE.into(), String::new()),
            cpu: Cpu::Model(UNAVAILABLE.into()),
            gpu: read_gpu(&root),
        };
        fs::remove_dir_all(&root).unwrap();
        for (lang, first, second) in [
            (
                Language::English,
                "Intel Graphics (0166)",
                "NVIDIA Graphics (2684)",
            ),
            (
                Language::German,
                "Intel-Grafik (0166)",
                "NVIDIA-Grafik (2684)",
            ),
            (
                Language::Turkish,
                "Intel grafik (0166)",
                "NVIDIA grafik (2684)",
            ),
        ] {
            assert_eq!(facts.graphics(lang), (first.into(), second.into()));
            assert_eq!(facts.report(lang), Some(format!("GPU\t{first}, {second}")));
        }
        facts.gpu.clear();
        assert_eq!(facts.report(Language::English), None);
    }

    #[test]
    fn graphics_show_only_reported_vendor_device_and_driver_information() {
        for (vendor, device, expected) in [
            (0x1002, Some(0x73df), "AMD (73df)"),
            (0x1af4, Some(0x10), "VirtIO GPU (0010)"),
            (0x10de, None, "NVIDIA Graphics"),
            (0xabcd, Some(0), "PCI abcd (0000)"),
        ] {
            assert_eq!(
                Graphics::Adapter { vendor, device }.caption(Language::English),
                expected
            );
        }
        let root = unique_temp_dir("graphics-driver");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("vendor"), "no reading").unwrap();
        fs::write(root.join("uevent"), "SLOT=0\nDRIVER=virtio_gpu\n").unwrap();
        let g = describe_drm_device(&root).unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(g.caption(Language::English), "Driver · virtio_gpu");
        assert_eq!(g.caption(Language::German), "Treiber · virtio_gpu");
        assert_eq!(g.caption(Language::Turkish), "Sürücü · virtio_gpu");
        assert_eq!(
            Graphics::Compatible("Intel Graphics".into()).caption(Language::German),
            "Intel Graphics"
        );
    }

    #[test]
    fn live_read_never_panics_and_reports_nonempty_fields() {
        let facts = Facts::read();
        assert!(!facts.system.0.is_empty());
        assert!(!facts.ram.0.is_empty());
        assert!(!facts.storage.0.is_empty());
        assert!(!facts.processor(Language::English).0.is_empty());
        assert!(!facts.graphics(Language::English).0.is_empty());
    }
}
