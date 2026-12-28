//! Review the wallpaper pair separately from choosing or importing a photo.
use super::{
    i18n, mpsc, name, preview, Area, Change, Choice, Frame, Gallery, Input, Language, Receiver,
    Target, Thumbnail, TryRecvError, CANCEL, PAGE, REFRESH, SAVE,
};
use finn_native::tokens::*;

pub const OPEN: usize = super::CONFIRM + 1;
pub(super) const FOLLOW: usize = OPEN + 1;
const RESET: usize = OPEN + 2;

type Extra = Vec<(usize, Thumbnail)>;

pub(super) struct Options {
    desktop: Option<usize>,
    lock: Option<usize>,
    default: Option<usize>,
    follows: bool,
    reset: bool,
    loading: Option<Receiver<Extra>>,
    extra: Extra,
}

impl Options {
    pub(super) fn open(g: &Gallery) -> Self {
        let current = |target| {
            g.items
                .iter()
                .position(|p| p.path() == g.prefs.path(target))
        };
        let desktop = current(Target::Desktop);
        let lock = current(Target::Lock);
        let default = g.items.iter().position(|p| p.is_default());
        // Use the exact previews already reviewed. Only decode off-page
        // images needed for these two cards, at most once per image.
        let mut missing = Vec::new();
        for i in [desktop, lock, default].into_iter().flatten() {
            if !(g.offset..g.offset + PAGE).contains(&i) && !missing.iter().any(|(at, _)| *at == i)
            {
                missing.push((i, g.items[i].clone()));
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
            desktop,
            lock,
            default,
            follows: g.prefs.follows_desktop(),
            reset: false,
            loading,
            extra: Vec::new(),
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
        at.checked_sub(g.offset)
            .and_then(|slot| g.previews.get(slot))
            .and_then(Option::as_ref)
            .or_else(|| self.extra.iter().find(|(i, _)| *i == at).map(|(_, t)| t))
    }

    fn can_toggle(&self, g: &Gallery) -> bool {
        !self.pending()
            && !self.reset
            && (!g.prefs.follows_desktop()
                || self.desktop.and_then(|at| self.preview(g, at)).is_some())
    }

    fn changed(&self, g: &Gallery) -> bool {
        self.reset || self.follows != g.prefs.follows_desktop()
    }

    pub(super) fn activate(&mut self, g: &Gallery, id: usize) -> Option<Change> {
        if self.pending() {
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
                    let at = self.desktop?;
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
        g: &Gallery,
        f: &mut Frame,
        input: &mut Input,
        bounds: Area,
        busy: bool,
        labels: Language,
    ) {
        let Area(x, _, w, _) = bounds;
        let half = (w - SP_2) * 0.5;
        let right = x + half + SP_2;
        let active = !busy && !self.pending();
        let lock = if self.follows {
            self.desktop
        } else {
            self.lock
        };
        f.label(
            labels.text("Wallpaper"),
            x,
            78.,
            SECTION,
            w - 112.,
            WINDOW_INK,
        );
        input.button_enabled(
            f,
            Area(x + w - 104., 61., 104., 32.),
            REFRESH,
            labels.text("Refresh"),
            false,
            active,
        );
        for (left, caption, at, target) in [
            (x, "Desktop", self.desktop, Target::Desktop),
            (
                right,
                "Lock Screen",
                lock,
                if self.follows {
                    Target::Desktop
                } else {
                    Target::Lock
                },
            ),
        ] {
            let at = if self.reset { self.default } else { at };
            let inner = half - SP_4;
            f.card(Area(left, 105., half, 158.), false);
            f.label(
                labels.text(caption),
                left + SP_2,
                122.,
                BODY,
                inner,
                WINDOW_INK,
            );
            let area = Area(left + SP_2, 138., inner, 94.);
            if let Some(image) = at.and_then(|i| self.preview(g, i)) {
                f.cover(image, area, R_SM);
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
                    185.,
                    LABEL,
                    inner - SP_4,
                    WINDOW_CAPTION,
                );
            }
            let caption = if self.reset || g.prefs.uses_default(target) {
                labels.text("FinnOS Default").to_owned()
            } else if let Some(i) = at {
                name(&g.items[i], labels, f, inner)
            } else {
                String::new()
            };
            f.label(&caption, left + SP_2, 247., LABEL, inner, WINDOW_CAPTION);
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
