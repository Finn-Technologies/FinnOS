//! Review the wallpaper pair separately from choosing or importing a photo.
use super::{
    i18n, mpsc, name, preview, Area, Change, Choice, Editor, Frame, Gallery, Input, Language,
    Receiver, Target, Thumbnail, TryRecvError, CANCEL, PAGE, REFRESH, SAVE,
};
use finn_native::tokens::*;

pub const OPEN: usize = super::CONFIRM + 1;
const FOLLOW: usize = OPEN + 1;
const RESET: usize = OPEN + 2;
const LIGHT: usize = OPEN + 3;
const DARK: usize = OPEN + 4;

type Extra = Vec<(usize, Thumbnail)>;

fn paint_preview(f: &mut Frame, image: &Thumbnail, area: Area, shade: bool) {
    f.cover(image, area, R_SM);
    if shade {
        // The surrounding window can be light while previewing Dark Mode.
        let ink = BONE.channel(true);
        f.rect(area, R_SM, Pair(ink, ink).scale_alpha(0.45), None);
    }
}

enum View {
    Options,
    // Follow the live scheme until the user chooses a sample.
    Preview(Option<bool>),
}

// The picker has its own file list and can start with folders. Never
// resolve its selection against the library, even for identical names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Photo {
    Library(usize),
    Picked(usize),
}

impl Photo {
    fn library(self) -> Option<usize> {
        match self {
            Self::Library(at) => Some(at),
            Self::Picked(_) => None,
        }
    }
}

// Pinning the same file twice is distinct from a linked lock screen.
// A dimming-only edit leaves both assignments and their link intact.
fn projected(
    desktop: Option<Photo>,
    lock: Option<Photo>,
    follows: bool,
    choice: Option<(Target, Photo)>,
) -> (Option<Photo>, Option<Photo>, bool) {
    match choice {
        Some((Target::Both, at)) => (Some(at), Some(at), true),
        Some((Target::Lock, at)) => (desktop, Some(at), false),
        Some((Target::Desktop, at)) if follows => (Some(at), Some(at), true),
        Some((Target::Desktop, at)) => (Some(at), lock, false),
        None => (desktop, lock, follows),
    }
}

pub(super) struct Options {
    view: View,
    desktop: Option<Photo>,
    lock: Option<Photo>,
    default: Option<usize>,
    follows: bool,
    reset: bool,
    loading: Option<Receiver<Extra>>,
    extra: Extra,
}

