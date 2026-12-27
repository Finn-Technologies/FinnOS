//! Preferences are per user. A saved keymap is separate from the
//! compositor's active keymap, so keep the layout test in this window.
mod catalog;
use super::search::{edits_text, Search};
use crate::brightness;
use crate::i18n::{normalized, Language};
pub(crate) use catalog::keyboard_summary;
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
    drawn: bool,
}

impl Picker {
    fn options(&self, snapshot: &Snapshot) -> Vec<Choice> {
        let term = normalized(self.query.text().trim());
        snapshot
            .options(self.field)
            .unwrap_or_default()
            .iter()
            .copied()
            .filter(|item| {
                term.is_empty()
                    || normalized(item.code).contains(&term)
                    || normalized(item.name).contains(&term)
                    || normalized(item.hint).contains(&term)
                    || normalized(self.labels.text(item.name)).contains(&term)
            })
            .collect()
    }

    fn choice(&self, snapshot: &Snapshot) -> Option<Choice> {
        let choice = self.selected?;
        let old = snapshot.code(self.field).ok()?;
        if old.is_some_and(|code| self.field.matches(code, choice.code)) {
            return None;
        }
        self.options(snapshot)
            .into_iter()
            .skip(self.offset)
            .take(COUNT)
            .find(|c| *c == choice)
    }

    fn reset_rows(&mut self) {
        self.offset = 0;
        self.selected = None;
        self.drawn = false;
    }

    fn step(&mut self, forward: bool, snapshot: &Snapshot) {
        if forward {
            if self.offset + COUNT >= self.options(snapshot).len() {
                return;
            }
            self.offset += COUNT;
        } else if self.offset > 0 {
            self.offset = self.offset.saturating_sub(COUNT);
        } else {
            return;
        }
        self.selected = None;
        self.drawn = false;
    }
}

