//! Choose among the installed and imported WebP images. The full Settings
//! app continues to handle importing, deleting and other file formats.
use crate::{
    i18n::{self, Language},
    probe, Action, Area, Frame, Input,
};
use finn_native::{
    preferences::wallpaper::{Picture, Target, Wallpaper},
    tokens::*,
    Thumbnail,
};
use std::{
    io,
    process::Command,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Duration,
};

pub const OPEN: usize = 140;
pub const CANCEL: usize = 141;
pub const REFRESH: usize = 142;
pub const PREV: usize = 143;
pub const NEXT: usize = 144;
const DIM: usize = 145;
const SAVE: usize = 146;
const FIRST_TARGET: usize = 147;
const FIRST_IMAGE: usize = 150;
pub const HOME: usize = 153;
pub const END: usize = 154;
const PAGE: usize = 3;
const TARGETS: [(Target, &str); 3] = [
    (Target::Desktop, "Desktop"),
    (Target::Lock, "Lock Screen"),
    (Target::Both, "Both"),
];

fn decode(picture: &Picture) -> io::Result<Thumbnail> {
    if !picture.unchanged() {
        return Err(io::Error::other("Picture changed"));
    }
    let result = probe::bytes(
        Command::new("dwebp")
            .arg(picture.path())
            .args(["-quiet", "-resize", "384", "0", "-o", "-"]),
        Duration::from_secs(6),
    )?;
    Thumbnail::png(&result).ok_or_else(|| io::Error::other("No preview"))
}

fn name(picture: &Picture, labels: Language, frame: &Frame, width: f32) -> String {
    if picture.is_default() {
        let title = labels.text("FinnOS Default");
        return if frame.measure(title, LABEL) <= width {
            title.to_owned()
        } else {
            labels.text("Default").to_owned()
        };
    }
    let file = picture
        .path()
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .replace(['_', '-'], " ");
    let mut chars = file.trim().chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => labels.text("Wallpaper").to_owned(),
    }
}

pub struct Change {
    prefs: Wallpaper,
    target: Target,
    picture: Option<Picture>,
    dim: bool,
}

impl Change {
    pub fn save(self) -> io::Result<()> {
        self.prefs
            .save(self.target, self.picture.as_ref(), self.dim)
    }
}

struct Gallery {
    prefs: Wallpaper,
    dim: bool,
    target: Target,
    items: Vec<Picture>,
    previews: Vec<Option<Thumbnail>>,
    offset: usize,
    selected: Option<usize>,
    message: Option<&'static str>,
}

impl Gallery {
    fn load() -> io::Result<Self> {
        let prefs = Wallpaper::load()?;
        let items = prefs.pictures()?;
        let mut gallery = Self {
            dim: prefs.dim,
            prefs,
            items,
            offset: 0,
            target: Target::Desktop,
            previews: vec![],
            selected: None,
            message: None,
        };
        gallery.reveal_current();
        Ok(gallery)
    }

    fn reveal_current(&mut self) {
        let path = self.prefs.path(self.target);
        if let Some(index) = self.items.iter().position(|p| p.path() == path) {
            self.offset = index / PAGE * PAGE;
        }
    }

    fn load_previews(&mut self) {
        self.previews.clear();
        self.selected = None;
        self.message = self.items.is_empty().then_some("No WebP wallpapers found.");
        for picture in self.items.iter().skip(self.offset).take(PAGE) {
            match decode(picture) {
                Ok(preview) => self.previews.push(Some(preview)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    self.message = Some("Install dwebp to view wallpapers.");
                    self.previews
                        .resize_with((self.items.len() - self.offset).min(PAGE), || None);
                    break;
                }
                Err(_) => {
                    self.message = Some("Some previews are unavailable.");
                    self.previews.push(None);
                }
            }
        }
    }

    fn current(&self, picture: &Picture) -> bool {
        picture.path() == self.prefs.path(self.target)
            && match self.target {
                Target::Desktop => true,
                Target::Lock => !self.prefs.follows_desktop(),
                Target::Both => self.prefs.follows_desktop(),
            }
    }

    fn can_choose(&self) -> bool {
        self.previews.iter().any(Option::is_some)
    }

    fn change(&self) -> Option<Change> {
        let picture = self
            .selected
            .and_then(|i| self.items.get(i))
            .filter(|p| !self.current(p))
            .cloned();
        (picture.is_some() || self.dim != self.prefs.dim).then(|| Change {
            prefs: self.prefs.clone(),
            target: self.target,
            picture,
            dim: self.dim,
        })
    }

