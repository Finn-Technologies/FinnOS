//! Same two glass surfaces as Rust Search. Direct activation of an installed
//! tile goes through the session broker. Merely editing a prompt stays local.
use super::*;
use resvg::usvg;
use std::collections::HashMap;
use tiny_skia::{Pixmap, Transform};

const OPEN: usize = 5000;
const PILL_H: f32 = 44.;
const GAP: f32 = 15.;
const CARD_H: f32 = 228.;
const PILL_W: f32 = 300.;
const CARD_W: f32 = 350.;
const LAUNCHERS: [(&str, &str, &[u8]); 5] = [
    (
        "files",
        "Files",
        include_bytes!("../../../../assets/icons/apps/files.svg"),
    ),
    (
        "terminal",
        "Terminal",
        include_bytes!("../../../../assets/icons/apps/terminal.svg"),
    ),
    (
        "settings",
        "Settings",
        include_bytes!("../../../../assets/icons/apps/settings-app.svg"),
    ),
    (
        "notes",
        "Notes",
        include_bytes!("../../../../assets/icons/apps/notes.svg"),
    ),
    (
        "calculator",
        "Calculator",
        include_bytes!("../../../../assets/icons/apps/calculator.svg"),
    ),
];

macro_rules! icon {
    ($s:literal) => {
        include_bytes!(concat!("../../../../assets/icons/shell/", $s, ".svg"))
    };
}

fn source(id: usize) -> &'static [u8] {
    if let Some((_, _, svg)) = id.checked_sub(OPEN).and_then(|i| LAUNCHERS.get(i)) {
        return svg;
    }
    match id {
        MORE => icon!("search-01"),
        WRITE => icon!("edit-01"),
        DICTATE => icon!("volume-02"),
        SNAP => icon!("desktop"),
        MODELS | PICK => icon!("sliders"),
        PROFILE => icon!("user"),
        UNSET => icon!("ds-close"),
        SEND => icon!("ds-ask"),
        WRITER => icon!("ds-proofread"),
        n if n == WRITER + 1 => icon!("ds-rewrite"),
        n if n == WRITER + 4 => icon!("ds-concise"),
        n if n == WRITER + 5 => icon!("ds-summary"),
        n if n == WRITER + 9 => icon!("ds-translate"),
        _ => icon!("ds-ask"),
    }
}

#[derive(Default)]
pub(super) struct Search {
    installed: Vec<usize>,
    icons: HashMap<(usize, u32, bool), Option<Pixmap>>,
    rows: Vec<Vec<usize>>,
}

impl Search {
    pub(super) fn catalogue(&mut self, installed: Vec<String>) {
        self.installed = LAUNCHERS
            .iter()
            .enumerate()
            .filter(|(_, (id, _, _))| installed.iter().any(|a| a == id))
            .map(|(i, _)| OPEN + i)
            .collect();
    }
    pub(super) fn launch(&self, id: usize) -> Option<harness::Card> {
        self.installed
            .contains(&id)
            .then(|| harness::Card::Open(LAUNCHERS[id - OPEN].0.into()))
    }

    fn raster(id: usize, px: u32, theme: finn_native::Theme) -> Option<Pixmap> {
        let svg = usvg::Tree::from_data(source(id), &usvg::Options::default()).ok()?;
        let mut pm = Pixmap::new(px, px)?;
        let scale = px as f32 / svg.size().width().max(svg.size().height());
        resvg::render(&svg, Transform::from_scale(scale, scale), &mut pm.as_mut());
        if id < OPEN {
            let ink = theme
                .color(if (WRITER..MODEL).contains(&id) {
                    FILL
                } else {
                    INK
                })
                .to_color_u8();
            for pix in pm.pixels_mut() {
                *pix =
                    tiny_skia::ColorU8::from_rgba(ink.red(), ink.green(), ink.blue(), pix.alpha())
                        .premultiply();
            }
        }
        Some(pm)
    }

    fn icon(&mut self, f: &mut Frame, id: usize, x: f32, y: f32, size: f32, scale: f32) {
        let px = (size * scale).round() as u32;
        let image = self.icons.entry((id, px, f.theme.dark)).or_insert_with(|| {
            let pm = Self::raster(id, px, f.theme);
            if pm.is_none() {
                eprintln!("Missing Search artwork for control {id}");
            }
            pm
        });
        if let Some(pm) = image {
            f.pixels.draw_pixmap(
                ((x - size / 2.) * scale).round() as i32,
                ((y - size / 2.) * scale).round() as i32,
                pm.as_ref(),
                &Default::default(),
                Transform::identity(),
                None,
            );
        }
    }

