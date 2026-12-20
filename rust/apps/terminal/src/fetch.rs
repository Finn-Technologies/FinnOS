//! Flat v6 fetch banner data (drawing lives in `render.rs`).

use crate::{system, theme::Scheme};

#[derive(Clone, Debug)]
pub struct FetchInfo {
    pub user: String,
    pub host: String,
    pub session: String,
    pub shell: String,
    pub ui_kit: String,
    pub display: String,
    pub boot: String,
    pub dir: String,
    pub refreshed: String,
    pub os: String,
    pub kernel: String,
    pub uptime: String,
    pub gpu: String,
    pub memory: String,
    pub disk: String,
    pub load: String,
    pub cpu: String,
    pub scheme: String,
    pub home_disk: (f64, f64),
    pub swap: String,
    pub net_iface: String,
    pub net_ipv4: String,
    pub net_dns: String,
    pub net_traffic: String,
    pub net_signal: String,
}

pub fn collect(scheme: &Scheme) -> FetchInfo {
    let host = system::hostname();
    let user = system::username();
    let (l1, l2, l3) = system::load_avg();
    let (mu, mt, mp) = system::mem_info();
    let (du, dt, dp) = system::disk_info();
    let session_type = system::session_type();
    let session_label = if session_type.contains("wayland") { "wayland".to_string() } else { session_type.clone() };
    let shell = system::shell_name();
    let time = system::local_time();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let (hu, ht, _) = system::disk_info_path(&home);
    let (su, st) = system::swap_info();
    let swap = if st > 0.0 { format!("{:.1} GB · {:.1} GB used", st, su) } else { "none".into() };
    let (net_iface, net_ipv4, net_dns, net_traffic) = system::net_summary();
    let net_signal = "None".to_string();
    FetchInfo {
        user: user.clone(),
        host: host.clone(),
        session: session_label,
        shell: format!("{shell} · finn-terminal"),
        ui_kit: "Rust · finn-ui".into(),
        display: system::display_resolution(),
        boot: system::boot_time(),
        dir: system::home_display(),
        refreshed: time,
        os: system::os_pretty_name(),
        kernel: system::kernel(),
        uptime: system::uptime(),
        gpu: system::gpu_name(),
        memory: format!("{mu:.1} / {mt:.1} GiB ({mp:.0}%)"),
        disk: format!("{du:.0} / {dt:.0} GB ({dp:.0}%)"),
        load: format!("{l1:.2}  {l2:.2}  {l3:.2}"),
        cpu: system::cpu_model(),
        scheme: scheme.name.clone(),
        home_disk: (hu, ht),
        swap,
        net_iface,
        net_ipv4,
        net_dns,
        net_traffic,
        net_signal,
    }
}

pub fn bar(pct: f64, width: usize) -> (String, String) {
    let filled = ((pct.clamp(0.0, 100.0) / 100.0) * width as f64).round() as usize;
    let filled = filled.min(width);
    ("█".repeat(filled), "░".repeat(width - filled))
}
