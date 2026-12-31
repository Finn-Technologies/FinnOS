//! Choose an installed wallpaper or import a local static photo.
mod options;
mod places;
mod preview;
mod trash;
use crate::{
    i18n::{self, Language},
    Action, Area, Frame, Input,
};
use finn_native::{
    preferences::wallpaper::{Picture, Target, Wallpaper},
    tokens::*,
    window::{NamedKey, ToastKind},
    Thumbnail,
};
pub use options::OPEN as OPTIONS;
use places::{Folder, Location, Picker, Place, PLACES};
use rustix::fs::{open, Mode, OFlags};
use std::{
    fs::File,
    io,
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
};
pub use trash::CONFIRM;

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
pub const ADD: usize = 155;
const FIRST_PLACE: usize = 410;
pub const UP: usize = FIRST_PLACE + PLACES.len();
const PHOTOS: usize = UP + 1;
const PAGE: usize = 3;
const TARGETS: [(Target, &str); 3] = [
    (Target::Desktop, "Desktop"),
    (Target::Lock, "Lock Screen"),
    (Target::Both, "Both"),
];

// The same slot opens a folder or selects a photo, and its close button
// identifies a different file as soon as the visible gallery changes.
// A pending Preview or Save press also belongs to the old selection.
fn gallery_action(id: usize) -> bool {
    id == SAVE
        || id == options::OPEN
        || (FIRST_IMAGE..FIRST_IMAGE + PAGE).contains(&id)
        || (trash::FIRST..CONFIRM).contains(&id)
}

fn open_picture(picture: &Picture, location: Option<&Location>) -> io::Result<File> {
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let file = match location {
        Some(folder) => folder.open_picture(picture, flags)?,
        None => File::from(open(picture.path(), flags, Mode::empty()).map_err(io::Error::other)?),
    };
    if !picture.matches_file(&file) {
        return Err(io::Error::other("Picture changed"));
    }
    Ok(file)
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

// A target can be showing an effective wallpaper from a different page.
// Only use photos already inspected when loading the library. Never open a
// path or echo an unchecked preference in the paint loop.
fn heading_picture<'a>(
    items: &'a [Picture],
    desktop: &Path,
    lock: &Path,
    target: Target,
    selected: Option<usize>,
) -> Option<(&'static str, &'a Picture)> {
    let active = match target {
        Target::Lock => Some(lock),
        Target::Both if desktop != lock => None,
        _ => Some(desktop),
    };
    if let Some(picture) = selected.and_then(|i| items.get(i)) {
        if active != Some(picture.path()) {
            return Some(("Selected", picture));
        }
    }
    let path = active?;
    let picture = items.iter().find(|p| p.path() == path)?;
    Some(("Current", picture))
}

pub struct Change {
    prefs: Wallpaper,
    target: Target,
    choice: Choice,
    dim: bool,
}

enum Choice {
    Reset,
    Library(Option<Picture>),
    Import(Picture, Location),
    Original(Picture, Location),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Applied(Target),
    Reset(Target),
    Moved,
}

impl Notice {
    pub fn message(self, labels: Language) -> (String, ToastKind) {
        let (text, kind) = match self {
            Self::Applied(Target::Desktop) => ("Desktop wallpaper updated", ToastKind::Success),
            Self::Applied(Target::Lock) => ("Lock Screen wallpaper updated", ToastKind::Success),
            Self::Applied(Target::Both) => (
                "Desktop & Lock Screen wallpaper updated",
                ToastKind::Success,
            ),
            Self::Reset(Target::Both) => ("Restored FinnOS default wallpaper", ToastKind::Success),
            Self::Reset(Target::Desktop) => ("Desktop wallpaper reset", ToastKind::Success),
            Self::Reset(Target::Lock) => ("Lock Screen follows Desktop", ToastKind::Info),
            Self::Moved => ("Photo moved to Trash", ToastKind::Info),
        };
        (labels.text(text).into(), kind)
    }
}

impl Choice {
    fn notice(&self, target: Target) -> Option<Notice> {
        match self {
            Self::Reset => Some(Notice::Reset(target)),
            Self::Library(None) => None, // Dimming only.
            _ => Some(Notice::Applied(target)),
        }
    }
}

fn already_applied(prefs: &Wallpaper, target: Target, picture: &Picture) -> bool {
    picture.path() == prefs.path(target)
        && match target {
            Target::Desktop => true,
            Target::Lock => !prefs.follows_desktop(),
            Target::Both => prefs.follows_desktop(),
        }
}

impl Change {
    // Keep the selected destination until the worker verifies the file.
    pub fn notice(&self) -> Option<Notice> {
        // Reusing the original also allows a dimming-only save.
        if let Choice::Original(picture, _) = &self.choice {
            if already_applied(&self.prefs, self.target, picture) {
                return None;
            }
        }
        self.choice.notice(self.target)
    }

    pub fn save(self) -> io::Result<()> {
        match self.choice {
            Choice::Reset => self.prefs.reset(self.target),
            Choice::Library(picture) => self.prefs.save(self.target, picture.as_ref(), self.dim),
            Choice::Original(picture, location) => {
                let _file = open_picture(&picture, Some(&location))
                    .map_err(|_| io::Error::other("Picture changed. Refresh and try again."))?;
                self.prefs.save(self.target, Some(&picture), self.dim)
            }
            Choice::Import(picture, location) => {
                let file = open_picture(&picture, Some(&location))
                    .map_err(|_| io::Error::other("Picture changed. Refresh and try again."))?;
                self.prefs.import(self.target, &picture, file, self.dim)
            }
        }
    }
}

struct Gallery {
    prefs: Wallpaper,
    place: Option<Picker>,
    folders: Vec<Folder>,
    return_to: Option<Folder>,
    dim: bool,
    target: Target,
    items: Vec<Picture>,
    previews: Vec<Option<preview::Tile>>,
    previous: Vec<Option<preview::Tile>>,
    trash: Option<trash::Controls>,
    offset: usize,
    selected: Option<usize>,
    message: Option<&'static str>,
}