    pub(super) fn navigate(&self, focus: Action, key: &Key) -> Option<Action> {
        let Action::Control(id) = focus else {
            return None;
        };
        let (r, c) = self
            .rows
            .iter()
            .enumerate()
            .find_map(|(i, row)| row.iter().position(|v| *v == id).map(|j| (i, j)))?;
        let row = &self.rows[r];
        let to = match key {
            Key::Named(NamedKey::ArrowDown) => {
                let next = &self.rows[(r + 1) % self.rows.len()];
                next[c * next.len() / row.len()]
            }
            Key::Named(NamedKey::ArrowUp) => {
                let prev = &self.rows[(r + self.rows.len() - 1) % self.rows.len()];
                prev[c * prev.len() / row.len()]
            }
            Key::Named(NamedKey::ArrowLeft) if r > 0 => row[(c + row.len() - 1) % row.len()],
            Key::Named(NamedKey::ArrowRight) if r > 0 => row[(c + 1) % row.len()],
            _ => return None,
        };
        Some(Action::Control(to))
    }
}

impl App {
    pub fn searching(&self) -> bool {
        self.compact() && !self.dictation_only
    }
    pub fn search_height(&self) -> u32 {
        (self.pill_height() + GAP + CARD_H) as u32
    }
    fn pill_height(&self) -> f32 {
        if self.wraps || self.chat.draft.text.contains('\n') {
            PILL_H + 2. * (SECTION + 6.)
        } else {
            PILL_H
        }
    }

    pub fn search_bounds(&self, w: f32, h: f32) -> [Area; 2] {
        let cw = w.min(CARD_W);
        let pw = PILL_W.min(w);
        let ph = self.pill_height();
        let top = ((h - self.search_height() as f32) / 2.).max(0.).round();
        [
            Area(((w - pw) / 2.).round(), top, pw, ph),
            Area(((w - cw) / 2.).round(), top + ph + GAP, cw, CARD_H),
        ]
    }

    fn hot(&mut self, f: &mut Frame, id: usize, a: Area, current: bool) {
        let action = Action::Control(id);
        self.input.register(a, action);
        let focus = self.input.focus == action;
        let hover = self.input.highlight(action);
        if current || focus || hover.is_some() {
            f.rect(
                a,
                R_MD,
                if current || focus {
                    TILE_ON
                } else {
                    hover.unwrap_or(SURFACE_HOVER)
                },
                (focus || current).then(|| f.theme.focus().scale_alpha(0.35)),
            );
        }
    }

