//! A missing battery is not evidence of an AC connection.
use crate::details::{Cell, Overview, Reader, Row, Source, Stat, Summary};
use finn_system::telemetry::{self, BatteryInfo};
use std::{fs, path::Path};

pub const SOURCE: Source = Source {
    read: Reader::Summary(|| overview(Path::new("/sys/class/power_supply"))),
    loading: "Reading power information…",
    // The two summary cards already report both missing readings.
    empty: "",
    more: "Open full power settings",
};

fn field(dir: &Path, key: &str) -> Option<String> {
    fs::read_to_string(dir.join(key))
        .ok()
        .map(|s| s.trim().to_owned())
}

fn adapter(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "Mains" => "AC Power",
        "USB" | "USB_DCP" | "USB_CDP" | "USB_ACA" => "USB power",
        "USB_C" => "USB-C power",
        "USB_PD" | "USB_PD_DRP" => "USB Power Delivery",
        "Wireless" => "Wireless charging",
        _ => return None,
    })
}

fn overview(root: &Path) -> Overview {
    let (summary, rows) = read_from(root);
    (Some(summary), Ok(rows))
}

fn read_from(root: &Path) -> (Summary, Vec<Row>) {
    let (mut packs, mut devices) = (Vec::new(), Vec::new());
    for b in telemetry::read_batteries_from(root) {
        let dir = root.join(&b.name);
        if field(&dir, "present").as_deref() == Some("0") {
            continue;
        }
        if field(&dir, "scope").as_deref() == Some("Device") {
            let mut row = battery(root, b);
            row.title = Cell::Joined("  ·  ", vec!["Device battery".into(), row.title]);
            devices.push(row);
        } else {
            packs.push(b);
        }
    }
    let mut sources = Vec::new();
    let mut adapters = Vec::new();
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let dir = entry.path();
        let Some(kind) = field(&dir, "type").as_deref().and_then(adapter) else {
            continue;
        };
        if field(&dir, "scope").as_deref() == Some("Device")
            || field(&dir, "present").as_deref() == Some("0")
        {
            continue;
        }
        let state = match field(&dir, "online").as_deref() {
            Some("1") => {
                if !sources.contains(&kind) {
                    sources.push(kind);
                }
                if kind == "AC Power" {
                    "Plugged in"
                } else {
                    "Connected"
                }
            }
            Some("0") => "Offline",
            _ => "Unknown",
        };
        adapters.push((entry.file_name(), kind, state));
    }
    adapters.sort_by(|a, b| a.0.cmp(&b.0));
    let stat = |label, value| Stat {
        label,
        value,
        alert: false,
    };
    let summary = if let [b] = packs.as_slice() {
        let mut level = stat(
            "Battery level",
            capacity(b).unwrap_or_else(|| "Unknown".into()),
        );
        level.alert = b.status == "Discharging" && matches!(b.capacity_percent, Some(0..=15));
        [level, stat("Status", status(&b.status))]
    } else {
        let source = match sources.as_slice() {
            [] => "Unknown",
            [one] => one,
            _ => "Multiple sources",
        };
        let count = if packs.is_empty() {
            stat("Battery", "Not reported".into())
        } else {
            stat("Batteries", packs.len().to_string().into())
        };
        [stat("Power source", source.into()), count]
    };
    let mut rows = Vec::with_capacity(packs.len() + adapters.len() + devices.len());
    for pack in packs {
        let row = battery(root, pack);
        #[cfg(feature = "sdk-preferences")]
        let row = match icon(&summary) {
            // Only a single system pack has a summary reading. Never
            // apply that reading to a peripheral or a second pack.
            Some(name) => Row {
                title: row.title.with_icon(name, summary[0].alert),
                ..row
            },
            None => row,
        };
        rows.push(row);
    }
    rows.extend(adapters.into_iter().map(|(name, kind, state)| Row {
        #[cfg(feature = "sdk-preferences")]
        title: if (kind, state) == ("AC Power", "Plugged in") {
            Cell::Label(kind).with_icon("plug", false)
        } else {
            kind.into()
        },
        #[cfg(not(feature = "sdk-preferences"))]
        title: kind.into(),
        state: state.into(),
        detail: name.to_string_lossy().into_owned().into(),
    }));
    rows.extend(devices);
    (summary, rows)
}