impl Gallery {
    fn load(target: Target) -> io::Result<Self> {
        let prefs = Wallpaper::load()?;
        let items = prefs.pictures()?;
        let mut gallery = Self {
            dim: prefs.dim,
            prefs,
            place: None,
            folders: Vec::new(),
            return_to: None,
            items,
            offset: 0,
            target,
            previews: vec![],
            previous: vec![],
            trash: None,
            selected: None,
            message: None,
        };
        gallery.reveal_current();
        Ok(gallery)
    }

    fn picker(&self, place: Picker, offset: usize) -> Self {
        Self {
            prefs: self.prefs.clone(),
            dim: self.dim,
            target: self.target,
            place: Some(place),
            folders: Vec::new(),
            return_to: None,
            items: Vec::new(),
            previews: Vec::new(),
            previous: Vec::new(),
            trash: None,
            selected: None,
            offset,
            message: None,
        }
    }

    fn reveal_current(&mut self) {
        let path = self.prefs.path(self.target);
        if let Some(index) = self.items.iter().position(|p| p.path() == path) {
            self.offset = index / PAGE * PAGE;
        }
    }

    fn len(&self) -> usize {
        self.folders.len() + self.items.len()
    }

    fn load_previews(&mut self) {
        // Only the wallpaper library keeps one previous page. Never
        // keep other folders' images in the picker or reuse failures.
        let mut earlier = std::mem::take(&mut self.previous);
        if self.place.is_none() {
            self.previous = std::mem::take(&mut self.previews);
        } else {
            self.previews.clear();
        }
        self.trash = None;
        self.selected = None;
        if let (0, Some(place)) = (self.len(), &mut self.place) {
            match place.list() {
                Ok((folders, items)) => {
                    self.folders = folders;
                    self.items = items;
                    if let Some(index) = self
                        .return_to
                        .as_ref()
                        .and_then(|f| f.position(&self.folders))
                    {
                        self.offset = index / PAGE * PAGE;
                    } else {
                        self.offset = self.offset.min(self.len().saturating_sub(1) / PAGE * PAGE);
                    }
                }
                Err(_) => {
                    self.message = Some("Cannot read photo folder.");
                    return;
                }
            }
        }
        self.message = (self.len() == 0).then_some("No wallpapers found.");
        for index in self.offset..self.len().min(self.offset + PAGE) {
            if index < self.folders.len() {
                self.previews.push(None);
                continue;
            }
            let picture = &self.items[index - self.folders.len()];
            let source = self
                .place
                .as_ref()
                .map(|place| place.source(picture).ok_or(preview::INVALID));
            let old = earlier.get_mut(self.previews.len()).and_then(Option::take);
            match source
                .transpose()
                .and_then(|dir| preview::tile(picture, dir, old))
            {
                Ok(preview) => self.previews.push(Some(preview)),
                Err(message) => {
                    // Keep showing other formats when one helper is absent.
                    if self.message.is_none() || message != preview::INVALID {
                        self.message = Some(message);
                    }
                    self.previews.push(None);
                }
            }
        }
        self.trash = trash::Controls::load(self);
    }

    fn reusing(&self) -> bool {
        match &self.place {
            Some(Picker::Photos(_)) => true,
            Some(Picker::Folder(place)) => place.place == Place::Library && place.at_root(),
            None => false,
        }
    }

    fn current(&self, picture: &Picture) -> bool {
        (self.place.is_none() || self.reusing())
            && already_applied(&self.prefs, self.target, picture)
    }

    fn can_choose(&self) -> bool {
        self.previews.iter().any(Option::is_some)
    }

    fn new_picture(&self) -> Option<&Picture> {
        self.selected
            .and_then(|i| self.items.get(i))
            .filter(|p| !self.current(p) || self.dim != self.prefs.dim && self.reusing())
    }

    fn can_save(&self) -> bool {
        self.new_picture().is_some() || self.place.is_none() && self.dim != self.prefs.dim
    }

    fn visible_preview(&self, index: usize) -> Option<&Thumbnail> {
        let slot = self
            .folders
            .len()
            .checked_add(index)?
            .checked_sub(self.offset)?;
        self.previews.get(slot)?.as_ref().map(|tile| &tile.image)
    }

    fn can_preview_pick(&self) -> bool {
        self.place.is_some()
            && self.new_picture().is_some()
            && self
                .selected
                .and_then(|i| self.visible_preview(i))
                .is_some()
    }

    fn change(&self) -> Option<Change> {
        if !self.can_save() {
            return None;
        }
        let picture = self.new_picture().cloned();
        let choice = match &self.place {
            Some(place) => {
                let picture = picture?;
                let location = place.source(&picture)?.clone();
                if self.reusing() {
                    Choice::Original(picture, location)
                } else {
                    Choice::Import(picture, location)
                }
            }
            None => Choice::Library(picture),
        };
        Some(Change {
            prefs: self.prefs.clone(),
            target: self.target,
            choice,
            dim: self.dim,
        })
    }

    fn activate(&mut self, id: usize) {
        if id == DIM && self.place.is_none() {
            self.dim = !self.dim;
        } else if let Some((target, _)) = id.checked_sub(FIRST_TARGET).and_then(|i| TARGETS.get(i))
        {
            if self.can_choose() && self.target != *target {
                self.target = *target;
                if self.place.is_none() {
                    self.selected = None;
                    self.reveal_current();
                }
            }
        } else if let Some(at) = id.checked_sub(FIRST_IMAGE) {
            if self.previews.get(at).is_some_and(Option::is_some) {
                self.selected = (self.offset + at).checked_sub(self.folders.len());
            }
        }
    }
}

#[derive(Default)]
pub struct Editor {
    lock_first: bool,
    loading: Option<Receiver<io::Result<Gallery>>>,
    gallery: Option<Gallery>,
    library: Option<Gallery>,
    review: Option<trash::Review>,
    options: Option<options::Options>,
    focus_after_load: Option<usize>,
    tiles_presented: bool,
    failed: bool,
}

impl Editor {
    pub fn open() -> Self {
        Self::start(false)
    }