    pub(super) fn search_menu(&mut self, f: &mut Frame, w: f32, h: f32) {
        let [pill, card] = self.search_bounds(w, h);
        let Area(x, y, pw, ph) = pill;
        let Area(l, t, cw, _) = card;
        let scale = f.pixels.width() as f32 / w;
        self.begin_capsule(pill);
        self.input.register(card, Action::Drag);
        let base = if self.opaque { GLASS } else { NOTIF_GLASS };
        for (area, r) in [(pill, PILL_H / 2.), (card, R_LG)] {
            f.rect(area, r, base, None);
            f.rect(
                Area(area.0 + 0.5, area.1 + 0.5, area.2 - 1., area.3 - 1.),
                r - 0.5,
                WINDOW_GLAZE.scale_alpha(0.38),
                Some(if f.theme.dark {
                    HAIR
                } else {
                    FILL.scale_alpha(0.7)
                }),
            );
        }
        let busy = self.busy();
        let empty = self.chat.draft.text.is_empty();
        let cy = y + PILL_H / 2.;
        self.search.rows.clear();
        if !busy {
            self.input.register(
                Area(x + 36., y + 3., pw - 42., ph - 6.),
                Action::Control(DRAFT),
            );
            self.search.rows.push(vec![DRAFT]);
            self.hot(f, MORE, Area(x + 6., y + 6., 32., 32.), false);
        }
        self.search.icon(f, MORE, x + 22., cy, 20., scale);
        if self.listening() {
            self.meter(f, x + 44., cy, pw - 144.);
        } else {
            let width = pw - if busy { 94. } else { 56. };
            let focus = !busy && self.input.focus == Action::Control(DRAFT);
            self.chat.draft.paint_at(
                f,
                Area(x + 41., y + 11., width, ph - 22.),
                "Ask DeepSystem",
                focus,
                false,
                SECTION,
            );
        }
        if busy {
            if self.listening() {
                self.glyph(f, STOP, x + pw - 68., cy, false);
                self.glyph(f, DICTATE, x + pw - 23., cy, true);
            } else {
                self.glyph(f, STOP, x + pw - 23., cy, true);
            }
        }
        if busy
            || !self.status.is_empty()
            || !self.preedit.is_empty()
            || self.chat.rule.is_some()
            || !empty
        {
            self.search_results(f, card, scale);
            return;
        }
        let installed = !self.search.installed.is_empty();
        let tiles = if installed {
            self.search.installed.clone()
        } else {
            vec![WRITER + 1, WRITER, WRITER + 5, WRITER + 9, WRITER + 4]
        };
        f.label(
            if installed {
                "Recommendations"
            } else {
                "Writing tools"
            },
            l + 15.,
            t + 21.,
            BODY,
            cw - 130.,
            DIM,
        );
        self.search_picker(f, card);
        let step = (cw - 24.) / tiles.len() as f32;
        for (idx, &id) in tiles.iter().enumerate() {
            let cx = l + 12. + step * (idx as f32 + 0.5);
            let cy = t + 60.;
            self.hot(f, id, Area(cx - step / 2., cy - 22., step, 62.), false);
            let name = if installed {
                self.search.icon(f, id, cx, cy, 34., scale);
                LAUNCHERS[id - OPEN].1
            } else {
                let tone = [
                    ACCENT,
                    SUCCESS,
                    ON.lerp(ACCENT, 0.65),
                    ACCENT.lerp(SUCCESS, 0.56),
                    WARNING,
                ][idx];
                f.rect(Area(cx - 15., cy - 15., 30., 30.), R_MD, tone, None);
                self.search.icon(f, id, cx, cy, 18., scale);
                WRITING[id - WRITER].0
            };
            let size = if f.measure(name, LABEL) > step - 2. {
                LABEL_SM
            } else {
                LABEL
            };
            let len = f.measure(name, size).min(step - 2.);
            f.label(name, cx - len / 2., cy + 29., size, len + 1., INK);
        }
        self.search.rows.push(tiles);
        f.label("Quick actions", l + 15., t + 118., BODY, cw - 30., DIM);
        self.search_actions(f, card, scale, if installed { WRITE } else { PROFILE });
    }

    fn search_picker(&mut self, f: &mut Frame, card: Area) {
        let label = self.router.manual.as_deref().map(short).unwrap_or("Auto");
        let width = (f.measure(label, BODY) + 36.).min(128.);
        self.picker(f, card.0 + card.2 - width - 5., card.1 + 21., 128.);
    }

    fn search_actions(&mut self, f: &mut Frame, card: Area, scale: f32, first: usize) {
        let Area(l, t, w, _) = card;
        let actions = [
            (
                first,
                if first == WRITE {
                    "Writing tools"
                } else {
                    "Personalize"
                },
            ),
            (DICTATE, "Voice prompt"),
            (SNAP, "Workspace"),
            (MODELS, "Models"),
        ];
        let step = (w - 20.) / 2.;
        for (i, (id, name)) in actions.into_iter().enumerate() {
            let x = l + 10. + step * (i % 2) as f32;
            let y = t + 155. + 42. * (i / 2) as f32;
            self.hot(f, id, Area(x, y - 19., step - 2., 38.), false);
            f.rect(
                Area(x + 5., y - 14., 28., 28.),
                R_SM,
                WINDOW_SELECTION,
                None,
            );
            if id == DICTATE {
                for (i, v) in [5., 10., 16., 9., 5.].into_iter().enumerate() {
                    f.rect(
                        Area(x + 12. + i as f32 * 3.1, y - v / 2., 1.8, v),
                        1.,
                        INK,
                        None,
                    );
                }
            } else {
                self.search.icon(f, id, x + 19., y, 17., scale);
            }
            f.label(name, x + 41., y, BODY, step - 46., INK);
        }
        for pair in actions.chunks(2) {
            self.search.rows.push(pair.iter().map(|a| a.0).collect());
        }
    }

