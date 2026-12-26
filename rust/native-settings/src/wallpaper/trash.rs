//! Reversible removal of an inactive library copy. This module never
//! unlinks files, empties the Trash or requests elevated privileges.
use super::{
    open_picture, Action, Area, File, Frame, Gallery, Input, Language, Location, Picture,
    Wallpaper, CANCEL, FIRST_IMAGE, PAGE,
};
use crate::{i18n, probe};
use finn_native::tokens::*;
use rustix::process::geteuid;
use std::{io, os::unix::fs::MetadataExt, process::Command, time::Duration};

pub(super) const FIRST: usize = super::PHOTOS + 1;
pub const CONFIRM: usize = FIRST + PAGE;
const CHANGED: &str = "Photo or settings changed. Cancel and refresh.";
const FAILED: &str = "Cannot move this photo to Trash.";
const UNKNOWN: &str = "Move unconfirmed. Check Trash and refresh.";

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp(i64, i64);

fn checked(folder: &Location, photo: &Picture) -> Option<(Stamp, File)> {
    let user = geteuid();
    if user.is_root()
        || !folder.private_library(user.as_raw())
        || photo.is_default()
        || photo.path().parent() != Picture::library_folder().as_deref()
    {
        return None;
    }
    let name = photo.path().file_name()?.to_str()?;
    if name.starts_with('.')
        || name.trim() != name
        || name
            .chars()
            .any(|c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return None;
    }
    let file = open_picture(photo, Some(folder)).ok()?;
    let info = file.metadata().ok()?;
    if info.uid() != user.as_raw() || info.nlink() != 1 || info.mode() & 0o022 != 0 {
        return None;
    }
    Some((Stamp(info.ctime(), info.ctime_nsec()), file))
}

pub(super) struct Controls {
    folder: Location,
    stamps: [Option<Stamp>; PAGE],
}

impl Controls {
    // Called by the preview worker. A missing Trash provider must not
    // create a button or a Delete shortcut with no working backend.
    pub(super) fn load(g: &Gallery) -> Option<Self> {
        if g.place.is_some() || !g.can_choose() || geteuid().is_root() {
            return None;
        }
        let folder = Location::library().ok()?;
        let stamps = std::array::from_fn(|slot| {
            g.previews.get(slot)?.as_ref()?;
            let photo = g.items.get(g.offset + slot)?;
            let (stamp, _) = checked(&folder, photo)?;
            (!g.prefs.uses(photo)).then_some(stamp)
        });
        if stamps.iter().all(Option::is_none) {
            return None;
        }
        probe::run("gio", &["help", "trash"], FAILED).ok()?;
        Some(Self { folder, stamps })
    }

    pub(super) fn enabled(&self, slot: usize) -> bool {
        self.stamps.get(slot).is_some_and(Option::is_some)
    }

    pub(super) fn request(&self, g: &Gallery, slot: usize) -> Option<Request> {
        Some(Request {
            folder: self.folder.clone(),
            photo: g.items.get(g.offset + slot)?.clone(),
            stamp: self.stamps.get(slot).copied().flatten()?,
            prefs: g.prefs.clone(),
        })
    }
}

pub struct Request {
    folder: Location,
    photo: Picture,
    stamp: Stamp,
    prefs: Wallpaper,
}

impl Request {
    pub fn submit(self) -> Result<(), String> {
        let mut result = Err(CHANGED);
        let guarded = self.prefs.with_unused_picture(&self.photo, || {
            result = self.move_checked();
            Ok(())
        });
        if guarded.is_err() {
            return Err(CHANGED.into());
        }
        result.map_err(str::to_owned)
    }

    fn move_checked(&self) -> Result<(), &'static str> {
        let (stamp, file) = checked(&self.folder, &self.photo).ok_or(CHANGED)?;
        if stamp != self.stamp {
            return Err(CHANGED);
        }
        let path = self.photo.path();
        let sent = probe::bytes(
            Command::new("gio")
                .args(["trash", "--"])
                .arg(path)
                .env("GIO_USE_VFS", "local")
                .env("G_FILENAME_ENCODING", "UTF-8"),
            Duration::from_secs(8),
        );
        if sent.is_ok()
            && path
                .symlink_metadata()
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            && self.photo.matches_file(&file)
            && file.metadata().is_ok_and(|meta| meta.nlink() == 1)
            && self.folder.private_library(geteuid().as_raw())
        {
            return Ok(());
        }
        if sent.is_err_and(|e| e.kind() != io::ErrorKind::TimedOut) && self.photo.unchanged() {
            Err(FAILED)
        } else {
            Err(UNKNOWN)
        }
    }
}

