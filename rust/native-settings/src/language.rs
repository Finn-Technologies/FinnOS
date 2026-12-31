//! Preferences are per user. A saved keymap is separate from the
//! compositor's active keymap, so keep the layout test in this window.
mod catalog;
use super::search::{edits_text, Search};
use crate::brightness;
use crate::choice_list::{ChoiceList, PAGE};
use crate::i18n::{matches_label, normalized, Language};
pub(crate) use catalog::keyboard_summary;
use catalog::{Choice, Field, KeyboardChange, Snapshot};
use finn_native::{
    preferences::language::{Keyboard, Locale},
    tokens::*,
    window::{Action, Input, Key, NamedKey},
    Area, Frame,
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const FIELDS: [Field; 3] = [Field::Language, Field::Layout, Field::Variant];
pub const OPEN: usize = 110;
const REFRESH: usize = 113;
pub const MORE: usize = 114;
pub(super) const TEST: usize = 115;
const CLEAR_TEST: usize = 116;
const FILTER: usize = 117;
const CLEAR_FILTER: usize = 118;
const CANCEL: usize = 119;
const PREVIOUS: usize = 120;
const NEXT: usize = 121;
const SAVE: usize = 122;
const FIRST: usize = 123;
const LIST_TOP: f32 = 132.;

pub(super) const SAMPLE_HINT: &str = "Type to test the active keyboard";

pub(super) fn editor_for(caption: &str) -> Option<usize> {
    let title = match caption {
        SAMPLE_HINT => return Some(TEST),
        "System language" => Field::Language.title(),
        _ => caption,
    };
    FIELDS
        .iter()
        .position(|field| field.title() == title)
        .map(|index| OPEN + index)
}

struct Picker {
    labels: Language,
    field: Field,
    observed_locale: Option<Locale>,
    query: Search,
    rows: ChoiceList<FIRST, 40>,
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
            .filter(|item| {
                term.is_empty()
                    || normalized(item.code).contains(&term)
                    || matches_label(item.name, &term)
                    || matches_label(item.hint, &term)
                    || matches_label(self.labels.text(item.name), &term)
            })
            .collect()
    }

    fn choice(&self, snapshot: &Snapshot) -> Option<Choice> {
        let choice = self.selected?;
        let old = snapshot.code(self.field).ok()?;
        if old.is_some_and(|code| self.field.matches(code, choice.code)) {
            return None;
        }
        let index = self
            .options(snapshot)
            .iter()
            .position(|&item| item == choice)?;
        self.rows.contains(index).then_some(choice)
    }

    fn reset_rows(&mut self) {
        self.rows.reset();
        self.selected = None;
    }

    fn navigate(&mut self, key: NamedKey, input: &mut Input, data: &Snapshot) -> bool {
        let Action::Control(id) = input.focus else {
            return false;
        };
        if input.shortcut || input.shift {
            return false;
        }
        let count = self.options(data).len();
        if count == 0 {
            return false;
        }
        if id == FILTER && key == NamedKey::ArrowDown {
            let start = self.rows.offset();
            let index = start + usize::from(!self.rows.contains(start));
            if index >= count {
                return false;
            }
            self.rows.focus_row(index, input);
        } else if !self.rows.navigate(key, input, count, |_| true) {
            return false;
        }
        if self.selected.is_some() && self.choice(data).is_none() {
            self.selected = None;
            input.forget_buttons(|id| id == SAVE);
        }
        true
    }

    fn step(&mut self, forward: bool, snapshot: &Snapshot) {
        if (forward && self.rows.next(self.options(snapshot).len()))
            || (!forward && self.rows.previous())
        {
            self.rows.page(forward);
            self.selected = None;
        }
    }
}

pub struct Page {
    labels: Language,
    current: Option<Snapshot>,
    picker: Option<Picker>,
    saved: Option<Field>,
    restore_refresh: bool,
    pane: Option<(f32, f32)>,
    pending: Option<Receiver<Result<Snapshot, String>>>,
    variants: Option<Receiver<(Keyboard, Vec<Choice>)>>,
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
            saved: None,
            restore_refresh: false,
            pane: None,
            pending: None,
            variants: None,
            sample: Search::default(),
            error: None,
            keyboard: brightness::Panel::keyboard(),
        }
    }
}

impl Page {
    pub fn check_keyboard(&mut self) -> bool {
        if self.editing() || self.pending() || self.variants.is_some() {
            return false;
        }
        let Some(current) = self.current.as_mut() else {
            return false;
        };
        let Ok(saved) = Keyboard::load() else {
            return false;
        };
        match current.observe_keyboard(saved) {
            KeyboardChange::Unchanged => false,
            KeyboardChange::Applied => true,
            KeyboardChange::Check(saved) => {
                // A new layout can require several XKB probes. Keep the
                // sample, choices and window responsive until they finish.
                let (tx, rx) = mpsc::channel();
                self.variants = Some(rx);
                std::thread::spawn(move || {
                    let choices = catalog::checked_variants(&saved);
                    let _ = tx.send((saved, choices));
                });
                false
            }
        }
    }

