//! Read-only counterpart of SettingsController::probeAppleWifi. Report
//! file and driver observations only. Neither proves Wi-Fi is working.
use crate::details::{Cell, Row, Snapshot};
use std::{fs, io, path::Path};

pub const APPLE_WIFI: usize = 267;
pub const COPY_REPORT: usize = 268;
const UNAVAILABLE: &str = "Cannot read Apple Wi-Fi details";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Driver {
    B43,
    Brcmsmac,
    Wl,
    Brcmfmac,
}

impl Driver {
    fn name(self) -> &'static str {
        match self {
            Self::B43 => "b43",
            Self::Brcmsmac => "brcmsmac",
            Self::Wl => "wl",
            Self::Brcmfmac => "brcmfmac",
        }
    }
}

fn chip(id: &str) -> Option<(&'static str, Driver)> {
    use Driver::*;
    Some(match id {
        "0x4311" | "0x4312" | "0x4315" => ("BCM4311/BCM4312", B43),
        "0x4328" | "0x4329" | "0x432a" => ("BCM4321", B43),
        "0x432b" | "0x432c" | "0x432d" => ("BCM4322", B43),
        "0x0576" | "0x4353" => ("BCM43224", Brcmsmac),
        "0x4357" => ("BCM43225", Brcmsmac),
        "0x4331" => ("BCM4331", B43),
        "0x43a0" => ("BCM4360", Wl),
        "0x43ba" => ("BCM43602", Brcmfmac),
        "0x4464" => ("BCM4364", Brcmfmac),
        _ => return None,
    })
}

fn apple(vendor: &str, model: &str) -> bool {
    ["Apple", "Apple Inc.", "Apple Computer, Inc."]
        .iter()
        .any(|apple| vendor.eq_ignore_ascii_case(apple))
        || [
            "iMac",
            "iMacPro",
            "Mac",
            "Macmini",
            "MacPro",
            "MacBook",
            "MacBookPro",
            "MacBookAir",
        ]
        .iter()
        .any(|family| {
            model
                .strip_prefix(family)
                .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_digit()))
        })
}

