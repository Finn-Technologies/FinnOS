use finn_native_apps::*;
use std::time::{Duration, Instant};
#[allow(dead_code)]
#[path = "../../../apps/monitor/src/sampler.rs"]
mod sampler;

struct Monitor {
    data: sampler::Snapshot,
    next: Instant,
    sampler: Option<sampler::Sampler>,
    task: Option<Task<(sampler::Sampler, sampler::Snapshot)>>,
    query: Editor,
    memory: bool,
    start: usize,
    count: usize,
    matches: usize,
    status: String,
}
impl Client for Monitor {
    fn paint(&mut self, f: &mut Frame, i: &mut Input, w: f32, h: f32) {
        window_title(f, i, w, h, "Monitor");
        self.query
            .field(f, i, Area(12., 44., w - 208., 32.), "Search processes");
        i.button(f, Area(w - 186., 44., 80., 32.), 2, "CPU", !self.memory);
        i.button(f, Area(w - 98., 44., 86., 32.), 3, "Memory", self.memory);
        let q = self.query.text.to_lowercase();
        let mut procs: Vec<_> = self
            .data
            .procs
            .iter()
            .filter(|p| p.name.to_lowercase().contains(&q))
            .collect();
        if self.memory {
            procs.sort_by_key(|p| std::cmp::Reverse(p.rss_kb))
        } else {
            procs.sort_by(|a, b| b.cpu_pct.total_cmp(&a.cpu_pct))
        }
        self.matches = procs.len();
        self.count = count(h);
        self.start = self.start.min(self.matches.saturating_sub(self.count));
        for (n, p) in procs.iter().skip(self.start).take(self.count).enumerate() {
            let y = 88. + n as f32 * STEP;
            f.card(Area(12., y, w - 24., 34.), false);
            f.label(&p.name, 22., y + 17., BODY, w - 222., WINDOW_INK);
            f.label(
                &format!(
                    "{}     {:.1}%     {}",
                    p.pid,
                    p.cpu_pct,
                    sampler::format_bytes(p.rss_kb * 1024)
                ),
                w - 194.,
                y + 17.,
                LABEL,
                178.,
                WINDOW_HINT,
            );
        }
        footer(f, w, h, &self.status);
    }
    fn activate(&mut self, id: usize, _: &mut Input) {
        if matches!(id, 2 | 3) {
            self.memory = id == 3;
            self.start = 0;
        }
    }
    fn key(&mut self, k: &Key, i: &mut Input) {
        if let Some(id) = focused_button(k, i) {
            self.activate(id, i);
            return;
        }
        if !page(k, &mut self.start, self.count, self.matches) && self.query.key(k, i) {
            self.start = 0;
            i.focus = Action::Control(FIELD)
        }
    }
    fn wants_paste(&self) -> bool {
        true
    }
    fn wants_clipboard(&self) -> bool {
        true
    }
    fn paste(&mut self, id: usize, t: &str) {
        if id == FIELD {
            self.query.insert(t);
            self.start = 0
        }
    }
    fn select_text(&mut self, _: usize, s: TextSelection) {
        self.query.select(s)
    }
    fn commit_text(&mut self, _: usize, t: &str) {
        self.query.insert(t)
    }
    fn poll(&mut self) -> bool {
        if let Some(res) = Task::poll(&mut self.task) {
            self.next = Instant::now() + Duration::from_secs(1);
            match res {
                Ok((s, data)) => {
                    self.status = format!(
                        "CPU {:.1}%   ·   {} memory used   ·   {} processes   ·   {}",
                        data.cpu_pct,
                        sampler::format_bytes(data.mem.used_kb() * 1024),
                        data.procs.len(),
                        data.uptime_text
                    );
                    self.data = data;
                    self.sampler = Some(s);
                }
                Err(e) => {
                    self.status = e;
                    self.sampler = Some(sampler::Sampler::new());
                }
            }
            return true;
        }
        if Instant::now() >= self.next {
            if let Some(mut s) = self.sampler.take() {
                self.task = Some(Task::spawn(move || {
                    let d = s.sample();
                    Ok((s, d))
                }));
            }
        }
        false
    }
    fn work_pending(&self) -> bool {
        self.task.is_some()
    }
}
fn main() -> Result {
    window::run(
        "Monitor",
        Monitor {
            data: Default::default(),
            next: Instant::now(),
            sampler: Some(sampler::Sampler::new()),
            task: None,
            query: Editor::default(),
            memory: false,
            start: 0,
            count: 0,
            matches: 0,
            status: "Reading processes…".into(),
        },
    )
}
