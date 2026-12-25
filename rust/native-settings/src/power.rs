//! Per-battery readings. A missing battery is not evidence of an AC connection.
use crate::details::{Cell, Row, Source};
use finn_system::telemetry::{self, BatteryInfo};

pub const SOURCE: Source = Source {
    read: crate::details::Reader::Rows(|| {
        Ok(telemetry::read_batteries()
            .into_iter()
            .map(battery)
            .collect())
    }),
    loading: "Reading battery information…",
    empty: "No battery information reported",
    more: "Open full power settings",
};

fn battery(b: BatteryInfo) -> Row {
    let mut details = Vec::new();
    if !b.status.is_empty() {
        details.push(match b.status.as_str() {
            "Charging" => "Charging".into(),
            "Discharging" => "Discharging".into(),
            "Full" => "Full".into(),
            "Not charging" => "Not charging".into(),
            "Unknown" => "Unknown".into(),
            _ => b.status.into(),
        });
    }
    if let Some(power) = b.power_now_uw {
        details.push(Cell::Measures("%1 W", vec![power as f64 / 1e6]));
    }
    if let (Some(now), Some(full)) = (b.energy_now_uwh, b.energy_full_uwh) {
        if full > 0 && now <= full {
            details.push(Cell::Measures(
                "%1 of %2 Wh",
                vec![now as f64 / 1e6, full as f64 / 1e6],
            ));
        }
    }
    if let Some(cycles) = b.cycle_count {
        details.push(if cycles == 1 {
            "1 cycle".into()
        } else {
            Cell::Format("%1 cycles", cycles.to_string())
        });
    }
    Row {
        title: b.name.into(),
        state: b
            .capacity_percent
            .filter(|p| *p <= 100)
            .map(|p| Cell::Percent(u32::from(p)))
            .unwrap_or_else(|| "".into()),
        detail: if details.is_empty() {
            "Battery status unavailable".into()
        } else {
            Cell::Joined("  ·  ", details)
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn power_capacity_energy_and_cycles_are_independent() {
        let mut data = BatteryInfo {
            name: "BAT0".into(),
            capacity_percent: Some(0),
            ..Default::default()
        };
        let row = battery(data.clone());
        assert_eq!(row.english().state, "0%");
        assert_eq!(row.english().detail, "Battery status unavailable");
        data.status = "Charging".into();
        data.capacity_percent = Some(101);
        data.energy_now_uwh = Some(21_500_000);
        data.energy_full_uwh = Some(44_000_000);
        data.power_now_uw = Some(6_800_000);
        data.cycle_count = Some(1);
        let row = battery(data.clone());
        assert!(row.english().state.is_empty());
        assert_eq!(
            row.english().detail,
            "Charging  ·  6.8 W  ·  21.5 of 44.0 Wh  ·  1 cycle"
        );
        assert_eq!(
            row.visible(crate::i18n::Language::German).detail,
            "Wird geladen  ·  6,8 W  ·  21,5 von 44,0 Wh  ·  1 Zyklus"
        );
        assert_eq!(
            row.visible(crate::i18n::Language::Turkish).detail,
            "Şarj oluyor  ·  6,8 W  ·  21,5 / 44,0 Wh  ·  1 döngü"
        );
        data.energy_full_uwh = Some(0);
        assert!(!battery(data).english().detail.contains("Wh"));
    }
}