// Match SettingsController::batteryIcon for a single system battery.
// A missing reading or a peripheral battery is not an AC power report.
#[cfg(feature = "sdk-preferences")]
pub fn icon([level, status]: &Summary) -> Option<&'static str> {
    match (&level.value, &status.value) {
        (_, Cell::Label("Charging")) => Some("battery-charging"),
        (Cell::Percent(0..=15), _) => Some("battery-empty"),
        (Cell::Percent(16..=35), _) => Some("battery-low"),
        (Cell::Percent(36..=75), _) => Some("battery-medium"),
        (Cell::Percent(76..=100), _) => Some("battery-full"),
        (Cell::Label("AC Power"), Cell::Label("Not reported")) => Some("plug"),
        _ => None,
    }
}

fn capacity(b: &BatteryInfo) -> Option<Cell> {
    b.capacity_percent
        .filter(|p| *p <= 100)
        .map(|p| Cell::Percent(u32::from(p)))
}

fn status(value: &str) -> Cell {
    match value {
        "Charging" => "Charging".into(),
        "Discharging" => "Discharging".into(),
        "Full" => "Full".into(),
        "Not charging" => "Not charging".into(),
        "Unknown" | "" => "Unknown".into(),
        _ => value.to_owned().into(),
    }
}

fn battery_amount(root: &Path, b: &BatteryInfo) -> Option<Cell> {
    if let (Some(now), Some(full)) = (b.energy_now_uwh, b.energy_full_uwh) {
        if full > 0 && now <= full {
            return Some(Cell::Measures(
                "%1 of %2 Wh",
                vec![now as f64 / 1e6, full as f64 / 1e6],
            ));
        }
    }
    // Linux power supplies may expose charge instead of energy. Read
    // a complete pair from this pack and keep its reported units. A
    // conversion to Wh would require more than the current voltage.
    let dir = root.join(&b.name);
    let reading = |key| field(&dir, key)?.parse::<u32>().ok();
    let now_uah = reading("charge_now")?;
    let full_uah = reading("charge_full")?;
    (full_uah > 0 && now_uah <= full_uah).then_some(Cell::Charge { now_uah, full_uah })
}

