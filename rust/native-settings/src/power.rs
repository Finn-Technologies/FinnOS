//! Per-battery readings. A missing battery is not evidence of an AC connection.
use crate::details::{Row, Source};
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
        details.push(b.status);
    }
    if let Some(power) = b.power_now_uw {
        details.push(format!("{:.1} W", power as f64 / 1e6));
    }
    if let (Some(now), Some(full)) = (b.energy_now_uwh, b.energy_full_uwh) {
        if full > 0 && now <= full {
            details.push(format!(
                "{:.1} of {:.1} Wh",
                now as f64 / 1e6,
                full as f64 / 1e6
            ));
        }
    }
    if let Some(cycles) = b.cycle_count {
        details.push(if cycles == 1 {
            "1 cycle".into()
        } else {
            format!("{cycles} cycles")
        });
    }
    Row {
        title: b.name,
        state: b
            .capacity_percent
            .filter(|p| *p <= 100)
            .map(|p| format!("{p}%"))
            .unwrap_or_default(),
        detail: if details.is_empty() {
            "Battery status unavailable".into()
        } else {
            details.join("  ·  ")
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
        assert_eq!(row.state, "0%");
        assert_eq!(row.detail, "Battery status unavailable");
        data.status = "Charging".into();
        data.capacity_percent = Some(101);
        data.energy_now_uwh = Some(21_500_000);
        data.energy_full_uwh = Some(44_000_000);
        data.power_now_uw = Some(6_800_000);
        data.cycle_count = Some(1);
        let row = battery(data.clone());
        assert!(row.state.is_empty());
        assert_eq!(
            row.detail,
            "Charging  ·  6.8 W  ·  21.5 of 44.0 Wh  ·  1 cycle"
        );
        data.energy_full_uwh = Some(0);
        assert!(!battery(data).detail.contains("Wh"));
    }
}