pub(super) fn badge(f: &mut Frame, input: &mut Input, tile: Area, slot: usize) {
    let button = Action::Control(FIRST + slot);
    let photo = Action::Control(FIRST_IMAGE + slot);
    if ![input.hover, input.focus]
        .iter()
        .any(|&a| a == photo || a == button)
    {
        return;
    }
    let area = Area(tile.0 + tile.2 - 31., tile.1 + 7., 24., 24.);
    input.register(area, button);
    // The Qt gallery places an 18 px dark disc over the photo. Leave
    // extra room around the glyph for the pointer and focus ring.
    let disc = Area(area.0 + 3., area.1 + 3., 18., 18.);
    let tint = if f.theme.high_contrast {
        BONE.1
    } else {
        LOCK_PILL.1
    };
    if input.focus == button {
        f.rect(area, R_PILL, FILL, Some(f.theme.focus()));
    }
    f.rect(disc, R_PILL, Pair(tint, tint), None);
    if let Some(highlight) = input.highlight(button) {
        f.rect(disc, R_PILL, highlight, None);
    }
    let width = f.measure("×", BODY);
    f.label(
        "×",
        area.0 + (area.2 - width) * 0.5,
        area.1 + 12.,
        BODY,
        area.2,
        FILL,
    );
}

pub(super) struct Review {
    pub(super) slot: usize,
    pub(super) error: Option<String>,
    pub(super) ready: bool,
}

impl Review {
    pub(super) fn paint(
        &mut self,
        g: &Gallery,
        f: &mut Frame,
        input: &mut Input,
        bounds: Area,
        busy: bool,
        labels: Language,
    ) {
        let Area(x, _, w, _) = bounds;
        let half = (w - SP_2) * 0.5;
        let inner = w - SP_6;
        let photo = &g.items[g.offset + self.slot];
        let name = photo
            .path()
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let lines = i18n::path_lines(f, name, inner);
        let readable = !name.is_empty()
            && lines.len() <= 10
            && lines.iter().all(|line| f.measure(line, LABEL) <= inner);
        self.ready = readable && !busy && self.error.is_none();
        f.label(
            labels.text("Move photo to Trash?"),
            x,
            77.,
            SECTION,
            w,
            WINDOW_INK,
        );
        f.card(Area(x, 98., w, 254.), false);
        let image_height = (208. - lines.len().min(10) as f32 * 14.).min(156.);
        let image_width = (image_height * 1.6).min(inner);
        if let Some(image) = &g.previews[self.slot] {
            f.cover(
                image,
                Area(x + (w - image_width) * 0.5, 110., image_width, image_height),
                R_SM,
            );
        }
        f.label(
            labels.text("My Wallpapers"),
            x + SP_3,
            128. + image_height,
            LABEL,
            inner,
            WINDOW_CAPTION,
        );
        for (i, line) in lines.iter().take(10).enumerate() {
            f.label(
                line,
                x + SP_3,
                146. + image_height + 14. * i as f32,
                LABEL,
                inner,
                WINDOW_INK,
            );
        }
        let message = if let Some(ref error) = self.error {
            error.as_str()
        } else if !readable {
            "The complete name must be visible."
        } else if busy {
            "Moving to Trash…"
        } else {
            "Only this file in My Wallpapers will move."
        };
        i18n::wrapped(
            f,
            labels.text(message),
            x,
            382.,
            LABEL,
            w,
            if self.error.is_some() || !readable {
                DANGER
            } else {
                WINDOW_CAPTION
            },
        );
        input.button_enabled(
            f,
            Area(x, 412., half, 36.),
            CANCEL,
            labels.text("Cancel"),
            false,
            !busy,
        );
        input.button_enabled(
            f,
            Area(x + half + SP_2, 412., half, 36.),
            CONFIRM,
            labels.text("Move to Trash"),
            false,
            self.ready,
        );
    }
}
