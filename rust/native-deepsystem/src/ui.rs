use crate::{
    editor::{wrap_at, Editor},
    engine::{self, Job, Output, Request, Signal},
    harness::{self, Local, Snapshot, Turn, WRITING},
    router::Router,
    settings::{Settings, PRESETS},
};
use finn_native::{
    tokens::*,
    window::{Action, Input, Key, NamedKey},
    Area, Frame,
};
use resvg::tiny_skia;
use std::ops::Range;
use std::time::Instant;
use tokio::sync::{mpsc, oneshot};
mod controls;
mod conversation;
mod paint;
mod search;

const DRAFT: usize = 1;
const MORE: usize = 2;
const MODELS: usize = 3;
const PROFILE: usize = 4;
const VOICE: usize = 5;
const CHAT: usize = 6;
const SAVE: usize = 7;
const SEND: usize = 8;
const STOP: usize = 9;
const PICK: usize = 10;
const WRITE: usize = 11;
const SNAP: usize = 12;
const DICTATE: usize = 13;
const LATEST: usize = 14;
const NEXT: usize = 15;
const BACK: usize = 16;
const DISCOVER: usize = 17;
const AUTO: usize = 18;
const DELETE: usize = 19;
const CLEAR: usize = 20;
const UNSET: usize = 21;
const CONFIRM: usize = 22;
const INSERT: usize = 23;
const COPY_DRAFT: usize = 24;
const RAIL: usize = 25;
const FIND: usize = 26;
const FIND_CLEAR: usize = 27;
const JUMP: usize = 6000;
const FIELD: usize = 30;
const PRESET: usize = 50;
const WRITER: usize = 80;
const MODEL: usize = 100;

const COPY: usize = 1000;
const APPLY: usize = 2000;
const ADD: usize = 3000;
const FOCUS: usize = 4000;
const BASE: usize = 0;
const IDS: usize = 1;
const KEY: usize = 2;
const GGUF: usize = 3;
const NAME: usize = 4;
const STYLE: usize = 5;
const SPEECH: usize = 6;
const VOCAB: usize = 7;

#[derive(Default)]
struct Chat {
    turns: Vec<Turn>,
    draft: Editor,
    rule: Option<String>,
    shared: Option<Snapshot>,
    scroll: Option<usize>,
    layouts: Vec<Layout>,
    index: conversation::Index,
    jump: Option<usize>,
}
#[derive(Default)]
struct Layout {
    width: f32,
    font: f32,
    preview: Option<conversation::Preview>,
    question: Vec<Range<usize>>,
    answer: Vec<Range<usize>>,
    len: usize,
}
impl Layout {
    fn rows(&self, turn: &Turn) -> usize {
        self.question.len()
            + self.answer.len()
            + 3
            + usize::from(turn.card.is_some() || turn.snapshot.is_some()) * 2
    }
}
#[derive(PartialEq, Clone, Copy)]
enum Page {
    Chat,
    Models,
    Profile,
    Voice,
    Pick,
    Write,
    More,
    Confirm,
    Windows,
}
struct Pending {
    cancel: oneshot::Sender<()>,
    stop: Option<oneshot::Sender<()>>,
    turn: bool,
    saving: bool,
}
pub struct App {
    pub input: Input,
    pub can_copy: bool,
    pub copy: Option<String>,
    page: Page,
    settings: Settings,
    fields: [Editor; 8],
    router: Router,
    chat: Chat,
    status: String,
    pending: Option<Pending>,
    window_list: Vec<(u64, String)>,
    search: search::Search,
    pub sender: Option<mpsc::UnboundedSender<Request>>,
    pub callback: Option<Box<dyn Fn(u64) -> engine::Emit>>,
    generation: u64,
    offset: usize,
    started: Instant,
    levels: [f32; 48],
    window_width: f32,
    wraps: bool,
    reveal: Option<Instant>,
    pub opaque: bool,
    pub dictation_only: bool,
    pub result: Option<String>,
    pub exit: bool,
    pub preedit: String,
    partial: String,
    max_scroll: usize,
}

