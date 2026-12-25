//! Preferences are per user. A saved keymap is separate from the
//! compositor's active keymap, so keep the layout test in this window.
mod catalog;
use super::search::Search;
use crate::i18n::{normalized, Language};
use catalog::{Choice, Field, Snapshot};
use finn_native::{
    tokens::*,
    window::{Action, Input, Key, NamedKey},
    Area, Frame,
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const FIELDS: [Field; 3] = [Field::Language, Field::Layout, Field::Variant];
pub const OPEN: usize = 110;
const REFRESH: usize = 113;
pub const MORE: usize = 114;
const TEST: usize = 115;
const CLEAR_TEST: usize = 116;
const FILTER: usize = 117;
const CLEAR_FILTER: usize = 118;
const CANCEL: usize = 119;
const PREVIOUS: usize = 120;
const NEXT: usize = 121;
const SAVE: usize = 122;
const FIRST: usize = 123;
const COUNT: usize = 4;

struct Picker {
    labels: Language,
    field: Field,
    query: Search,
    offset: usize,
    selected: Option<Choice>,
}

impl Picker {
    fn options(&self, snapshot: &Snapshot) -> Vec<Choice> {
        let term = normalized(self.query.text().trim());
        snapshot
            .options(self.field)
            .unwrap_or_default()
            .iter()
            .copied()
            .filter(|(code, name)| {
                term.is_empty()
                    || normalized(code).contains(&term)
                    || normalized(name).contains(&term)
                    || normalized(self.labels.text(name)).contains(&term)
            })
            .collect()
    }

    fn choice(&self, snapshot: &Snapshot) -> Option<Choice> {
        let choice = self.selected?;
        let old = snapshot.code(self.field).ok()?;
        if old.is_some_and(|code| self.field.matches(code, choice.0)) {
            return None;
        }
        self.options(snapshot)
            .into_iter()
            .skip(self.offset)
            .take(COUNT)
            .find(|c| *c == choice)
    }

    fn step(&mut self, forward: bool, snapshot: &Snapshot) {
        if forward {
            if self.offset + COUNT >= self.options(snapshot).len() {
                return;
            }
            self.offset += COUNT;
        } else {
            self.offset = self.offset.saturating_sub(COUNT);
        }
        self.selected = None;
    }
}

#[derive(Default)]
pub struct Page {
    labels: Language,
    current: Option<Snapshot>,
    picker: Option<Picker>,
    pending: Option<Receiver<Result<Snapshot, String>>>,
    sample: Search,
    error: Option<String>,
}

impl Page {
    pub fn set_language(&mut self, labels: Language) {
        self.labels = labels;
        if let (Some(picker), Some(data)) = (&mut self.picker, &self.current) {
            let previous = picker.options(data);
            picker.labels = labels;
            if previous != picker.options(data) {
                // A translated filter can expose an entirely different row
                // at the same position. Require a fresh choice before Save.
                picker.offset = 0;
                picker.selected = None;
            }
        }
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn editing(&self) -> bool {
        self.picker.is_some()
    }

    pub fn leave(&mut self) {
        self.sample.clear();
        self.picker = None;
    }

    pub fn refresh(&mut self) {
        if !self.pending() {
            self.leave();
            self.current = None;
            self.start(|| Ok(Snapshot::load()));
        }
    }

    fn start(&mut self, request: impl FnOnce() -> Result<Snapshot, String> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.error = None;
        std::thread::spawn(move || {
            let _ = tx.send(request());
        });
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = self.pending.as_ref() else {
            return false;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(_) => self.error = Some("Could not finish reading preferences".into()),
            Ok(Err(e)) => self.error = Some(e),
            Ok(Ok(data)) => {
                self.current = Some(data);
                self.leave();
            }
        }
        self.pending = None;
        true
    }

    pub fn activate(&mut self, id: usize, input: &mut Input) {
        if self.pending() {
            return;
        }
        if id == REFRESH {
            return self.refresh();
        }
        let Some(data) = self.current.as_ref() else {
            return;
        };
        if let Some(picker) = self.picker.as_mut() {
            self.error = None;
            match id {
                CANCEL => {
                    self.picker = None;
                    input.focus = Action::None;
                }
                CLEAR_FILTER => {
                    picker.query.clear();
                    picker.offset = 0;
                    picker.selected = None;
                    input.focus = Action::Control(FILTER);
                }
                PREVIOUS | NEXT => picker.step(id == NEXT, data),
                SAVE => {
                    if let Some(choice) = picker.choice(data) {
                        let old = data.clone();
                        let field = picker.field;
                        self.start(move || old.save(field, choice));
                    }
                }
                FILTER | FIRST.. => {
                    let index = if id == FILTER { 0 } else { id - FIRST };
                    if index < COUNT {
                        picker.selected = picker.options(data).get(picker.offset + index).copied();
                        if picker.choice(data).is_some() {
                            input.focus = Action::Control(SAVE);
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        if id == CLEAR_TEST {
            self.sample.clear();
            input.focus = Action::Control(TEST);
        } else if let Some(field) = id.checked_sub(OPEN).and_then(|n| FIELDS.get(n)).copied() {
            if data.options(field).is_ok() {
                self.sample.clear();
                self.error = None;
                self.picker = Some(Picker {
                    labels: self.labels,
                    field,
                    query: Search::default(),
                    offset: 0,
                    selected: None,
                });
                input.focus = Action::Control(FILTER);
            }
        }
    }

    fn edit_filter(&mut self, edit: impl FnOnce(&mut Search)) {
        let Some(picker) = self.picker.as_mut() else {
            return;
        };
        let old = picker.query.text().to_owned();
        edit(&mut picker.query);
        if picker.query.text() != old {
            picker.offset = 0;
            picker.selected = None;
            self.error = None;
        }
    }

    pub fn select_text(&mut self, control: usize, selection: finn_native::window::TextSelection) {
        if self.pending() {
            return;
        }
        match control {
            TEST if !self.editing() => self.sample.select(selection),
            FILTER => {
                if let Some(picker) = self.picker.as_mut() {
                    picker.query.select(selection);
                }
            }
            _ => {}
        }
    }

    pub fn paste(&mut self, control: usize, text: &str) {
        if self.pending() {
            return;
        }
        match control {
            TEST if !self.editing() => self.sample.paste(text),
            FILTER => self.edit_filter(|query| query.paste(text)),
            _ => {}
        }
    }

    pub fn key(&mut self, key: &Key, input: &mut Input) -> bool {
        if self.pending() {
            return false;
        }
        if *key == Key::Named(NamedKey::F5) {
            self.refresh();
            return true;
        }
        if self.editing() {
            match key {
                Key::Named(NamedKey::Escape) => self.activate(CANCEL, input),
                Key::Named(NamedKey::PageDown) => self.activate(NEXT, input),
                Key::Named(NamedKey::PageUp) => self.activate(PREVIOUS, input),
                _ if input.focus == Action::Control(FILTER) && edits_text(key) => {
                    self.edit_filter(|query| query.edit(key, input));
                }
                _ => return false,
            }
            return true;
        }
        if input.focus == Action::Control(TEST) && edits_text(key) {
            self.sample.edit(key, input);
            return true;
        }
        false
    }

    pub fn paint(&self, f: &mut Frame, input: &mut Input, left: f32, width: f32, busy: bool) {
        let x = left + SP_3;
        let w = width - SP_6;
        let blocked = busy || self.pending();
        if let Some(data) = self.current.as_ref() {
            if let Some(picker) = self.picker.as_ref() {
                picker.paint(data, f, input, Area(x, 64., w, 327.), blocked);
            } else {
                for (n, field) in FIELDS.into_iter().enumerate() {
                    let y = 64. + 60. * n as f32;
                    let capability = data.options(field);
                    row(
                        f,
                        input,
                        Area(x, y, w, 54.),
                        (!blocked && capability.is_ok()).then_some(OPEN + n),
                        false,
                    );
                    f.label(
                        self.labels.text(field.title()),
                        x + SP_3,
                        y + 16.,
                        LABEL,
                        w - SP_6,
                        WINDOW_CAPTION,
                    );
                    f.label(
                        &data.label(field, self.labels),
                        x + SP_3,
                        y + 37.,
                        BODY,
                        w - 44.,
                        WINDOW_INK,
                    );
                    match capability {
                        Ok(_) => {
                            f.label("›", x + w - 23., y + 27., SECTION, 20., WINDOW_CAPTION);
                        }
                        Err(msg) if data.code(field).is_ok() => {
                            let start = (f.measure(self.labels.text(field.title()), LABEL) + 24.)
                                .max(w * 0.38);
                            f.label(
                                self.labels.text(msg),
                                x + start,
                                y + 16.,
                                LABEL,
                                w - start - SP_3,
                                WINDOW_CAPTION,
                            );
                        }
                        _ => {}
                    }
                }
                if !blocked {
                    self.sample.field(
                        f,
                        input,
                        Area(x, 254., w, 34.),
                        (TEST, CLEAR_TEST),
                        self.labels.text("Type to test the active keyboard"),
                        false,
                    );
                }
            }
        }
        if !self.editing() && !blocked {
            input.button(
                f,
                Area(x + w * 2. / 3., 310., w / 3., 34.),
                REFRESH,
                self.labels.text("Refresh"),
                false,
            );
            input.button(
                f,
                Area(x, 355., w, 36.),
                MORE,
                self.labels.text("Open full language settings"),
                false,
            );
        } else if self.editing() && self.error.is_some() && !blocked {
            input.button(
                f,
                Area(x, 434., w, 32.),
                REFRESH,
                self.labels.text("Refresh"),
                false,
            );
        }
        let message = if self.pending() {
            if self.current.is_some() {
                "Checking and saving…"
            } else {
                "Reading preferences…"
            }
        } else if let Some(error) = &self.error {
            error.as_str()
        } else if !self.editing() {
            "Saved preferences can differ from active input."
        } else {
            ""
        };
        f.label(
            self.labels.text(message),
            x,
            416.,
            LABEL,
            w,
            if self.error.is_some() {
                DANGER
            } else {
                WINDOW_CAPTION
            },
        );
    }
}

fn edits_text(key: &Key) -> bool {
    matches!(
        key,
        Key::Character(_)
            | Key::Named(
                NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::Space
                    | NamedKey::Home
                    | NamedKey::End
                    | NamedKey::Backspace
                    | NamedKey::Delete
            )
    )
}

fn row(f: &mut Frame, input: &mut Input, area: Area, id: Option<usize>, selected: bool) {
    f.card(area, false);
    if let Some(id) = id {
        let action = Action::Control(id);
        input.register(area, action);
        let focus = (input.focus == action).then_some(f.theme.focus());
        if let Some(fill) = input
            .highlight(action)
            .or(selected.then_some(WINDOW_SELECTION))
            .or(focus.map(|_| SURFACE_HOVER))
        {
            f.rect(area, R_NAV, fill, focus);
        }
    }
}

impl Picker {
    fn paint(
        &self,
        data: &Snapshot,
        f: &mut Frame,
        input: &mut Input,
        Area(x, y, w, _): Area,
        blocked: bool,
    ) {
        f.label(
            self.labels.text(self.field.title()),
            x,
            y + 10.,
            BODY,
            w,
            WINDOW_INK,
        );
        if !blocked {
            self.query.field(
                f,
                input,
                Area(x, y + 28., w, 30.),
                (FILTER, CLEAR_FILTER),
                self.labels.text("Filter by name or code"),
                true,
            );
        }
        let options = self.options(data);
        let old = data.code(self.field).ok().flatten();
        if options.is_empty() {
            f.label(
                self.labels.text("No matches"),
                x,
                161.,
                BODY,
                w,
                WINDOW_CAPTION,
            );
        }
        for (n, choice) in options.iter().skip(self.offset).take(COUNT).enumerate() {
            let &(code, name) = choice;
            let top = y + 68. + 39. * n as f32;
            let current = old.is_some_and(|s| self.field.matches(s, code));
            let chosen = self.selected == Some(*choice);
            row(
                f,
                input,
                Area(x, top, w, 35.),
                (!blocked).then_some(FIRST + n),
                chosen,
            );
            let detail = if current {
                self.labels.text("Saved")
            } else if chosen {
                self.labels.text("Selected")
            } else {
                code
            };
            let len = f.measure(detail, LABEL).ceil();
            f.label(
                self.labels.text(name),
                x + SP_3,
                top + 17.,
                BODY,
                w - len - 36.,
                WINDOW_INK,
            );
            f.label(
                detail,
                x + w - len - SP_3,
                top + 17.,
                LABEL,
                len,
                WINDOW_CAPTION,
            );
        }
        let hint = match self.field {
            Field::Language => "Applies to apps that follow your language.",
            Field::Layout => "A new layout starts with its standard variant.",
            Field::Variant => "Save checks the variant against the chosen layout.",
        };
        f.label(self.labels.text(hint), x, 300., LABEL, w, WINDOW_CAPTION);
        if blocked {
            return;
        }
        let cell = (w - 8.) / 2.;
        if self.offset > 0 {
            input.button(
                f,
                Area(x, 314., cell, 32.),
                PREVIOUS,
                self.labels.text("Previous"),
                false,
            );
        }
        if self.offset + COUNT < options.len() {
            input.button(
                f,
                Area(x + cell + 8., 314., cell, 32.),
                NEXT,
                self.labels.text("Next"),
                false,
            );
        }
        input.button(
            f,
            Area(x, 355., cell, 36.),
            CANCEL,
            self.labels.text("Cancel"),
            false,
        );
        if self.choice(data).is_some() {
            input.button(
                f,
                Area(x + cell + 8., 355., cell, 36.),
                SAVE,
                self.labels.text("Save"),
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    fn paint(page: &Page, width: u32, busy: bool) -> Input {
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(width, 480, 1., Theme::default()).unwrap();
        let mut input = Input::default();
        page.paint(&mut f, &mut input, 0., width as f32, busy);
        input
    }

    #[test]
    fn unavailable_options_and_pending_selections_have_no_targets() {
        let mut page = Page {
            current: Some(catalog::fixture(false)),
            ..Page::default()
        };
        let mut i = paint(&page, 360, false);
        for id in 0..3 {
            assert_eq!(i.hit(120., 92. + 60. * id as f32), Action::None);
            page.activate(OPEN + id, &mut i);
            assert!(!page.editing());
        }
        assert_eq!(i.hit(150., 270.), Action::Control(TEST));
        page.current = Some(catalog::fixture(true));
        let i = paint(&page, 550, true);
        for y in [92., 152., 212., 270., 327., 370.] {
            assert_eq!(i.hit(490., y), Action::None);
        }
    }

    #[test]
    fn filter_select_and_cancel_never_save_or_reuse_hidden_choices() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut i = paint(&page, 360, false);
        assert_eq!(i.hit(80., 150.), Action::Control(OPEN + 1));
        page.activate(OPEN + 1, &mut i);
        assert!(page.key(&Key::Named(NamedKey::PageDown), &mut i));
        assert_eq!(page.picker.as_ref().unwrap().offset, COUNT);
        assert!(page.key(&Key::Character("turk".into()), &mut i));
        assert_eq!(page.picker.as_ref().unwrap().offset, 0);
        assert_eq!(paint(&page, 360, false).hit(289., 372.), Action::None);
        page.activate(FILTER, &mut i);
        assert_eq!(i.focus, Action::Control(SAVE));
        assert_eq!(
            page.picker.as_ref().unwrap().selected,
            Some(("tr", "Turkish"))
        );
        assert_eq!(
            paint(&page, 360, false).hit(289., 372.),
            Action::Control(SAVE)
        );
        page.activate(CLEAR_FILTER, &mut i);
        page.activate(SAVE, &mut i);
        assert!(!page.pending());
        assert!(page.key(&Key::Named(NamedKey::Escape), &mut i));
        assert!(!page.editing());
    }

    #[test]
    fn a_changed_translation_invalidates_only_a_changed_result_list() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut input = Input::default();
        page.set_language(Language::German);
        page.activate(OPEN + 1, &mut input);
        page.paste(FILTER, "TÜRKISCH");
        page.activate(FILTER, &mut input);
        assert_eq!(
            paint(&page, 360, false).hit(289., 372.),
            Action::Control(SAVE)
        );
        page.set_language(Language::Turkish);
        let picker = page.picker.as_ref().unwrap();
        assert_eq!(picker.query.text(), "TÜRKISCH");
        assert_eq!(picker.selected, None);
        assert!(picker.options(page.current.as_ref().unwrap()).is_empty());
        assert_eq!(paint(&page, 360, false).hit(289., 372.), Action::None);
        page.activate(SAVE, &mut input);
        assert!(!page.pending());

        for term in ["Türkçe", "Turkish", "tr"] {
            page.activate(CLEAR_FILTER, &mut input);
            page.paste(FILTER, term);
            page.activate(FILTER, &mut input);
            assert_eq!(
                page.picker.as_ref().unwrap().selected,
                Some(("tr", "Turkish"))
            );
        }
        // Locale-independent English search remains valid after a switch.
        page.activate(CLEAR_FILTER, &mut input);
        page.paste(FILTER, "Turkish");
        page.activate(FILTER, &mut input);
        page.set_language(Language::German);
        assert_eq!(
            paint(&page, 360, false).hit(289., 372.),
            Action::Control(SAVE)
        );
        assert_eq!(
            page.picker.as_ref().unwrap().selected,
            Some(("tr", "Turkish"))
        );
    }

    #[test]
    fn paste_is_confined_to_the_active_language_field() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut input = Input::default();
        page.paste(TEST, "café");
        assert_eq!(page.sample.text(), "café");
        page.activate(OPEN + 1, &mut input);
        page.activate(NEXT, &mut input);
        page.paste(TEST, "unrelated");
        page.paste(FILTER, "germ");
        assert!(page.sample.text().is_empty());
        let picker = page.picker.as_ref().unwrap();
        assert_eq!(picker.offset, 0);
        assert_eq!(
            picker.options(page.current.as_ref().unwrap()),
            [("de", "German")]
        );
        assert!(!page.pending());
    }

    #[test]
    fn layout_sample_is_local_and_discarded_on_leave() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut i = Input::default();
        i.focus = Action::Control(TEST);
        assert!(page.key(&Key::Character("çğı".into()), &mut i));
        assert_eq!(page.sample.text(), "çğı");
        page.leave();
        assert_eq!(page.sample.text(), "");
        assert!(!page.pending());
    }
}