// A PCI bridge can host the wireless driver on a child device. Never
// display the bridge name or arbitrary driver names as the Wi-Fi driver.
fn binding(device: &Path) -> io::Result<Option<Driver>> {
    let link = match fs::read_link(device.join("driver")) {
        Ok(link) => link,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let name = link.file_name().and_then(|s| s.to_str());
    let bus = match name {
        Some("bcma-pci-bridge") => "bcma",
        Some("ssb" | "b43-pci-bridge") => "ssb",
        _ => return wireless_driver(name).map(Some),
    };
    for child in fs::read_dir(device)? {
        let child = child?;
        if !child
            .file_name()
            .as_encoded_bytes()
            .starts_with(bus.as_bytes())
        {
            continue;
        }
        if let Ok(link) = fs::read_link(child.path().join("driver")) {
            if let Ok(driver) = wireless_driver(link.file_name().and_then(|s| s.to_str())) {
                return Ok(Some(driver));
            }
        }
    }
    Err(io::ErrorKind::Unsupported.into())
}

fn wireless_driver(name: Option<&str>) -> io::Result<Driver> {
    [Driver::B43, Driver::Brcmsmac, Driver::Wl, Driver::Brcmfmac]
        .into_iter()
        .find(|d| Some(d.name()) == name)
        .ok_or(io::ErrorKind::Unsupported.into())
}

fn firmware(root: &Path, driver: Driver) -> io::Result<bool> {
    let check = |path: &Path| match path.metadata() {
        Ok(meta) => Ok(meta.is_file()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    };
    match driver {
        Driver::Brcmsmac => {
            Ok(check(&root.join("brcm/bcm43xx-0.fw"))?
                || check(&root.join("brcm/bcm43xx-0.fw.zst"))?)
        }
        Driver::B43 => {
            let files = match fs::read_dir(root.join("b43")) {
                Ok(files) => files,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
                Err(e) => return Err(e),
            };
            for entry in files {
                let entry = entry?;
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("ucode")
                    && (name.ends_with(".fw") || name.ends_with(".fw.zst"))
                    && check(&entry.path())?
                {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Err(io::ErrorKind::Unsupported.into()),
    }
}

struct Card {
    model: String,
    chip: &'static str,
    expected: Driver,
    bound: io::Result<Option<Driver>>,
    files: Option<io::Result<bool>>,
}

impl Card {
    fn driver(&self) -> &'static str {
        match self.bound {
            Ok(Some(driver)) => driver.name(),
            Ok(None) => "no driver",
            Err(_) => "Unknown",
        }
    }

    fn file_status(&self) -> Option<&'static str> {
        self.files.as_ref().map(|found| match found {
            Ok(true) => "firmware present",
            Ok(false) => "firmware missing",
            Err(_) => "Unknown",
        })
    }

    fn notice(&self) -> Option<Row> {
        if matches!(self.bound, Ok(Some(d)) if self.expected != Driver::Wl || d == Driver::Wl)
            && matches!(self.files, None | Some(Ok(true)))
        {
            return None;
        }
        let short_chip = match self.chip {
            "BCM4311/BCM4312" => "BCM4311/12",
            name => name,
        };
        Some(Row {
            title: Cell::Button("Apple Wi-Fi", APPLE_WIFI, "Details"),
            state: self.driver().into(),
            detail: match self.file_status() {
                Some(status) => Cell::Joined(" · ", vec![short_chip.into(), status.into()]),
                None => self.chip.into(),
            },
        })
    }

    // Use the same reading as the visible chip. Clipboard requests
    // must never probe a replacement device or include interface rows.
    fn report(&self, kernel: Option<&str>) -> String {
        let mut lines = vec!["FinnOS Apple Wi-Fi report".to_owned()];
        // Only copy a conventional Mac model identifier. Some firmware
        // supplies an arbitrary product name instead.
        let model = self.model.trim();
        let number = |s: &str| (1..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
        if let Some((product, revision)) = model.split_once(',') {
            let generation = product.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            if apple("", product) && number(generation) && number(revision) {
                lines.push(format!("model: {model}"));
            }
        }
        lines.push(format!("chip: {}", self.chip));
        lines.push(format!("driver: {}", self.driver()));
        lines.push(format!("expected driver: {}", self.expected.name()));
        lines.push(format!(
            "broadcom-wl needed: {}",
            if self.expected == Driver::Wl {
                "yes"
            } else {
                "no"
            }
        ));
        if let Some(kernel) = kernel
            .filter(|s| !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_graphic()))
        {
            lines.push(format!("kernel: {kernel}"));
        }
        if let Some(files) = self.file_status() {
            lines.push(format!("firmware files: {files}"));
        }
        lines.join("\n")
    }

    fn rows(&self) -> Vec<Row> {
        let field = |title: &'static str, value: &'static str| Row {
            title: title.into(),
            state: "".into(),
            detail: value.into(),
        };
        let mut rows = vec![
            Row {
                title: "Chip".into(),
                state: "".into(),
                detail: Cell::AppleWifi {
                    chip: self.chip,
                    report: self.report(rustix::system::uname().release().to_str().ok()),
                },
            },
            field("Wi-Fi driver", self.driver()),
        ];
        if !matches!(self.bound, Ok(Some(_))) {
            rows.push(field("Expected driver", self.expected.name()));
        }
        if let Some(status) = self.file_status() {
            rows.push(field("Firmware files", status));
        } else if self.expected == Driver::Wl && !matches!(self.bound, Ok(Some(Driver::Wl))) {
            rows.push(field(
                "Requires broadcom-wl",
                "Use Ethernet or a USB Wi-Fi adapter.",
            ));
        }
        rows
    }
}

fn read_from(product: &Path, pci: &Path, files: &Path) -> io::Result<Option<Card>> {
    let vendor = fs::read_to_string(product.with_file_name("sys_vendor"));
    let model = fs::read_to_string(product);
    if !apple(
        vendor.as_deref().unwrap_or("").trim(),
        model.as_deref().unwrap_or("").trim(),
    ) {
        vendor?;
        model?;
        return Ok(None);
    }
    let mut devices = fs::read_dir(pci)?.collect::<io::Result<Vec<_>>>()?;
    devices.sort_by_key(|entry| entry.file_name());
    for entry in devices {
        let dir = entry.path();
        let value = |key| fs::read_to_string(dir.join(key)).map(|s| s.trim().to_owned());
        if value("vendor")? != "0x14e4" {
            continue;
        }
        let class = value("class")?;
        if !class
            .strip_prefix("0x0280")
            .is_some_and(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            continue;
        }
        let Some((chip, expected)) = chip(&value("device")?) else {
            continue;
        };
        let bound = binding(&dir);
        let driver = bound.as_ref().ok().copied().flatten().unwrap_or(expected);
        let files =
            matches!(driver, Driver::B43 | Driver::Brcmsmac).then(|| firmware(files, driver));
        return Ok(Some(Card {
            model: model.unwrap_or_default(),
            chip,
            expected,
            bound,
            files,
        }));
    }
    Ok(None)
}

fn read() -> io::Result<Option<Card>> {
    read_from(
        Path::new(finn_system::hardware::DMI_PRODUCT_NAME),
        Path::new("/sys/bus/pci/devices"),
        Path::new("/usr/lib/firmware"),
    )
}

pub(super) fn rows() -> Snapshot {
    Ok(read()
        .map_err(|_| UNAVAILABLE)?
        .map_or_else(Vec::new, |card| card.rows()))
}

pub(super) fn prepend(interfaces: Snapshot) -> Snapshot {
    with_card(interfaces, read().ok().flatten())
}

fn with_card(interfaces: Snapshot, card: Option<Card>) -> Snapshot {
    let Some(notice) = card.and_then(|card| card.notice()) else {
        return interfaces;
    };
    let mut rows = interfaces.unwrap_or_else(|message| {
        vec![Row {
            title: "Network".into(),
            state: "Unavailable".into(),
            detail: message.into(),
        }]
    });
    rows.insert(0, notice);
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;
    use finn_native::{tokens::*, Renderer, Theme};
    use std::os::unix::fs::symlink;

    #[test]
    fn report_copies_only_the_recognized_product_and_observed_fields() {
        let mut card = Card {
            model: "iMac9,1\n".into(),
            chip: "BCM4311/BCM4312",
            expected: Driver::B43,
            bound: Ok(Some(Driver::B43)),
            files: Some(Ok(false)),
        };
        assert_eq!(
            card.report(Some("6.12.7-1")),
            "FinnOS Apple Wi-Fi report\nmodel: iMac9,1\nchip: BCM4311/BCM4312\ndriver: b43\n\
             expected driver: b43\nbroadcom-wl needed: no\nkernel: 6.12.7-1\nfirmware files: firmware missing"
        );
        let rows = card.rows();
        card.files = Some(Ok(true));
        let Cell::AppleWifi { chip, report } = &rows[0].detail else {
            panic!("missing snapshot");
        };
        assert_eq!(*chip, card.chip);
        assert!(report.ends_with("firmware missing"));
        assert!(card.report(None).ends_with("firmware present"));
        for name in [
            "",
            "other",
            "Mac1extra,1",
            "iMac9,1\nsecond",
            "Mac1,123456789",
        ] {
            card.model = name.into();
            let report = card.report(Some("two\nlines"));
            assert!(!report.contains("model:"));
            assert!(!report.contains("kernel:"));
        }
        card.model = "MacBookPro11,3".into();
        card.expected = Driver::Wl;
        card.chip = "BCM4360";
        card.bound = Err(io::ErrorKind::Unsupported.into());
        card.files = None;
        let report = card.report(None);
        assert!(report.contains("model: MacBookPro11,3\nchip: BCM4360\ndriver: Unknown"));
        assert!(report.ends_with("expected driver: wl\nbroadcom-wl needed: yes"));
    }

    #[test]
    fn apple_hardware_and_supported_broadcom_devices_only() {
        for (vendor, product) in [
            ("Apple Inc.", ""),
            ("apple computer, inc.", ""),
            ("", "MacBookPro9,1"),
            ("", "iMac7,1"),
            ("", "Macmini6,2"),
        ] {
            assert!(apple(vendor, product));
        }
        assert!(!apple("Pineapple", "Machine"));
        for (ids, expected) in [
            (
                "4311 4312 4315 4328 4329 432a 432b 432c 432d 4331",
                Driver::B43,
            ),
            ("0576 4353 4357", Driver::Brcmsmac),
            ("43a0", Driver::Wl),
            ("43ba 4464", Driver::Brcmfmac),
        ] {
            for id in ids.split_whitespace() {
                assert_eq!(chip(&format!("0x{id}")).unwrap().1, expected);
            }
        }
        for invalid in ["", "0x431", "4311", "0x4311-extra", "0x43ff"] {
            assert!(chip(invalid).is_none());
        }
    }

    #[test]
    fn refresh_reads_binding_and_files_again_without_claiming_connectivity() {
        let root = std::env::temp_dir().join(format!("settings-apple-wifi-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let product = root.join("product_name");
        let pci = root.join("pci");
        let dev = pci.join("0000:01:00.0");
        fs::create_dir_all(&dev).unwrap();
        let read = || read_from(&product, &pci, &root).unwrap();
        let card = || read().unwrap();
        fs::write(&product, "Machine\n").unwrap();
        fs::write(root.join("sys_vendor"), "Other").unwrap();
        fs::write(dev.join("vendor"), "0x14e4\n").unwrap();
        fs::write(dev.join("device"), "0x4312\n").unwrap();
        fs::write(dev.join("class"), "0x028000\n").unwrap();
        assert!(read().is_none());
        fs::write(&product, "iMac10,1\n").unwrap();
        fs::write(dev.join("vendor"), "0xabcd").unwrap();
        assert!(read().is_none());
        fs::write(dev.join("vendor"), "0x14e4").unwrap();
        for class in ["0x020000", "0x0280", "0x0280000", "0x0280zz"] {
            fs::write(dev.join("class"), class).unwrap();
            assert!(read().is_none());
        }
        fs::write(dev.join("class"), "0x028001").unwrap();
        assert_eq!(card().driver(), "no driver");
        assert_eq!(card().rows()[2].english().detail, "b43");
        let rows = with_card(Err("Cannot list network interfaces"), read()).unwrap();
        assert_eq!(rows[1].english().detail, "Cannot list network interfaces");
        assert!(matches!(
            rows[0].title,
            Cell::Button("Apple Wi-Fi", APPLE_WIFI, "Details")
        ));
        symlink("../../drivers/bcma-pci-bridge", dev.join("driver")).unwrap();
        assert_eq!(card().driver(), "Unknown");
        let bus = dev.join("bcma0:1");
        fs::create_dir(&bus).unwrap();
        symlink("../../drivers/b43", bus.join("driver")).unwrap();
        assert_eq!(card().driver(), "b43");
        let b43 = root.join("b43");
        fs::create_dir_all(b43.join("ucode1.fw")).unwrap();
        fs::write(b43.join("ucode2.fw.tmp"), "").unwrap();
        assert_eq!(card().file_status(), Some("firmware missing"));
        fs::write(b43.join("ucode2.fw"), "").unwrap();
        assert_eq!(card().file_status(), Some("firmware present"));
        assert!(card().notice().is_none());
        assert!(with_card(Err("ip"), read()).is_err());
        fs::remove_file(dev.join("driver")).unwrap();
        fs::write(dev.join("device"), "0x4357").unwrap();
        fs::write(root.join("brcm"), "").unwrap();
        assert_eq!(card().file_status(), Some("Unknown"));
        fs::remove_file(root.join("brcm")).unwrap();
        fs::create_dir(root.join("brcm")).unwrap();
        symlink("../brcmsmac", dev.join("driver")).unwrap();
        assert_eq!(card().file_status(), Some("firmware missing"));
        fs::write(root.join("brcm/bcm43xx-0.fw.zst"), "").unwrap();
        assert!(card().notice().is_none());
        fs::remove_file(dev.join("driver")).unwrap();
        for (id, driver) in [("0x43a0", "wl"), ("0x4464", "brcmfmac")] {
            fs::write(dev.join("device"), id).unwrap();
            assert!(card().file_status().is_none());
            assert!(card().notice().is_some());
            symlink(driver, dev.join("driver")).unwrap();
            assert_eq!(card().driver(), driver);
            assert!(card().notice().is_none());
            fs::remove_file(dev.join("driver")).unwrap();
        }
        symlink("unrecognized", dev.join("driver")).unwrap();
        assert_eq!(card().driver(), "Unknown");
        fs::remove_dir_all(dev).unwrap();
        assert!(read().is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_visible_notices_can_open_details() {
        use crate::details::{List, Reader, Source};
        use finn_native::window::{Action, Input, NamedKey};
        let mut list = List::new(Source {
            read: Reader::Summary(|| {
                let interfaces = super::super::parse("eth0 UP\neth1 UP\neth2 DOWN\neth3 DOWN\n");
                super::super::overview(interfaces, |rows| {
                    with_card(
                        rows,
                        Some(Card {
                            model: String::new(),
                            chip: "BCM4360",
                            expected: Driver::Wl,
                            bound: Ok(None),
                            files: None,
                        }),
                    )
                })
            }),
            ..super::super::SOURCE
        });
        list.refresh();
        assert!(!list.editable(APPLE_WIFI));
        let start = std::time::Instant::now();
        while !list.poll() {
            assert!(start.elapsed().as_secs() < 5);
            std::thread::yield_now();
        }
        assert!(list.summary().is_none());
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        for (key, busy, enabled) in [
            (NamedKey::PageUp, false, true),
            (NamedKey::PageDown, false, false),
            (NamedKey::PageUp, true, false),
            (NamedKey::F5, false, false),
        ] {
            list.key(key);
            let mut input = Input::default();
            list.paint(&mut frame, &mut input, 0., 360., busy, Language::German);
            assert_eq!(input.hit(292., 90.) == Action::Control(APPLE_WIFI), enabled);
            assert_eq!(!busy && list.editable(APPLE_WIFI), enabled);
        }
    }

    #[test]
    fn compact_apple_wifi_notices_and_details_fit_in_all_languages() {
        let mut renderer = Renderer::new().unwrap();
        let frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        for lang in [Language::English, Language::German, Language::Turkish] {
            assert!(frame.measure(lang.text("Copy report"), BODY) <= 128.);
            for id in ["0x4311", "0x4357", "0x43a0", "0x43ba"] {
                let (chip, expected) = chip(id).unwrap();
                for present in [true, false] {
                    let card = Card {
                        model: String::new(),
                        chip,
                        expected,
                        bound: Ok(None),
                        files: matches!(expected, Driver::B43 | Driver::Brcmsmac)
                            .then_some(Ok(present)),
                    };
                    let row = card.notice().unwrap();
                    let row = row.visible(lang);
                    assert!(
                        frame.measure(&row.title, BODY) + frame.measure(&row.state, LABEL) <= 206.
                    );
                    assert!(frame.measure(&row.detail, LABEL) <= 216., "{}", row.detail);
                    for field in card.rows() {
                        let field = field.visible(lang);
                        assert!(frame.measure(&field.title, BODY) <= 306.);
                        assert!(
                            frame.measure(&field.detail, LABEL) <= 316.,
                            "{}",
                            field.detail
                        );
                    }
                }
            }
        }
    }
}
