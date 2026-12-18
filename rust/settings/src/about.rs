use std::{fs, process::Command};

pub fn facts() -> [Option<String>; 4] {
    [
        fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| memory(&s)),
        root_capacity(),
        fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| cpu(&s)),
        graphics(),
    ]
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        let value = value.trim();
        (name.trim() == key && !value.is_empty()).then_some(value)
    })
}

fn capacity(kib: &str) -> Option<String> {
    let n = kib.parse::<u64>().ok()?;
    match n {
        0 => None,
        1..=1023 => Some(format!("{n} KiB")),
        1024..=1048575 => Some(format!("{:.1} MiB", n as f64 / 1024.)),
        _ => Some(format!("{:.1} GiB", n as f64 / 1048576.)),
    }
}

fn memory(text: &str) -> Option<String> {
    let mut fields = field(text, "MemTotal")?.split_whitespace();
    let value = fields.next()?;
    if fields.next()? != "kB" || fields.next().is_some() {
        return None;
    }
    capacity(value)
}

fn root_capacity() -> Option<String> {
    // Ask only for the size so spaces in a filesystem name cannot shift columns.
    let output = Command::new("/usr/bin/df")
        .args(["-k", "--output=size", "/"])
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    capacity(
        std::str::from_utf8(&output.stdout)
            .ok()?
            .lines()
            .nth(1)?
            .trim(),
    )
}

fn cpu(text: &str) -> Option<String> {
    if let Some(model) = field(text, "model name").or_else(|| field(text, "cpu model")) {
        return Some(model.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    // Some ARM kernels expose identifiers but no marketing name.
    let implementer = hex_id(field(text, "CPU implementer")?)?;
    let part = hex_id(field(text, "CPU part")?)?;
    Some(format!("ARM {implementer:#04x} / {part:#05x}"))
}

fn hex_id(text: &str) -> Option<u16> {
    u16::from_str_radix(text.trim().strip_prefix("0x")?, 16).ok()
}

fn graphics() -> Option<String> {
    let mut cards = fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let index = entry
                .file_name()
                .to_str()?
                .strip_prefix("card")?
                .parse::<u32>()
                .ok()?;
            let device = entry.path().join("device");
            let read = |key| hex_id(&fs::read_to_string(device.join(key)).ok()?);
            let vendor = read("vendor")?;
            let name = match vendor {
                0x8086 => "Intel".to_owned(),
                0x1002 => "AMD".to_owned(),
                0x10de => "NVIDIA".to_owned(),
                0x1af4 => "VirtIO".to_owned(),
                _ => format!("PCI {vendor:04x}"),
            };
            let label = match read("device") {
                Some(id) => format!("{name} ({id:04x})"),
                None => name,
            };
            Some((index, label))
        })
        .collect::<Vec<_>>();
    cards.sort_unstable();
    (!cards.is_empty()).then(|| {
        cards
            .into_iter()
            .map(|(_, label)| label)
            .collect::<Vec<_>>()
            .join(", ")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn memory_units() {
        assert_eq!(
            memory("MemTotal: 16777216 kB\nMemFree: 3 kB").as_deref(),
            Some("16.0 GiB")
        );
        assert_eq!(memory("MemTotal: 0 kB"), None);
        assert_eq!(memory("MemTotal: 65536 B"), None);
        assert_eq!(memory("MemFree: 8 kB"), None);
    }
    #[test]
    fn cpu_identity() {
        assert_eq!(
            cpu("processor: 0\nmodel name  :  A   B").as_deref(),
            Some("A B")
        );
        assert_eq!(
            cpu("CPU implementer: 0x61\nCPU part: 0x053").as_deref(),
            Some("ARM 0x61 / 0x053")
        );
        assert_eq!(cpu("processor: 0"), None);
    }
    #[test]
    fn pci_ids() {
        assert_eq!(hex_id("0x10de\n"), Some(0x10de));
        assert_eq!(hex_id("0x10000"), None);
        assert_eq!(hex_id("unknown"), None);
    }
}
