//! Common input handling for a single temporary editor. The SDK
//! dispatches text only to the currently focused visible control.
use crate::{
    i18n::Language,
    search::{edits_text, Search},
};
use finn_native::{
    window::{Action, Input, Key, NamedKey, TextSelection},
    Frame,
};
use std::sync::mpsc::Receiver;

pub const CANCEL: usize = 241;
pub const REFRESH: usize = 242;

pub trait Form {
    fn opener(&self) -> usize;
    fn pending(&self) -> bool;
    fn poll(&mut self) -> bool;
    fn finished(&mut self, error: Option<String>);
    fn field(&mut self, id: usize) -> Option<&mut Search>;
    fn edited(&mut self);
    fn activate(&mut self, id: usize, i: &mut Input) -> Option<Receiver<Result<(), String>>>;
    fn paint(
        &self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    );

    fn select_text(&mut self, id: usize, selection: TextSelection) {
        if let Some(field) = self.field(id) {
            field.select(selection);
        }
    }

    #[cfg(test)]
    fn paste(&mut self, id: usize, text: &str) {
        self.paste_into(id, &|field| field.paste(text));
    }

    fn paste_into(&mut self, id: usize, insert: &dyn Fn(&mut Search)) {
        if self.pending() {
            return;
        }
        if let Some(field) = self.field(id) {
            let before = field.text().to_owned();
            insert(field);
            if field.text() != before {
                self.edited();
            }
        }
    }

    fn key(&mut self, key: &Key, i: &mut Input) -> Option<usize> {
        match key {
            Key::Named(NamedKey::Escape) => return Some(CANCEL),
            Key::Named(NamedKey::F5) => return Some(REFRESH),
            _ => {}
        }
        if let Action::Control(id) = i.focus {
            if edits_text(key) {
                if let Some(field) = self.field(id) {
                    field.edit(key, i);
                    self.edited();
                    return None;
                }
            }
            // Form editors receive text and shortcuts before the page.
            // A modified Space must not clear, dismiss or submit a draft.
            if matches!(key, Key::Named(NamedKey::Space)) {
                return i.choice_key(NamedKey::Space, id..id.checked_add(1)?);
            }
            if matches!(key, Key::Named(NamedKey::Enter)) {
                return Some(id);
            }
        }
        None
    }
}
