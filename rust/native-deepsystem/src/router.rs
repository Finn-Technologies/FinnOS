//! Offline routing. A pool always belongs to a single, explicitly chosen provider.
use std::collections::HashMap;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Task {
    Quick,
    Write,
    Code,
    Reason,
    Long,
}
impl Task {
    pub fn classify(text: &str, writing: bool) -> Self {
        let lower = text.to_lowercase();
        let has = |words: &[&str]| {
            lower
                .split(|c: char| !c.is_alphanumeric())
                .any(|s| words.contains(&s))
        };
        if writing
            || has(&[
                "translate",
                "übersetze",
                "rewrite",
                "proofread",
                "summarise",
                "summarize",
                "paraphrase",
                "korrigiere",
                "özetle",
                "çevir",
            ])
        {
            Self::Write
        } else if text.contains("```")
            || has(&[
                "debug",
                "compile",
                "compiler",
                "refactor",
                "rust",
                "python",
                "javascript",
                "typescript",
                "sql",
                "code",
                "function",
                "cargo",
                "stacktrace",
                "programmieren",
                "kod",
            ])
        {
            Self::Code
        } else if has(&[
            "prove",
            "analyse",
            "analyze",
            "reason",
            "derive",
            "compare",
            "strategy",
            "tradeoffs",
            "evaluate",
            "plan",
            "design",
            "beweise",
            "vergleiche",
            "analysiere",
            "karşılaştır",
        ]) {
            Self::Reason
        } else if text.chars().count() > 1500 {
            Self::Long
        } else {
            Self::Quick
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Quick => "Everyday",
            Self::Write => "Writing",
            Self::Code => "Coding",
            Self::Reason => "Reasoning",
            Self::Long => "Long input",
        }
    }
}

