//! A review must complete before an explicit, separate import action.
//! Keep Cancel first in the tab order on both pages.
use super::import::{name, Review};
use crate::{
    form::{Form, CANCEL, REFRESH},
    i18n::{self, Language},
    search::Search,
};
use finn_native::{
    tokens::*,
    window::{Action, Input},
    Area, Frame,
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub const OPEN: usize = 400;
const PATH: usize = OPEN + 1;
const CLEAR: usize = PATH + 1;
const REVIEW: usize = CLEAR + 1;
const CONFIRM: usize = REVIEW + 1;
const EDIT: usize = CONFIRM + 1;

// Preserve both the directory and the basename on the review screen.
// The shared text field limits the path to 128 bytes.
fn path_lines<'a>(f: &Frame, text: &'a str, width: f32) -> Vec<&'a str> {
    let mut rest = text;
    let mut lines = Vec::new();
    while !rest.is_empty() {
        let stops: Vec<_> = finn_native::grapheme::boundaries(rest).skip(1).collect();
        let count = stops.partition_point(|&n| f.measure(&rest[..n], LABEL) <= width);
        let mut end = stops[count.saturating_sub(1)];
        if end != rest.len() {
            if let Some(&at) = stops[count * 3 / 4..count]
                .iter()
                .rev()
                .find(|&&at| rest[..at].ends_with(['/', ' ']))
            {
                end = at;
            }
        }
        let (line, tail) = rest.split_at(end);
        lines.push(line);
        rest = tail;
    }
    lines
}

#[derive(Default)]
pub struct Editor {
    path: Search,
    query: Option<Receiver<Result<Review, &'static str>>>,
    reviewed: Option<Review>,
    submitted: bool,
    error: Option<String>,
}

impl Editor {
    fn editing(&self) -> bool {
        !self.pending() && self.reviewed.is_none() && !self.submitted
    }
}

impl Form for Editor {
    fn pending(&self) -> bool {
        self.query.is_some()
    }