    pub fn for_lock() -> Self {
        Self::start(true)
    }

    fn start(lock_first: bool) -> Self {
        let mut editor = Self {
            lock_first,
            ..Self::default()
        };
        editor.load(None);
        editor
    }

    fn load(&mut self, current: Option<Gallery>) {
        self.load_with_selection(current, None);
    }

    fn load_with_selection(&mut self, current: Option<Gallery>, selection: Option<usize>) {
        let (tx, rx) = mpsc::channel();
        self.tiles_presented = false;
        self.loading = Some(rx);
        self.failed = false;
        let initial = if self.lock_first {
            Target::Lock
        } else {
            Target::Desktop
        };
        std::thread::spawn(move || {
            let result = current
                .map_or_else(|| Gallery::load(initial), Ok)
                .map(|mut gallery| {
                    gallery.load_previews();
                    gallery.selected = selection.filter(|i| {
                        i.checked_sub(gallery.offset)
                            .and_then(|slot| gallery.previews.get(slot))
                            .is_some_and(Option::is_some)
                    });
                    gallery
                });
            let _ = tx.send(result);
        });
    }

    pub fn pending(&self) -> bool {
        self.loading.is_some() || self.options.as_ref().is_some_and(options::Options::pending)
    }

    pub fn key(&self, key: NamedKey, input: &mut Input) -> Option<usize> {
        let Action::Control(id) = input.focus else {
            return None;
        };
        // Cancel can close a loading page or a review. A failed read
        // still offers Refresh even though there are no tiles.
        if id == CANCEL {
            return input.choice_key(key, id..id + 1);
        }
        if self.pending() || self.review.is_some() {
            return None;
        }
        if id == REFRESH
            && !self
                .options
                .as_ref()
                .is_some_and(options::Options::previewing)
        {
            return input.choice_key(key, id..id + 1);
        }
        if !self.tiles_presented {
            return None;
        }
        // Stay in the visible row. In particular, a photo and its trash
        // badge are separate controls even when their targets overlap.
        let row = if let Some(options) = &self.options {
            if id == SAVE && !options.previewing() {
                id..id + 1
            } else {
                options.choices()
            }
        } else if matches!(id, ADD | PREV | NEXT | PHOTOS | options::OPEN | SAVE) {
            id..id + 1
        } else if (FIRST_PLACE..=UP).contains(&id) {
            let start = FIRST_PLACE + (id - FIRST_PLACE) / PAGE * PAGE;
            start..start + PAGE
        } else if (FIRST_TARGET..FIRST_TARGET + TARGETS.len()).contains(&id) {
            FIRST_TARGET..FIRST_TARGET + TARGETS.len()
        } else if id == DIM {
            DIM..DIM + 1
        } else {
            FIRST_IMAGE..FIRST_IMAGE + PAGE
        };
        input.choice_key(key, row)
    }

    pub fn delete_target(&self, focus: Action) -> Option<usize> {
        let Action::Control(id) = focus else {
            return None;
        };
        let slot = id.checked_sub(FIRST_IMAGE)?;
        if !self.tiles_presented
            || self.review.is_some()
            || self.options.is_some()
            || !self.gallery.as_ref()?.trash.as_ref()?.enabled(slot)
        {
            return None;
        }
        Some(trash::FIRST + slot)
    }

    pub fn return_from_search(&mut self) {
        // A reset or removal always needs a fresh review. Keep the
        // underlying selection and any unsaved preview or picker edits.
        self.review = None;
        self.focus_after_load = None;
    }

    pub fn reviewing(&self) -> bool {
        self.review.is_some()
    }

    pub fn dismiss_review(&mut self) -> Option<usize> {
        if self.options.take().is_some() {
            return Some(options::OPEN);
        }
        self.review.take().map(|review| FIRST_IMAGE + review.slot)
    }

    pub fn removal(&mut self) -> Option<trash::Request> {
        let review = self
            .review
            .as_mut()
            .filter(|r| r.ready && r.error.is_none())?;
        review.ready = false;
        Some(review.request.clone())
    }

    pub fn removed(&mut self, error: Option<String>) -> Option<Notice> {
        let review = self.review.as_mut()?;
        if let Some(error) = error {
            review.error = Some(error);
            // A stale or unverifiable entry must be listed again before
            // it can produce another request, even after leaving review.
            if let Some(g) = &mut self.gallery {
                g.trash = None;
            }
            return None;
        }
        let mut g = self.gallery.take()?;
        let removed = g.offset + review.slot;
        // Reload both previews and controls after a reset or Trash move.
        g.previous.clear();
        g.previews.clear();
        if let Some((target, after)) = review.request.reset.take() {
            // Reset alone never moves a photo. Reload the controls and
            // require a fresh review even if the user still wants to move it.
            g.prefs = after;
            self.focus_after_load = Some(FIRST_IMAGE + review.slot);
            self.review = None;
            let selection = g.selected.filter(|&i| i != removed);
            self.load_with_selection(Some(g), selection);
            return Some(Notice::Reset(target));
        }
        g.items.remove(removed);
        g.offset = g.offset.min(g.len().saturating_sub(1) / PAGE * PAGE);
        // Keep the draft (including dimming) when a different copy moves.
        let selection = g
            .selected
            .filter(|&i| i != removed)
            .map(|i| i - usize::from(i > removed));
        self.review = None;
        self.focus_after_load = Some(FIRST_IMAGE);
        self.load_with_selection(Some(g), selection);
        Some(Notice::Moved)
    }