pub struct Page {
    labels: Language,
    current: Option<Snapshot>,
    picker: Option<Picker>,
    pending: Option<Receiver<Result<Snapshot, String>>>,
    sample: Search,
    error: Option<String>,
    keyboard: brightness::Panel,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            labels: Language::default(),
            current: None,
            picker: None,
            pending: None,
            sample: Search::default(),
            error: None,
            keyboard: brightness::Panel::keyboard(),
        }
    }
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
                picker.reset_rows();
            }
        }
    }

    pub fn work_pending(&self) -> bool {
        self.pending.is_some() || self.keyboard.pending()
    }

    // A slow LED query must not disable typing, block a layout change
    // or display a save message on the preferences page.
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    fn keyboard_available(&self) -> bool {
        !self.keyboard.pending() && self.keyboard.available()
    }

    pub fn editing(&self) -> bool {
        self.picker.is_some() || self.keyboard.visible
    }

    pub fn leave(&mut self) {
        self.sample.clear();
        self.picker = None;
        self.keyboard.visible = false;
    }

    pub fn refresh(&mut self) {
        if !self.pending() {
            self.leave();
            self.current = None;
            self.keyboard.refresh();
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
        let changed = self.keyboard.poll();
        let Some(rx) = self.pending.as_ref() else {
            return changed;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return changed,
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
        if self.keyboard.visible {
            self.keyboard.activate(id, input);
            return;
        }
        if self.pending() {
            return;
        }
        if id == REFRESH {
            return self.refresh();
        }
        if id == brightness::OPEN && self.picker.is_none() && self.keyboard_available() {
            self.sample.clear();
            self.keyboard.activate(id, input);
            return;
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
                    picker.reset_rows();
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
                // Enter in the field may immediately follow the last
                // typed character. Row clicks require the new results
                // to have replaced the old hit targets first.
                FILTER | FIRST.. if id == FILTER || picker.drawn => {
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
                    drawn: false,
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
            picker.reset_rows();
            self.error = None;
        }
    }

    pub fn field(&mut self, control: usize) -> Option<&mut Search> {
        if self.pending() || self.keyboard.visible {
            return None;
        }
        match control {
            TEST if !self.editing() => Some(&mut self.sample),
            FILTER => Some(&mut self.picker.as_mut()?.query),
            _ => None,
        }
    }

    pub fn select_text(&mut self, control: usize, selection: finn_native::window::TextSelection) {
        if let Some(field) = self.field(control) {
            field.select(selection);
        }
    }

    #[cfg(test)]
    fn paste(&mut self, control: usize, text: &str) {
        self.paste_into(control, |field| field.paste(text));
    }

    pub fn paste_into(&mut self, control: usize, insert: impl FnOnce(&mut Search)) {
        if self.pending() || self.keyboard.visible {
            return;
        }
        match control {
            TEST if !self.editing() => insert(&mut self.sample),
            FILTER => self.edit_filter(insert),
            _ => {}
        }
    }

    pub fn key(&mut self, key: &Key, input: &mut Input) -> bool {
        if self.keyboard.visible {
            return matches!(key, Key::Named(k) if self.keyboard.key(*k, input));
        }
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
                Key::Named(NamedKey::Space) if !input.shortcut => {
                    if let Action::Control(id) = input.focus {
                        if (FIRST..FIRST + COUNT).contains(&id) {
                            self.activate(id, input);
                            return true;
                        }
                    }
                    return false;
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

    pub fn paint(&mut self, f: &mut Frame, input: &mut Input, left: f32, width: f32, busy: bool) {
        if self.keyboard.visible {
            self.keyboard
                .paint(f, input, left, width, busy, self.labels);
            return;
        }
        let x = left + SP_3;
        let w = width - SP_6;
        let blocked = busy || self.pending();
        if let Some(data) = self.current.as_ref() {
            if let Some(picker) = self.picker.as_mut() {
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
            if self.keyboard_available() {
                input.button(
                    f,
                    Area(x, 310., w * 2. / 3. - SP_2, 34.),
                    brightness::OPEN,
                    self.labels.text("Keyboard brightness"),
                    false,
                );
            }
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
    fn paint_choice(
        &self,
        f: &mut Frame,
        input: &mut Input,
        Area(x, y, width, height): Area,
        item: Choice,
        old: Option<&str>,
        id: Option<usize>,
    ) {
        let saved = old.is_some_and(|s| self.field.matches(s, item.code));
        let selected = !saved && self.selected == Some(item);
        let target = Area(x + 1., y + 1., width - 2., height - 2.);
        let action = id.map(Action::Control);
        if let Some(action) = action {
            input.register(target, action);
        }
        let ring = action
            .filter(|&a| input.focus == a)
            .map(|_| f.theme.focus_ring());
        let hover = action.and_then(|a| input.highlight(a));
        let fill = if saved {
            Some(TILE_ON)
        } else if selected {
            Some(WINDOW_SELECTION)
        } else {
            hover
        };
        if ring.is_some() || fill.is_some() {
            f.rect(target, R_NAV, fill.unwrap_or(SURFACE_HOVER), ring);
        }

        let title = self.labels.text(item.name);
        let center = y + height * 0.5;
        let left = x + 14.;
        let mut right = x + width - 14.;
        let uppercase = (self.field == Field::Layout).then(|| item.code.to_ascii_uppercase());
        if saved {
            f.rect(
                Area(right - 8., center - 4., 8., 8.),
                R_PILL,
                f.theme.focus_ring(),
                None,
            );
            right -= 8. + SP_2;
        }
        let detail = if saved {
            self.labels.text("Saved")
        } else if selected {
            self.labels.text("Selected")
        } else {
            uppercase.as_deref().unwrap_or(item.code)
        };
        if !detail.is_empty() {
            let len = f.measure(detail, LABEL_SM).ceil();
            right -= len;
            f.label(detail, right, center, LABEL_SM, len, MUTE);
            right -= SP_2;
        }

        // Match FinnOS's inline native name or keyboard sample. Wrap the
        // hint on narrow cards instead of letting it run into the code.
        let ink = if saved { ON } else { INK };
        let available = right - left;
        if item.hint.is_empty() || item.hint == title {
            f.label(title, left, center, BODY, available, ink);
            return;
        }
        let title_width = f.measure(title, BODY).ceil();
        let hint_width = f.measure(item.hint, LABEL).ceil();
        if title_width + SP_2 + hint_width <= available {
            f.label(title, left, center, BODY, title_width, ink);
            f.label(
                item.hint,
                left + title_width + SP_2,
                center,
                LABEL,
                hint_width,
                MUTE,
            );
        } else {
            f.label(title, left, center - 7., BODY, available, ink);
            f.label(item.hint, left, center + 8., LABEL, available, MUTE);
        }
    }

    fn paint(
        &mut self,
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
        if !self.drawn || blocked {
            // Enter can focus Save before the first filtered frame. Keep
            // that new focus, never the press on a previous selection.
            let focus_save =
                !blocked && input.focus == Action::Control(SAVE) && self.choice(data).is_some();
            input.forget_buttons(|id| (FIRST..FIRST + COUNT).contains(&id) || id == SAVE);
            if focus_save {
                input.focus = Action::Control(SAVE);
            }
        }
        self.drawn = !blocked;
        let count = options.len().saturating_sub(self.offset).min(COUNT);
        if count > 0 {
            f.card(Area(x, y + 68., w, 40. * count as f32), false);
        }
        for (n, &choice) in options.iter().skip(self.offset).take(COUNT).enumerate() {
            let top = y + 68. + 40. * n as f32;
            if n > 0 {
                f.rect(Area(x, top - 1., w, 1.), 0., HAIR, None);
            }
            self.paint_choice(
                f,
                input,
                Area(x, top, w, 40.),
                choice,
                old,
                (!blocked).then_some(FIRST + n),
            );
        }
        let hint = match self.field {
            Field::Language => "Applies to apps that follow your language.",
            Field::Layout => "A new layout starts with its standard variant.",
            Field::Variant => "Save checks the variant against the chosen layout.",
        };
        f.label(self.labels.text(hint), x, 303., LABEL, w, WINDOW_CAPTION);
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

    fn paint(page: &mut Page, width: u32, busy: bool) -> Input {
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(width, 480, 1., Theme::default()).unwrap();
        let mut input = Input::default();
        page.paint(&mut f, &mut input, 0., width as f32, busy);
        input
    }

    #[test]
    fn hidden_keyboard_backlight_never_opens_and_the_label_fits_on_compact_screens() {
        let mut page = Page::default();
        let mut input = paint(&mut page, 360, false);
        assert_eq!(input.hit(100., 324.), Action::None);
        page.activate(brightness::OPEN, &mut input);
        assert!(!page.editing());
        let mut renderer = Renderer::new().unwrap();
        for (language, scale) in [
            (Language::English, 1.),
            (Language::German, 1.25),
            (Language::Turkish, 2.),
        ] {
            let f = renderer
                .frame(
                    (360. * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            let button_width = (360. - SP_6) * 2. / 3. - SP_2;
            assert!(f.measure(language.text("Keyboard brightness"), BODY) < button_width - 24.);
        }
    }

    #[test]
    fn a_slow_light_probe_does_not_block_keyboard_preferences() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            keyboard: brightness::Panel::waiting_keyboard(),
            ..Page::default()
        };
        assert!(page.work_pending() && !page.pending());
        let mut input = paint(&mut page, 360, false);
        assert_eq!(input.hit(100., 324.), Action::None);
        assert_eq!(input.hit(150., 270.), Action::Control(TEST));
        assert_eq!(input.hit(116., 150.), Action::Control(OPEN + 1));
        page.activate(OPEN + 1, &mut input);
        assert!(page.editing());
        assert!(page.poll());
        assert!(!page.work_pending());
        assert!(page.editing());
    }

    #[test]
    fn unavailable_options_and_pending_selections_have_no_targets() {
        let mut page = Page {
            current: Some(catalog::fixture(false)),
            ..Page::default()
        };
        let mut i = paint(&mut page, 360, false);
        for id in 0..3 {
            assert_eq!(i.hit(120., 92. + 60. * id as f32), Action::None);
            page.activate(OPEN + id, &mut i);
            assert!(!page.editing());
        }
        assert_eq!(i.hit(150., 270.), Action::Control(TEST));
        page.current = Some(catalog::fixture(true));
        let i = paint(&mut page, 550, true);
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
        let mut i = paint(&mut page, 360, false);
        assert_eq!(i.hit(80., 150.), Action::Control(OPEN + 1));
        page.activate(OPEN + 1, &mut i);
        assert!(page.key(&Key::Named(NamedKey::PageDown), &mut i));
        assert_eq!(page.picker.as_ref().unwrap().offset, COUNT);
        assert!(page.key(&Key::Character("turk".into()), &mut i));
        assert_eq!(page.picker.as_ref().unwrap().offset, 0);
        assert_eq!(paint(&mut page, 360, false).hit(289., 372.), Action::None);
        page.activate(FILTER, &mut i);
        assert_eq!(i.focus, Action::Control(SAVE));
        assert_eq!(
            page.picker
                .as_ref()
                .unwrap()
                .selected
                .map(|c| (c.code, c.name)),
            Some(("tr", "Turkish"))
        );
        assert_eq!(
            paint(&mut page, 360, false).hit(289., 372.),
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
            paint(&mut page, 360, false).hit(289., 372.),
            Action::Control(SAVE)
        );
        page.set_language(Language::Turkish);
        let picker = page.picker.as_ref().unwrap();
        assert_eq!(picker.query.text(), "TÜRKISCH");
        assert_eq!(picker.selected, None);
        assert!(picker.options(page.current.as_ref().unwrap()).is_empty());
        assert_eq!(paint(&mut page, 360, false).hit(289., 372.), Action::None);
        page.activate(SAVE, &mut input);
        assert!(!page.pending());

        for term in ["Türkçe", "Turkish", "tr"] {
            page.activate(CLEAR_FILTER, &mut input);
            page.paste(FILTER, term);
            page.activate(FILTER, &mut input);
            assert_eq!(
                page.picker
                    .as_ref()
                    .unwrap()
                    .selected
                    .map(|c| (c.code, c.name)),
                Some(("tr", "Turkish"))
            );
        }
        // Locale-independent English search remains valid after a switch.
        page.activate(CLEAR_FILTER, &mut input);
        page.paste(FILTER, "Turkish");
        page.activate(FILTER, &mut input);
        page.set_language(Language::German);
        assert_eq!(
            paint(&mut page, 360, false).hit(289., 372.),
            Action::Control(SAVE)
        );
        assert_eq!(
            page.picker
                .as_ref()
                .unwrap()
                .selected
                .map(|c| (c.code, c.name)),
            Some(("tr", "Turkish"))
        );
    }

    #[test]
    fn native_language_names_and_keyboard_samples_match_in_catalog_order() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut input = Input::default();
        for (term, languages, layouts) in [
            ("français", "fr_FR.UTF-8", ""),
            ("日本語", "ja_JP.UTF-8", ""),
            ("русский", "ru_RU.UTF-8", ""),
            ("español", "es_ES.UTF-8", ""),
            ("türkçe", "tr_TR.UTF-8", ""),
            ("简体中文", "zh_CN.UTF-8", ""),
            ("العربية", "ar_SA.UTF-8", "ar"),
            ("हिन्दी", "hi_IN.UTF-8", ""),
            ("polski", "pl_PL.UTF-8", ""),
            ("qwertz", "", "de,ch"),
            ("AZERTY", "", "fr"),
            ("abnt2", "", "br"),
            ("йцукен", "", "ru,ua"),
            ("עברית", "", "il"),
            ("jis", "", "jp"),
            ("2-bulsik", "", "kr"),
            ("qwerty", "", "us,gb,es,it,pt,nl,se,no,dk,fi,ca,pl,tr"),
            ("zzmissing", "", ""),
        ] {
            for (field, expected) in [(OPEN, languages), (OPEN + 1, layouts)] {
                page.activate(field, &mut input);
                page.paste(FILTER, term);
                let matches = page
                    .picker
                    .as_ref()
                    .unwrap()
                    .options(page.current.as_ref().unwrap());
                let codes = matches.iter().map(|c| c.code).collect::<Vec<_>>().join(",");
                assert_eq!(codes, expected, "{term}");
                page.activate(CANCEL, &mut input);
            }
        }
    }

    #[test]
    fn changing_results_disarms_old_rows_but_enter_can_select_before_paint() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut input = Input::default();
        let mut renderer = Renderer::new().unwrap();
        let mut repaint = |page: &mut Page, input: &mut Input| {
            let mut frame = renderer.frame(450, 600, 1.25, Theme::default()).unwrap();
            input.chrome(&mut frame, 360.);
            page.paint(&mut frame, input, 0., 360., false);
        };
        page.activate(OPEN + 1, &mut input);
        repaint(&mut page, &mut input);
        assert_eq!(input.hit(150., 152.), Action::Control(FIRST));
        assert_eq!(input.hit(150., 172.), Action::None);
        for change in [NEXT, PREVIOUS, FILTER, CLEAR_FILTER] {
            input.pressed = Action::Control(FIRST);
            input.hover = input.pressed;
            input.focus = input.pressed;
            if change == FILTER {
                page.paste(FILTER, "AZERTY");
            } else {
                page.activate(change, &mut input);
            }
            page.activate(FIRST, &mut input);
            assert!(page.picker.as_ref().unwrap().selected.is_none());
            repaint(&mut page, &mut input);
            assert_eq!(input.pressed, Action::None);
            assert_eq!(input.hover, Action::None);
            assert_ne!(input.focus, Action::Control(FIRST));
        }

        input.focus = Action::Control(FIRST + 2);
        assert!(page.key(&Key::Named(NamedKey::Space), &mut input));
        let selected = |p: &Page| p.picker.as_ref().unwrap().selected.map(|item| item.code);
        assert_eq!(selected(&page), Some("de"));
        assert_eq!(input.focus, Action::Control(SAVE));
        repaint(&mut page, &mut input);
        input.pressed = Action::Control(SAVE);
        page.paste(FILTER, "azerty");
        page.activate(FILTER, &mut input);
        repaint(&mut page, &mut input);
        assert_eq!(input.pressed, Action::None);
        assert_eq!(input.focus, Action::Control(SAVE));
        assert_eq!(input.hit(150., 192.), Action::None);
        assert_eq!(selected(&page), Some("fr"));
        assert!(!page.pending());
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
            picker
                .options(page.current.as_ref().unwrap())
                .iter()
                .map(|c| (c.code, c.name))
                .collect::<Vec<_>>(),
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