    fn poll(&mut self) -> bool {
        let Some(rx) = &self.query else { return false };
        match rx.try_recv() {
            Ok(Ok(review)) => self.reviewed = Some(review),
            Ok(Err(error)) => self.error = Some(error.to_owned()),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                self.error = Some("Cannot prepare a private import.".into())
            }
        }
        self.query = None;
        true
    }

    fn finished(&mut self, error: Option<String>) {
        self.error = error;
    }

    fn field(&mut self, id: usize) -> Option<&mut Search> {
        (id == PATH && self.editing()).then_some(&mut self.path)
    }

    fn edited(&mut self) {
        self.error = None;
    }

    fn activate(&mut self, id: usize, i: &mut Input) -> Option<Receiver<Result<(), String>>> {
        if self.submitted || self.pending() {
            return None;
        }
        match id {
            CLEAR if self.editing() => {
                self.path.clear();
                self.edited();
                i.focus = Action::Control(PATH);
            }
            REVIEW | PATH if self.editing() => {
                let text = self.path.text().to_owned();
                if let Err(error) = name(&text) {
                    self.error = Some(error.into());
                    return None;
                }
                let (tx, rx) = mpsc::channel();
                self.query = Some(rx);
                self.error = None;
                i.focus = Action::None;
                std::thread::spawn(move || {
                    let _ = tx.send(Review::prepare(text));
                });
            }
            EDIT | REFRESH => {
                self.reviewed = None;
                self.error = None;
                i.focus = Action::Control(PATH);
            }
            CONFIRM => {
                let review = self.reviewed.take()?;
                self.submitted = true;
                i.focus = Action::None;
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(review.import().map_err(str::to_owned));
                });
                return Some(rx);
            }
            _ => {}
        }
        None
    }

    fn paint(
        &self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    ) {
        let x = left + SP_3;
        let w = width - SP_6;
        let start = x + SP_3;
        let inner = w - SP_6;
        let done = self.submitted && !busy;
        f.label(
            labels.text("WireGuard"),
            x,
            78.,
            SECTION,
            w - 130.,
            WINDOW_INK,
        );
        i.button_enabled(
            f,
            Area(x + w - 120., 61., 120., 34.),
            CANCEL,
            labels.text(if done { "Back to VPN" } else { "Cancel" }),
            false,
            !busy,
        );
        f.card(Area(x, 106., w, 90.), false);
        if self.editing() && !busy {
            f.label(
                labels.text("WireGuard file"),
                start,
                125.,
                BODY,
                inner,
                WINDOW_INK,
            );
            self.path.field(
                f,
                i,
                Area(start, 144., inner, 36.),
                (PATH, CLEAR),
                "/home/user/vpn.conf",
                false,
            );
        } else {
            let lines = path_lines(f, self.path.text(), inner);
            let step = if lines.len() <= 5 { 15. } else { 13. };
            let y = 151. - step * 0.5 * lines.len().saturating_sub(1) as f32;
            for (index, line) in lines.iter().enumerate() {
                f.label(
                    line,
                    start,
                    y + index as f32 * step,
                    LABEL,
                    inner,
                    WINDOW_INK,
                );
            }
        }
        f.card(Area(x, 206., w, 113.), false);
        f.label(
            labels.text("Only import files you trust."),
            start,
            225.,
            BODY,
            inner,
            WINDOW_INK,
        );
        for (y, line) in [
            (259., "NetworkManager may save the profile for all users."),
            (
                296.,
                "It may connect automatically and change network routes.",
            ),
        ] {
            i18n::wrapped(f, labels.text(line), start, y, LABEL, inner, WINDOW_CAPTION);
        }
        let (message, color) = if busy {
            ("Importing profile…", WINDOW_HINT)
        } else if let Some(error) = &self.error {
            (error.as_str(), DANGER)
        } else if done {
            (
                "Profile imported. Check its connection status in VPN.",
                WINDOW_CAPTION,
            )
        } else if self.pending() {
            ("Checking file and profile name…", WINDOW_HINT)
        } else if let Some(review) = &self.reviewed {
            f.label(
                labels.text("Profile name"),
                x,
                342.,
                LABEL,
                w,
                WINDOW_CAPTION,
            );
            f.label(&review.name, x, 365., BODY, w, WINDOW_INK);
            ("", WINDOW_HINT)
        } else {
            (
                "Enter a file path. Do not paste keys or file contents.",
                WINDOW_CAPTION,
            )
        };
        i18n::wrapped(f, labels.text(message), x, 354., LABEL, w, color);
        if self.reviewed.is_some() {
            // Keep Import away from the old Review target. A second
            // click at the same location can only return to editing.
            let half = (w - SP_2) * 0.5;
            i.button_enabled(
                f,
                Area(x + half + SP_2, 393., half, 36.),
                EDIT,
                labels.text("Edit path"),
                false,
                !busy,
            );
            i.button_enabled(
                f,
                Area(x, 393., half, 36.),
                CONFIRM,
                labels.text("Import"),
                !busy,
                !busy,
            );
        } else if !self.submitted {
            let ready = !busy && self.editing() && !self.path.text().is_empty();
            i.button_enabled(
                f,
                Area(x + w - 142., 393., 142., 36.),
                REVIEW,
                labels.text("Review"),
                ready,
                ready,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn paths_are_never_implicitly_confirmed_or_changed_by_deferred_paste() {
        let mut editor = Editor::default();
        let mut i = Input::default();
        editor.paste(PATH, "wg0.conf");
        assert!(editor.activate(REVIEW, &mut i).is_none());
        assert!(editor.error.is_some() && editor.editing());
        assert!(editor.activate(CONFIRM, &mut i).is_none());
        editor.activate(CLEAR, &mut i);
        assert_eq!(i.focus, Action::Control(PATH));
        editor.paste(PATH, "/dir/wg0.conf");
        let (tx, rx) = mpsc::channel();
        editor.query = Some(rx);
        editor.paste(PATH, "other");
        assert!(!editor.poll());
        assert_eq!(editor.path.text(), "/dir/wg0.conf");
        assert!(editor.activate(CONFIRM, &mut i).is_none());
        drop(tx);
        assert!(editor.poll());
        assert!(editor.error.is_some() && editor.editing());
        editor.submitted = true;
        editor.finished(None);
        editor.activate(CLEAR, &mut i);
        editor.paste(PATH, "late");
        assert!(editor.activate(REVIEW, &mut i).is_none());
        assert_eq!(editor.path.text(), "/dir/wg0.conf");
        assert!(!editor.pending());
    }

    #[test]
    fn compact_review_keeps_the_complete_path_and_only_valid_targets() {
        let mut renderer = Renderer::new().unwrap();
        for (scale, labels) in [
            (1., Language::English),
            (1.25, Language::German),
            (2., Language::Turkish),
        ] {
            let mut f = renderer
                .frame(
                    (360. * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            let mut editor = Editor::default();
            let paint = |editor: &Editor, f: &mut Frame, busy| {
                let mut i = Input::default();
                editor.paint(f, &mut i, 0., 360., busy, labels);
                i
            };
            let i = paint(&editor, &mut f, false);
            assert_eq!(i.hit(100., 162.), Action::Control(PATH));
            assert_eq!(i.hit(278., 412.), Action::None);
            assert_eq!(i.hit(290., 78.), Action::Control(CANCEL));
            let value = format!("/{}/wg0.conf", "W".repeat(118));
            assert_eq!(value.len(), crate::search::LIMIT);
            editor.paste(PATH, &value);
            let i = paint(&editor, &mut f, false);
            assert_eq!(i.hit(278., 412.), Action::Control(REVIEW));
            assert_eq!(i.hit(82., 412.), Action::None);
            let i = paint(&editor, &mut f, true);
            for (x, y) in [
                (290., 78.),
                (100., 162.),
                (320., 162.),
                (278., 412.),
                (82., 412.),
            ] {
                assert_eq!(i.hit(x, y), Action::None);
            }
            for text in [
                value,
                "/a b/👩‍💻/İş belgeleri/Dateien für das Team/rom.conf".to_owned(),
            ] {
                let lines = path_lines(&f, &text, 312.);
                assert!(lines.len() <= 6);
                assert!(lines.iter().all(|line| f.measure(line, LABEL) <= 312.));
                assert_eq!(lines.concat(), text);
            }
        }
    }
}
