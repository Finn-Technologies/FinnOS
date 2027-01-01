use crate::{
    core::Worker,
    desktop,
    harness::{self, Card, Local, Reply, Snapshot},
    network,
    router::{Decision, Task},
    settings::Settings,
    voice,
};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};

pub enum Job {
    Chat {
        decision: Decision,
        messages: Vec<Value>,
        writing: bool,
        shared: Option<Snapshot>,
    },
    Voice(oneshot::Receiver<()>),
    Local(Local),
    Discover,
    Apply(Card),
    Save,
}
pub enum Output {
    Answer {
        reply: Reply,
        first: Option<Duration>,
        elapsed: Duration,
        tools: usize,
    },
    Preview(Snapshot),
    Models(Vec<String>),
    Dictation(String),
    Notice(String),
}
pub enum Signal {
    Stage(&'static str),
    Level(f32),
    Delta(String),
    Reset,
    Done(Result<Output, String>),
}
pub type Emit = Box<dyn Fn(Signal) + Send>;
pub struct Request {
    pub job: Job,
    pub settings: Settings,
    pub cancel: oneshot::Receiver<()>,
    pub emit: Emit,
}

pub struct Engine {
    client: reqwest::Client,
    worker: Option<Worker>,
    desktop: desktop::Desktop,
}
impl Engine {
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            client: network::client()?,
            worker: None,
            desktop: Default::default(),
        })
    }
    pub async fn run(&mut self, job: Job, s: Settings, emit: &Emit) -> Result<Output, String> {
        match job {
            Job::Save => tokio::task::spawn_blocking(move || {
                s.save()
                    .map(|_| Output::Notice("Preferences saved".into()))
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|_| "Could not save preferences.")?,
            Job::Apply(Card::Focus(id, label)) => {
                return self
                    .desktop
                    .focus(env!("FINN_MCP"), id, &label)
                    .await
                    .map(Output::Notice)
            }
            Job::Apply(card) => tokio::task::spawn_blocking(move || {
                card.apply().map(|_| {
                    Output::Notice(
                        if matches!(card, Card::Open(_)) {
                            "Launch requested"
                        } else {
                            "Preference saved"
                        }
                        .into(),
                    )
                })
            })
            .await
            .map_err(|_| "Action failed.")?,
            Job::Voice(stop) => return voice::dictate(&s, stop, emit).await.map(Output::Dictation),
            Job::Discover => {
                return network::discover(&self.client, &s)
                    .await
                    .map(Output::Models)
            }
            Job::Local(local) => {
                let mut reply = Reply {
                    text: String::new(),
                    card: None,
                    tool: None,
                };
                match local {
                    Local::Calc(expr) => reply.text = harness::calc(&expr)?,
                    Local::Card(card) => reply.card = Some(card),
                    Local::WorkspaceCalc(expr) => {
                        let value = harness::calc(&expr)?;
                        let mut snap = self.desktop.snapshot(env!("FINN_MCP")).await?;
                        snap.text = format!("{expr} = {value}\n\n{}", snap.text);
                        return Ok(Output::Preview(snap));
                    }
                    Local::Snapshot => {
                        return self
                            .desktop
                            .snapshot(env!("FINN_MCP"))
                            .await
                            .map(Output::Preview)
                    }
                    Local::Focus(query) => {
                        reply.card = Some(
                            self.desktop
                                .snapshot(env!("FINN_MCP"))
                                .await?
                                .focus(&query)?,
                        )
                    }
                }
                Ok(Output::Answer {
                    reply,
                    first: None,
                    elapsed: Duration::ZERO,
                    tools: 0,
                })
            }
            Job::Chat {
                decision,
                mut messages,
                writing,
                shared,
            } => {
                let start = Instant::now();
                s.validate()?;
                let (base, key, model) = if s.base.is_empty() {
                    if !self
                        .worker
                        .as_mut()
                        .is_some_and(|w| w.running(&decision.model))
                    {
                        emit(Signal::Stage("Starting CoreAI…"));
                        self.worker = None;
                        self.worker = Some(Worker::start(&decision.model).await?);
                    }
                    let w = self.worker.as_ref().unwrap();
                    (&w.base, &w.key, "local")
                } else {
                    self.worker = None;
                    (&s.base, &s.key, decision.model.as_str())
                };
                let mut first = None;
                let limit = match decision.task {
                    Task::Quick => 512,
                    Task::Write | Task::Long => 1536,
                    Task::Code | Task::Reason => 2048,
                };
                let mut used = Vec::new();
                loop {
                    let mut payload =
                        json!({"model":model,"messages":messages,"stream":true,"max_tokens":limit});
                    // These switches are specific to our managed llama-server. Avoid
                    // paying for a long thinking pass on a short edit or quick reply.
                    if s.base.is_empty() && matches!(decision.task, Task::Quick | Task::Write) {
                        payload["chat_template_kwargs"] = json!({"enable_thinking":false});
                        payload["reasoning_budget"] = json!(0);
                        payload["reasoning_effort"] = json!("low");
                    }
                    let answer = network::complete(&self.client, base, key, payload, |part| {
                        first.get_or_insert_with(|| start.elapsed());
                        emit(Signal::Delta(part.into()));
                    })
                    .await?;
                    let reply = harness::parse(
                        &answer,
                        shared.as_ref(),
                        writing || decision.task == Task::Write,
                    )?;
                    if let Some(expr) = &reply.tool {
                        if !s.local() {
                            return Err("Cloud models cannot run local tools.".into());
                        }
                        if used.len() >= 2 || used.contains(expr) {
                            return Err("Repeated calculation or tool limit reached.".into());
                        }
                        let result = harness::calc(expr)?;
                        used.push(expr.clone());
                        emit(Signal::Reset);
                        emit(Signal::Stage("Checked arithmetic locally…"));
                        messages.push(
                            json!({"role":"assistant","content":format!("TOOL:calc {expr}")}),
                        );
                        messages.push(json!({"role":"user","content":format!("Local calculator result: {result}. Use this value in your answer.")}));
                        continue;
                    }
                    return Ok(Output::Answer {
                        reply,
                        first,
                        elapsed: start.elapsed(),
                        tools: used.len(),
                    });
                }
            }
        }
    }
}