#[derive(Default, Clone)]
pub struct Stats {
    pub first_ms: Option<u64>,
    pub failures: u8,
}
#[derive(Default)]
pub struct Router {
    pub stats: HashMap<String, Stats>,
    pub manual: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Decision {
    pub model: String,
    pub reason: String,
    pub task: Task,
}

impl Router {
    pub fn record(&mut self, model: &str, first: Option<Duration>) {
        let s = self.stats.entry(model.into()).or_default();
        if let Some(first) = first {
            let ms = first.as_millis() as u64;
            s.first_ms = Some(s.first_ms.map_or(ms, |old| (old * 3 + ms) / 4));
            s.failures = 0;
        } else {
            s.failures = s.failures.saturating_add(1);
        }
    }
    pub fn pick(
        &self,
        pool: &[String],
        text: &str,
        writing: bool,
        last: Option<&str>,
    ) -> Result<Decision, String> {
        let task = Task::classify(text, writing);
        if let Some(id) = &self.manual {
            if !pool.contains(id) {
                return Err("Choose a model from this provider.".into());
            }
            return Ok(Decision {
                model: id.clone(),
                task,
                reason: "Manual selection".into(),
            });
        }
        let lower = text.to_lowercase();
        let follow = task == Task::Quick
            && text.split_whitespace().count() < 12
            && [
                "and ",
                "it ",
                "that ",
                "make it ",
                "why",
                "shorter",
                "continue",
                "again",
                "what about ",
                "weiter",
                "kürzer",
            ]
            .iter()
            .any(|w| lower.starts_with(w));
        let mut best = None;
        for id in pool {
            let name = id.rsplit('/').next().unwrap_or(id).to_ascii_lowercase();
            let hint = |parts: &[&str]| parts.iter().any(|p| name.contains(p));
            let parts = || name.split(|c: char| !c.is_ascii_alphanumeric());
            let params = parts()
                .filter_map(|s| s.strip_suffix('b')?.parse::<u16>().ok())
                .find(|n| *n > 0);
            let small = params.is_some_and(|n| n <= 8)
                || hint(&[
                    "mini", "flash", "nano", "lite", "fast", "small", "haiku", "instant",
                ]);
            let code = hint(&["coder", "codex", "code-", "codestral", "coding"]);
            let reason = hint(&["think", "reason", "-r1", "o1-", "o3-", "opus", "large"])
                || parts().any(|p| matches!(p, "o1" | "o3" | "r1" | "pro"));
            let matches = match task {
                Task::Quick => small,
                Task::Write => hint(&["write", "translate", "editor", "writer"]),
                Task::Reason => reason,
                Task::Code => code,
                Task::Long => hint(&["long", "128k", "200k", "1m-"]),
            };
            let mut score = if matches {
                80
            } else if code || reason {
                if task == Task::Code && reason {
                    25
                } else {
                    -15
                }
            } else if small && task == Task::Write {
                15
            } else {
                0
            };
            let mut why = if matches {
                "model name matches task"
            } else {
                "provider order"
            };
            if follow && last == Some(id) {
                score += 110;
                why = "follow-up";
            }
            if let Some(size) = params {
                if task == Task::Quick || task == Task::Write {
                    score -= i32::from(size.min(40)) / 2;
                } else if task == Task::Reason || task == Task::Code {
                    score += i32::from(size.min(40)) / 2;
                }
                if !matches && why == "provider order" && pool.len() > 1 {
                    why = "model size hint"
                }
            }
            let mut time = String::new();
            if let Some(s) = self.stats.get(id) {
                score -= 120 * i32::from(s.failures.min(3));
                if let Some(ms) = s.first_ms {
                    score += if ms < 1000 {
                        12
                    } else if ms < 3000 {
                        6
                    } else if ms > 10000 {
                        -10
                    } else {
                        0
                    };
                    time = format!(" · ~{ms} ms to first text");
                }
            }
            if best.as_ref().is_none_or(|(n, _)| score > *n) {
                let reason = if pool.len() == 1 {
                    format!("{} · only model{time}", task.label())
                } else {
                    format!("{} · {why}{time}", task.label())
                };
                best = Some((
                    score,
                    Decision {
                        model: id.clone(),
                        reason,
                        task,
                    },
                ));
            }
        }
        best.map(|p| p.1)
            .ok_or("Add a model in Models first.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routing() {
        let ids = [
            "base",
            "tiny-mini",
            "q-coder",
            "deep-r1",
            "long-128k",
            "writer",
        ]
        .map(String::from);
        let mut r = Router::default();
        for (q, k) in [
            ("Hello", 1),
            ("debug Rust", 2),
            ("prove it", 3),
            ("übersetze das", 5),
            (&"x".repeat(1600), 4),
        ] {
            assert_eq!(r.pick(&ids, q, false, None).unwrap().model, ids[k]);
        }
        assert_eq!(
            r.pick(&ids, "make it better", false, Some("q-coder"))
                .unwrap()
                .model,
            ids[2]
        );
        r.record("q-coder", None);
        assert_ne!(
            r.pick(&ids, "debug Rust", false, None).unwrap().model,
            ids[2]
        );
        r.manual = Some(ids[2].clone());
        assert_eq!(r.pick(&ids, "hello", false, None).unwrap().model, ids[2]);
        assert!(r.pick(&ids[..1], "hello", false, None).is_err());
    }
    #[test]
    fn measured_tie_break() {
        let mut r = Router::default();
        r.record("b", Some(Duration::from_millis(54)));
        assert_eq!(
            r.pick(&["a".into(), "b".into()], "Hello", false, None)
                .unwrap()
                .model,
            "b"
        );
    }
    #[test]
    #[ignore = "release microbenchmark"]
    fn decisions_per_second() {
        let ids = ["fast", "base", "q-coder", "deep-r1", "long-128k", "writer"].map(String::from);
        let r = Router::default();
        let now = std::time::Instant::now();
        for _ in 0..100_000 {
            std::hint::black_box(r.pick(&ids, "debug a Rust lifetime", false, None).unwrap());
        }
        eprintln!("100000 routing decisions in {:?}", now.elapsed());
    }
}
