use super::*;
fn row(i: &mut Input, f: &mut Frame, area: Area, id: usize, label: &str, selected: bool) {
    let a = Action::Control(id);
    i.register(area, a);
    let fill = i
        .highlight(a)
        .or_else(|| selected.then_some(WINDOW_SELECTION));
    if fill.is_some() || i.focus == a {
        f.rect(
            area,
            R_NAV,
            fill.unwrap_or(SURFACE_HOVER),
            (i.focus == a).then(|| f.theme.focus()),
        )
    }
    f.label(
        label,
        area.0 + 10.,
        area.1 + area.3 / 2.,
        BODY,
        area.2 - 20.,
        WINDOW_INK,
    );
}

impl App {
    pub fn measure_prompt(&mut self, f: &Frame, width: f32) {
        let text = &self.chat.draft.text;
        self.wraps = !text.is_empty() && f.measure(text, SECTION) > width.min(300.) - 60.;
    }

    pub(super) fn begin_capsule(&mut self, area: Area) {
        // The compact surface has no title bar. Preserve key and pointer gestures,
        // but discard old hit targets (especially the window controls).
        let old = std::mem::take(&mut self.input);
        self.input.focus = old.focus;
        self.input.pressed = old.pressed;
        self.input.hover = old.hover;
        self.input.shift = old.shift;
        self.input.shortcut = old.shortcut;
        self.input.register(area, Action::Drag);
    }

    pub fn paint(&mut self, f: &mut Frame, w: f32, h: f32) {
        self.paint_at(f, w, h, Instant::now());
    }

    pub(super) fn paint_at(&mut self, f: &mut Frame, w: f32, h: f32, now: Instant) {
        self.window_width = w;
        let width = (w - 32.).min(700.);
        let x = (w - width) / 2.;
        if self.searching() {
            self.measure_prompt(f, w);
            self.search_menu(f, w, h);
            return;
        }
        if self.page == Page::Chat && h < 196. {
            let zone = Area(0., 0., w, h);
            self.begin_capsule(zone);
            self.dictation_field(f, zone);
            return;
        }
        if self.in_chat() {
            self.conversation(f, w, h, now);
            return;
        }
        if self.opaque {
            f.rect(Area(0., 0., w, h), R_LG, SURFACE_CANVAS, None);
        }
        f.window_glass(w, h, Some(0.));
        if self.page == Page::Chat && self.compact() {
            self.input.chrome(f, w);
            let height = self.desired_height() as f32;
            self.dictation_field(f, Area(x, ((h - height) / 2.).max(42.), width, height));
            return;
        }
        if self.page != Page::Chat {
            self.input.chrome(f, w);
            let heading = match self.page {
                Page::Chat => unreachable!(),
                Page::Pick => "Choose model",
                Page::Profile => "Personalization",
                Page::Voice => "Voice typing",
                Page::Write => "Writing tools",
                Page::Models => "Models",
                Page::More => "Tools",
                Page::Confirm => "Clear conversation?",
                Page::Windows => "Focus a window",
            };
            f.label(heading, 20., 22., TITLE, w - 146., WINDOW_INK);
            self.input
                .button(f, Area(x, 48., 78., 30.), CHAT, "Back", false);
            if self.busy() {
                self.input
                    .button(f, Area(x + width - 78., 48., 78., 30.), STOP, "Stop", true);
            }
            self.panel(f, x, width, h);
            f.label(&self.status, x, h - 18., LABEL, width, DIM);
        }
    }

