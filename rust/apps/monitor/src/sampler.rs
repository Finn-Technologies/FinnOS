//! Live `/proc` telemetry sampler with 60-sample ring buffers and safe `SIGTERM` helper.

use finn_system::telemetry::{self, CpuCounters, LoadAverage, MemoryInfo};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    time::Instant,
};

pub const HISTORY_LEN: usize = 60;

#[derive(Clone, Debug)]
pub struct ProcEntry {
    pub pid: i32,
    pub name: String,
    pub cpu_pct: f32,
    pub rss_kb: u64,
    pub _state: char,
}

#[derive(Clone, Debug)]
pub struct NetIface {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub cpu_pct: f32,
    pub mem: MemoryInfo,
    pub load: Option<LoadAverage>,
    pub net_rx_kbs: f32,
    pub net_tx_kbs: f32,
    pub disk_read_kbs: f32,
    pub disk_write_kbs: f32,
    pub cpu_history: Vec<f64>,
    pub mem_history: Vec<f64>,
    pub swap_history: Vec<f64>,
    pub net_history: Vec<f64>,
    pub disk_history: Vec<f64>,
    pub ifaces: Vec<NetIface>,
    pub procs: Vec<ProcEntry>,
    pub uptime_text: String,
}

pub struct Sampler {
    prev_cpu: Option<CpuCounters>,
    prev_proc_ticks: HashMap<i32, u64>,
    prev_net: (u64, u64),
    prev_disk: (u64, u64),
    prev_time: Instant,
    cpu_hist: VecDeque<f64>,
    mem_hist: VecDeque<f64>,
    swap_hist: VecDeque<f64>,
    net_hist: VecDeque<f64>,
    disk_hist: VecDeque<f64>,
    page_size_kb: u64,
    num_cpus: f32,
}

impl Sampler {
    pub fn new() -> Self {
        let mut cpu_hist = VecDeque::with_capacity(HISTORY_LEN);
        let mut mem_hist = VecDeque::with_capacity(HISTORY_LEN);
        let mut swap_hist = VecDeque::with_capacity(HISTORY_LEN);
        let mut net_hist = VecDeque::with_capacity(HISTORY_LEN);
        let mut disk_hist = VecDeque::with_capacity(HISTORY_LEN);
        for _ in 0..HISTORY_LEN {
            cpu_hist.push_back(0.0);
            mem_hist.push_back(0.0);
            swap_hist.push_back(0.0);
            net_hist.push_back(0.0);
            disk_hist.push_back(0.0);
        }
        let page_size_kb = (unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64 / 1024).max(4);
        let num_cpus = (unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) } as f32).max(1.0);
        let prev_net = sum_net_bytes(&read_net_ifaces());
        let prev_disk = read_disk_sectors();
        Self {
            prev_cpu: telemetry::read_cpu_counters(),
            prev_proc_ticks: HashMap::new(),
            prev_net,
            prev_disk,
            prev_time: Instant::now(),
            cpu_hist,
            mem_hist,
            swap_hist,
            net_hist,
            disk_hist,
            page_size_kb,
            num_cpus,
        }
    }

    pub fn sample(&mut self) -> Snapshot {
        let now = Instant::now();
        let dt_secs = now.duration_since(self.prev_time).as_secs_f32().max(0.1);
        self.prev_time = now;

        let curr_cpu = telemetry::read_cpu_counters();
        let (cpu_pct, total_delta) = match (self.prev_cpu, curr_cpu) {
            (Some(p), Some(c)) => {
                let pct = CpuCounters::utilization_since(p, c).unwrap_or(0.0);
                let dt = c.total().saturating_sub(p.total());
                (pct, dt)
            }
            _ => (0.0, 0),
        };
        self.prev_cpu = curr_cpu;

        let mem = telemetry::read_meminfo().unwrap_or_default();
        let mem_pct = mem.used_percent().unwrap_or(0.0);
        let swap_pct = if mem.swap_total_kb > 0 {
            (mem.swap_total_kb.saturating_sub(mem.swap_free_kb) as f32
                / mem.swap_total_kb as f32)
                * 100.0
        } else {
            0.0
        };

        let ifaces = read_net_ifaces();
        let net_now = sum_net_bytes(&ifaces);
        let net_rx_kbs = net_now.0.saturating_sub(self.prev_net.0) as f32 / 1024.0 / dt_secs;
        let net_tx_kbs = net_now.1.saturating_sub(self.prev_net.1) as f32 / 1024.0 / dt_secs;
        self.prev_net = net_now;

        let disk_now = read_disk_sectors();
        // Linux /proc/diskstats reports 512-byte sectors.
        let disk_read_kbs =
            (disk_now.0.saturating_sub(self.prev_disk.0) as f32 * 0.5) / dt_secs;
        let disk_write_kbs =
            (disk_now.1.saturating_sub(self.prev_disk.1) as f32 * 0.5) / dt_secs;
        self.prev_disk = disk_now;

        push_ring(&mut self.cpu_hist, f64::from(cpu_pct));
        push_ring(&mut self.mem_hist, f64::from(mem_pct));
        push_ring(&mut self.swap_hist, f64::from(swap_pct));
        push_ring(&mut self.net_hist, f64::from(net_rx_kbs + net_tx_kbs));
        push_ring(&mut self.disk_hist, f64::from(disk_read_kbs + disk_write_kbs));

        let (procs, next_ticks) =
            read_processes(&self.prev_proc_ticks, total_delta, self.num_cpus, self.page_size_kb);
        self.prev_proc_ticks = next_ticks;

        Snapshot {
            cpu_pct,
            mem,
            load: telemetry::read_loadavg(),
            net_rx_kbs,
            net_tx_kbs,
            disk_read_kbs,
            disk_write_kbs,
            cpu_history: self.cpu_hist.iter().copied().collect(),
            mem_history: self.mem_hist.iter().copied().collect(),
            swap_history: self.swap_hist.iter().copied().collect(),
            net_history: self.net_hist.iter().copied().collect(),
            disk_history: self.disk_hist.iter().copied().collect(),
            ifaces,
            procs,
            uptime_text: read_uptime(),
        }
    }
}