    fn activate(&mut self, id: usize) {
        if id == DIM {
            self.dim = !self.dim;
        } else if let Some((target, _)) = id.checked_sub(FIRST_TARGET).and_then(|i| TARGETS.get(i))
        {
            if self.can_choose() && self.target != *target {
                self.target = *target;
                self.selected = None;
                self.reveal_current();
            }
        } else if let Some(at) = id.checked_sub(FIRST_IMAGE) {
            if self.previews.get(at).is_some_and(Option::is_some) {
                self.selected = Some(self.offset + at);
            }
        }
    }
}

#[derive(Default)]
pub struct Editor {
    loading: Option<Receiver<io::Result<Gallery>>>,
    gallery: Option<Gallery>,
    failed: bool,
}

impl Editor {
    pub fn open() -> Self {
        let mut editor = Self::default();
        editor.load(None);
        editor
    }

    fn load(&mut self, current: Option<Gallery>) {
        let (tx, rx) = mpsc::channel();
        self.loading = Some(rx);
        self.failed = false;
        std::thread::spawn(move || {
            let result = current.map_or_else(Gallery::load, Ok).map(|mut gallery| {
                gallery.load_previews();
                gallery
            });
            let _ = tx.send(result);
        });
    }

    pub fn pending(&self) -> bool {
        self.loading.is_some()
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.loading else {
            return false;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(Ok(gallery)) => self.gallery = Some(gallery),
            _ => self.failed = true,
        }
        self.loading = None;
        true
    }

    pub fn activate(&mut self, id: usize) -> Option<Change> {
        if self.pending() {
            return None;
        }
        if id == REFRESH {
            *self = Self::open();
            return None;
        }
        let gallery = self.gallery.as_mut()?;
        let before = gallery.offset;
        match id {
            SAVE => return gallery.change(),
            PREV if gallery.offset >= PAGE => gallery.offset -= PAGE,
            NEXT if gallery.offset + PAGE < gallery.items.len() => gallery.offset += PAGE,
            HOME => gallery.offset = 0,
            END => gallery.offset = gallery.items.len().saturating_sub(1) / PAGE * PAGE,
            _ => gallery.activate(id),
        }
        if gallery.offset == before {
            return None;
        }
        let gallery = self.gallery.take();
        self.load(gallery);
        None
    }