pub fn start() -> Result<(mpsc::UnboundedSender<Request>, std::thread::JoinHandle<()>), String> {
    let (tx, mut rx) = mpsc::unbounded_channel::<Request>();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let mut engine = Engine::new()?;
    let join = std::thread::spawn(move || {
        runtime.block_on(async move {
            loop {
                let req = if engine.worker.is_some() || engine.desktop.connected() {
                    match timeout(Duration::from_secs(120), rx.recv()).await {
                        Ok(req) => req,
                        Err(_) => {
                            engine.worker = None;
                            engine.desktop = Default::default();
                            continue;
                        }
                    }
                } else {
                    rx.recv().await
                };
                let Some(Request {
                    job,
                    settings,
                    mut cancel,
                    emit,
                }) = req
                else {
                    break;
                };
                let result = tokio::select! {
                    biased;
                    _ = &mut cancel => {
                        engine.worker = None;
                        continue
                    },
                    r = timeout(Duration::from_secs(180), engine.run(job, settings, &emit)) =>
                        r.unwrap_or_else(|_|Err("Request timed out.".into()))
                };
                emit(Signal::Done(result));
            }
        })
    });
    Ok((tx, join))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::Router;

    #[tokio::test]
    async fn reuse_local_worker() {
        let Ok(path) = std::env::var("FINN_TEST_GGUF") else {
            return;
        };
        let s = Settings {
            gguf: path,
            ..Default::default()
        };
        let mut engine = Engine::new().unwrap();
        let emit: Emit = Box::new(|_| {});
        let mut url = None;
        for prompt in ["This sentence have one error.", "She write very well."] {
            let rule = harness::instruction("proofread", "").unwrap();
            let decision = Router::default()
                .pick(&s.pool(), prompt, true, None)
                .unwrap();
            let messages = harness::messages(&s, &[], prompt, Task::Write, Some(&rule), false);
            let job = Job::Chat {
                decision,
                messages,
                writing: true,
                shared: None,
            };
            let Output::Answer {
                first,
                elapsed,
                reply,
                ..
            } = engine.run(job, s.clone(), &emit).await.unwrap()
            else {
                panic!()
            };
            assert!(!reply.text.is_empty());
            let addr = engine.worker.as_ref().unwrap().base.clone();
            assert_eq!(url.get_or_insert(addr.clone()), &addr);
            eprintln!(
                "First visible output {first:?}, total {elapsed:?}, response {}",
                reply.text.chars().take(100).collect::<String>()
            );
        }
    }
}