    #[cfg(target_os = "linux")]
    pub fn drop_photo(&mut self, path: std::path::PathBuf) -> bool {
        if !self.tiles_presented
            || self.pending()
            || self.options.is_some()
            || self.review.is_some()
            || self.library.is_some()
        {
            return false;
        }
        let Some(library) = self.gallery.take() else {
            return false;
        };
        let mut picker = library.picker(Picker::Folder(Location::new(Place::Home)), 0);
        self.library = Some(library);
        self.tiles_presented = false;
        self.focus_after_load = Some(FIRST_IMAGE);
        let (tx, rx) = mpsc::channel();
        self.loading = Some(rx);
        std::thread::spawn(move || {
            // A drop is a choice in the picker. Keep the existing draft
            // until Import or Apply is explicitly confirmed by the user.
            match Location::dropped(&path) {
                Ok((location, picture)) => {
                    picker.place = Some(Picker::Folder(location));
                    picker.items.push(picture);
                    picker.load_previews();
                    if picker.can_choose() {
                        picker.selected = Some(0);
                    }
                }
                Err(_) => picker.message = Some("Choose a supported photo in your home folder."),
            }
            let _ = tx.send(Ok(picker));
        });
        true
    }

    pub fn dismiss_picker(&mut self) -> bool {
        let Some(library) = self.library.take() else {
            return false;
        };
        self.loading = None;
        self.failed = false;
        self.focus_after_load = None;
        self.tiles_presented = false;
        self.gallery = Some(library);
        true
    }

    pub fn poll(&mut self) -> bool {
        if let Some(options) = &mut self.options {
            return options.poll();
        }
        let Some(rx) = &self.loading else {
            return false;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(Ok(mut gallery)) => {
                if let Some(folder) = gallery.return_to.take() {
                    // Never let Return activate a replacement at the old
                    // slot when the folder is no longer listed.
                    self.focus_after_load = folder
                        .position(&gallery.folders)
                        .and_then(|n| n.checked_sub(gallery.offset))
                        .filter(|&slot| slot < PAGE)
                        .map(|slot| FIRST_IMAGE + slot);
                }
                self.gallery = Some(gallery);
            }
            _ => self.failed = true,
        }
        self.loading = None;
        true
    }

    pub fn activate(&mut self, id: usize) -> Option<Change> {
        if self.pending() || self.review.is_some() || (!self.tiles_presented && gallery_action(id))
        {
            return None;
        }
        // A preview has no Refresh or Save. In particular F5 must not
        // silently replace the gallery and discard the underlying draft.
        if let Some(options) = &mut self.options {
            if id != REFRESH || options.previewing() {
                return options.activate(self.gallery.as_ref()?, id);
            }
        }
        if id == REFRESH {
            *self = Self::start(self.lock_first);
            self.focus_after_load = Some(REFRESH);
            return None;
        }
        if id == options::OPEN {
            let g = self.gallery.as_ref()?;
            if self.tiles_presented && (g.place.is_none() || g.can_preview_pick()) {
                self.options = Some(options::Options::open(g, self.library.as_ref()));
            }
            return None;
        }
        if id == ADD && self.library.is_none() {
            let gallery = self.gallery.take()?;
            let picker = gallery.picker(Picker::Folder(Location::new(Place::Pictures)), 0);
            self.library = Some(gallery);
            self.focus_after_load = Some(FIRST_PLACE);
            self.load(Some(picker));
            return None;
        }
        let gallery = self.gallery.as_mut()?;
        if let Some(slot) = id.checked_sub(trash::FIRST) {
            self.review = gallery.trash.as_ref()?.review(slot);
            return None;
        }
        if let Some(picker) = &gallery.place {
            let current = picker.folder();
            let destination = if let Some(place) =
                id.checked_sub(FIRST_PLACE).and_then(|i| PLACES.get(i))
            {
                (current.is_none_or(|dir| dir.place != *place || !dir.at_root())
                    || gallery.len() == 0)
                    .then(|| (Picker::Folder(Location::new(*place)), 0))
            } else if id == PHOTOS {
                (current.is_some() || gallery.len() == 0).then(|| (Picker::Photos(Vec::new()), 0))
            } else if id == UP {
                current
                    .and_then(Location::up)
                    .map(|(dir, offset)| (Picker::Folder(dir), offset))
            } else if (FIRST_IMAGE..FIRST_IMAGE + PAGE).contains(&id) {
                gallery
                    .folders
                    .get(gallery.offset + id - FIRST_IMAGE)
                    .and_then(|folder| current?.down(folder, gallery.offset))
                    .map(|place| (Picker::Folder(place), 0))
            } else {
                None
            };
            if let Some((place, offset)) = destination {
                let mut picker = gallery.picker(place, offset);
                if id == UP {
                    picker.return_to = current.and_then(Location::current_folder).cloned();
                }
                self.gallery = None;
                self.focus_after_load = Some(if id == PHOTOS || (FIRST_PLACE..UP).contains(&id) {
                    id
                } else {
                    FIRST_IMAGE
                });
                self.load(Some(picker));
                return None;
            }
        }
        let before = gallery.offset;
        match id {
            SAVE => return gallery.change(),
            PREV if gallery.offset >= PAGE => gallery.offset -= PAGE,
            NEXT if gallery.offset + PAGE < gallery.len() => gallery.offset += PAGE,
            HOME => gallery.offset = 0,
            END => gallery.offset = gallery.len().saturating_sub(1) / PAGE * PAGE,
            _ => gallery.activate(id),
        }
        if gallery.offset == before {
            return None;
        }
        let gallery = self.gallery.take();
        self.focus_after_load = Some(FIRST_IMAGE);
        self.load(gallery);
        None
    }

    fn restore_focus(&mut self, input: &mut Input) {
        // Navigation can replace a page while the pointer is down. Forget
        // the old mapping even if loading finished between two frames.
        if !self.tiles_presented {
            input.forget_buttons(gallery_action);
            self.tiles_presented = self.gallery.is_some() && !self.pending();
        }
        // An intermediate loading frame has no tile or place targets.
        // Give fast and slow reads the same focus, without stealing it
        // if the user has already navigated to Cancel or the sidebar.
        if self.pending() {
            return;
        }
        let Some(id) = self.focus_after_load.take() else {
            return;
        };
        if input.focus != Action::None {
            return;
        }
        let Some(g) = &self.gallery else { return };
        let target = if id == FIRST_IMAGE {
            g.previews
                .iter()
                .enumerate()
                .find(|(n, preview)| g.offset + n < g.folders.len() || preview.is_some())
                .map_or(REFRESH, |(n, _)| FIRST_IMAGE + n)
        } else {
            id
        };
        input.focus = Action::Control(target);
    }