    pub fn paint(
        &self,
        f: &mut Frame,
        input: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    ) {
        let x = left + SP_3;
        let w = width - SP_6;
        let half = (w - SP_2) * 0.5;
        f.label(
            labels.text("Wallpaper"),
            x,
            78.,
            SECTION,
            w - 120.,
            WINDOW_INK,
        );
        if !busy {
            input.button(
                f,
                Area(x, 412., half, 36.),
                CANCEL,
                labels.text("Cancel"),
                false,
            );
            if !self.pending() {
                input.button(
                    f,
                    Area(x + w - 104., 61., 104., 32.),
                    REFRESH,
                    labels.text("Refresh"),
                    false,
                );
            }
        }
        let Some(g) = &self.gallery else {
            i18n::wrapped(
                f,
                labels.text(if self.failed {
                    "Cannot read wallpapers or preferences."
                } else {
                    "Reading wallpapers…"
                }),
                x,
                134.,
                BODY,
                w,
                if self.failed { DANGER } else { WINDOW_CAPTION },
            );
            return;
        };
        let tile = (w - 2. * SP_2) / 3.;
        for (n, (target, caption)) in TARGETS.into_iter().enumerate() {
            let caption = labels.text(caption);
            let a = Area(x + n as f32 * (tile + SP_2), 105., tile, 34.);
            if busy || !g.can_choose() {
                let size = if f.measure(caption, BODY) <= tile - SP_2 {
                    BODY
                } else {
                    LABEL
                };
                f.label(caption, a.0 + 4., 122., size, tile - SP_2, WINDOW_CAPTION);
            } else {
                input.button(f, a, FIRST_TARGET + n, caption, g.target == target);
            }
        }
        if g.items.is_empty() {
            f.card(Area(x, 151., w, 116.), false);
            i18n::wrapped(
                f,
                labels.text("No WebP wallpapers found."),
                x + SP_3,
                193.,
                BODY,
                w - SP_6,
                WINDOW_INK,
            );
            i18n::wrapped(
                f,
                labels.text("Import a picture in full Appearance settings."),
                x + SP_3,
                222.,
                LABEL,
                w - SP_6,
                WINDOW_CAPTION,
            );
        }
        for (index, preview) in g.previews.iter().enumerate() {
            let item = &g.items[g.offset + index];
            let a = Area(x + index as f32 * (tile + SP_2), 151., tile, 116.);
            let action = Action::Control(FIRST_IMAGE + index);
            let selected = g
                .selected
                .map_or_else(|| g.current(item), |id| id == g.offset + index);
            let enabled = !busy && preview.is_some();
            if enabled {
                input.register(a, action);
            }
            let fill = if selected {
                WINDOW_SELECTION
            } else if enabled {
                input.highlight(action).unwrap_or(TILE)
            } else {
                TILE
            };
            let edge = if input.focus == action && enabled {
                WINDOW_INK
            } else if selected {
                f.theme.focus()
            } else {
                WINDOW_DIVIDER
            };
            f.rect(a, R_SM, fill, Some(edge));
            if let Some(image) = preview {
                f.cover(image, Area(a.0 + 4., a.1 + 4., tile - 8., 80.), R_SM);
            } else {
                i18n::wrapped(
                    f,
                    labels.text("Unavailable"),
                    a.0 + SP_2,
                    a.1 + 44.,
                    LABEL,
                    tile - SP_4,
                    WINDOW_HINT,
                );
            }
            let space = if selected { tile - 30. } else { tile - SP_4 };
            let caption = name(item, labels, f, space);
            f.label(&caption, a.0 + SP_2, a.1 + 100., LABEL, space, WINDOW_INK);
            if selected {
                f.rect(
                    Area(a.0 + tile - 17., a.1 + 96., 8., 8.),
                    R_PILL,
                    f.theme.focus(),
                    None,
                );
            }
        }
        if !g.items.is_empty() {
            let title = labels
                .text("%1 of %2")
                .replace("%1", &(g.offset / PAGE + 1).to_string())
                .replace("%2", &g.items.len().div_ceil(PAGE).to_string());
            f.label(
                &title,
                x + (w - f.measure(&title, LABEL)) / 2.,
                291.,
                LABEL,
                w / 3.,
                WINDOW_CAPTION,
            );
            if !busy && g.offset > 0 {
                input.button(
                    f,
                    Area(x, 275., tile, 32.),
                    PREV,
                    labels.text("Previous"),
                    false,
                );
            }
            if !busy && g.offset + PAGE < g.items.len() {
                input.button(
                    f,
                    Area(x + w - tile, 275., tile, 32.),
                    NEXT,
                    labels.text("Next"),
                    false,
                );
            }
        }
        let row = Area(x, 320., w, 44.);
        f.card(row, false);
        let dim = labels.text("Dim wallpaper in Dark Mode");
        if f.measure(dim, BODY) <= w - 86. {
            input.switch(f, row, DIM, dim, g.dim, !busy);
        } else {
            input.switch(f, row, DIM, "", g.dim, !busy);
            i18n::wrapped(f, dim, x + SP_3, 342., BODY, w - 86., WINDOW_INK);
        }
        let status = match g.target {
            Target::Both => "The lock screen will follow the desktop.",
            Target::Lock => "Choose a separate lock screen wallpaper.",
            Target::Desktop if g.prefs.follows_desktop() => "The lock screen follows the desktop.",
            _ => "The lock screen uses a separate wallpaper.",
        };
        i18n::wrapped(
            f,
            labels.text(if g.items.is_empty() {
                status
            } else {
                g.message.unwrap_or(status)
            }),
            x,
            386.,
            LABEL,
            w,
            WINDOW_CAPTION,
        );
        let save = Area(x + half + SP_2, 412., half, 36.);
        if !busy && g.change().is_some() {
            input.button(f, save, SAVE, labels.text("Save"), true);
        } else {
            f.rect(save, R_SM, TILE, Some(WINDOW_DIVIDER));
            f.label(
                labels.text("Save"),
                save.0 + (half - f.measure(labels.text("Save"), BODY)) / 2.,
                430.,
                BODY,
                half,
                WINDOW_HINT,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn interrupted_load_cannot_expose_a_preview_or_save_target() {
        let (tx, rx) = mpsc::channel();
        let mut editor = Editor {
            loading: Some(rx),
            ..Editor::default()
        };
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut input = Input::default();
        editor.paint(&mut frame, &mut input, 0., 360., false, Language::English);
        assert_eq!(input.hit(280., 78.), Action::None);
        assert_eq!(input.hit(80., 430.), Action::Control(CANCEL));
        assert!(editor.pending() && !editor.poll());
        drop(tx);
        assert!(editor.poll() && editor.failed && !editor.pending());
        input.chrome(&mut frame, 360.);
        editor.paint(&mut frame, &mut input, 0., 360., false, Language::English);
        assert_eq!(input.hit(280., 78.), Action::Control(REFRESH));
        assert_eq!(input.hit(80., 200.), Action::None);
        assert_eq!(input.hit(263., 430.), Action::None);
        assert!(editor.activate(SAVE).is_none());
    }
}
