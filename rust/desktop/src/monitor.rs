use gtk::{glib, prelude::*};
use std::{fs, time::Duration};

#[derive(Clone, Copy)]
struct Cpu {
    total: u64,
    idle: u64,
}

impl Cpu {
    fn parse(text: &str) -> Option<Self> {
        let mut values = text.lines().next()?.split_whitespace();
        if values.next()? != "cpu" {
            return None;
        }
        // Guest time is already counted in user and nice.
        let ticks = values
            .take(8)
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        let idle = ticks
            .get(3)?
            .checked_add(ticks.get(4).copied().unwrap_or(0))?;
        let total = ticks.into_iter().try_fold(0u64, u64::checked_add)?;
        Some(Self { total, idle })
    }
    fn usage(self, prev: Self) -> Option<f64> {
        let elapsed = self.total.checked_sub(prev.total)?;
        let busy = elapsed.checked_sub(self.idle.checked_sub(prev.idle)?)?;
        (elapsed > 0).then(|| busy as f64 / elapsed as f64)
    }
}

fn kib(text: &str, key: &str) -> Option<u64> {
    let mut fields = text
        .lines()
        .find_map(|line| line.strip_prefix(key))?
        .split_whitespace();
    let value = fields.next()?.parse().ok()?;
    (fields.next()? == "kB").then_some(value)
}

fn memory(text: &str) -> Option<(u64, u64)> {
    let total = kib(text, "MemTotal:")?;
    let used = total.checked_sub(kib(text, "MemAvailable:")?)?;
    (total > 0).then_some((used, total))
}

fn processes() -> std::io::Result<Vec<(u64, u32, String)>> {
    let mut rows: Vec<_> = fs::read_dir("/proc")?
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse::<u32>().ok()?;
            let data = fs::read_to_string(entry.path().join("status")).ok()?;
            let name = data
                .lines()
                .next()?
                .strip_prefix("Name:")?
                .trim()
                .to_owned();
            Some((kib(&data, "VmRSS:")?, pid, name))
        })
        .collect();
    rows.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    Ok(rows)
}

pub fn page() -> gtk::Box {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let cpu = gtk::ProgressBar::new();
    let ram = gtk::ProgressBar::new();
    let metrics = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    metrics.set_homogeneous(true);
    root.pack_start(&metrics, false, false, 0);
    for bar in [&cpu, &ram] {
        bar.set_show_text(true);
        bar.set_text(Some("Sampling…"));
        let card = finn_ui::components::card();
        bar.set_valign(gtk::Align::Center);
        card.pack_start(bar, true, true, 0);
        metrics.pack_start(&card, true, true, 0);
    }
    let search = finn_ui::components::search("Filter processes by name or PID");
    root.pack_start(&search, false, false, 0);
    let store = gtk::ListStore::new(&[
        String::static_type(),
        u32::static_type(),
        String::static_type(),
    ]);
    let view = gtk::TreeView::with_model(&store);
    finn_ui::style(&view, "processes");
    for (i, title) in ["Process", "PID", "Resident memory"].iter().enumerate() {
        let column = gtk::TreeViewColumn::new();
        let renderer = gtk::CellRendererText::new();
        column.set_title(title);
        column.set_expand(i == 0);
        TreeViewColumnExt::pack_start(&column, &renderer, true);
        TreeViewColumnExt::add_attribute(&column, &renderer, "text", i as i32);
        view.append_column(&column);
    }
    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.add(&view);
    root.pack_start(&scroll, true, true, 0);
    let weak = root.downgrade();
    let mut prev = fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|s| Cpu::parse(&s));
    let mut refresh = move || {
        if weak.upgrade().is_none() {
            return glib::ControlFlow::Break;
        }
        let current = fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|s| Cpu::parse(&s));
        if let Some(usage) = current.zip(prev).and_then(|(a, b)| a.usage(b)) {
            cpu.set_fraction(usage);
            cpu.set_text(Some(&format!("CPU   {:.1}%", usage * 100.)));
        } else {
            cpu.set_fraction(0.);
            cpu.set_text(Some("CPU unavailable"));
        }
        prev = current;
        if let Some((used, total)) = fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| memory(&s))
        {
            ram.set_fraction(used as f64 / total as f64);
            ram.set_text(Some(&format!(
                "Memory   {:.2} / {:.2} GiB",
                used as f64 / 1048576.,
                total as f64 / 1048576.
            )));
        } else {
            ram.set_fraction(0.);
            ram.set_text(Some("Memory unavailable"));
        }
        let filter = search.text().to_lowercase();
        store.clear();
        match processes() {
            Ok(rows) => {
                for (rss, pid, name) in rows {
                    if name.to_lowercase().contains(&filter) || pid.to_string().contains(&filter) {
                        let size = format!("{:.1} MiB", rss as f64 / 1024.);
                        store.insert_with_values(None, &[(0, &name), (1, &pid), (2, &size)]);
                    }
                }
            }
            Err(e) => search.set_placeholder_text(Some(&format!("Processes unavailable ({e})"))),
        }
        glib::ControlFlow::Continue
    };
    refresh();
    glib::timeout_add_local(Duration::from_secs(1), refresh);
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpu_excludes_guest_and_counts_io_wait_as_idle() {
        let a = Cpu::parse("cpu  1 2 3 4 5 6 7 8 9 10").unwrap();
        let b = Cpu::parse("cpu  3 2 3 5 6 6 7 8 11 10").unwrap();
        assert_eq!(b.usage(a), Some(0.5));
        assert_eq!(a.usage(b), None);
        assert_eq!(a.usage(a), None);
    }
    #[test]
    fn available_is_not_free() {
        assert_eq!(
            memory("MemTotal: 100 kB\nMemFree: 1 kB\nMemAvailable: 70 kB"),
            Some((30, 100))
        );
        assert_eq!(memory("MemTotal: 1 kB\nMemAvailable: 2 kB"), None);
        assert_eq!(memory("MemTotal: 1 kB"), None);
    }
}