fn battery(root: &Path, b: BatteryInfo) -> Row {
    let mut details = Vec::new();
    if let Some(power) = b.power_now_uw {
        details.push(Cell::Measures("%1 W", vec![power as f64 / 1e6]));
    }
    if let Some(amount) = battery_amount(root, &b) {
        details.push(amount);
    }
    if let Some(cycles) = b.cycle_count {
        details.push(if cycles == 1 {
            "1 cycle".into()
        } else {
            Cell::Format("%1 cycles", cycles.to_string())
        });
    }
    let state = capacity(&b).unwrap_or_else(|| "".into());
    let mut title = b.name.into();
    // Leave room on the second line for the energy and cycle counters.
    if !b.status.is_empty() {
        let status = status(&b.status);
        if details.is_empty() {
            details.push(status);
        } else {
            title = Cell::Joined("  ·  ", vec![title, status]);
        }
    }
    if details.is_empty() {
        details.push("Battery status unavailable".into());
    }
    Row {
        state,
        title,
        detail: Cell::Joined("  ·  ", details),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::details::{List, OverviewUpdates};
    use crate::i18n::Language;
    use finn_native::{
        window::{Action, Client, Input, NamedKey},
        Renderer, Theme,
    };
    use std::time::{Duration, Instant};

    fn supply(root: &Path, name: &str, kind: &str, fields: &[(&str, &str)]) {
        let dir = root.join(name);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("type"), format!("{kind}\n")).unwrap();
        for (key, value) in fields {
            fs::write(dir.join(key), format!("{value}\n")).unwrap();
        }
    }

    #[test]
    fn adapter_summary_requires_known_online_system_inputs() {
        let root = std::env::temp_dir().join(format!("settings-adapters-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let (summary, rows) = read_from(&root);
        assert!(rows.is_empty());
        assert_eq!(summary[0].value, "Unknown".into());
        assert_eq!(summary[1].value, "Not reported".into());
        supply(&root, "AC0", "Mains", &[]);
        supply(&root, "AC1", "Mains", &[("present", "0"), ("online", "1")]);
        supply(
            &root,
            "BAT0",
            "Battery",
            &[("capacity", "100"), ("present", "0")],
        );
        supply(
            &root,
            "hid",
            "Battery",
            &[("scope", "Device"), ("capacity", "80")],
        );
        supply(
            &root,
            "inductive",
            "Wireless",
            &[("scope", "Device"), ("online", "1")],
        );
        supply(&root, "test", "Other", &[("online", "1")]);
        for (input, expected, state) in [
            ("", "Unknown", "Unknown"),
            ("0", "Unknown", "Offline"),
            ("yes", "Unknown", "Unknown"),
            ("1", "AC Power", "Plugged in"),
        ] {
            if !input.is_empty() {
                fs::write(root.join("AC0/online"), input).unwrap();
            }
            let (summary, rows) = read_from(&root);
            assert_eq!(rows.len(), 2);
            assert_eq!(summary[0].value, expected.into());
            assert_eq!(summary[1].value, "Not reported".into());
            assert_eq!(rows[0].english().state, state);
            assert_eq!(
                rows[1].visible(Language::German).title,
                "Geräteakku  ·  hid"
            );
        }
        supply(&root, "C0", "USB_PD", &[("online", "1")]);
        assert_eq!(read_from(&root).0[0].value, "Multiple sources".into());
        fs::write(root.join("AC0/online"), "0").unwrap();
        assert_eq!(read_from(&root).0[0].value, "USB Power Delivery".into());
        supply(&root, "BAT1", "Battery", &[("capacity", "10")]);
        supply(&root, "BAT2", "Battery", &[("capacity", "90")]);
        let (summary, rows) = read_from(&root);
        assert_eq!(summary[1].label, "Batteries");
        assert_eq!(summary[1].value.render(Language::English), "2");
        assert_eq!(rows[0].english().state, "10%");
        assert_eq!(rows[1].english().state, "90%");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn sidebar_uses_only_a_reported_system_level_or_confirmed_supply() {
        let root = std::env::temp_dir().join(format!("settings-power-icon-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let badge = || icon(&read_from(&root).0);
        let symbols = || {
            read_from(&root)
                .1
                .into_iter()
                .map(|row| match row.title {
                    Cell::Icon { name, alert, .. } => Some((name, alert)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let plug = Some(("plug", false));
        assert_eq!(badge(), None);
        supply(
            &root,
            "mouse",
            "Battery",
            &[("scope", "Device"), ("capacity", "99")],
        );
        assert_eq!(badge(), None);
        supply(&root, "AC", "Mains", &[("online", "1")]);
        assert_eq!(badge(), Some("plug"));
        assert_eq!(symbols(), [plug, None]);
        supply(&root, "BAT0", "Battery", &[("status", "Discharging")]);
        assert_eq!(badge(), None);
        assert_eq!(symbols(), [None, plug, None]);
        for (level, expected) in [
            ("0", "battery-empty"),
            ("15", "battery-empty"),
            ("16", "battery-low"),
            ("35", "battery-low"),
            ("36", "battery-medium"),
            ("75", "battery-medium"),
            ("76", "battery-full"),
            ("100", "battery-full"),
        ] {
            fs::write(root.join("BAT0/capacity"), level).unwrap();
            assert_eq!(badge(), Some(expected));
            assert_eq!(
                symbols(),
                [Some((expected, matches!(level, "0" | "15"))), plug, None]
            );
        }
        fs::write(root.join("BAT0/capacity"), "101").unwrap();
        assert_eq!(badge(), None);
        fs::write(root.join("BAT0/status"), "Charging").unwrap();
        assert_eq!(badge(), Some("battery-charging"));
        assert_eq!(symbols(), [Some(("battery-charging", false)), plug, None]);
        fs::write(root.join("AC/online"), "0").unwrap();
        fs::write(root.join("BAT0/capacity"), "15").unwrap();
        assert_eq!(symbols(), [Some(("battery-charging", false)), None, None]);
        supply(&root, "BAT1", "Battery", &[("capacity", "50")]);
        assert_eq!(badge(), None);
        assert_eq!(symbols(), [None, None, None, None]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn summary_highlights_only_reported_low_discharging_levels() {
        let root = std::env::temp_dir().join(format!("settings-levels-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        supply(&root, "BAT0", "Battery", &[]);
        for (level, state, value, alert) in [
            ("", "", "Unknown", false),
            ("101", "Discharging", "Unknown", false),
            ("16", "Discharging", "16%", false),
            ("15", "Discharging", "15%", true),
            ("0", "Discharging", "0%", true),
            ("0", "Charging", "0%", false),
        ] {
            fs::write(root.join("BAT0/status"), state).unwrap();
            fs::write(root.join("BAT0/capacity"), level).unwrap();
            let ([level, status], _) = read_from(&root);
            assert_eq!(level.value.render(Language::English), value);
            assert_eq!(level.alert, alert);
            assert_eq!(
                status.value.render(Language::English),
                if state.is_empty() { "Unknown" } else { state }
            );
        }
        fs::remove_dir_all(root).unwrap();
    }

    fn panel_root() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("settings-power-panel-{}", std::process::id()))
    }

    fn idle_list() -> List {
        let mut list = List::new(Source {
            read: Reader::Summary(|| (None, Ok(Vec::new()))),
            ..SOURCE
        });
        list.refresh();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !list.poll() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        list
    }

    #[test]
    fn visible_samples_skip_unchanged_readings_and_yield_to_manual_refresh() {
        let mut list = idle_list();
        let mut updates = OverviewUpdates::default();
        let start = Instant::now();
        assert!(!updates.poll(Some(&mut list), start));
        let due = start + Duration::from_secs(3);
        assert!(!updates.poll(Some(&mut list), due));
        assert!(updates.pending());
        while updates.pending() {
            assert!(start.elapsed() < Duration::from_secs(5));
            assert!(!updates.poll(Some(&mut list), due));
            std::thread::yield_now();
        }

        let next = due + Duration::from_secs(3);
        assert!(!updates.poll(Some(&mut list), next));
        assert!(updates.pending());
        list.key(NamedKey::F5);
        assert!(!updates.poll(Some(&mut list), next));
        assert!(!updates.pending());
        assert!(list.summary_reader().is_none());
        while !list.poll() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert!(!list.replace_overview((None, Ok(Vec::new()))));
    }

    #[test]
    fn closing_power_discards_an_unfinished_reading() {
        let mut app = crate::Settings::new();
        let mut list = idle_list();
        let start = Instant::now();
        app.power_updates.poll(Some(&mut list), start);
        app.power_updates
            .poll(Some(&mut list), start + Duration::from_secs(3));
        assert!(app.power_updates.pending());
        app.lists[crate::POWER] = Some(list);
        app.page = crate::POWER;
        app.menu = true;
        app.poll();
        assert!(!app.power_updates.pending());
    }

    #[test]
    fn panel_pages_and_refresh_replace_summary_and_rows_together() {
        let root = panel_root();
        fs::create_dir(&root).unwrap();
        supply(
            &root,
            "BAT0",
            "Battery",
            &[
                ("status", "Discharging"),
                ("capacity", "14"),
                ("power_now", "6800000"),
                ("energy_now", "6160000"),
                ("energy_full", "44000000"),
                ("charge_now", "675500"),
                ("charge_full", "4500000"),
                ("cycle_count", "128"),
            ],
        );
        supply(&root, "AC0", "Mains", &[("online", "0")]);
        supply(&root, "C0", "USB_C", &[("online", "0")]);
        let mut app = crate::Settings::new();
        app.lists[crate::POWER] = Some(crate::details::List::new(Source {
            read: Reader::Summary(|| overview(&panel_root())),
            ..SOURCE
        }));
        app.open(crate::POWER);
        let mut renderer = Renderer::new().unwrap();
        let captures = std::env::var_os("FINN_TEST_POWER_CAPTURES").map(std::path::PathBuf::from);
        if let Some(path) = &captures {
            fs::create_dir(path).unwrap();
        }
        let mut first = Vec::new();
        for stage in ["low", "next", "previous", "charge", "charging"] {
            let list = app.list().unwrap();
            match stage {
                "next" => list.key(NamedKey::PageDown),
                "previous" => list.key(NamedKey::PageUp),
                _ => {
                    if stage == "charge" {
                        fs::remove_file(root.join("BAT0/energy_now")).unwrap();
                        list.key(NamedKey::F5);
                    } else if stage == "charging" {
                        fs::write(root.join("BAT0/energy_now"), "6160000").unwrap();
                        fs::write(root.join("BAT0/status"), "Charging").unwrap();
                        fs::write(root.join("AC0/online"), "1").unwrap();
                        list.key(NamedKey::PageDown);
                        list.key(NamedKey::F5);
                    }
                    let start = std::time::Instant::now();
                    while !list.poll() {
                        assert!(start.elapsed().as_secs() < 10);
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                }
            }
            for (width, left, scale, dark, lang) in [
                (360, 0., 1, false, Language::German),
                (800, 250., 2, true, Language::Turkish),
            ] {
                // The capture run exercises every 2× frame. One large
                // frame suffices for the routine layout and target checks.
                if scale == 2 && captures.is_none() && stage != "low" {
                    continue;
                }
                app.labels = lang;
                let mut i = Input::default();
                let mut f = renderer
                    .frame(
                        width * scale,
                        480 * scale,
                        scale as f32,
                        Theme {
                            dark,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                app.paint(&mut f, &mut i, width as f32, 480.);
                let col = (width as f32 - left) / 3.;
                assert_eq!(
                    i.hit(left + col * 0.5, 327.) != Action::None,
                    stage == "next"
                );
                assert_eq!(
                    i.hit(left + col * 1.5, 327.) != Action::None,
                    stage != "next"
                );
                assert_eq!(
                    i.hit(left + col * 2.5, 327.),
                    Action::Control(crate::details::REFRESH)
                );
                assert_eq!(i.hit(left + 40., 90.), Action::None);
                let first_row = if width == 360 { 207. } else { 175. };
                assert_eq!(i.hit(left + 34., first_row), Action::None);
                assert_eq!(i.hit(left + 34., first_row + 60.), Action::None);
                if width == 360 {
                    let pixels = f.pixels.data();
                    let cards = 64 * 360 * 4..174 * 360 * 4;
                    let rows = 180 * 360 * 4..294 * 360 * 4;
                    if stage == "low" {
                        first = pixels.to_vec();
                    }
                    assert_eq!(first[cards.clone()] == pixels[cards], stage != "charging");
                    assert_eq!(
                        first[rows.clone()] == pixels[rows],
                        matches!(stage, "low" | "previous")
                    );
                }
                if let Some(path) = &captures {
                    f.pixels
                        .save_png(path.join(format!("{stage}-{width}.png")))
                        .unwrap();
                }
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn charge_is_local_to_a_pack_and_never_supplies_a_missing_percentage() {
        let root = std::env::temp_dir().join(format!("settings-charge-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        supply(
            &root,
            "BAT0",
            "Battery",
            &[
                ("status", "Discharging"),
                ("charge_now", "675500"),
                ("charge_full", "4500000"),
                ("cycle_count", "4"),
            ],
        );
        supply(
            &root,
            "hid",
            "Battery",
            &[
                ("scope", "Device"),
                ("charge_now", "1"),
                ("charge_full", "320050"),
                ("capacity", "92"),
            ],
        );
        let ([level, _], rows) = read_from(&root);
        assert_eq!(level.value, "Unknown".into());
        assert!(!level.alert);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].english().title, "BAT0  ·  Discharging");
        assert!(rows[0].english().state.is_empty());
        assert_eq!(rows[0].english().detail, "675.5 of 4500 mAh  ·  4 cycles");
        assert_eq!(
            rows[0].visible(Language::German).detail,
            "675,5 von 4500 mAh  ·  4 Zyklen"
        );
        assert_eq!(
            rows[0].visible(Language::Turkish).detail,
            "675,5 / 4500 mAh  ·  4 döngü"
        );
        assert_eq!(rows[1].english().detail, "0.001 of 320.05 mAh");
        assert_eq!(rows[1].english().state, "92%");
        fs::write(root.join("BAT0/energy_now"), "14000000").unwrap();
        assert_eq!(rows, read_from(&root).1);
        fs::write(root.join("BAT0/energy_full"), "44000000").unwrap();
        assert_eq!(
            read_from(&root).1[0].english().detail,
            "14.0 of 44.0 Wh  ·  4 cycles"
        );
        fs::write(root.join("BAT0/energy_full"), "10").unwrap();
        assert_eq!(rows, read_from(&root).1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn charge_requires_current_and_full_readings_in_the_same_units() {
        let root =
            std::env::temp_dir().join(format!("settings-charge-range-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        supply(
            &root,
            "BAT0",
            "Battery",
            &[
                ("energy_full", "9000000"),
                ("charge_full_design", "7000000"),
                ("charge_now", "15"),
                ("status", "Full"),
            ],
        );
        let detail = || read_from(&root).1[0].english().detail.into_owned();
        assert_eq!(detail(), "Full");
        for (now, full, expected) in [
            ("0", "100000", "0 of 100 mAh"),
            ("99999", "99999", "99.999 of 99.999 mAh"),
            ("100", "99", "Full"),
            ("1", "0", "Full"),
            ("0", "0", "Full"),
            ("-1", "100", "Full"),
            ("0", "-1", "Full"),
            ("12", "4294967296", "Full"),
            ("", "100", "Full"),
            ("1.2", "100", "Full"),
            ("40", "unknown", "Full"),
        ] {
            fs::write(root.join("BAT0/charge_now"), now).unwrap();
            fs::write(root.join("BAT0/charge_full"), full).unwrap();
            assert_eq!(detail(), expected);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn power_capacity_energy_and_cycles_are_independent() {
        let root = std::env::temp_dir().join(format!("settings-energy-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let mut data = BatteryInfo {
            name: "BAT0".into(),
            capacity_percent: Some(0),
            ..Default::default()
        };
        let row = battery(&root, data.clone());
        assert_eq!(row.english().state, "0%");
        assert_eq!(row.english().detail, "Battery status unavailable");
        data.status = "Charging".into();
        data.capacity_percent = Some(101);
        data.energy_now_uwh = Some(21_500_000);
        data.energy_full_uwh = Some(44_000_000);
        data.power_now_uw = Some(6_800_000);
        data.cycle_count = Some(1);
        let row = battery(&root, data.clone());
        assert!(row.english().state.is_empty());
        assert_eq!(row.english().title, "BAT0  ·  Charging");
        assert_eq!(
            row.english().detail,
            "6.8 W  ·  21.5 of 44.0 Wh  ·  1 cycle"
        );
        assert_eq!(
            row.visible(crate::i18n::Language::German).title,
            "BAT0  ·  Wird geladen"
        );
        assert_eq!(
            row.visible(crate::i18n::Language::Turkish).title,
            "BAT0  ·  Şarj oluyor"
        );
        assert_eq!(
            row.visible(crate::i18n::Language::German).detail,
            "6,8 W  ·  21,5 von 44,0 Wh  ·  1 Zyklus"
        );
        assert_eq!(
            row.visible(crate::i18n::Language::Turkish).detail,
            "6,8 W  ·  21,5 / 44,0 Wh  ·  1 döngü"
        );
        data.energy_full_uwh = Some(0);
        assert!(!battery(&root, data).english().detail.contains("Wh"));
        fs::remove_dir(root).unwrap();
    }
}