fn push_ring(ring: &mut VecDeque<f64>, val: f64) {
    if ring.len() >= HISTORY_LEN {
        ring.pop_front();
    }
    ring.push_back(if val.is_finite() { val.max(0.0) } else { 0.0 });
}

fn sum_net_bytes(ifaces: &[NetIface]) -> (u64, u64) {
    ifaces
        .iter()
        .filter(|i| i.name != "lo")
        .fold((0u64, 0u64), |acc, i| {
            (acc.0.saturating_add(i.rx_bytes), acc.1.saturating_add(i.tx_bytes))
        })
}

pub fn parse_net_dev(text: &str) -> Vec<NetIface> {
    let mut out = Vec::new();
    for line in text.lines().skip(2) {
        let Some((name_part, rest)) = line.split_once(':') else {
            continue;
        };
        let name = name_part.trim().to_owned();
        let cols: Vec<&str> = rest.split_whitespace().collect();
        if cols.len() >= 9 {
            let rx = cols[0].parse::<u64>().unwrap_or(0);
            let tx = cols[8].parse::<u64>().unwrap_or(0);
            out.push(NetIface {
                name,
                rx_bytes: rx,
                tx_bytes: tx,
            });
        }
    }
    out
}

fn read_net_ifaces() -> Vec<NetIface> {
    fs::read_to_string("/proc/net/dev")
        .ok()
        .map(|s| parse_net_dev(&s))
        .unwrap_or_default()
}

pub fn parse_diskstats_sectors(text: &str) -> (u64, u64) {
    let mut read_s = 0u64;
    let mut write_s = 0u64;
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        let dev = cols[2];
        // Count whole block devices to avoid double-counting partitions.
        let is_whole = (dev.starts_with("sd") && dev.len() == 3)
            || (dev.starts_with("vd") && dev.len() == 3)
            || (dev.starts_with("nvme") && !dev.contains('p'))
            || (dev.starts_with("mmcblk") && !dev.contains('p'));
        if is_whole {
            read_s = read_s.saturating_add(cols[5].parse::<u64>().unwrap_or(0));
            write_s = write_s.saturating_add(cols[9].parse::<u64>().unwrap_or(0));
        }
    }
    (read_s, write_s)
}

fn read_disk_sectors() -> (u64, u64) {
    fs::read_to_string("/proc/diskstats")
        .ok()
        .map(|s| parse_diskstats_sectors(&s))
        .unwrap_or((0, 0))
}