impl App {
    pub fn new(settings: Settings, draft: String, rule: Option<String>, page: &str) -> Self {
        let page = match page {
            "models" | "providers" => Page::Models,
            "profile" => Page::Profile,
            "voice" => Page::Voice,
            _ => Page::Chat,
        };
        let chat = Chat {
            draft: Editor::new(draft),
            rule,
            ..Default::default()
        };
        let mut input = Input::default();
        input.focus = Action::Control(DRAFT);
        let fields = [
            &settings.base,
            &settings.models,
            &settings.key,
            &settings.gguf,
            &settings.name,
            &settings.style,
            &settings.speech,
            &settings.vocabulary,
        ]
        .map(|s| Editor::new(s.clone()));
        Self {
            input,
            page,
            settings,
            fields,
            router: Router::default(),
            chat,
            status: String::new(),
            pending: None,
            sender: None,
            callback: None,
            generation: 0,
            offset: 0,
            started: Instant::now(),
            levels: [0.; 48],
            window_width: 1.,
            wraps: false,
            reveal: None,
            opaque: false,
            can_copy: false,
            copy: None,
            dictation_only: false,
            result: None,
            exit: false,
            preedit: String::new(),
            partial: String::new(),
            max_scroll: 0,
            window_list: vec![],
            search: Default::default(),
        }
    }
    pub fn transitioning(&self) -> bool {
        self.reveal.is_some()
    }

    pub fn compact(&self) -> bool {
        self.page == Page::Chat && self.chat.turns.is_empty()
    }