    pub fn paint(
        &mut self,
        f: &mut Frame,
        input: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    ) {
        self.restore_focus(input);
        input.toast_below(448.);
        let x = left + SP_3;
        let w = width - SP_6;
        if let Some(options) = &self.options {
            options.paint(self, f, input, Area(x, 61., w, 387.), busy, labels);
            return;
        }
        if let (Some(review), Some(g)) = (&mut self.review, &self.gallery) {
            review.paint(g, f, input, Area(x, 61., w, 387.), busy, labels);
            return;
        }
        let half = (w - SP_2) * 0.5;
        let picking = self.library.is_some();
        let can_add = !picking && !busy && self.gallery.is_some();
        let can_preview =
            picking && !busy && self.gallery.as_ref().is_some_and(Gallery::can_preview_pick);
        let caption = self.gallery.as_ref().filter(|_| !picking).and_then(|g| {
            heading_picture(
                &g.items,
                g.prefs.path(Target::Desktop),
                g.prefs.path(Target::Lock),
                g.target,
                g.selected,
            )
        });
        let available = w - if can_add || can_preview { 218. } else { 112. };
        let title = labels.text(
            if picking
                && (!can_preview
                    || f.measure(labels.text("Choose Wallpaper Photo"), LABEL) <= available)
            {
                "Choose Wallpaper Photo"
            } else {
                "Wallpaper"
            },
        );
        let size = if f.measure(title, SECTION) <= available {
            SECTION
        } else {
            LABEL
        };
        f.label(
            title,
            x,
            if picking || caption.is_some() {
                67.
            } else {
                78.
            },
            size,
            available,
            WINDOW_INK,
        );
        if let Some((role, picture)) = caption {
            let role = labels.text(role);
            let offset = f.measure(role, LABEL) + SP_2;
            f.label(role, x, 86., LABEL, available, WINDOW_CAPTION);
            let room = available - offset;
            let title = name(picture, labels, f, room);
            f.label(&title, x + offset, 86., LABEL, room, WINDOW_INK);
        }
        if !busy {
            input.button(
                f,
                Area(x, 412., half, 36.),
                CANCEL,
                labels.text("Cancel"),
                false,
            );
            if !self.pending() {
                if can_add || can_preview {
                    input.button(
                        f,
                        Area(x + w - 210., 61., 98., 32.),
                        if picking { options::OPEN } else { ADD },
                        labels.text(if picking { "Preview" } else { "Add" }),
                        false,
                    );
                }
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
        if let Some(picker) = &g.place {
            let place = picker.folder();
            let caption = match place {
                Some(dir) => dir.caption(labels.text(dir.place.label()), f, available),
                None => labels.text("Your Photos").to_owned(),
            };
            f.label(&caption, x, 86., LABEL, available, WINDOW_CAPTION);
            for (n, folder) in PLACES.into_iter().enumerate() {
                let a = Area(
                    x + (n % PAGE) as f32 * (tile + SP_2),
                    100. + (n / PAGE) as f32 * 34.,
                    tile,
                    28.,
                );
                let caption = labels.text(folder.label());
                input.button_enabled(
                    f,
                    a,
                    FIRST_PLACE + n,
                    caption,
                    place.is_some_and(|dir| folder == dir.place && dir.at_root()),
                    !busy,
                );
            }
            input.button_enabled(
                f,
                Area(x + w - tile, 134., tile, 28.),
                UP,
                labels.text("Up"),
                false,
                !busy && place.is_some_and(Location::can_go_up),
            );
        }
        let targets_y = if picking { 330. } else { 105. };
        if picking {
            f.label(labels.text("Apply to"), x, 317., LABEL, w, WINDOW_CAPTION);
        }
        for (n, (target, caption)) in TARGETS.into_iter().enumerate() {
            let caption = labels.text(caption);
            let a = Area(x + n as f32 * (tile + SP_2), targets_y, tile, 34.);
            if busy || !g.can_choose() {
                let size = if f.measure(caption, BODY) <= tile - SP_2 {
                    BODY
                } else {
                    LABEL
                };
                f.label(
                    caption,
                    a.0 + 4.,
                    targets_y + 17.,
                    size,
                    tile - SP_2,
                    WINDOW_CAPTION,
                );
            } else {
                input.button(f, a, FIRST_TARGET + n, caption, g.target == target);
            }
        }
        let top = if picking { 170. } else { 151. };
        if !busy && g.len() > PAGE {
            input.drag_page_area(Area(x, top, w, 267. - top), PREV, NEXT);
        }
        #[cfg(target_os = "linux")]
        let file_over = can_add && input.file_drop_target(Area(x, top, w, 267. - top));
        if g.len() == 0 {
            f.card(Area(x, top, w, 267. - top), false);
            i18n::wrapped(
                f,
                labels.text(g.message.unwrap_or("No wallpapers found.")),
                x + SP_3,
                193.,
                BODY,
                w - SP_6,
                WINDOW_INK,
            );
            i18n::wrapped(
                f,
                labels.text(if picking {
                    "Choose another folder or open full Settings."
                } else {
                    "Add a PNG, JPEG, WebP or BMP from a local folder."
                }),
                x + SP_3,
                222.,
                LABEL,
                w - SP_6,
                WINDOW_CAPTION,
            );
        }
        for (index, preview) in g.previews.iter().enumerate() {
            let i = g.offset + index;
            let a = Area(x + index as f32 * (tile + SP_2), top, tile, 267. - top);
            if let Some(folder) = g.folders.get(i) {
                let ink = input.button_surface(f, a, FIRST_IMAGE + index, false, !busy);
                if f.has_icon("Folder") {
                    f.icon("Folder", a.0 + tile * 0.5 - 12., top + 22.);
                } else {
                    let kind = labels.text("Folder");
                    f.label(
                        kind,
                        a.0 + (tile - f.measure(kind, LABEL)) * 0.5,
                        top + 34.,
                        LABEL,
                        tile - SP_4,
                        WINDOW_CAPTION,
                    );
                }
                f.label(folder.name(), a.0 + SP_2, 251., LABEL, tile - SP_4, ink);
                continue;
            }
            let item = &g.items[i - g.folders.len()];
            let action = Action::Control(FIRST_IMAGE + index);
            let selected = g
                .selected
                .map_or_else(|| g.current(item), |id| id == i - g.folders.len());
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
            if let Some(view) = preview {
                f.cover(
                    &view.image,
                    Area(a.0 + 4., a.1 + 4., tile - 8., a.3 - 36.),
                    R_SM,
                );
                if let Some(picker @ Picker::Photos(_)) = &g.place {
                    if let Some(source) = picker.source(item) {
                        source_badge(f, labels, a, source.place);
                    }
                }
            } else {
                i18n::wrapped(
                    f,
                    labels.text("Unavailable"),
                    a.0 + SP_2,
                    top + (a.3 - 28.) * 0.5,
                    LABEL,
                    tile - SP_4,
                    WINDOW_HINT,
                );
            }
            let space = if selected { tile - 30. } else { tile - SP_4 };
            let caption = name(item, labels, f, space);
            f.label(&caption, a.0 + SP_2, 251., LABEL, space, WINDOW_INK);
            if selected {
                f.rect(
                    Area(a.0 + tile - 17., 247., 8., 8.),
                    R_PILL,
                    f.theme.focus(),
                    None,
                );
            }
            if enabled && g.trash.as_ref().is_some_and(|t| t.enabled(index)) {
                trash::badge(f, input, a, index);
            }
        }
        #[cfg(target_os = "linux")]
        if file_over {
            let accent = f.theme.focus();
            f.rect(
                Area(x - 2., top - 2., w + 4., 271. - top),
                R_SM,
                accent.scale_alpha(0.1),
                Some(accent),
            );
        }
        if g.len() > 0 && (!picking || g.len() > PAGE) {
            let title = labels
                .text("%1 of %2")
                .replace("%1", &(g.offset / PAGE + 1).to_string())
                .replace("%2", &g.len().div_ceil(PAGE).to_string());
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
            if !busy && g.offset + PAGE < g.len() {
                input.button(
                    f,
                    Area(x + w - tile, 275., tile, 32.),
                    NEXT,
                    labels.text("Next"),
                    false,
                );
            }
        }
        if !picking {
            let row = Area(x, 320., w, 44.);
            f.card(row, false);
            let dim = labels.text("Dim wallpaper in Dark Mode");
            let detail = labels.text("The wallpaper follows the appearance of the system.");
            let sizes = i18n::switch_sizes(f, w - 86., &[(dim, detail)]);
            input.switch(f, row, DIM, "", g.dim, !busy);
            i18n::switch_labels(f, row, dim, detail, sizes);
        }
        let status = match g.target {
            _ if g.reusing() => "Apply uses the original without copying it.",
            _ if picking
                && !g.previews.is_empty()
                && g.offset + g.previews.len() <= g.folders.len() =>
            {
                "Open a folder to find photos."
            }
            _ if picking => "Import saves a copy and applies it.",
            Target::Both => "The lock screen will follow the desktop.",
            Target::Lock => "Choose a separate lock screen wallpaper.",
            Target::Desktop if g.prefs.follows_desktop() => "The lock screen follows the desktop.",
            _ => "The lock screen uses a separate wallpaper.",
        };
        if picking {
            input.button_enabled(
                f,
                Area(x + w - 110., 370., 110., 32.),
                PHOTOS,
                labels.text("Your Photos"),
                matches!(g.place, Some(Picker::Photos(_))),
                !busy,
            );
        } else {
            input.button_enabled(
                f,
                Area(x + w - 98., 370., 98., 32.),
                options::OPEN,
                labels.text(if g.can_save() { "Preview" } else { "Options" }),
                false,
                !busy,
            );
        }
        i18n::wrapped(
            f,
            labels.text(if g.len() == 0 {
                status
            } else {
                g.message.unwrap_or(status)
            }),
            x,
            386.,
            LABEL,
            if picking { w - 118. } else { w - 106. },
            WINDOW_CAPTION,
        );
        let save = Area(x + half + SP_2, 412., half, 36.);
        let action = labels.text(if g.reusing() {
            "Apply"
        } else if picking {
            "Import"
        } else {
            "Save"
        });
        if !busy && g.can_save() {
            input.button(f, save, SAVE, action, true);
        } else {
            f.rect(save, R_SM, TILE, Some(WINDOW_DIVIDER));
            f.label(
                action,
                save.0 + (half - f.measure(action, BODY)) / 2.,
                430.,
                BODY,
                half,
                WINDOW_HINT,
            );
        }
    }
}

fn source_badge(f: &mut Frame, labels: Language, tile: Area, place: Place) {
    let mut title = labels.text(place.label());
    let width = tile.2 - 26.;
    if place == Place::Library && f.measure(title, LABEL) > width {
        title = labels.text("Library");
    }
    let tint = if f.theme.high_contrast {
        BONE.1
    } else {
        LOCK_PILL.1
    };
    let x = tile.0 + 8.;
    let y = tile.1 + tile.3 - 55.;
    let w = f.measure(title, LABEL).min(width);
    f.rect(Area(x, y, w + 10., 18.), R_PILL, Pair(tint, tint), None);
    f.label(title, x + 5., y + 9., LABEL, width, FILL);
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn confirmations_fit_below_the_smallest_footer_in_all_languages() {
        let mut renderer = Renderer::new().unwrap();
        for density in [1, 2] {
            let f = renderer
                .frame(
                    360 * density,
                    480 * density,
                    density as f32,
                    Theme::default(),
                )
                .unwrap();
            for labels in [Language::English, Language::German, Language::Turkish] {
                let mut unique = std::collections::HashSet::new();
                for notice in [
                    Notice::Applied(Target::Desktop),
                    Notice::Applied(Target::Lock),
                    Notice::Applied(Target::Both),
                    Notice::Reset(Target::Desktop),
                    Notice::Reset(Target::Lock),
                    Notice::Reset(Target::Both),
                    Notice::Moved,
                ] {
                    let (text, kind) = notice.message(labels);
                    if labels != Language::English {
                        assert_ne!(text, notice.message(Language::English).0);
                    }
                    assert_eq!(
                        kind,
                        if matches!(notice, Notice::Moved | Notice::Reset(Target::Lock)) {
                            ToastKind::Info
                        } else {
                            ToastKind::Success
                        }
                    );
                    // The SDK gives a single line 32 px of outer margin and 48 px of padding.
                    assert!(
                        f.measure(&text, (BODY + LABEL) * 0.5).ceil() <= 280.,
                        "{text}"
                    );
                    assert!(unique.insert(text));
                }
            }
        }
    }

    #[test]
    fn a_reset_and_a_trash_move_have_distinct_confirmations() {
        assert_eq!(Choice::Library(None).notice(Target::Both), None);
        for target in [Target::Desktop, Target::Lock, Target::Both] {
            assert_eq!(Choice::Reset.notice(target), Some(Notice::Reset(target)));
        }
        let mut editor = Editor::default();
        assert_eq!(editor.removed(None), None);
        assert_eq!(editor.removed(Some("Failed".into())), None);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn heading_distinguishes_current_linked_and_pending_pictures_across_pages() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!("native-heading-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let desktop = dir.join("night-sky.png");
        let lock = dir.join("Göl.webp");
        for path in [&desktop, &lock] {
            fs::write(path, b"metadata only").unwrap();
        }
        let items = Picture::in_open_folder(&File::open(&dir).unwrap(), &dir).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        let index = items.iter().position(|p| p.path() == lock).unwrap();
        let heading = |target, linked, selected| {
            let other = if linked { &desktop } else { &lock };
            heading_picture(&items, &desktop, other, target, selected)
                .map(|(role, photo)| (role, photo.path()))
        };
        let home = Some(("Current", desktop.as_path()));
        assert_eq!(heading(Target::Desktop, false, None), home);
        assert_eq!(heading(Target::Lock, true, None), home);
        assert_eq!(heading(Target::Both, true, None), home);
        assert_eq!(heading(Target::Both, false, None), None);
        let separate = Some(("Current", lock.as_path()));
        assert_eq!(heading(Target::Lock, false, None), separate);
        assert_eq!(heading(Target::Lock, false, Some(index)), separate);
        for target in [Target::Desktop, Target::Both] {
            assert_eq!(
                heading(target, false, Some(index)),
                Some(("Selected", lock.as_path()))
            );
        }
        assert!(heading_picture(&items, &dir, &lock, Target::Desktop, None).is_none());
    }

    #[test]
    fn repeated_wallpaper_search_keeps_the_lock_target_and_pending_gallery() {
        use finn_native::window::Client;

        let mut settings = crate::Settings::new();
        settings.page = crate::APPEARANCE;
        let (tx, rx) = mpsc::channel();
        settings.wallpaper = Some(Editor {
            lock_first: true,
            loading: Some(rx),
            focus_after_load: Some(FIRST_IMAGE),
            ..Editor::default()
        });
        let mut input = Input::default();
        for caption in ["Wallpaper", "Dim wallpaper in Dark Mode"] {
            settings.menu = true;
            settings.search.load(caption);
            input.focus = Action::Control(crate::SEARCH);
            settings.activate(crate::APPEARANCE, &mut input);
            let editor = settings.wallpaper.as_ref().unwrap();
            assert!(editor.lock_first && editor.pending());
            assert!(editor.focus_after_load.is_none());
            assert!(!settings.menu && settings.search.text().is_empty());
            assert_eq!(input.focus, Action::None);
            assert!(settings.pending.is_none());
        }
        assert!(tx
            .send(Err(io::Error::other("Gallery unavailable")))
            .is_ok());
        assert!(settings.wallpaper.as_mut().unwrap().poll());
        assert!(settings.wallpaper.as_ref().unwrap().failed);
    }

    #[test]
    fn wallpaper_space_photo_badges_keep_their_tab_order_between_frames() {
        let mut r = Renderer::new().unwrap();
        let mut frame = r.frame(360, 480, 1., Theme::default()).unwrap();
        let editor = Editor {
            tiles_presented: true,
            ..Editor::default()
        };
        for focus in [
            Action::None,
            Action::Control(FIRST_IMAGE),
            Action::Control(trash::FIRST),
        ] {
            let mut i = Input::default();
            i.focus = focus;
            i.hover = Action::Control(FIRST_IMAGE + 1);
            for n in 0..PAGE {
                let x = n as f32 * 120.;
                let tile = Area(x, 150., 108., 114.);
                let photo = Action::Control(FIRST_IMAGE + n);
                i.register(tile, photo);
                trash::badge(&mut frame, &mut i, tile, n);
                let visible = n == 1 || (n == 0 && focus != Action::None);
                let hit = if visible {
                    Action::Control(trash::FIRST + n)
                } else {
                    photo
                };
                assert_eq!(i.hit(x + 89., 169.), hit);
                assert_eq!(i.hit(x, 150.), photo);
            }
            i.register(Area(0., 275., 108., 32.), Action::Control(PREV));
            i.focus = Action::None;
            // No intervening paint between these keystrokes.
            for n in 0..PAGE {
                i.traverse(false);
                assert_eq!(i.focus, Action::Control(FIRST_IMAGE + n));
                i.traverse(false);
                assert_eq!(i.focus, Action::Control(trash::FIRST + n));
                assert_eq!(editor.key(NamedKey::Space, &mut i), None);
            }
            i.traverse(false);
            assert_eq!(i.focus, Action::Control(PREV));
            for n in (0..PAGE).rev() {
                i.traverse(true);
                assert_eq!(i.focus, Action::Control(trash::FIRST + n));
                i.traverse(true);
                assert_eq!(i.focus, Action::Control(FIRST_IMAGE + n));
            }
        }
    }

    #[test]
    fn wallpaper_space_activates_only_presented_gallery_buttons() {
        let mut editor = Editor::default();
        let mut i = Input::default();
        for id in [ADD, PREV, NEXT, PHOTOS, options::OPEN, SAVE] {
            i.focus = Action::Control(id);
            assert_eq!(editor.key(NamedKey::Space, &mut i), None);
            i.register(Area(0., 0., 30., 30.), i.focus);
            // New page, old buttons. Wait until the new gallery is shown.
            editor.tiles_presented = false;
            assert_eq!(editor.key(NamedKey::Space, &mut i), None);
            editor.tiles_presented = true;
            i.pressed = Action::Control(FIRST_IMAGE);
            i.shift = true;
            assert_eq!(editor.key(NamedKey::Space, &mut i), None);
            i.shift = false;
            i.shortcut = true;
            assert_eq!(editor.key(NamedKey::Space, &mut i), None);
            i.shortcut = false;
            assert_eq!(editor.key(NamedKey::ArrowRight, &mut i), None);
            assert_eq!(i.focus, Action::Control(id));
            assert_eq!(editor.key(NamedKey::Space, &mut i), Some(id));
            assert_eq!(i.pressed, Action::None);
        }
        for id in [trash::FIRST, CONFIRM, HOME, END] {
            i.focus = Action::Control(id);
            i.register(Area(0., 0., 30., 30.), i.focus);
            assert_eq!(editor.key(NamedKey::Space, &mut i), None);
        }
    }

    #[test]
    fn wallpaper_space_can_cancel_a_load_without_waiting_for_the_gallery() {
        use finn_native::window::{Client, Key};

        let (tx, rx) = mpsc::channel();
        let mut s = crate::Settings::new();
        s.page = crate::APPEARANCE;
        s.wallpaper = Some(Editor {
            loading: Some(rx),
            ..Editor::default()
        });
        let mut r = Renderer::new().unwrap();
        let mut frame = r.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        s.paint(&mut frame, &mut i, 360., 480.);
        let space = Key::Named(NamedKey::Space);
        i.focus = Action::Control(REFRESH);
        s.key(&space, &mut i);
        assert!(s.wallpaper.as_ref().unwrap().pending());
        i.focus = i.hit(80., 430.);
        assert_eq!(i.focus, Action::Control(CANCEL));
        s.key(&space, &mut i);
        assert!(s.wallpaper.is_none());
        assert_eq!(i.focus, Action::Control(OPEN));
        assert!(s.pending.is_none());
        assert!(tx.send(Err(io::Error::other("Cancelled"))).is_err());
    }

    #[test]
    fn gallery_keys_require_a_presented_page_and_respect_row_boundaries() {
        let mut editor = Editor::default();
        let mut input = Input::default();
        for id in [
            FIRST_IMAGE,
            FIRST_IMAGE + 2,
            trash::FIRST,
            FIRST_TARGET + 2,
            UP - 3,
            UP - 2,
            UP - 1,
            DIM,
        ] {
            input.register(Area(0., 0., 24., 24.), Action::Control(id));
        }
        input.focus = Action::Control(FIRST_IMAGE);
        assert_eq!(editor.key(NamedKey::Space, &mut input), None);
        assert_eq!(editor.key(NamedKey::ArrowRight, &mut input), None);
        assert_eq!(input.focus, Action::Control(FIRST_IMAGE));
        editor.tiles_presented = true;
        assert_eq!(editor.key(NamedKey::ArrowRight, &mut input), None);
        assert_eq!(
            editor.key(NamedKey::Space, &mut input),
            Some(FIRST_IMAGE + 2)
        );
        for id in [UP - 3, UP - 1, FIRST_TARGET + 2, DIM] {
            input.focus = Action::Control(id);
            assert_eq!(editor.key(NamedKey::ArrowRight, &mut input), None);
            assert_eq!(editor.key(NamedKey::Space, &mut input), Some(id));
        }
        for id in [UP, FIRST_IMAGE + 1, trash::FIRST] {
            input.focus = Action::Control(id);
            assert_eq!(editor.key(NamedKey::Space, &mut input), None);
        }
    }

    #[test]
    fn only_input_tied_to_the_previous_gallery_is_cleared() {
        let mut editor = Editor::default();
        let mut input = Input::default();
        for id in [
            FIRST_IMAGE,
            FIRST_IMAGE + PAGE - 1,
            trash::FIRST,
            CONFIRM - 1,
            SAVE,
            options::OPEN,
        ] {
            let old = Action::Control(id);
            input.pressed = old;
            input.hover = old;
            input.focus = old;
            editor.restore_focus(&mut input);
            assert_eq!([input.pressed, input.hover, input.focus], [Action::None; 3]);
        }
        for id in [ADD, CANCEL, REFRESH, FIRST_PLACE, FIRST_TARGET, NEXT] {
            let other = Action::Control(id);
            input.focus = other;
            input.pressed = other;
            editor.restore_focus(&mut input);
            assert_eq!((input.focus, input.pressed), (other, other));
        }
        // Pressing a visible thumbnail after navigation still works.
        editor.tiles_presented = true;
        input.pressed = Action::Control(FIRST_IMAGE);
        editor.restore_focus(&mut input);
        assert_eq!(input.pressed, Action::Control(FIRST_IMAGE));
    }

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
        assert_eq!(input.hit(193., 78.), Action::None);
        assert_eq!(input.hit(280., 78.), Action::None);
        assert_eq!(input.hit(80., 430.), Action::Control(CANCEL));
        assert!(editor.pending() && !editor.poll());
        drop(tx);
        assert!(editor.poll() && editor.failed && !editor.pending());
        input.chrome(&mut frame, 360.);
        editor.paint(&mut frame, &mut input, 0., 360., false, Language::English);
        assert_eq!(input.hit(193., 78.), Action::None);
        assert_eq!(input.hit(280., 78.), Action::Control(REFRESH));
        assert_eq!(input.hit(80., 200.), Action::None);
        assert_eq!(input.hit(263., 430.), Action::None);
        input.focus = Action::Control(REFRESH);
        assert_eq!(editor.key(NamedKey::Space, &mut input), Some(REFRESH));
        assert!(editor.activate(SAVE).is_none());
    }
}