    fn panel(&mut self, f: &mut Frame, x: f32, w: f32, h: f32) {
        let data = match self.page {
            Page::Models => vec![
                (BASE, "API base", "Blank uses CoreAI"),
                (
                    IDS,
                    "Model IDs · comma separated",
                    "Enter chat model IDs or use Discover",
                ),
                (KEY, "API key · this session only", "Optional"),
                (
                    GGUF,
                    "CoreAI · GGUF paths, comma separated",
                    "/path/to/model.gguf",
                ),
            ],
            Page::Profile => vec![
                (NAME, "Assistant name", "FinnIntelligence"),
                (
                    STYLE,
                    "Personal instructions",
                    "Tone, preferences and background",
                ),
            ],
            Page::Voice => vec![
                (
                    SPEECH,
                    "Whisper model",
                    "Absolute path to a whisper.cpp model",
                ),
                (VOCAB, "Vocabulary", "Names, terms, deep system=DeepSystem"),
            ],
            _ => vec![],
        };
        if !data.is_empty() {
            let mut y = 94.;
            if self.page == Page::Models {
                let cap = ((w - 84.) / 106.).floor() as usize;
                self.paging(f, x, w, y, PRESETS.len(), cap);
                for (n, (label, base)) in
                    PRESETS.iter().skip(self.offset * cap).take(cap).enumerate()
                {
                    self.input.button(
                        f,
                        Area(x + n as f32 * 106., y, 101., 28.),
                        PRESET + self.offset * cap + n,
                        label,
                        self.fields[BASE].text == *base,
                    );
                }
                y += 36.;
            }
            for (id, label, hint) in data {
                f.label(label, x, y + 7., LABEL, w, DIM);
                let area = Area(x, y + 21., w, 32.);
                let a = Action::Control(FIELD + id);
                let focus = self.input.focus == a;
                self.input.register(area, a);
                f.rect(
                    area,
                    R_SM,
                    TILE,
                    Some(if focus { f.theme.focus() } else { HAIR }),
                );
                self.fields[id].paint(
                    f,
                    Area(x + 9., y + 27., w - 18., 20.),
                    hint,
                    focus,
                    id == KEY,
                );
                y += 61.;
            }
            self.input
                .button(f, Area(x, y + 3., 94., 31.), SAVE, "Save", true);
            if self.page == Page::Models && !self.fields[BASE].text.trim().is_empty() {
                self.input.button(
                    f,
                    Area(x + 101., y + 3., 99., 31.),
                    DISCOVER,
                    "Discover",
                    false,
                );
            }
            let info = match self.page {
                Page::Voice => [
                    "Dictation runs locally using PipeWire and whisper-cli.",
                    "Ctrl+D starts or stops recording. Esc discards it.",
                    "Review your words before sending.",
                ],
                Page::Models => [
                    "Auto uses only this provider. Changing it clears the conversation.",
                    "Discover lists candidates. Check chat support before saving.",
                    "No model is installed or loaded automatically.",
                ],
                _ => [
                    "Sent to the selected provider with each chat request.",
                    "Keys and conversations stay in memory.",
                    "",
                ],
            };
            for (n, line) in info.iter().enumerate() {
                let yy = y + 59. + n as f32 * 22.;
                if yy < h - 31. {
                    f.label(line, x, yy, LABEL, w, DIM);
                }
            }
            return;
        }
        let rows: Vec<_> = match self.page {
            Page::Pick => {
                let mut options = vec![(
                    AUTO,
                    "Auto · match the task and recent speed".into(),
                    self.router.manual.is_none(),
                )];
                for (n, id) in self.settings.pool().into_iter().enumerate() {
                    options.push((
                        MODEL + n,
                        short(&id).to_owned(),
                        self.router.manual.as_ref() == Some(&id),
                    ))
                }
                options.push((MODELS, "Manage models…".into(), false));
                options
            }
            Page::Write => WRITING
                .iter()
                .enumerate()
                .map(|(n, p)| (WRITER + n, p.0.to_owned(), false))
                .collect(),
            Page::More => {
                let mut rows = vec![
                    (DICTATE, "Voice prompt   ·   Ctrl+D".into(), false),
                    (WRITE, "Writing tools".into(), false),
                    (SNAP, "Preview workspace".into(), false),
                    (MODELS, "Models and providers".into(), false),
                    (VOICE, "Voice typing".into(), false),
                    (PROFILE, "Personalization".into(), false),
                ];
                if self.can_copy && !self.chat.draft.text.is_empty() {
                    rows.push((COPY_DRAFT, "Copy draft".into(), false))
                }
                if !self.chat.turns.is_empty() {
                    rows.push((DELETE, "Clear conversation…".into(), false))
                }
                rows
            }
            Page::Confirm => vec![
                (CONFIRM, "Clear messages and draft".into(), false),
                (CHAT, "Keep conversation".into(), false),
            ],
            Page::Windows => self
                .window_list
                .iter()
                .enumerate()
                .map(|(n, (_, label))| (FOCUS + n, label.clone(), false))
                .collect(),
            _ => vec![],
        };
        let cap = ((h - 150.) / 38.).max(1.) as usize;
        self.paging(f, x, w, 50., rows.len(), cap);
        for (idx, (id, label, selected)) in rows
            .into_iter()
            .skip(self.offset * cap)
            .take(cap)
            .enumerate()
        {
            row(
                &mut self.input,
                f,
                Area(x, 97. + idx as f32 * 38., w, 36.),
                id,
                &label,
                selected,
            );
        }
    }
    fn paging(&mut self, f: &mut Frame, x: f32, w: f32, y: f32, total: usize, cap: usize) {
        self.offset = self.offset.min(total.saturating_sub(1) / cap);
        if self.offset > 0 {
            self.input
                .button(f, Area(x + w - 76., y, 34., 28.), BACK, "‹", false)
        }
        if (self.offset + 1) * cap < total {
            self.input
                .button(f, Area(x + w - 36., y, 34., 28.), NEXT, "›", false)
        }
    }
    pub(super) fn prompt_status(&self) -> (String, String) {
        let mut status = self.status.clone();
        let mut tag = String::new();
        if self.listening() {
            status = format!("{} · {} s", self.status, self.started.elapsed().as_secs())
        } else if !self.preedit.is_empty() {
            status = self.preedit.clone()
        } else if let Some(rule) = &self.chat().rule {
            tag = "Cancel edit".into();
            if status.is_empty() {
                status = rule.clone()
            }
        } else if status.is_empty() && !self.dictation_only && !self.chat.draft.text.is_empty() {
            let c = self.chat();
            let prompt = &c.draft.text;
            if matches!(harness::local(prompt), Ok(Some(_))) {
                status = "Local action · no model needed".into()
            } else if let Ok(d) = self.router.pick(
                &self.settings.pool(),
                prompt,
                false,
                c.turns
                    .iter()
                    .rev()
                    .find(|t| t.complete)
                    .map(|t| t.model.as_str()),
            ) {
                status = format!(
                    "{} · {} · {}",
                    self.settings.provider(),
                    short(&d.model),
                    d.reason
                )
            } else {
                status = "Choose a model in Auto for chat".into()
            }
        }
        if self.chat().scroll.is_some() {
            tag = "Latest".into()
        }
        (status, tag)
    }