    fn poll_variants(&mut self, visible: bool) -> bool {
        let Some(rx) = &self.variants else {
            return false;
        };
        let result = rx.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) {
            return false;
        }
        self.variants = None;
        let Ok((saved, choices)) = result else {
            return false;
        };
        // Don't rebase a picker, accept an obsolete layout, or replace
        // unrelated locale changes that arrived while XKB was running.
        if !visible
            || self.editing()
            || self.pending()
            || Keyboard::load().ok().as_ref() != Some(&saved)
        {
            return false;
        }
        let Some(current) = &mut self.current else {
            return false;
        };
        current.apply_keyboard(saved, choices);
        true
    }

    pub fn observe_locale(&mut self, locale: Locale) -> bool {
        // A picker must keep the file version it opened with. Replacing
        // it here would let a stale Save overwrite an external edit.
        if let Some(picker) = &mut self.picker {
            picker.observed_locale = Some(locale);
            return false;
        }
        if self.pending() {
            return false;
        }
        let Some(data) = self.current.as_mut() else {
            return false;
        };
        if data.locale.as_ref().ok() == Some(&locale) {
            return false;
        }
        data.locale = Ok(locale);
        true
    }

    fn finish_picker(&mut self, saved: bool) {
        let Some(picker) = self.picker.take() else {
            return;
        };
        // After a successful language save use its readback. Otherwise
        // show the latest observation on the first frame after closing.
        if saved && picker.field == Field::Language {
            return;
        }
        if let (Some(data), Some(locale)) = (&mut self.current, picker.observed_locale) {
            data.locale = Ok(locale);
        }
    }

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
        self.pending.is_some() || self.variants.is_some() || self.keyboard.work_pending()
    }

    // A slow LED query must not disable typing, block a layout change
    // or display a save message on the preferences page.
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn loading_for(&self, target: usize) -> bool {
        self.pending()
            && self.current.is_none()
            && (target != brightness::OPEN || !self.keyboard.saving())
    }

    pub fn waiting_for(&self, target: usize) -> bool {
        self.pending() || (target == brightness::OPEN && self.keyboard.pending())
    }

    fn keyboard_available(&self) -> bool {
        !self.keyboard.pending() && self.keyboard.available()
    }

    pub fn editing(&self) -> bool {
        self.picker.is_some() || self.keyboard.visible
    }

    pub(super) fn can_test(&self) -> bool {
        self.current.is_some() && !self.pending() && !self.editing()
    }

    pub fn leave(&mut self) {
        self.restore_refresh = false;
        self.clear_editor();
    }

    fn clear_editor(&mut self) {
        self.saved = None;
        self.variants = None;
        self.sample.clear();
        self.picker = None;
        self.pane = None;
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

    fn field_target(data: &Snapshot, field: Field) -> Action {
        FIELDS
            .iter()
            .position(|f| *f == field)
            .filter(|_| data.options(field).is_ok())
            .map_or(Action::None, |n| Action::Control(OPEN + n))
    }

    fn confirmation(&self, field: Field, data: &Snapshot) -> Option<String> {
        match field {
            Field::Language => {
                // The save reply can arrive before the desktop locale watcher.
                let locale = data.locale.as_ref().ok()?;
                locale.preference()?;
                let labels = Language::desktop(locale);
                Some(
                    labels
                        .text("Language set to %1")
                        .replace("%1", &data.label(field, labels)),
                )
            }
            Field::Layout | Field::Variant => {
                let layout = data.code(Field::Layout).ok()??;
                let variant = data.code(Field::Variant).ok()??;
                let name = keyboard_summary(Some(layout), variant, self.labels);
                Some(
                    self.labels
                        .text("Keyboard layout saved as %1")
                        .replace("%1", &name),
                )
            }
        }
    }

    pub fn poll(&mut self, visible: bool) -> bool {
        let mut changed = self.keyboard.poll(visible);
        changed |= self.poll_variants(visible);
        let Some(rx) = self.pending.as_ref() else {
            return changed;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return changed,
            Err(_) => self.error = Some("Could not finish reading preferences".into()),
            Ok(Err(e)) => self.error = Some(e),
            Ok(Ok(data)) => {
                let saved = self.picker.as_ref().filter(|_| visible).map(|p| p.field);
                self.current = Some(data);
                self.finish_picker(true);
                self.clear_editor();
                self.saved = saved;
            }
        }
        self.restore_refresh &= visible;
        self.pending = None;
        true
    }

    pub fn scroll_by(&mut self, at: (f32, f32), distance: f32, i: &Input) -> bool {
        if self.pending() {
            return false;
        }
        if self.keyboard.visible {
            return self.keyboard.scroll_by(at, distance, i);
        }
        let (Some(picker), Some(data)) = (&mut self.picker, &self.current) else {
            return false;
        };
        let count = picker.options(data).len();
        if !picker.rows.scroll_by(at, distance, count, i) {
            return false;
        }
        if picker.choice(data).is_none() {
            picker.selected = None;
        }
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
            self.refresh();
            self.restore_refresh = input.focus == Action::Control(REFRESH);
            return;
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
                    input.focus = Self::field_target(data, picker.field);
                    self.finish_picker(false);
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
                        // A fast conflict can return before the busy frame
                        // removes Save. Never leave it armed for Enter.
                        input.forget_buttons(|id| id == SAVE);
                        self.start(move || old.save(field, choice));
                    }
                }
                // Enter in the field may immediately follow the last
                // typed character. Row clicks require the new results
                // to have replaced the old hit targets first.
                FILTER | FIRST.. => {
                    let index = if id == FILTER {
                        let start = picker.rows.offset();
                        Some(start + usize::from(!picker.rows.contains(start)))
                    } else {
                        picker.rows.index(id)
                    };
                    if let Some(index) = index {
                        picker.selected = picker.options(data).get(index).copied();
                        if picker.selected.is_some() {
                            picker.rows.reveal(index);
                        }
                        if picker.choice(data).is_some() {
                            input.focus = Action::Control(SAVE);
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        if matches!(id, TEST | CLEAR_TEST) {
            if id == CLEAR_TEST {
                self.sample.clear();
            }
            input.focus = Action::Control(TEST);
        } else if let Some(field) = id.checked_sub(OPEN).and_then(|n| FIELDS.get(n)).copied() {
            if data.options(field).is_ok() {
                self.sample.clear();
                self.error = None;
                let mut rows = ChoiceList::default();
                if let Some((x, width)) = self.pane {
                    rows.set_bounds(x, LIST_TOP, width);
                }
                self.picker = Some(Picker {
                    labels: self.labels,
                    field,
                    observed_locale: None,
                    query: Search::default(),
                    rows,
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
            picker.reset_rows();
            self.error = None;
        }
    }

    pub fn field(&mut self, control: usize) -> Option<&mut Search> {
        if self.pending() || self.keyboard.visible {
            return None;
        }
        match control {
            TEST if self.can_test() => Some(&mut self.sample),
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
            TEST if self.can_test() => insert(&mut self.sample),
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
            if input.shortcut || input.shift {
                return false;
            }
            self.activate(REFRESH, input);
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
                Key::Named(
                    k @ (NamedKey::ArrowUp | NamedKey::ArrowDown | NamedKey::Home | NamedKey::End),
                ) => {
                    let (Some(picker), Some(data)) = (&mut self.picker, &self.current) else {
                        return false;
                    };
                    return picker.navigate(*k, input, data);
                }
                Key::Named(NamedKey::Space) => {
                    let Some(id) =
                        input.choice_key(NamedKey::Space, CLEAR_FILTER..FIRST + PAGE + 1)
                    else {
                        return false;
                    };
                    self.activate(id, input);
                }
                _ => return false,
            }
            return true;
        }
        if *key == Key::Named(NamedKey::Space) {
            let ids = if input.focus == Action::Control(brightness::OPEN) {
                brightness::OPEN..brightness::OPEN + 1
            } else if input.focus == Action::Control(CLEAR_TEST) {
                CLEAR_TEST..CLEAR_TEST + 1
            } else {
                OPEN..REFRESH + 1
            };
            if let Some(id) = input.choice_key(NamedKey::Space, ids) {
                self.activate(id, input);
                return true;
            }
        }
        if input.focus == Action::Control(TEST) && self.can_test() && edits_text(key) {
            self.sample.edit(key, input);
            return true;
        }
        false
    }

    pub fn paint(&mut self, f: &mut Frame, input: &mut Input, left: f32, width: f32, busy: bool) {
        if self.pending() || self.editing() || self.keyboard.visible || self.error.is_some() {
            self.saved = None;
            input.dismiss_toast();
        } else if let Some((field, data)) = self.saved.take().zip(self.current.as_ref()) {
            if !busy && input.focus == Action::None {
                input.focus = Self::field_target(data, field);
            }
            if let Some(message) = self.confirmation(field, data) {
                input.show_toast(message, finn_native::window::ToastKind::Success);
            }
        }
        if self.keyboard.visible {
            self.keyboard
                .paint(f, input, left, width, busy, self.labels);
            return;
        }
        let x = left + SP_3;
        let w = width - SP_6;
        let blocked = busy || self.pending();
        self.pane = (!blocked).then_some((x, w));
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
                    let mut value_y = y + 37.;
                    match capability {
                        Ok(_) => {
                            f.label("›", x + w - 23., y + 27., SECTION, 20., WINDOW_CAPTION);
                        }
                        Err(msg) if data.code(field).is_ok() => {
                            let start = (f.measure(self.labels.text(field.title()), LABEL) + 24.)
                                .max(w * 0.38);
                            let notice = self.labels.text(msg);
                            let available = w - start - SP_3;
                            // A second line can touch accents in the saved
                            // value below. Leave both rows of text room.
                            if f.measure(notice, LABEL) > available {
                                value_y += 3.;
                            }
                            crate::i18n::wrapped(
                                f,
                                notice,
                                x + start,
                                y + 16.,
                                LABEL,
                                available,
                                WINDOW_CAPTION,
                            );
                        }
                        _ => {}
                    }
                    f.label(
                        &data.label(field, self.labels),
                        x + SP_3,
                        value_y,
                        BODY,
                        w - 44.,
                        WINDOW_INK,
                    );
                }
                if !blocked {
                    self.sample.field(
                        f,
                        input,
                        Area(x, 254., w, 34.),
                        (TEST, CLEAR_TEST),
                        self.labels.text(SAMPLE_HINT),
                        false,
                    );
                }
            }
        }
        if !self.editing() && !blocked {
            if std::mem::take(&mut self.restore_refresh) && input.focus == Action::None {
                input.focus = Action::Control(REFRESH);
            }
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
        let status_y = 416.;
        input.toast_below(status_y + LABEL);
        f.label(
            self.labels.text(message),
            x,
            status_y,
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

struct RowLabels<'a> {
    labels: Language,
    field: Field,
    old: Option<&'a str>,
    selected: Option<Choice>,
}

impl RowLabels<'_> {
    fn paint(
        &self,
        f: &mut Frame,
        input: &mut Input,
        Area(x, y, width, height): Area,
        item: Choice,
        id: Option<usize>,
    ) {
        let saved = self.old.is_some_and(|s| self.field.matches(s, item.code));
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
}

impl Picker {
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
        if !self.rows.drawn() || blocked {
            // Enter can focus Save before the first filtered frame. Keep
            // that new focus, never the press on a previous selection.
            let focus_save =
                !blocked && input.focus == Action::Control(SAVE) && self.choice(data).is_some();
            input.forget_buttons(|id| id == SAVE);
            if focus_save {
                input.focus = Action::Control(SAVE);
            }
        }
        let labels = RowLabels {
            labels: self.labels,
            field: self.field,
            old,
            selected: self.selected,
        };
        self.rows.paint(
            f,
            input,
            (x, LIST_TOP, w),
            options.len(),
            blocked,
            |f, i, area, n, id| labels.paint(f, i, area, options[n], id),
        );
        // Tab may have revealed one edge and hidden the selected row at
        // the other. Returning to it must not rearm the old Save button.
        if self.selected.is_some() && self.choice(data).is_none() {
            self.selected = None;
            input.forget_buttons(|id| id == SAVE);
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
        if self.rows.previous() {
            input.button(
                f,
                Area(x, 314., cell, 32.),
                PREVIOUS,
                self.labels.text("Previous"),
                false,
            );
        }
        if self.rows.next(options.len()) {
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
    fn picker_navigation_keeps_focus_on_choices_across_pages() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut input = Input::default();
        page.activate(OPEN + 1, &mut input);
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let last = page
            .current
            .as_ref()
            .unwrap()
            .options(Field::Layout)
            .unwrap()
            .len()
            - 1;
        for (key, index) in [
            (NamedKey::ArrowDown, 0),
            (NamedKey::ArrowUp, 0),
            (NamedKey::ArrowDown, 1),
            (NamedKey::ArrowDown, 2),
            (NamedKey::ArrowDown, 3),
            (NamedKey::ArrowDown, 4),
            (NamedKey::ArrowUp, 3),
            (NamedKey::End, last),
            (NamedKey::ArrowDown, last),
            (NamedKey::Home, 0),
        ] {
            let focus = input.focus;
            input = Input::default();
            input.focus = focus;
            page.paint(&mut frame, &mut input, 0., 360., false);
            input.pressed = Action::Control(FIRST + 1);
            assert!(page.key(&Key::Named(key), &mut input));
            assert_eq!(input.pressed, Action::None);
            let picker = page.picker.as_ref().unwrap();
            assert!(picker.selected.is_none());
            assert_eq!(input.focus, Action::Control(FIRST + index % PAGE));
            assert_eq!(picker.rows.offset(), index / PAGE * PAGE);
            assert!(!page.pending());
        }
        page.activate(CANCEL, &mut input);
        assert_eq!(input.focus, Action::Control(OPEN + 1));
        assert!(!page.editing());
    }

    #[test]
    fn picker_navigation_cannot_select_a_reused_slot_before_paint() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut input = Input::default();
        page.activate(OPEN + 1, &mut input);
        let mut input = paint(&mut page, 360, false);
        page.activate(FIRST + 2, &mut input);
        assert_eq!(input.focus, Action::Control(SAVE));
        input.focus = Action::Control(FIRST + 3);
        for _ in 0..2 {
            assert!(page.key(&Key::Named(NamedKey::ArrowDown), &mut input));
        }
        assert_eq!(input.focus, Action::Control(FIRST + 1));
        assert!(page.picker.as_ref().unwrap().selected.is_none());
        page.activate(FIRST + 1, &mut input);
        assert!(page.picker.as_ref().unwrap().selected.is_none());
        page.activate(SAVE, &mut input);
        assert!(!page.pending());

        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(550, 480, 1., Theme::default()).unwrap();
        page.paint(&mut frame, &mut input, 0., 550., false);
        assert_eq!(input.focus, Action::Control(FIRST + 1));
        assert!(page.key(&Key::Named(NamedKey::Space), &mut input));
        assert_eq!(input.focus, Action::Control(SAVE));
        assert_eq!(page.picker.as_ref().unwrap().selected.unwrap().code, "it");
        assert!(!page.pending());
    }

    #[test]
    fn picker_navigation_waits_for_filtered_rows_and_respects_text_keys() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut input = Input::default();
        page.activate(OPEN + 1, &mut input);
        page.paste(FILTER, "azerty");
        for key in [NamedKey::Home, NamedKey::End] {
            assert!(page.key(&Key::Named(key), &mut input));
            assert_eq!(input.focus, Action::Control(FILTER));
        }
        input.shift = true;
        assert!(!page.key(&Key::Named(NamedKey::ArrowDown), &mut input));
        assert_eq!(input.focus, Action::Control(FILTER));
        input.shift = false;
        assert!(page.key(&Key::Named(NamedKey::ArrowDown), &mut input));
        page.activate(FIRST, &mut input);
        assert!(page.picker.as_ref().unwrap().selected.is_none());

        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        page.paint(&mut frame, &mut input, 0., 360., false);
        for key in [NamedKey::End, NamedKey::ArrowDown, NamedKey::Home] {
            assert!(page.key(&Key::Named(key), &mut input));
            assert_eq!(input.focus, Action::Control(FIRST));
        }
        page.activate(FIRST, &mut input);
        assert_eq!(page.picker.as_ref().unwrap().selected.unwrap().code, "fr");
        assert!(!page.pending());
    }

    #[test]
    fn picker_navigation_drops_queued_focus_after_a_scroll_or_filter_change() {
        let mut renderer = Renderer::new().unwrap();
        for scroll in [true, false] {
            let mut page = Page {
                current: Some(catalog::fixture(true)),
                ..Page::default()
            };
            let mut input = Input::default();
            page.activate(OPEN + 1, &mut input);
            let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            page.paint(&mut frame, &mut input, 0., 360., false);
            input.focus = Action::Control(FIRST + PAGE - 1);
            assert!(page.key(&Key::Named(NamedKey::ArrowDown), &mut input));
            if scroll {
                assert!(page.scroll_by((125., LIST_TOP + 5.), 16., &input));
            } else {
                page.paste(FILTER, "azerty");
            }
            input.chrome(&mut frame, 360.);
            page.paint(&mut frame, &mut input, 0., 360., false);
            assert_eq!(input.focus, Action::None);
            assert!(page.picker.as_ref().unwrap().selected.is_none());
        }
    }

    #[test]
    fn language_picker_keeps_page_history() {
        let mut s = crate::Settings::new();
        s.page = crate::LANGUAGE;
        s.language.current = Some(catalog::fixture(true));
        let mut input = Input::default();
        s.language.activate(OPEN, &mut input);
        crate::tests::check_detail_history(&mut s, &mut input, OPEN);
        assert!(!s.language.editing() && !s.language.pending());
    }

    #[test]
    fn language_search_waits_for_the_loaded_row_and_never_queues_a_save() {
        check_language_search("Keyboard layout", FILTER);
        check_language_search("Layout test", TEST);
    }

    fn check_language_search(query: &str, target: usize) {
        use crate::{navigation, Settings, LANGUAGE, SEARCH};
        use finn_native::window::Client;

        let mut renderer = Renderer::new().unwrap();
        for case in [
            "open", "absent", "save", "failed", "escape", "back", "refocus", "leave",
        ] {
            let (tx, rx) = mpsc::channel();
            let mut settings = Settings::new();
            settings.language.pending = Some(rx);
            if case == "save" {
                settings.language.current = Some(catalog::fixture(true));
            }
            let mut input = Input::default();
            settings.key(&Key::Character(query.into()), &mut input);
            settings.key(&Key::Named(NamedKey::Enter), &mut input);
            assert_eq!(settings.page, LANGUAGE);
            assert_eq!(settings.pending_panel.is_some(), case != "save");
            assert!(!settings.language.editing());
            assert_ne!(input.focus, Action::Control(TEST));
            settings.language.paste(TEST, "too soon");
            assert!(settings.language.sample.text().is_empty());
            match case {
                "escape" => settings.key(&Key::Named(NamedKey::Escape), &mut input),
                "back" => settings.activate(navigation::BACK, &mut input),
                "refocus" => input.focus = Action::Control(SEARCH),
                "leave" => settings.activate(crate::GENERAL, &mut input),
                _ => {}
            }
            let result = if case == "failed" {
                Err("No preferences".into())
            } else {
                Ok(catalog::fixture(case != "absent"))
            };
            assert!(tx.send(result).is_ok());
            assert!(settings.language.poll(settings.page == LANGUAGE));
            let mut frame = renderer.frame(800, 500, 1., Theme::default()).unwrap();
            settings.paint(&mut frame, &mut input, 800., 500.);
            assert!(settings.pending_panel.is_none(), "{case}");
            assert_eq!(settings.page == LANGUAGE, case != "leave");
            let sample = target == TEST && matches!(case, "open" | "absent");
            assert_eq!(input.focus == Action::Control(TEST), sample, "{case}");
            assert_eq!(
                settings.language.editing(),
                target == FILTER && case == "open",
                "{case}"
            );
            assert!(!settings.language.pending());
            if case == "refocus" {
                assert_eq!(input.focus, Action::Control(SEARCH));
            }
            if case == "open" && target == FILTER {
                let picker = settings.language.picker.as_ref().unwrap();
                assert_eq!(picker.field, Field::Layout);
                assert!(picker.selected.is_none());
                assert_eq!(input.focus, Action::Control(FILTER));
                settings.key(&Key::Named(NamedKey::Escape), &mut input);
                assert_eq!(input.focus, Action::Control(OPEN + 1));
            }
        }
    }

    #[test]
    fn shifted_space_edits_the_test_and_filter_but_never_selects_a_layout() {
        use finn_native::window::Client;

        let mut s = crate::Settings::new();
        s.page = crate::LANGUAGE;
        s.language.current = Some(catalog::fixture(true));
        let mut i = Input::default();
        i.focus = Action::Control(TEST);
        i.shift = true;
        let space = Key::Named(NamedKey::Space);
        s.key(&space, &mut i);
        assert_eq!(s.language.sample.text(), " ");
        s.language.activate(OPEN + 1, &mut i);
        assert_eq!(i.focus, Action::Control(FILTER));
        s.key(&space, &mut i);
        assert_eq!(s.language.picker.as_ref().unwrap().query.text(), " ");
        s.language.activate(CLEAR_FILTER, &mut i);
        i = paint(&mut s.language, 360, false);
        i.focus = Action::Control(FIRST + 1);
        i.shift = true;
        s.key(&space, &mut i);
        assert!(s.language.picker.as_ref().unwrap().selected.is_none());
        assert_eq!(i.focus, Action::Control(FIRST + 1));
        i.shift = false;
        s.key(&space, &mut i);
        assert_eq!(i.focus, Action::Control(SAVE));
        assert!(!s.language.pending());
    }

    #[test]
    fn layout_test_search_refocuses_the_local_sample_without_a_reload() {
        use crate::{Settings, LANGUAGE};
        use finn_native::window::Client;

        let mut settings = Settings::new();
        settings.page = LANGUAGE;
        settings.language.current = Some(catalog::fixture(true));
        settings.language.paste(TEST, "çğı");
        let mut input = Input::default();
        settings.key(&Key::Character("Test keyboard layout".into()), &mut input);
        settings.key(&Key::Named(NamedKey::Enter), &mut input);
        assert_eq!(input.focus, Action::Control(TEST));
        settings.key(&Key::Character("z".into()), &mut input);
        assert_eq!(settings.language.sample.text(), "çğız");
        assert!(!settings.menu && settings.search.text().is_empty());
        assert!(!settings.language.work_pending() && settings.pending_panel.is_none());
        settings.activate(crate::GENERAL, &mut input);
        assert!(settings.language.sample.text().is_empty());
    }

    #[test]
    fn layout_test_does_not_accept_text_without_a_snapshot() {
        let mut page = Page::default();
        let mut input = Input::default();
        input.focus = Action::Control(TEST);
        assert!(page.field(TEST).is_none());
        page.paste(TEST, "paste");
        assert!(!page.key(&Key::Character("a".into()), &mut input));
        assert!(page.sample.text().is_empty());
    }

    #[test]
    fn editor_space_opens_keyboard_lighting_only_from_an_enabled_button() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            keyboard: brightness::Panel::lit_keyboard(),
            ..Page::default()
        };
        let space = Key::Named(NamedKey::Space);
        let mut i = paint(&mut page, 360, true);
        i.focus = Action::Control(brightness::OPEN);
        assert!(!page.key(&space, &mut i));
        assert!(!page.editing());
        let mut i = paint(&mut page, 360, false);
        i.focus = i.hit(100., 324.);
        assert_eq!(i.focus, Action::Control(brightness::OPEN));
        assert!(page.key(&space, &mut i));
        assert!(page.keyboard.visible && page.keyboard.pending());
        assert!(!page.keyboard.saving());
        assert_eq!(i.focus, Action::None);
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
        assert!(page.waiting_for(brightness::OPEN));
        assert!(!page.waiting_for(OPEN + 1));
        let mut input = paint(&mut page, 360, false);
        assert_eq!(input.hit(100., 324.), Action::None);
        assert_eq!(input.hit(150., 270.), Action::Control(TEST));
        assert_eq!(input.hit(116., 150.), Action::Control(OPEN + 1));
        page.activate(OPEN + 1, &mut input);
        assert!(page.editing());
        assert!(page.poll(true));
        assert!(!page.work_pending());
        assert!(page.editing());
    }

    #[test]
    fn compact_language_warning_uses_both_lines_without_covering_the_value() {
        let mut renderer = Renderer::new().unwrap();
        for labels in [Language::English, Language::German] {
            let mut page = Page {
                labels,
                current: Some(catalog::fixture(false)),
                ..Page::default()
            };
            let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            page.paint(&mut f, &mut Input::default(), 0., 360., false);
            let background = f.pixels.pixel(320, 97).unwrap();
            let ink = |y| (185..315).any(|x| f.pixels.pixel(x, y).unwrap() != background);
            // The field title sits at y=80. A single truncated line there
            // leaves the outer parts of the caption area empty.
            assert!((68..74).any(ink) && (87..93).any(ink));
            for y in 94..96 {
                assert!((24..336).all(|x| f.pixels.pixel(x, y).unwrap() == background));
            }
        }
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
        assert_eq!(page.picker.as_ref().unwrap().rows.offset(), PAGE);
        assert!(page.key(&Key::Character("turk".into()), &mut i));
        assert_eq!(page.picker.as_ref().unwrap().rows.offset(), 0);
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
    fn a_spelling_hint_never_changes_the_chosen_locale() {
        for (query, code) in [
            ("turkce", "tr_TR.UTF-8"),
            ("TU\u{308}RKC\u{327}E", "tr_TR.UTF-8"),
            ("francais", "fr_FR.UTF-8"),
            ("espanol", "es_ES.UTF-8"),
            ("Espan\u{303}ol", "es_ES.UTF-8"),
            ("portugues (brasil)", "pt_BR.UTF-8"),
        ] {
            let mut page = Page {
                current: Some(catalog::fixture(true)),
                ..Page::default()
            };
            let mut input = Input::default();
            page.activate(OPEN, &mut input);
            page.paste(FILTER, query);
            page.activate(FILTER, &mut input);
            let picker = page.picker.as_ref().unwrap();
            assert_eq!(picker.query.text(), query);
            assert_eq!(picker.selected.map(|v| v.code), Some(code), "{query}");
            assert_eq!(input.focus, Action::Control(SAVE));
            page.activate(CANCEL, &mut input);
            assert!(!page.pending());
        }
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
    fn gestures_clip_choices_and_keep_only_visible_drafts() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut i = Input::default();
        let mut renderer = Renderer::new().unwrap();
        let mut repaint = |page: &mut Page, i: &mut Input, busy| {
            let mut f = renderer.frame(450, 600, 1.25, Theme::default()).unwrap();
            i.chrome(&mut f, 360.);
            page.paint(&mut f, i, 0., 360., busy);
        };
        let at = (110., 180.);
        let edge = FIRST + PAGE;
        let selected = |page: &Page| page.picker.as_ref().unwrap().selected.map(|c| c.code);
        page.activate(OPEN + 1, &mut i);
        assert!(!page.scroll_by(at, 24., &i));
        repaint(&mut page, &mut i, false);
        assert!(!page.scroll_by((100., 105.), 24., &i));
        assert!(!page.scroll_by((100., 293.), 24., &i));
        assert!(!page.scroll_by(at, f32::INFINITY, &i));
        assert!(page.scroll_by(at, 1., &i));
        page.activate(FIRST + 1, &mut i);
        assert_eq!(selected(&page), None);
        repaint(&mut page, &mut i, false);
        page.activate(edge, &mut i);
        assert_eq!(selected(&page), None);
        i.pressed = Action::Control(FIRST + 1);
        assert!(page.scroll_by(at, 23., &i));
        repaint(&mut page, &mut i, false);
        assert_eq!(i.pressed, Action::None);
        assert_eq!(i.hit(100., 131.), Action::None);
        assert_eq!(i.hit(100., 141.), Action::Control(FIRST));
        assert_eq!(i.hit(100., 280.), Action::Control(edge));
        assert_eq!(i.hit(100., 292.), Action::None);
        i.focus = Action::Control(edge - 1);
        i.traverse(false);
        assert_eq!(i.focus, Action::Control(edge));
        repaint(&mut page, &mut i, false);
        assert_eq!(i.focus, Action::Control(edge - 1));
        assert!(page.key(&Key::Named(NamedKey::Space), &mut i));
        assert_eq!(selected(&page), Some("es"));
        assert!(page.scroll_by(at, 48., &i));
        repaint(&mut page, &mut i, false);
        assert_eq!(i.hit(240., 372.), Action::Control(SAVE));
        assert_eq!(selected(&page), Some("es"));
        i.pressed = Action::Control(SAVE);
        assert!(page.scroll_by(at, 144., &i));
        page.activate(SAVE, &mut i);
        assert!(!page.pending());
        assert_eq!(selected(&page), None);
        assert!(page.scroll_by(at, -192., &i));
        repaint(&mut page, &mut i, false);
        assert_eq!(i.pressed, Action::None);
        assert_eq!(i.hit(240., 372.), Action::None);
        assert!(page.scroll_by(at, 24., &i));
        repaint(&mut page, &mut i, false);
        let Action::Control(id) = i.hit(100., 280.) else {
            panic!("missing edge")
        };
        page.activate(id, &mut i);
        repaint(&mut page, &mut i, false);
        assert_eq!(selected(&page), Some("it"));
        assert_eq!(i.focus, Action::Control(SAVE));
        assert_eq!(i.hit(100., 260.), Action::Control(edge - 1));
        assert_eq!(i.hit(100., 280.), Action::Control(edge - 1));
        repaint(&mut page, &mut i, true);
        assert!(!page.scroll_by(at, 24., &i));
        assert_eq!(i.hit(100., 192.), Action::None);
        page.activate(CANCEL, &mut i);
        assert!(!page.scroll_by(at, 24., &i));
    }

    #[test]
    fn opening_and_filtering_accept_pixels_before_the_first_results_frame() {
        let mut p = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut i = paint(&mut p, 360, false);
        p.activate(OPEN + 1, &mut i);
        let at = (110., 183.);
        for n in 0..2 {
            if n == 1 {
                p.paste(FILTER, "QWERTY");
            }
            assert!(!p.scroll_by((110., 105.), 24., &i));
            for _ in 0..4 {
                assert!(p.scroll_by(at, 24., &i));
            }
            p.activate(FIRST, &mut i);
            assert!(p.picker.as_ref().unwrap().selected.is_none());
            let input = paint(&mut p, 360, false);
            assert_eq!(input.hit(110., 149.), Action::Control(FIRST));
            assert_eq!(input.hit(110., 161.), Action::Control(FIRST + 1));
            assert_eq!(p.picker.as_ref().unwrap().rows.index(FIRST), Some(2));
        }
    }

    #[test]
    fn a_new_filter_starts_at_the_first_result_after_scrolling() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut i = Input::default();
        let at = (100., 168.);
        page.activate(OPEN + 1, &mut i);
        page.paste(FILTER, "qwerty");
        paint(&mut page, 360, false);
        assert!(page.scroll_by(at, 39., &i));
        // The top item's inset target is completely outside the viewport.
        page.activate(FILTER, &mut i);
        assert_eq!(page.picker.as_ref().unwrap().selected.unwrap().code, "gb");
        assert!(page.scroll_by(at, 1000., &i));
        page.activate(CLEAR_FILTER, &mut i);
        page.paste(FILTER, "qwertz");
        assert!(!page.scroll_by(at, 24., &i));
        let input = paint(&mut page, 360, false);
        assert_eq!(input.hit(100., 150.), Action::Control(FIRST));
        assert_eq!(input.hit(100., 190.), Action::Control(FIRST + 1));
        assert_eq!(input.hit(100., 230.), Action::None);
        assert!(!page.scroll_by(at, 24., &i));
        page.activate(FIRST + 1, &mut i);
        assert_eq!(page.picker.as_ref().unwrap().selected.unwrap().code, "ch");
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
        assert_eq!(picker.rows.offset(), 0);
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
    fn variant_probe_preserves_typing_and_cannot_rebase_a_picker() {
        let (sender, receiver) = mpsc::channel();
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            variants: Some(receiver),
            ..Page::default()
        };
        assert!(page.work_pending() && !page.pending());
        page.paste(TEST, "zwy");
        assert!(!page.poll(true));
        assert_eq!(page.sample.text(), "zwy");
        let mut input = Input::default();
        page.activate(OPEN + 1, &mut input);
        page.paste(FILTER, "turk");
        page.activate(FILTER, &mut input);
        sender.send((Keyboard::default(), vec![])).unwrap();
        assert!(!page.poll(true));
        assert!(!page.work_pending());
        let picker = page.picker.as_ref().unwrap();
        assert_eq!(picker.query.text(), "turk");
        assert_eq!(
            picker.choice(page.current.as_ref().unwrap()).unwrap().code,
            "tr"
        );
        assert_eq!(input.focus, Action::Control(SAVE));
    }

    #[test]
    fn a_hidden_page_drops_late_keyboard_readings() {
        let (sender, receiver) = mpsc::channel();
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            variants: Some(receiver),
            ..Page::default()
        };
        sender.send((Keyboard::default(), vec![])).unwrap();
        assert!(!page.poll(false));
        assert!(!page.work_pending());
        let (sender, receiver) = mpsc::channel();
        page.variants = Some(receiver);
        page.leave();
        assert!(!page.work_pending());
        assert!(sender.send((Keyboard::default(), vec![])).is_err());
    }

    #[test]
    fn recovering_a_locale_keeps_the_sample_and_does_not_reload_the_page() {
        let mut snapshot = catalog::fixture(true);
        snapshot.locale = Err("Cannot read language preferences");
        let mut page = Page {
            current: Some(snapshot),
            ..Page::default()
        };
        page.paste(TEST, "çğı");
        assert!(page.observe_locale(Locale::default()));
        assert!(!page.observe_locale(Locale::default()));
        assert_eq!(page.sample.text(), "çğı");
        let data = page.current.as_ref().unwrap();
        assert_eq!(data.code(Field::Language), Ok(None));
        assert!(!data.options(Field::Language).unwrap().is_empty());
        assert!(!page.work_pending());
    }

    #[test]
    fn locale_observations_wait_for_the_picker_and_pending_requests() {
        let mut snapshot = catalog::fixture(true);
        snapshot.locale = Err("Cannot read language preferences");
        let mut page = Page {
            current: Some(snapshot),
            ..Page::default()
        };
        let mut input = Input::default();
        page.activate(OPEN + 1, &mut input);
        page.paste(FILTER, "turk");
        assert!(!page.observe_locale(Locale::default()));
        assert_eq!(page.picker.as_ref().unwrap().query.text(), "turk");
        assert!(page.current.as_ref().unwrap().locale.is_err());
        page.activate(CANCEL, &mut input);
        assert_eq!(page.current.as_ref().unwrap().locale, Ok(Locale::default()));
        page.current.as_mut().unwrap().locale = Err("Cannot read language preferences");
        page.pending = Some(mpsc::channel().1);
        assert!(!page.observe_locale(Locale::default()));
        page.pending = None;
        assert!(page.observe_locale(Locale::default()));
    }

    #[test]
    fn keyboard_saves_keep_live_locale_updates_and_language_saves_use_their_readback() {
        for (id, language_save) in [(OPEN, true), (OPEN + 1, false)] {
            let mut page = Page {
                current: Some(catalog::fixture(true)),
                ..Page::default()
            };
            page.activate(id, &mut Input::default());
            let (sender, receiver) = mpsc::channel();
            page.pending = Some(receiver);
            assert!(!page.observe_locale(Locale::default()));
            let mut reply = catalog::fixture(true);
            reply.locale = Err("Cannot read language preferences");
            sender.send(Ok(reply)).unwrap();
            assert!(page.poll(true));
            assert!(!page.editing());
            assert_eq!(page.current.unwrap().locale.is_err(), language_save);
        }
    }

    #[test]
    fn cancel_and_success_return_to_the_originating_preference_only_once() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        for id in [OPEN, OPEN + 1] {
            let mut input = Input::default();
            page.activate(id, &mut input);
            assert!(page.key(&Key::Named(NamedKey::Escape), &mut input));
            assert_eq!(input.focus, Action::Control(id));
            assert!(page.saved.is_none());
            page.activate(id, &mut input);
            let (tx, rx) = mpsc::channel();
            page.pending = Some(rx);
            tx.send(Ok(catalog::fixture(true))).unwrap();
            assert!(page.poll(true));
            assert_eq!(page.saved, Some(FIELDS[id - OPEN]));
            assert_eq!(paint(&mut page, 360, false).focus, Action::Control(id));
            assert!(page.saved.is_none());
            assert_eq!(paint(&mut page, 360, false).focus, Action::None);
        }
    }

    #[test]
    fn a_read_failure_or_hidden_reply_cannot_confirm_a_change() {
        for (open, visible, success) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            let mut page = Page {
                current: Some(catalog::fixture(true)),
                ..Page::default()
            };
            if open {
                page.activate(OPEN, &mut Input::default());
            }
            let (tx, rx) = mpsc::channel();
            page.pending = Some(rx);
            assert!(!page.poll(visible));
            tx.send(if success {
                Ok(catalog::fixture(true))
            } else {
                Err("Save failed".to_string())
            })
            .unwrap();
            assert!(page.poll(visible));
            assert!(page.saved.is_none());
            assert_eq!(page.error.is_some(), !success);
        }
        let empty = catalog::fixture(true);
        for field in FIELDS {
            assert_eq!(Page::default().confirmation(field, &empty), None);
        }
    }

    #[test]
    fn language_buttons_restore_refresh_only_for_the_visible_request() {
        for (success, visible) in [(true, true), (false, true), (true, false)] {
            let mut page = Page::default();
            let (tx, rx) = mpsc::channel();
            page.pending = Some(rx);
            page.restore_refresh = true;
            assert_eq!(paint(&mut page, 360, false).focus, Action::None);
            tx.send(if success {
                Ok(catalog::fixture(true))
            } else {
                Err("Read error".to_owned())
            })
            .unwrap();
            assert!(page.poll(visible));
            let expected = if visible {
                Action::Control(REFRESH)
            } else {
                Action::None
            };
            assert_eq!(paint(&mut page, 360, false).focus, expected);
            assert_eq!(paint(&mut page, 360, false).focus, Action::None);
            page.restore_refresh = true;
            page.leave();
            assert!(!page.restore_refresh);
        }
    }

    #[test]
    fn language_buttons_clear_local_fields_without_selecting_a_result() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let mut i = Input::default();
        let space = Key::Named(NamedKey::Space);
        for (field, clear) in [(TEST, CLEAR_TEST), (FILTER, CLEAR_FILTER)] {
            if field == FILTER {
                page.activate(OPEN + 1, &mut i);
            }
            i.focus = Action::Control(field);
            assert!(page.key(&Key::Character("fr".into()), &mut i));
            i = paint(&mut page, 360, false);
            i.focus = Action::Control(clear);
            i.shift = true;
            assert!(!page.key(&space, &mut i));
            i.shift = false;
            i.shortcut = true;
            assert!(!page.key(&space, &mut i));
            i.shortcut = false;
            i.pressed = Action::Control(OPEN);
            assert!(page.key(&space, &mut i));
            assert_eq!(i.focus, Action::Control(field));
            assert_eq!(i.pressed, Action::None);
            assert_eq!(page.sample.text(), "");
            if let Some(picker) = &page.picker {
                assert_eq!(picker.query.text(), "");
                assert!(picker.selected.is_none());
            }
            i = paint(&mut page, 360, false);
            i.focus = Action::Control(clear);
            assert!(!page.key(&space, &mut i));
            assert!(!page.pending());
        }
    }

    #[test]
    fn language_buttons_page_and_cancel_without_saving() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        page.activate(OPEN + 1, &mut Input::default());
        let space = Key::Named(NamedKey::Space);
        for (id, offset) in [(NEXT, PAGE), (PREVIOUS, 0)] {
            let mut i = paint(&mut page, 360, false);
            i.focus = Action::Control(id);
            i.shift = true;
            assert!(!page.key(&space, &mut i));
            i.shift = false;
            assert!(page.key(&space, &mut i));
            let picker = page.picker.as_ref().unwrap();
            assert_eq!(picker.rows.offset(), offset);
            assert!(picker.selected.is_none());
        }
        let mut i = paint(&mut page, 360, false);
        i.focus = Action::Control(FIRST + 2);
        assert!(page.key(&space, &mut i));
        assert_eq!(i.focus, Action::Control(SAVE));
        assert_eq!(i.hit(289., 372.), Action::None);
        assert!(!page.pending());
        let mut i = paint(&mut page, 360, false);
        i.focus = Action::Control(CANCEL);
        assert!(page.key(&space, &mut i));
        assert_eq!(i.focus, Action::Control(OPEN + 1));
        assert!(!page.editing() && !page.pending());
    }

    #[test]
    fn space_opens_only_a_current_preference_row_without_modifiers() {
        let mut page = Page {
            current: Some(catalog::fixture(true)),
            ..Page::default()
        };
        let key = Key::Named(NamedKey::Space);
        let mut input = paint(&mut page, 360, true);
        input.focus = Action::Control(OPEN);
        assert!(!page.key(&key, &mut input));
        let mut input = paint(&mut page, 360, false);
        input.focus = Action::Control(OPEN);
        input.shift = true;
        assert!(!page.key(&key, &mut input));
        input.shift = false;
        input.shortcut = true;
        assert!(!page.key(&key, &mut input));
        input.shortcut = false;
        input.pressed = Action::Control(OPEN + 1);
        assert!(page.key(&key, &mut input));
        assert_eq!(input.pressed, Action::None);
        assert_eq!(input.focus, Action::Control(FILTER));
        assert_eq!(page.picker.as_ref().unwrap().field, Field::Language);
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