fn read_uptime() -> String {
    let Ok(raw) = fs::read_to_string("/proc/uptime") else {
        return "Unavailable".into();
    };
    let Some(secs) = raw.split_whitespace().next().and_then(|s| s.parse::<f64>().ok()) else {
        return "Unavailable".into();
    };
    let s = secs as u64;
    format!("{}h {}m {}s", s / 3600, (s % 3600) / 60, s % 60)
}

pub fn parse_proc_stat_line(stat: &str) -> Option<(String, char, u64, u64)> {
    let lparen = stat.find('(')?;
    let rparen = stat.rfind(')')?;
    if rparen <= lparen {
        return None;
    }
    let name = stat[lparen + 1..rparen].to_owned();
    let rest: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
    if rest.len() < 22 {
        return None;
    }
    let state = rest[0].chars().next().unwrap_or('?');
    let utime = rest[11].parse::<u64>().ok()?;
    let stime = rest[12].parse::<u64>().ok()?;
    let rss_pages = rest[21].parse::<u64>().unwrap_or(0);
    Some((name, state, utime.saturating_add(stime), rss_pages))
}

fn read_processes(
    prev_ticks: &HashMap<i32, u64>,
    total_delta: u64,
    num_cpus: f32,
    page_size_kb: u64,
) -> (Vec<ProcEntry>, HashMap<i32, u64>) {
    let mut out = Vec::new();
    let mut next_ticks = HashMap::new();
    let Ok(rd) = fs::read_dir("/proc") else {
        return (out, next_ticks);
    };
    for entry in rd.flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
            continue;
        };
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")) else {
            continue;
        };
        let Some((name, state, ticks, rss_pages)) = parse_proc_stat_line(&stat) else {
            continue;
        };
        let delta = prev_ticks
            .get(&pid)
            .map(|p| ticks.saturating_sub(*p))
            .unwrap_or(0);
        let cpu_pct = if total_delta > 0 {
            ((delta as f32 / total_delta as f32) * 100.0 * num_cpus).clamp(0.0, 100.0 * num_cpus)
        } else {
            0.0
        };
        next_ticks.insert(pid, ticks);
        out.push(ProcEntry {
            pid,
            name,
            cpu_pct,
            rss_kb: rss_pages.saturating_mul(page_size_kb),
            _state: state,
        });
    }
    (out, next_ticks)
}

/// Safely sends `SIGTERM` to a user process; strictly refuses `PID <= 1`.
pub fn terminate_pid(pid: i32) -> Result<(), String> {
    if pid <= 1 {
        return Err("Refusing to terminate PID <= 1".into());
    }
    let rc = unsafe { libc::kill(pid, libc::SIGTERM) };
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("kill({pid}, SIGTERM) failed: {}", std::io::Error::last_os_error()))
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_kbs(kbs: f32) -> String {
    if kbs >= 1024.0 {
        format!("{:.1} MB/s", kbs / 1024.0)
    } else {
        format!("{kbs:.0} KB/s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_net_dev_and_diskstats() {
        let net = "\
Inter-|   Receive | Transmit
 face |bytes packets errs drop fifo frame compressed multicast|bytes packets errs drop fifo colls carrier compressed
    lo: 1000 10 0 0 0 0 0 0 1000 10 0 0 0 0 0 0
  eth0: 2048 20 0 0 0 0 0 0 4096 30 0 0 0 0 0 0
";
        let ifaces = parse_net_dev(net);
        assert_eq!(ifaces.len(), 2);
        assert_eq!(sum_net_bytes(&ifaces), (2048, 4096));

        let disk = "   8       0 sda 10 0 100 0 20 0 200 0 0 0 0\n   8       1 sda1 5 0 50 0 10 0 100 0 0 0 0\n";
        assert_eq!(parse_diskstats_sectors(disk), (100, 200));
    }

    #[test]
    fn parses_proc_stat_with_spaces_in_name() {
        let line = "42 (my worker) S 1 1 1 0 -1 0 0 0 0 0 120 30 0 0 20 0 1 0 0 0 512 0 0";
        let (name, state, ticks, rss) = parse_proc_stat_line(line).unwrap();
        assert_eq!(name, "my worker");
        assert_eq!(state, 'S');
        assert_eq!(ticks, 150);
        assert_eq!(rss, 512);
    }

    #[test]
    fn refuses_terminate_init_or_invalid_pid() {
        assert!(terminate_pid(0).is_err());
        assert!(terminate_pid(1).is_err());
        assert!(terminate_pid(-5).is_err());
    }
}