    fn dictation_field(&mut self, f: &mut Frame, area: Area) {
        let Area(x, top, w, h) = area;
        let (status, _) = self.prompt_status();
        let cy = top + 32.;
        let populated = !self.chat.draft.text.trim().is_empty();
        let listening = self.listening();
        let busy = self.busy();
        let right = x + w - 31.;
        let limit = right
            - if listening || (!busy && populated) {
                76.
            } else {
                30.
            };
        let radius = R_XL + 4.;
        f.rect(
            area,
            radius,
            if self.opaque {
                TILE
            } else {
                WINDOW_GLAZE.lerp(TILE, 0.25)
            },
            Some(HAIR),
        );
        let start = x + 22.;
        if listening {
            self.meter(f, start, cy, limit - start);
        } else {
            let leading = CLOCK + 6.;
            self.chat.draft.paint_at(
                f,
                Area(start, cy - leading / 2., limit - start, leading),
                "Review your words…",
                self.input.focus == Action::Control(DRAFT) && !busy,
                false,
                CLOCK,
            );
        }
        if !busy {
            self.input.register(
                Area(start - 6., cy - 20., limit - start + 12., 40.),
                Action::Control(DRAFT),
            );
            self.glyph(
                f,
                DICTATE,
                if populated { right - 46. } else { right },
                cy,
                false,
            );
            if populated {
                self.glyph(f, INSERT, right, cy, true);
            }
        } else if listening {
            self.glyph(f, STOP, right - 46., cy, false);
            self.glyph(f, DICTATE, right, cy, true);
        } else {
            self.glyph(f, STOP, right, cy, true);
        }
        f.label(&status, x + 24., top + h - 20., LABEL, w - 48., DIM);
    }

    pub fn scroll(&mut self, lines: i32) {
        if self.page == Page::Chat {
            let max = self.max_scroll;
            let c = self.chat_mut();
            c.jump = None;
            let next = c
                .scroll
                .unwrap_or(max)
                .saturating_add_signed(lines as isize)
                .min(max);
            c.scroll = (next < max).then_some(next)
        }
    }
}