    pub fn desired_height(&self) -> u32 {
        match self.page {
            Page::Chat if self.dictation_only => 112,
            Page::Chat if !self.chat.turns.is_empty() => 460,
            Page::Chat => self.search_height(),
            Page::Pick => (165 + self.settings.pool().len() as u32 * 38).clamp(236, 408),
            Page::Confirm => 236,
            Page::More => 384,
            Page::Profile | Page::Voice => 374,
            Page::Models => 450,
            _ => 408,
        }
    }
    pub fn minimum_height(&self) -> u32 {
        match self.page {
            Page::Chat if self.dictation_only => 96,
            Page::Chat if !self.chat.turns.is_empty() => 322,
            Page::Chat => self.search_height(),
            Page::Models => 440,
            Page::Profile | Page::Voice => 330,
            _ => 230,
        }
    }
    pub fn initial_width(&self) -> u32 {
        if self.dictation_only {
            480
        } else if self.page == Page::Chat {
            388
        } else {
            520
        }
    }
    pub fn catalogue(&mut self, installed: Vec<String>) {
        self.search.catalogue(installed)
    }
    fn chat(&self) -> &Chat {
        &self.chat
    }
    fn chat_mut(&mut self) -> &mut Chat {
        &mut self.chat
    }
    fn go(&mut self, page: Page) {
        if self.page == Page::Models && page != Page::Models {
            for (id, value) in [
                &self.settings.base,
                &self.settings.models,
                &self.settings.key,
                &self.settings.gguf,
            ]
            .into_iter()
            .enumerate()
            {
                self.fields[id] = Editor::new(value.clone());
            }
        }
        if page != Page::Chat {
            self.reveal = None;
        }
        self.page = page;
        self.offset = 0;
        self.input.focus = if page == Page::Chat {
            Action::Control(DRAFT)
        } else {
            Action::None
        };
        self.status.clear();
    }
    fn edited(&self) -> Settings {
        let [base, models, key, gguf, name, style, speech, vocabulary] =
            self.fields.each_ref().map(|e| e.text.trim().to_owned());
        Settings {
            base: base.trim_end_matches('/').into(),
            models,
            key,
            gguf,
            name,
            style,
            speech,
            vocabulary,
        }
    }
    fn run(&mut self, job: Job, turn: bool) {
        let Some(tx) = &self.sender else { return };
        let mut stop = None;
        let saving = matches!(job, Job::Save);
        let s = if saving || matches!(job, Job::Discover) {
            self.edited()
        } else {
            self.settings.clone()
        };
        let job = if matches!(job, Job::Voice(_)) {
            let (tx, rx) = oneshot::channel();
            stop = Some(tx);
            Job::Voice(rx)
        } else {
            job
        };
        let (cancel, rx) = oneshot::channel();
        self.generation += 1;
        let generation = self.generation;
        let deliver = self.callback.as_ref().unwrap()(generation);
        if tx
            .send(Request {
                job,
                settings: s,
                cancel: rx,
                emit: deliver,
            })
            .is_err()
        {
            self.status = "Assistant worker stopped".into();
            return;
        }
        self.started = Instant::now();
        self.levels.fill(0.);
        self.pending = Some(Pending {
            cancel,
            stop,
            turn,
            saving,
        });
    }
    pub fn listening(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.stop.is_some())
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn resume_prompt(&mut self, voice: bool) {
        // A shortcut must never discard unsaved provider or profile changes.
        if self.page != Page::Chat || self.dictation_only {
            return;
        }
        self.input.focus = Action::Control(DRAFT);
        if voice {
            self.record();
        }
    }
    pub fn record(&mut self) {
        if let Some(p) = &mut self.pending {
            if let Some(stop) = p.stop.take() {
                let _ = stop.send(());
                self.status = "Transcribing locally…".into();
            }
        } else if self.settings.speech.is_empty() && !self.dictation_only {
            self.go(Page::Voice);
            self.input.focus = Action::Control(FIELD + SPEECH);
            self.status = "Choose a local Whisper model to start dictating.".into();
        } else {
            self.input.focus = Action::Control(DRAFT);
            self.status = "Opening microphone…".into();
            self.run(Job::Voice(oneshot::channel().1), false)
        }
    }
    pub fn cancel(&mut self) {
        if let Some(p) = self.pending.take() {
            self.generation += 1;
            self.partial.clear();
            let _ = p.cancel.send(());
            if p.turn {
                self.fail("Stopped".into(), false)
            }
            self.status = "Stopped".into();
        }
        if self.dictation_only {
            self.exit = true;
        }
    }
    fn fail(&mut self, error: String, record: bool) {
        let t = self.chat_mut().turns.last_mut().unwrap();
        t.answer.clear();
        t.note = error;
        if record && !t.model.is_empty() {
            let model = t.model.clone();
            self.router.record(&model, None)
        }
    }
    pub fn event(&mut self, generation: u64, event: Signal) {
        if self.generation != generation || self.pending.is_none() {
            return;
        }
        match event {
            Signal::Stage(s) => {
                self.status = s.into();
                if s.starts_with("Transcribing") {
                    self.pending.as_mut().unwrap().stop = None
                }
            }
            Signal::Level(level) if self.listening() => {
                self.levels.rotate_left(1);
                self.levels[47] = level.clamp(0., 1.);
                self.status = "Listening…".into()
            }
            Signal::Level(_) => {}
            Signal::Reset => {
                self.partial.clear();
                if self.pending.as_ref().unwrap().turn {
                    self.chat.layouts.pop();
                    self.chat_mut().turns.last_mut().unwrap().answer.clear()
                }
            }
            Signal::Delta(text) => {
                self.status = "Responding…".into();
                self.partial += &text;
                let end = self.partial.rfind('\n').map_or(0, |i| i + 1);
                let mut visible = String::new();
                for line in self.partial[..end].split_inclusive('\n') {
                    if !harness::directive_prefix(line) || line.trim().is_empty() {
                        visible += line
                    }
                }
                self.partial.drain(..end);
                if !harness::directive_prefix(&self.partial) {
                    visible += &self.partial;
                    self.partial.clear();
                }
                self.chat_mut().turns.last_mut().unwrap().answer += &visible;
            }
            Signal::Done(result) => {
                let pending = self.pending.take().unwrap();
                self.partial.clear();
                self.status.clear();
                match result {
                    Err(e) => {
                        if pending.turn {
                            self.fail(e.clone(), true)
                        }
                        self.status = e;
                    }
                    Ok(Output::Answer {
                        reply,
                        first,
                        elapsed,
                        tools,
                    }) => {
                        let c = self.chat_mut();
                        c.layouts.pop();
                        let t = c.turns.last_mut().unwrap();
                        t.answer = reply.text;
                        t.card = reply.card;
                        if let Some(delay) = first {
                            t.complete = true;
                            t.note = format!(
                                "{} · {} ms to first text · {:.1} s",
                                short(&t.model),
                                delay.as_millis(),
                                elapsed.as_secs_f32()
                            );
                            if tools > 0 {
                                t.note += &format!(" · {tools} calculations")
                            }
                            let model = t.model.clone();
                            self.router.record(&model, first)
                        } else {
                            t.note = "On device".into()
                        }
                    }
                    Ok(Output::Preview(snapshot)) => {
                        let t = self.chat_mut().turns.last_mut().unwrap();
                        t.answer = snapshot.text.clone();
                        t.snapshot = Some(snapshot);
                        t.note = "Private preview · window titles may be sensitive".into();
                    }
                    Ok(Output::Dictation(text)) => {
                        self.input.focus = Action::Control(DRAFT);
                        self.insert(&text);
                        if self.status.is_empty() {
                            self.status = "Review your dictation".into()
                        }
                    }
                    Ok(Output::Models(ids)) => {
                        self.fields[IDS] = Editor::new(ids.join(", "));
                        self.status = "Review the model IDs before saving.".into()
                    }
                    Ok(Output::Notice(text)) => {
                        if pending.saving {
                            let next = self.edited();
                            if self.settings.base != next.base && self.chat.shared.is_some() {
                                self.chat.draft = Editor::default();
                            }
                            if self.settings.base != next.base
                                || self.settings.gguf != next.gguf
                                || self.settings.models != next.models
                            {
                                let draft = std::mem::take(&mut self.chat_mut().draft);
                                let rule = self.chat_mut().rule.take();
                                self.chat = Chat {
                                    draft,
                                    rule,
                                    ..Default::default()
                                };
                                self.router = Router::default();
                            }
                            self.settings = next;
                            self.go(Page::Chat);
                        }
                        self.status = text;
                    }
                }
            }
        }
    }
    fn submit(&mut self, force: Option<Local>) {
        if self.busy() {
            return;
        }
        self.input.focus = Action::Control(DRAFT);
        let prompt = if force.is_some() {
            "/snapshot"
        } else {
            self.chat().draft.text.trim()
        }
        .to_owned();
        if prompt.is_empty() {
            return;
        }
        let current_rule = self.chat().rule.clone();
        let rule = current_rule.as_deref();
        let local = if force.is_some() || rule.is_some() {
            force.clone()
        } else {
            match harness::local(&prompt) {
                Ok(v) => v,
                Err(e) => {
                    self.status = e;
                    return;
                }
            }
        };
        let mut t = Turn {
            question: prompt.clone(),
            ..Default::default()
        };
        let job = if let Some(local) = local {
            self.status = "Working on device…".into();
            Job::Local(local)
        } else {
            let last = self
                .chat()
                .turns
                .iter()
                .rev()
                .find(|t| t.complete)
                .map(|t| t.model.as_str());
            let decision =
                match self
                    .router
                    .pick(&self.settings.pool(), &prompt, rule.is_some(), last)
                {
                    Ok(d) => d,
                    Err(e) => {
                        self.status = e;
                        return;
                    }
                };
            let shared = self
                .chat()
                .shared
                .clone()
                .filter(|s| prompt.contains(&s.text) && self.settings.local());
            let messages = harness::messages(
                &self.settings,
                &self.chat().turns,
                &prompt,
                decision.task,
                rule,
                shared.is_some(),
            );
            t.model = decision.model.clone();
            t.note = decision.reason.clone();
            self.status = format!("Asking {}…", short(&t.model));
            Job::Chat {
                decision,
                messages,
                writing: rule.is_some(),
                shared,
            }
        };
        let c = self.chat_mut();
        if force.is_none() {
            c.draft = Editor::default();
            c.rule = None;
            c.shared = None
        }
        c.scroll = None;
        c.jump = None;
        c.index.reset();
        if c.turns.len() >= 100 {
            c.turns.remove(0);
            c.layouts.clear()
        }
        c.turns.push(t);
        if c.turns.len() == 1 {
            self.reveal = Some(Instant::now());
        }
        self.run(job, true);
    }
    pub fn activate(&mut self, id: usize) {
        if self.navigate_chat(id) {
            return;
        }
        if self.busy() {
            match id {
                STOP => self.cancel(),
                DICTATE => self.record(),
                _ => {}
            }
            return;
        }
        self.input.focus = Action::Control(id);
        self.status.clear();
        if self.searching() {
            if let Some(card) = self.search.launch(id) {
                self.input.focus = Action::Control(DRAFT);
                self.run(Job::Apply(card), false);
                return;
            }
        }
        match id {
            CHAT => self.go(Page::Chat),
            MODELS => self.go(Page::Models),
            PROFILE => self.go(Page::Profile),
            VOICE => self.go(Page::Voice),
            PICK => self.go(Page::Pick),
            WRITE => self.go(Page::Write),
            MORE => self.go(Page::More),
            DELETE => self.go(Page::Confirm),
            CONFIRM => {
                self.chat = Chat::default();
                self.wraps = false;
                self.reveal = None;
                self.go(Page::Chat)
            }
            SAVE => match self.edited().validate() {
                Ok(()) => self.run(Job::Save, false),
                Err(e) => self.status = e,
            },
            BACK => self.offset = self.offset.saturating_sub(1),
            NEXT => self.offset += 1,
            DISCOVER => {
                self.status = "Looking up models…".into();
                self.run(Job::Discover, false)
            }
            SEND => self.submit(None),
            SNAP => {
                self.go(Page::Chat);
                self.submit(Some(Local::Snapshot))
            }
            DICTATE => {
                if self.page != Page::Chat {
                    self.go(Page::Chat);
                }
                self.record()
            }
            UNSET => {
                self.chat_mut().rule = None;
                self.input.focus = Action::Control(DRAFT)
            }
            CLEAR => {
                self.chat_mut().draft = Editor::default();
                self.input.focus = Action::Control(DRAFT)
            }
            INSERT if self.dictation_only && !self.chat().draft.text.trim().is_empty() => {
                self.result = Some(self.chat().draft.text.clone());
                self.exit = true
            }
            COPY_DRAFT if self.can_copy => {
                self.copy = Some(self.chat().draft.text.clone());
                self.go(Page::Chat)
            }
            AUTO => {
                self.router.manual = None;
                self.go(Page::Chat)
            }
            PRESET..WRITER => {
                if let Some((_, base)) = PRESETS.get(id - PRESET) {
                    if self.fields[BASE].text != *base {
                        self.fields[BASE] = Editor::new(base.to_string());
                        self.reset_provider()
                    }
                }
            }
            WRITER..MODEL => {
                if let Some((_, rule)) = WRITING.get(id - WRITER) {
                    self.chat_mut().rule = Some(rule.to_string());
                    self.go(Page::Chat)
                }
            }
            MODEL..COPY => {
                if let Some(m) = self.settings.pool().get(id - MODEL) {
                    self.router.manual = Some(m.clone());
                    self.go(Page::Chat)
                }
            }
            COPY..APPLY if self.can_copy => {
                if let Some(t) = self.chat().turns.get(id - COPY) {
                    self.copy = Some(t.answer.clone())
                }
            }
            APPLY..ADD => {
                if let Some(card) = self
                    .chat()
                    .turns
                    .get(id - APPLY)
                    .and_then(|t| t.card.clone())
                {
                    self.run(Job::Apply(card), false)
                }
            }
            ADD..FOCUS => {
                if let Some(s) = self
                    .chat()
                    .turns
                    .get((id - ADD) / 2)
                    .and_then(|t| t.snapshot.clone())
                {
                    if id.is_multiple_of(2) {
                        if !self.settings.local() {
                            self.status = "Choose a local provider to attach a workspace.".into();
                            self.input.focus = Action::Control(DRAFT);
                            return;
                        }
                        let c = self.chat_mut();
                        if c.draft.insert(&format!("\n{}\n", s.text)) {
                            c.shared = Some(s)
                        } else {
                            self.status = "Draft too long.".into()
                        }
                        self.input.focus = Action::Control(DRAFT)
                    } else {
                        self.window_list = s.windows;
                        self.go(Page::Windows)
                    }
                }
            }
            FOCUS.. => {
                if let Some((n, title)) = self.window_list.get(id - FOCUS).cloned() {
                    self.go(Page::Chat);
                    self.run(Job::Apply(harness::Card::Focus(n, title)), false)
                }
            }
            _ => {}
        }
    }
    fn reset_provider(&mut self) {
        self.fields[KEY] = Editor::default();
        self.fields[IDS] = Editor::default()
    }
    fn editor(&mut self) -> Option<&mut Editor> {
        if self.finding() {
            return Some(&mut self.chat.index.query);
        }
        if self.busy() {
            return None;
        }
        match self.input.focus {
            Action::Control(DRAFT) if self.page == Page::Chat => Some(&mut self.chat_mut().draft),
            Action::Control(id) if (FIELD..FIELD + 8).contains(&id) => {
                self.fields.get_mut(id - FIELD)
            }
            _ => None,
        }
    }
    pub fn insert(&mut self, s: &str) {
        let field = self.input.focus;
        if field == Action::Control(DRAFT) && !self.busy() {
            self.status.clear();
        }
        if self.finding() {
            self.chat.index.offset = 0;
        }
        let s = if field != Action::Control(DRAFT) {
            s.replace(['\r', '\n', '\t'], " ")
        } else {
            s.replace('\r', "")
        };
        if let Some(e) = self.editor() {
            if !e.insert(&s) {
                self.status = "Text exceeds 8,000 characters.".into();
                return;
            }
            if field == Action::Control(FIELD + BASE) {
                self.reset_provider();
            }
        }
    }
    pub fn key(&mut self, key: &Key, ctrl: bool, shift: bool) {
        if self.index_key(key, ctrl, shift) {
            return;
        }
        if matches!(key, Key::Named(NamedKey::Escape)) {
            if self.busy() || self.dictation_only {
                self.cancel()
            } else if self.compact() && self.chat.rule.is_none() {
                self.exit = true
            } else {
                self.chat.rule = None;
                self.go(Page::Chat)
            }
            return;
        }
        if self.page == Page::Chat
            && ctrl
            && matches!(key,Key::Character(c) if c.eq_ignore_ascii_case("k"))
            && !self.busy()
        {
            self.go(Page::More);
            return;
        }
        if ctrl
            && matches!(key,Key::Character(c) if c.eq_ignore_ascii_case("d"))
            && self.page == Page::Chat
        {
            self.record();
            return;
        }
        if self.busy() {
            return;
        }
        if self.searching() && !ctrl {
            if let Some(next) = self.search.navigate(self.input.focus, key) {
                self.input.focus = next;
                return;
            }
            if self.input.focus != Action::Control(DRAFT)
                && matches!(
                    key,
                    Key::Character(_) | Key::Named(NamedKey::Space | NamedKey::Backspace)
                )
            {
                if matches!(key, Key::Named(NamedKey::Space)) {
                    if let Action::Control(id) = self.input.focus {
                        self.activate(id);
                        return;
                    }
                }
                self.input.focus = Action::Control(DRAFT);
            }
        }
        if matches!(key, Key::Named(NamedKey::Tab)) {
            self.input.traverse(shift);
            return;
        }
        if matches!(key, Key::Named(NamedKey::Enter)) {
            if self.input.focus == Action::Control(DRAFT) {
                if shift {
                    self.insert("\n")
                } else if self.dictation_only {
                    self.activate(INSERT)
                } else {
                    self.submit(None)
                }
            } else if let Action::Control(id) = self.input.focus {
                self.activate(id)
            }
            return;
        }
        if ctrl {
            if let Key::Character(c) = key {
                match c.to_lowercase().as_str() {
                    "c" | "x"
                        if self.can_copy && self.input.focus != Action::Control(FIELD + KEY) =>
                    {
                        let base = self.input.focus == Action::Control(FIELD + BASE);
                        if let Some(e) = self.editor() {
                            let value = e.selected().to_owned();
                            if !value.is_empty() {
                                if c.eq_ignore_ascii_case("x") {
                                    e.insert("");
                                    if base {
                                        self.reset_provider();
                                    }
                                }
                                self.copy = Some(value)
                            }
                        }
                        return;
                    }
                    _ => {}
                }
            }
        }
        let field = self.input.focus;
        if field == Action::Control(DRAFT) {
            self.status.clear();
        }
        if let Some(e) = self.editor() {
            let old = if field == Action::Control(FIELD + BASE) {
                Some(e.text.clone())
            } else {
                None
            };
            if !e.key(key, ctrl, shift) {
                self.status = "Text exceeds 8,000 characters.".into()
            } else if old.as_ref().is_some_and(|v| v != &e.text) {
                self.reset_provider()
            }
        }
    }
}
fn short(id: &str) -> &str {
    if id.starts_with('/') {
        id.rsplit('/').next().unwrap_or(id)
    } else {
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(a: &mut App, w: u32, h: u32) {
        let mut renderer = finn_native::Renderer::new().unwrap();
        let mut frame = renderer.frame(w, h, 1., Default::default()).unwrap();
        a.paint(&mut frame, w as f32, h as f32);
    }
    #[test]
    fn shortcut_preserves_drafts_and_credentials_being_edited() {
        let mut a = App::new(Settings::default(), "Keep me".into(), None, "");
        a.input.focus = Action::Control(PICK);
        a.resume_prompt(false);
        assert_eq!(a.input.focus, Action::Control(DRAFT));
        a.resume_prompt(true);
        assert!(a.page == Page::Voice);
        assert_eq!(a.chat.draft.text, "Keep me");
        a.go(Page::Models);
        a.fields[KEY] = Editor::new("unsaved".into());
        a.resume_prompt(false);
        a.resume_prompt(true);
        assert!(a.page == Page::Models && !a.busy());
        assert_eq!(a.fields[KEY].text, "unsaved");
    }
    #[test]
    fn single_surface_controls_and_small_layout() {
        let mut app = App::new(Settings::default(), String::new(), None, "");
        assert_eq!(app.initial_width(), 388);
        assert_eq!(app.desired_height(), 287);
        frame(&mut app, 350, 287);
        assert_eq!(app.input.hit(47., 22.), Action::Control(MORE));
        assert_eq!(app.input.hit(308., 80.), Action::Control(PICK));
        assert_eq!(app.input.hit(204., 22.), Action::Control(DRAFT));
        assert_eq!(app.input.hit(50., 52.), Action::None);
        assert_eq!(app.input.hit(44., 120.), Action::Control(WRITER + 1));
        assert_eq!(app.input.hit(283., 214.), Action::Control(DICTATE));
        assert_eq!(app.input.hit(65., 256.), Action::Control(SNAP));
        app.key(&Key::Named(NamedKey::ArrowDown), false, false);
        assert_eq!(app.input.focus, Action::Control(WRITER + 1));
        app.key(&Key::Named(NamedKey::ArrowRight), false, false);
        assert_eq!(app.input.focus, Action::Control(WRITER));
        app.key(&Key::Named(NamedKey::ArrowUp), false, false);
        assert_eq!(app.input.focus, Action::Control(DRAFT));
        app.insert("hello");
        frame(&mut app, 350, 287);
        assert_eq!(app.input.hit(70., 130.), Action::Control(SEND));
        app.insert("\nsecond line");
        assert_eq!(app.desired_height(), 331);
        frame(&mut app, 350, 331);
        assert_eq!(app.input.hit(70., 174.), Action::Control(SEND));
        frame(&mut app, 800, 540);
        assert_eq!(app.input.hit(400., 135.), Action::Control(DRAFT));
        app.activate(SEND);
        assert!(app.chat.turns.is_empty() && !app.status.is_empty());
        assert_eq!(app.input.focus, Action::Control(DRAFT));
        for page in [
            Page::More,
            Page::Pick,
            Page::Profile,
            Page::Models,
            Page::Voice,
            Page::Write,
        ] {
            app.go(page);
            let h = app.desired_height();
            frame(&mut app, 360, h);
            assert_eq!(app.input.hit(41., 60.), Action::Control(CHAT));
        }
    }
    #[test]
    fn grow_when_text_wraps_and_shrink_when_it_fits() {
        let mut a = App::new(
            Settings::default(),
            "Ask about the weather in Helsinki".into(),
            None,
            "",
        );
        frame(&mut a, 350, 287);
        assert_eq!(a.desired_height(), 331);
        a.key(&Key::Character("a".into()), true, false);
        a.key(&Key::Named(NamedKey::Backspace), false, false);
        frame(&mut a, 350, 331);
        assert_eq!(a.desired_height(), 287);
        a.insert("\n");
        assert_eq!(a.desired_height(), 331);
    }
    #[test]
    fn only_listed_apps_are_launchable() {
        let mut a = App::new(Settings::default(), String::new(), None, "");
        a.catalogue(vec!["notes".into(), "other".into()]);
        frame(&mut a, 350, 287);
        let Action::Control(id) = a.input.hit(175., 120.) else {
            panic!()
        };
        assert_eq!(
            a.search.launch(id),
            Some(harness::Card::Open("notes".into()))
        );
        a.insert("not");
        frame(&mut a, 350, 287);
        assert_eq!(a.input.hit(70., 192.), Action::Control(id));
        a.catalogue(vec![]);
        assert!(a.search.launch(id).is_none());
        frame(&mut a, 350, 287);
        assert_ne!(a.input.hit(70., 192.), Action::Control(id));
    }

    #[test]
    fn composer_moves_once_and_two_short_turns_fit() {
        let mut a = App::new(Settings::default(), "24*7".into(), None, "");
        a.submit(None);
        a.chat.turns[0].answer = "168".into();
        let start = a.reveal.unwrap();
        let mut renderer = finn_native::Renderer::new().unwrap();
        for (ms, y) in [(0, 17.), (140, 334.), (280, 379.)] {
            let mut f = renderer.frame(640, 408, 1., Default::default()).unwrap();
            a.paint_at(
                &mut f,
                640.,
                408.,
                start + std::time::Duration::from_millis(ms),
            );
            assert_eq!(a.input.hit(320., y), Action::Control(DRAFT));
            assert_eq!(a.transitioning(), ms < 280);
            assert_eq!(a.max_scroll, 0);
        }
        a.insert("15% of 240");
        a.submit(None);
        a.chat.turns[1].answer = "36".into();
        frame(&mut a, 640, 408);
        assert!(!a.transitioning());
        assert_eq!(a.input.hit(320., 379.), Action::Control(DRAFT));
        assert_eq!(a.max_scroll, 0);
    }

    #[test]
    fn search_to_conversation_and_voice_entry() {
        let mut a = App::new(Settings::default(), "24*7".into(), None, "");
        frame(&mut a, 350, 287);
        a.submit(None);
        assert!(a.transitioning());
        assert_eq!(a.desired_height(), 460);
        let mut renderer = finn_native::Renderer::new().unwrap();
        let mut f = renderer
            .frame(
                640,
                408,
                1.,
                finn_native::Theme {
                    reduced: true,
                    ..Default::default()
                },
            )
            .unwrap();
        a.paint(&mut f, 640., 408.);
        assert!(!a.transitioning());
        assert_eq!(a.input.hit(320., 379.), Action::Control(DRAFT));
        assert_eq!(a.input.hit(30., 379.), Action::Control(MORE));
        assert_eq!(a.input.hit(620., 20.), Action::Close);
        a.insert("42*2");
        a.submit(None);
        assert!(!a.transitioning());
        assert_eq!(a.chat.turns.len(), 2);
        a.activate(CONFIRM);
        frame(&mut a, 350, 287);
        assert!(a.compact());
        a.key(&Key::Character("d".into()), true, false);
        assert!(a.page == Page::Voice && !a.busy());
        a.key(&Key::Named(NamedKey::Escape), false, false);
        assert!(a.compact() && !a.exit);
        a.key(&Key::Named(NamedKey::Escape), false, false);
        assert!(a.exit);
    }
    #[test]
    fn reading_while_streaming_resize_and_clear() {
        let mut app = App::new(Settings::default(), String::new(), None, "");
        app.chat.turns.push(Turn {
            question: "Read".into(),
            answer: "An answer.\n".repeat(40),
            ..Default::default()
        });
        frame(&mut app, 520, 494);
        assert!(app.chat.scroll.is_none());
        app.scroll(-6);
        let old = app.chat.scroll.unwrap();
        app.chat.turns[0].answer += "More\ntext\n";
        frame(&mut app, 520, 494);
        assert_eq!(app.chat.scroll, Some(old));
        app.activate(LATEST);
        frame(&mut app, 360, 480);
        assert!(app.chat.scroll.is_none());
        app.activate(CONFIRM);
        frame(&mut app, 640, 520);
        assert!(app.chat.turns.is_empty() && app.chat.scroll.is_none());
    }
    #[test]
    fn stop_rejects_late_replies_and_endpoint_edits_clear_secret() {
        let s = Settings {
            base: "http://127.0.0.1/v1".into(),
            models: "first, second".into(),
            key: "test".into(),
            ..Default::default()
        };
        let mut app = App::new(s, "hello".into(), None, "");
        let (tx, mut rx) = mpsc::unbounded_channel();
        app.sender = Some(tx);
        app.callback = Some(Box::new(|_| Box::new(|_| {})));
        app.submit(None);
        let mut req = rx.try_recv().unwrap();
        let g = app.generation;
        app.event(g, Signal::Delta("start".into()));
        app.cancel();
        assert!(req.cancel.try_recv().is_ok());
        app.event(g, Signal::Delta("late".into()));
        assert!(app.chat.turns[0].answer.is_empty() && !app.chat.turns[0].complete);
        app.go(Page::Models);
        app.can_copy = true;
        app.input.focus = Action::Control(FIELD + BASE);
        app.key(&Key::Character("a".into()), true, false);
        app.key(&Key::Character("x".into()), true, false);
        assert!(app.fields[KEY].text.is_empty() && app.fields[IDS].text.is_empty());
    }
}