impl Options {
    pub(super) fn open(g: &Gallery, library: Option<&Gallery>) -> Self {
        let saved = library.unwrap_or(g);
        let current = |target| {
            saved
                .items
                .iter()
                .position(|p| p.path() == g.prefs.path(target))
                .map(Photo::Library)
        };
        let chosen = g.new_picture().and(g.selected).map(|at| {
            let source = if library.is_some() {
                Photo::Picked(at)
            } else {
                Photo::Library(at)
            };
            (g.target, source)
        });
        let (desktop, lock, follows) = projected(
            current(Target::Desktop),
            current(Target::Lock),
            g.prefs.follows_desktop(),
            chosen,
        );
        let (view, default) = if g.can_save() {
            (View::Preview(None), None)
        } else {
            (View::Options, g.items.iter().position(|p| p.is_default()))
        };
        // Use the exact previews already reviewed. Only decode off-page
        // images needed for these two cards, at most once per image.
        let mut missing = Vec::new();
        for i in [desktop, lock, default.map(Photo::Library)]
            .into_iter()
            .flatten()
            .filter_map(Photo::library)
        {
            if !(saved.offset..saved.offset + PAGE).contains(&i)
                && !missing.iter().any(|(at, _)| *at == i)
            {
                missing.push((i, saved.items[i].clone()));
            }
        }
        let loading = (!missing.is_empty()).then(|| {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let previews = missing
                    .into_iter()
                    .filter_map(|(at, p)| preview::decode(&p, None).ok().map(|thumb| (at, thumb)))
                    .collect();
                let _ = tx.send(previews);
            });
            rx
        });
        Self {
            view,
            desktop,
            lock,
            default,
            follows,
            reset: false,
            loading,
            extra: Vec::new(),
        }
    }

    pub(super) fn previewing(&self) -> bool {
        matches!(self.view, View::Preview(_))
    }

    pub(super) fn choices(&self) -> std::ops::Range<usize> {
        if self.previewing() {
            LIGHT..DARK + 1
        } else {
            FOLLOW..FOLLOW + 1
        }
    }

    pub(super) fn pending(&self) -> bool {
        self.loading.is_some()
    }

    pub(super) fn poll(&mut self) -> bool {
        let Some(rx) = &self.loading else {
            return false;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(extra) => self.extra = extra,
            Err(TryRecvError::Disconnected) => {}
        }
        self.loading = None;
        true
    }

    fn preview<'a>(&'a self, g: &'a Gallery, at: usize) -> Option<&'a Thumbnail> {
        g.visible_preview(at)
            .or_else(|| self.extra.iter().find(|(i, _)| *i == at).map(|(_, t)| t))
    }

    fn can_toggle(&self, g: &Gallery) -> bool {
        !self.pending()
            && !self.reset
            && (!g.prefs.follows_desktop()
                || self
                    .desktop
                    .and_then(Photo::library)
                    .and_then(|at| self.preview(g, at))
                    .is_some())
    }

    fn changed(&self, g: &Gallery) -> bool {
        self.reset || self.follows != g.prefs.follows_desktop()
    }

    pub(super) fn activate(&mut self, g: &Gallery, id: usize) -> Option<Change> {
        if self.pending() {
            return None;
        }
        if let View::Preview(dark) = &mut self.view {
            if matches!(id, LIGHT | DARK) {
                *dark = Some(id == DARK);
            }
            return None;
        }
        match id {
            FOLLOW if self.can_toggle(g) => self.follows = !self.follows,
            RESET if g.prefs.has_overrides() => self.reset = !self.reset,
            SAVE if self.changed(g) => {
                let choice = if self.reset || self.follows {
                    Choice::Reset
                } else {
                    // Pin the reviewed desktop path. Later desktop changes
                    // leave that explicit lock path in place.
                    let at = self.desktop?.library()?;
                    self.preview(g, at)?;
                    Choice::Library(Some(g.items.get(at)?.clone()))
                };
                return Some(Change {
                    prefs: g.prefs.clone(),
                    target: if self.reset {
                        Target::Both
                    } else {
                        Target::Lock
                    },
                    choice,
                    dim: g.prefs.dim,
                });
            }
            _ => {}
        }
        None
    }

    pub(super) fn paint(
        &self,
        editor: &Editor,
        f: &mut Frame,
        input: &mut Input,
        bounds: Area,
        busy: bool,
        labels: Language,
    ) {
        let Some(g) = &editor.gallery else { return };
        let saved = editor.library.as_ref().unwrap_or(g);
        let Area(x, _, w, _) = bounds;
        let half = (w - SP_2) * 0.5;
        let right = x + half + SP_2;
        let active = !busy && !self.pending();
        let lock = if self.follows {
            self.desktop
        } else {
            self.lock
        };
        let draft = self.previewing();
        let dark = match self.view {
            View::Preview(Some(dark)) => dark,
            _ => f.theme.dark,
        };
        f.label(
            labels.text(if draft { "Preview" } else { "Wallpaper" }),
            x,
            78.,
            SECTION,
            w - 112.,
            WINDOW_INK,
        );
        if !draft {
            input.button_enabled(
                f,
                Area(x + w - 104., 61., 104., 32.),
                REFRESH,
                labels.text("Refresh"),
                false,
                active,
            );
        }
        let inner = half - SP_4;
        // Match the 16:10 Settings preview even on very wide windows.
        let width = if draft { inner.min(240.) } else { inner };
        let height = if draft { width * 0.625 } else { 94. };
        for (left, caption, at, target, dim) in [
            (x, "Desktop", self.desktop, Target::Desktop, g.dim),
            (
                right,
                "Lock Screen",
                lock,
                if self.follows {
                    Target::Desktop
                } else {
                    Target::Lock
                },
                // The lock preview stays shaded in Dark Mode even when
                // it follows an undimmed desktop.
                true,
            ),
        ] {
            let at = if self.reset {
                self.default.map(Photo::Library)
            } else {
                at
            };
            // The selected image always comes from the presented picker
            // tile. Only the other screen can need a library read.
            let (picture, image) = match at {
                Some(Photo::Library(i)) => (saved.items.get(i), self.preview(saved, i)),
                Some(Photo::Picked(i)) => (g.items.get(i), g.visible_preview(i)),
                None => (None, None),
            };
            f.card(Area(left, 105., half, height + 64.), false);
            f.label(
                labels.text(caption),
                left + SP_2,
                122.,
                BODY,
                inner,
                WINDOW_INK,
            );
            let area = Area(left + (half - width) * 0.5, 138., width, height);
            if let Some(image) = image {
                paint_preview(f, image, area, dark && dim);
            } else {
                f.rect(area, R_SM, TILE, Some(WINDOW_DIVIDER));
                i18n::wrapped(
                    f,
                    labels.text(if self.pending() {
                        "Reading wallpapers…"
                    } else {
                        "No preview"
                    }),
                    area.0 + SP_2,
                    area.1 + height * 0.5,
                    LABEL,
                    width - SP_4,
                    WINDOW_CAPTION,
                );
            }
            let caption =
                if self.reset || ((!draft || at.is_none()) && g.prefs.uses_default(target)) {
                    labels.text("FinnOS Default").to_owned()
                } else if let Some(picture) = picture {
                    name(picture, labels, f, inner)
                } else {
                    String::new()
                };
            f.label(
                &caption,
                left + SP_2,
                153. + height,
                LABEL,
                inner,
                WINDOW_CAPTION,
            );
        }

        if draft {
            for (at, id, title) in [(x, LIGHT, "Light"), (right, DARK, "Dark")] {
                input.button_enabled(
                    f,
                    Area(at, 328., half, 34.),
                    id,
                    labels.text(title),
                    dark == (id == DARK),
                    active,
                );
            }
            i18n::wrapped(
                f,
                labels.text(if g.place.is_none() {
                    "Return to the gallery to save."
                } else if g.reusing() {
                    "Go back to apply this photo."
                } else {
                    "Go back to import this photo."
                }),
                x,
                386.,
                LABEL,
                w,
                WINDOW_CAPTION,
            );
            input.button_enabled(
                f,
                Area(right, 412., half, 36.),
                CANCEL,
                labels.text("Back"),
                false,
                !busy,
            );
            return;
        }

        let row = Area(x, 275., w, 44.);
        f.card(row, false);
        input.switch(
            f,
            row,
            FOLLOW,
            "",
            self.follows || self.reset,
            active && self.can_toggle(g),
        );
        i18n::wrapped(
            f,
            labels.text("Show on Lock Screen"),
            x + SP_3,
            297.,
            BODY,
            w - 86.,
            WINDOW_INK,
        );

        if g.prefs.has_overrides() {
            input.button_enabled(
                f,
                Area(x, 329., w, 34.),
                RESET,
                labels.text(if self.reset {
                    "Undo Reset"
                } else {
                    "Reset to Default"
                }),
                false,
                active,
            );
        }
        let message = if self.pending() {
            "Reading wallpapers…"
        } else if self.reset {
            "Both screens will use the FinnOS default. Photos are kept."
        } else if !self.can_toggle(g) {
            "Choose a lock screen picture in the gallery."
        } else if self.follows {
            "The lock screen will follow the desktop."
        } else {
            "Changing the desktop will keep this lock screen picture."
        };
        i18n::wrapped(f, labels.text(message), x, 386., LABEL, w, WINDOW_CAPTION);
        input.button_enabled(
            f,
            Area(x, 412., half, 36.),
            CANCEL,
            labels.text("Cancel"),
            false,
            !busy,
        );
        let enabled = active && self.changed(g);
        input.button_enabled(
            f,
            Area(right, 412., half, 36.),
            SAVE,
            labels.text("Save"),
            enabled,
            enabled,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn draft_applies_only_the_selected_assignments() {
        let home = Some(Photo::Library(0));
        let lock = Some(Photo::Library(1));
        let chosen = Some(Photo::Library(2));
        assert_eq!(projected(home, lock, false, None), (home, lock, false));
        assert_eq!(projected(None, None, true, None), (None, None, true));
        for (follows, previous) in [(false, lock), (false, home), (true, home)] {
            let select =
                |target| projected(home, previous, follows, Some((target, Photo::Library(2))));
            assert_eq!(
                select(Target::Desktop),
                (chosen, if follows { chosen } else { previous }, follows)
            );
            assert_eq!(select(Target::Lock), (home, chosen, false));
            assert_eq!(select(Target::Both), (chosen, chosen, true));
        }
        assert_eq!(
            projected(None, lock, false, Some((Target::Lock, Photo::Library(2)))),
            (None, chosen, false)
        );
    }

    #[test]
    fn a_picker_index_never_selects_the_library_photo_in_the_same_slot() {
        let saved = Some(Photo::Library(0));
        let picked = Photo::Picked(0);
        assert_eq!(picked.library(), None);
        for (target, follows, expected) in [
            (Target::Lock, true, (saved, Some(picked), false)),
            (Target::Desktop, false, (Some(picked), saved, false)),
            (Target::Desktop, true, (Some(picked), Some(picked), true)),
            (Target::Both, false, (Some(picked), Some(picked), true)),
        ] {
            assert_eq!(
                projected(saved, saved, follows, Some((target, picked))),
                expected
            );
        }
    }

    #[test]
    fn shade_only_covers_the_dark_preview_and_does_not_change_the_source() {
        let mut renderer = Renderer::new().unwrap();
        let original = [224, 76, 44, 255];
        let mut source = renderer.frame(1, 1, 1., Theme::default()).unwrap();
        source.pixels.data_mut().copy_from_slice(&original);
        let image = Thumbnail::png(&source.pixels.encode_png().unwrap()).unwrap();

        for scale in [1., 1.25, 2.] {
            for (dark, sample, dim, high_contrast) in [
                (false, false, true, false),
                (true, true, true, false),
                (true, true, true, true),
                (true, true, false, false),
                (false, true, true, false),
                (false, true, true, true),
                (true, false, true, false),
            ] {
                let theme = Theme {
                    dark,
                    high_contrast,
                    ..Theme::default()
                };
                let mut frame = renderer.frame(80, 80, scale, theme).unwrap();
                paint_preview(&mut frame, &image, Area(4., 4., 32., 32.), sample && dim);
                let at = (20. * scale) as u32;
                let pixel = frame.pixels.pixel(at, at).unwrap();
                let rgba = [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()];
                if sample && dim {
                    // Qt Settings, same source, 45% shade. The SDK's dark
                    // surface differs slightly from the legacy color.
                    for (value, reference) in rgba.into_iter().zip([127, 47, 31, 255]) {
                        assert!(value.abs_diff(reference) <= 2, "{rgba:?}");
                    }
                } else {
                    assert_eq!(rgba, original);
                }
                assert_eq!(frame.pixels.pixel(0, 0).unwrap().alpha(), 0);
                let corner = (4. * scale) as u32;
                assert_eq!(frame.pixels.pixel(corner, corner).unwrap().alpha(), 0);
            }
        }
    }
}