    fn search_results(&mut self, f: &mut Frame, card: Area, scale: f32) {
        let Area(x, t, w, _) = card;
        let busy = self.busy();
        let prompt = self.chat.draft.text.trim().to_owned();
        let rule = self.chat.rule.as_deref();
        let local = if rule.is_none() {
            harness::local(&prompt).ok().flatten()
        } else {
            None
        };
        let mut main = "Ask DeepSystem".to_owned();
        let mut detail = if let Some(action) = local {
            if let Local::Calc(expr) = action {
                main = harness::calc(&expr).unwrap_or_else(|_| "Calculate".into());
            } else {
                main = "On-device action".into()
            }
            "On device".into()
        } else if let Some(instruction) = rule {
            main = WRITING
                .iter()
                .find(|(_, desc)| *desc == instruction)
                .map_or("Edit", |v| v.0)
                .into();
            instruction.to_owned()
        } else if let Ok(d) = self
            .router
            .pick(&self.settings.pool(), &prompt, false, None)
        {
            format!("{} · {}", short(&d.model), d.reason)
        } else {
            "Choose a model to start chatting".into()
        };
        if !self.status.is_empty() {
            detail = self.status.clone()
        }
        if !self.preedit.is_empty() {
            detail = self.preedit.clone()
        }
        if busy {
            f.label(
                if self.listening() {
                    "Voice prompt"
                } else {
                    "DeepSystem"
                },
                x + 16.,
                t + 23.,
                SECTION,
                w - 32.,
                INK,
            );
            f.label(&detail, x + 16., t + 59., BODY, w - 32., DIM);
            if self.listening() {
                f.label(
                    &format!("{} s · Ctrl+D to finish", self.started.elapsed().as_secs()),
                    x + 16.,
                    t + 92.,
                    BODY,
                    w - 32.,
                    DIM,
                );
            }
            return;
        }
        f.label("DeepSystem", x + 15., t + 21., BODY, w - 160., DIM);
        self.search_picker(f, card);
        let can_send = !prompt.is_empty();
        let focused = self.input.focus == Action::Control(DRAFT);
        if can_send {
            self.hot(f, SEND, Area(x + 10., t + 43., w - 20., 56.), focused);
            self.search.rows.push(vec![SEND]);
            self.search.icon(f, SEND, x + 35., t + 71., 22., scale);
            f.label(&main, x + 57., t + 61., BODY, w - 110., INK);
            f.label(&detail, x + 57., t + 81., LABEL, w - 106., DIM);
            let tx = x + w - 35.;
            let ty = t + 71.;
            f.rect(
                Area(tx - 12., ty - 12., 24., 24.),
                R_LG,
                f.theme.focus(),
                None,
            );
            f.rect(Area(tx - 0.8, ty - 5., 1.6, 11.), 0.8, FILL, None);
            for k in 0..=8 {
                let d = k as f32 * 0.5;
                for dx in [-d, d] {
                    f.rect(Area(tx + dx - 0.8, ty - 6. + d, 1.6, 1.6), 0.8, FILL, None);
                }
            }
        } else {
            f.label(&main, x + 16., t + 59., BODY, w - 32., INK);
            f.label(&detail, x + 16., t + 82., LABEL, w - 32., DIM);
        }
        let q = prompt.to_lowercase();
        let matches: Vec<_> = self
            .search
            .installed
            .iter()
            .copied()
            .filter(|id| {
                !q.is_empty()
                    && LAUNCHERS[id - OPEN]
                        .1
                        .to_lowercase()
                        .starts_with(q.strip_prefix("open ").unwrap_or(&q))
            })
            .take(2)
            .collect();
        if self.chat.rule.is_some() || !matches.is_empty() {
            let rows = if self.chat.rule.is_some() {
                vec![UNSET]
            } else {
                matches
            };
            for (i, id) in rows.into_iter().enumerate() {
                let y = t + 133. + 48. * i as f32;
                self.hot(f, id, Area(x + 10., y - 21., w - 20., 42.), false);
                let name = if id == UNSET {
                    "Cancel edit".into()
                } else {
                    format!("Open {}", LAUNCHERS[id - OPEN].1)
                };
                self.search.icon(f, id, x + 35., y, 23., scale);
                f.label(&name, x + 57., y, BODY, w - 80., INK);
                self.search.rows.push(vec![id]);
            }
        } else {
            f.label("Quick actions", x + 15., t + 120., BODY, w - 30., DIM);
            self.search_actions(f, card, scale, WRITE);
        }
    }
}
