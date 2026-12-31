use gtk::{
    gdk::RGBA,
    glib::{self, translate::*},
    prelude::*,
    Box as Panel, Button, Label, Orientation, Widget,
};
use libloading::Library;
use std::{
    cell::{Cell, RefCell},
    ffi::{c_char, c_int, c_long, c_void, CStr, CString},
    fs::{self, File},
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::MetadataExt},
    },
    ptr,
    rc::Rc,
    sync::OnceLock,
};

type Terminal = *mut gtk::ffi::GtkWidget;
type SelectedText = unsafe extern "C" fn(Terminal, c_int) -> *mut c_char;
type WriteContents = unsafe extern "C" fn(
    Terminal,
    *mut gtk::gio::ffi::GOutputStream,
    c_int,
    *mut gtk::gio::ffi::GCancellable,
    *mut *mut glib::ffi::GError,
) -> glib::ffi::gboolean;
type PasteText = unsafe extern "C" fn(Terminal, *const c_char);
const VTE_FORMAT_TEXT: c_int = 1;
type Completion = unsafe extern "C" fn(Terminal, c_int, *mut glib::ffi::GError, *mut c_void);
type Spawn = unsafe extern "C" fn(
    Terminal,
    c_int,
    *const c_char,
    *mut *mut c_char,
    *mut *mut c_char,
    glib::ffi::GSpawnFlags,
    glib::ffi::GSpawnChildSetupFunc,
    *mut c_void,
    glib::ffi::GDestroyNotify,
    c_int,
    *mut gtk::gio::ffi::GCancellable,
    Completion,
    *mut c_void,
);

type SetColor = unsafe extern "C" fn(Terminal, *const gtk::gdk::ffi::GdkRGBA);
type SetColors = unsafe extern "C" fn(
    Terminal,
    *const gtk::gdk::ffi::GdkRGBA,
    *const gtk::gdk::ffi::GdkRGBA,
    *const gtk::gdk::ffi::GdkRGBA,
    usize,
);

struct Colors {
    palette: SetColors,
    ink: SetColor,
    paper: SetColor,
    cursor: SetColor,
    cursor_text: SetColor,
    selection: SetColor,
    selection_text: SetColor,
}

fn contrast(a: &RGBA, b: &RGBA) -> f64 {
    fn linear(channel: f64) -> f64 {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }
    let luminance = |c: &RGBA| {
        0.2126 * linear(c.red()) + 0.7152 * linear(c.green()) + 0.0722 * linear(c.blue())
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[derive(Clone, Copy)]
struct Tint {
    color: Option<RGBA>,
    opacity: f64,
}

impl Tint {
    fn over(self, paper: &RGBA, fallback: RGBA) -> RGBA {
        // VTE wants an opaque result. Recompute it on each theme change,
        // even for a pane with its own saved colors.
        let color = self.color.unwrap_or(fallback);
        let mix = |fg, bg| fg * self.opacity + bg * (1. - self.opacity);
        RGBA::new(
            mix(color.red(), paper.red()),
            mix(color.green(), paper.green()),
            mix(color.blue(), paper.blue()),
            1.,
        )
    }
}

struct AnsiPalette {
    normal: Option<[RGBA; 8]>,
    bright: Option<[RGBA; 8]>,
    guard: bool,
    previous: Cell<Option<RGBA>>,
}

impl AnsiPalette {
    // GTK 3 VTE accepts a contiguous palette starting at index zero.
    // Keep its standard cube in the half the profile did not specify.
    fn default_entry(index: usize) -> RGBA {
        let channel = |bit: usize| {
            let base = if index & bit == 0 { 0. } else { 192. };
            (base + if index >= 8 { 63. } else { 0. }) / 255.
        };
        RGBA::new(channel(1), channel(2), channel(4), 1.)
    }

    fn entry(&self, index: usize, paper: &RGBA) -> RGBA {
        let bank = if index < 8 {
            &self.normal
        } else {
            &self.bright
        };
        let Some(colors) = bank else {
            return Self::default_entry(index);
        };
        let fg = colors[index % 8];
        if !self.guard || index == 0 {
            return fg;
        }
        let minimum = if index == 8 { 4.5 } else { 3. };
        if contrast(&fg, paper) >= minimum {
            return fg;
        }
        // Match Rust Terminal's 5% steps, rounding each channel to
        // eight bits. Mid tones may need the opposite endpoint.
        let luma = 0.2126 * paper.red() + 0.7152 * paper.green() + 0.0722 * paper.blue();
        let target = if luma * 255. > 140. { 0. } else { 1. };
        for end in [target, 1. - target] {
            for step in 1..=20 {
                let t = f64::from(step) / 20.;
                let mix = |c: f64| ((c * 255.).round() * (1. - t) + end * 255. * t).round() / 255.;
                let candidate = RGBA::new(mix(fg.red()), mix(fg.green()), mix(fg.blue()), 1.);
                if contrast(&candidate, paper) >= minimum {
                    return candidate;
                }
            }
        }
        fg
    }

    fn changed(&self, paper: &RGBA) -> bool {
        let previous = self.previous.replace(Some(*paper));
        previous.is_none() || (self.guard && previous != Some(*paper))
    }
}

#[derive(Clone, Default)]
struct PaneColors {
    ansi: Option<Rc<AnsiPalette>>,
    ink: Option<RGBA>,
    paper: Option<RGBA>,
    accent: Option<RGBA>,
    cursor: Option<Tint>,
    selection: Option<Tint>,
}

impl PaneColors {
    fn grid(&self, ink: RGBA, paper: RGBA, accent: RGBA) -> (RGBA, RGBA, RGBA) {
        // A partial profile can lose contrast when the desktop switches
        // themes. In that case keep the live pair together.
        let foreground = self.ink.unwrap_or(ink);
        let background = self.paper.unwrap_or(paper);
        let accent = self.accent.unwrap_or(accent);
        if contrast(&foreground, &background) >= 4.5 {
            (foreground, background, accent)
        } else {
            (ink, paper, accent)
        }
    }

    fn highlights(&self, ink: &RGBA, paper: &RGBA, accent: RGBA) -> (RGBA, RGBA, RGBA, RGBA) {
        let visible = |color: &RGBA| contrast(color, paper) >= 3.;
        let fallback = if visible(&accent) { accent } else { *ink };
        let cursor = self
            .cursor
            .map(|t| t.over(paper, accent))
            .filter(visible)
            .unwrap_or(fallback);
        let custom = self.ink.is_some() || self.paper.is_some() || self.accent.is_some();
        let readable = |bg: &RGBA| {
            let preferred = if contrast(bg, ink) > contrast(bg, paper) {
                *ink
            } else {
                *paper
            };
            // Two readable grid colors can both be hard to read on
            // the user's accent. Only change custom highlights here.
            if !custom || contrast(bg, &preferred) >= 4.5 {
                return preferred;
            }
            let black = RGBA::new(0., 0., 0., 1.);
            if contrast(bg, &black) >= 4.5 {
                black
            } else {
                RGBA::new(1., 1., 1., 1.)
            }
        };

        // Use the FinnTerminalView overlay when no usable selection was
        // saved. A custom cursor normally leaves the selection alone.
        let standard = Tint {
            color: None,
            opacity: 100. / 255.,
        };
        let mut selection = self
            .selection
            .map(|t| t.over(paper, accent))
            .filter(|c| contrast(c, paper) >= 1.1)
            .unwrap_or_else(|| standard.over(paper, fallback));
        // Select All can cover the cursor cell. Identical opaque colors
        // would hide the cursor even when both contrast with the paper.
        if contrast(&selection, &cursor) < 1.1 {
            selection = standard.over(paper, cursor);
        }
        let text = if self.selection.is_some() || custom {
            readable(&selection)
        } else {
            *ink
        };
        (cursor, readable(&cursor), selection, text)
    }
}

#[test]
fn selection_and_cursor_remain_visible_against_identical_accents() {
    let light = RGBA::new(1., 1., 1., 1.);
    let dark = RGBA::new(0., 0., 0., 1.);
    let custom = RGBA::new(0.47, 0.1, 0.9, 1.);
    for (ink, paper) in [(light, dark), (dark, light)] {
        let (cursor, text, selection, _) = PaneColors::default().highlights(&ink, &paper, paper);
        assert_eq!(cursor, ink);
        assert_eq!(text, paper);
        assert!(contrast(&ink, &selection) >= 4.5);
        assert!(contrast(&paper, &selection) >= 2.);
        let (cursor, text, selection, _) = PaneColors::default().highlights(&ink, &paper, custom);
        assert_eq!(cursor, custom);
        assert!(contrast(&cursor, &text) >= 4.5);
        assert!(contrast(&selection, &ink) >= 4.5);
    }
}

impl Colors {
    fn load(lib: &Library) -> Result<Self, libloading::Error> {
        // GTK 3 VTE borrows the GdkRGBA values for the duration of the call.
        unsafe {
            Ok(Self {
                palette: *lib.get(b"vte_terminal_set_colors\0")?,
                ink: *lib.get(b"vte_terminal_set_color_foreground\0")?,
                paper: *lib.get(b"vte_terminal_set_color_background\0")?,
                cursor: *lib.get(b"vte_terminal_set_color_cursor\0")?,
                cursor_text: *lib.get(b"vte_terminal_set_color_cursor_foreground\0")?,
                selection: *lib.get(b"vte_terminal_set_color_highlight\0")?,
                selection_text: *lib.get(b"vte_terminal_set_color_highlight_foreground\0")?,
            })
        }
    }

    fn apply(&self, terminal: &Widget, profile: &PaneColors) {
        let Some(window) = terminal.toplevel() else {
            return;
        };
        let style = window.style_context();
        let state = gtk::StateFlags::NORMAL;
        let ink = style.color(state);
        let Ok(paper) = style
            .style_property_for_state("background-color", state)
            .get::<RGBA>()
        else {
            return;
        };
        if paper.alpha() == 0. || contrast(&ink, &paper) < 4.5 {
            return;
        }
        let (r, g, b, a) = finn_ui::preferences::accent_rgba();
        let (ink, paper, accent) = profile.grid(ink, paper, RGBA::new(r, g, b, a));
        let (cursor, character, selection, text) = profile.highlights(&ink, &paper, accent);
        if let Some(saved) = &profile.ansi {
            // Leave an application's palette alone on remap, accent
            // changes and other updates that do not affect contrast.
            if saved.changed(&paper) {
                let colors: [_; 16] = std::array::from_fn(|i| {
                    let c = saved.entry(i, &paper);
                    gtk::gdk::ffi::GdkRGBA {
                        red: c.red(),
                        green: c.green(),
                        blue: c.blue(),
                        alpha: 1.,
                    }
                });
                // This is a live GTK 3 VTE. The C array stays in scope
                // until set_colors has copied all sixteen entries.
                unsafe {
                    (self.palette)(
                        terminal.as_ptr(),
                        ink.to_glib_none().0,
                        paper.to_glib_none().0,
                        colors.as_ptr(),
                        colors.len(),
                    );
                }
            }
        }
        for (set, color) in [
            (self.paper, paper),
            (self.ink, ink),
            (self.cursor, cursor),
            (self.cursor_text, character),
            (self.selection, selection),
            (self.selection_text, text),
        ] {
            // Called only for the VTE instance returned by api.new.
            unsafe { set(terminal.as_ptr(), color.to_glib_none().0) };
        }
    }
}

// Optional VTE 0.80 properties for OSC 9;4. VTE owns parsing and resets.
type QueryProperty = unsafe extern "C" fn(
    *const c_char,
    *mut *const c_char,
    *mut c_int,
    *mut c_int,
    *mut c_int,
) -> glib::ffi::gboolean;

#[derive(Clone, Copy)]
struct ProgressApi {
    value_id: c_int,
    hint_id: c_int,
    value: unsafe extern "C" fn(Terminal, c_int, *mut u64) -> glib::ffi::gboolean,
    hint: unsafe extern "C" fn(Terminal, c_int, *mut i64) -> glib::ffi::gboolean,
}

impl ProgressApi {
    fn load(lib: &Library) -> Option<Self> {
        // Query the registry after constructing a terminal. Some GTK 3
        // runtimes expose termprops but lack the progress properties.
        unsafe {
            let query: QueryProperty = *lib.get(b"vte_query_termprop\0").ok()?;
            let id = |name: &CStr| {
                let mut id = 0;
                (query(
                    name.as_ptr(),
                    ptr::null_mut(),
                    &mut id,
                    ptr::null_mut(),
                    ptr::null_mut(),
                ) != 0)
                    .then_some(id)
            };
            Some(Self {
                value_id: id(c"vte.progress.value")?,
                hint_id: id(c"vte.progress.hint")?,
                value: *lib.get(b"vte_terminal_get_termprop_uint_by_id\0").ok()?,
                hint: *lib.get(b"vte_terminal_get_termprop_int_by_id\0").ok()?,
            })
        }
    }

    unsafe fn read(self, terminal: Terminal) -> Option<Progress> {
        let (mut value, mut hint) = (0, 0);
        if unsafe { (self.value)(terminal, self.value_id, &mut value) } == 0 {
            return None;
        }
        let has_hint = unsafe { (self.hint)(terminal, self.hint_id, &mut hint) } != 0;
        Progress::reported(value, has_hint.then_some(hint))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Progress {
    Active(u8),
    Error,
    Busy,
    Paused(u8),
}

impl Progress {
    fn reported(value: u64, hint: Option<i64>) -> Option<Self> {
        if value > 100 {
            return None;
        }
        Some(match hint {
            None | Some(1) => Self::Active(value as u8),
            Some(2) => Self::Error,
            Some(3) => Self::Busy,
            Some(4) => Self::Paused(value as u8),
            _ => return None,
        })
    }

    fn description(self) -> String {
        match self {
            Self::Active(n) => format!("{n}%"),
            Self::Error => "Error".into(),
            Self::Busy => "In progress".into(),
            Self::Paused(n) => format!("Paused at {n}%"),
        }
    }

    fn draw(self, label: &Label, cr: &gtk::cairo::Context) {
        // Match the tab track in the existing Rust Terminal without
        // requesting more space or resizing a foreground PTY.
        let w = f64::from(label.allocated_width());
        let y = f64::from(label.allocated_height() - 4);
        if w < 8. || y < 1. {
            return;
        }
        let style = label.style_context();
        let ink = style.color(gtk::StateFlags::NORMAL);
        let (r, g, b, a) = finn_ui::preferences::accent_rgba();
        let accent = RGBA::new(r, g, b, a);
        let (x, length, color) = match self {
            Self::Active(n) => (0., w * f64::from(n) / 100., accent),
            Self::Paused(n) => (
                0.,
                w * f64::from(n) / 100.,
                style.lookup_color("warning_color").unwrap_or(ink),
            ),
            Self::Error => (0., w, style.lookup_color("error_color").unwrap_or(ink)),
            Self::Busy => {
                let phase = if finn_ui::preferences::reduced_motion() {
                    0.5
                } else {
                    (glib::monotonic_time() as f64 * 0.0000006).fract()
                };
                (w * 0.7 * phase, w * 0.3, accent)
            }
        };
        let _ = cr.save();
        cr.set_source_rgba(ink.red(), ink.green(), ink.blue(), 0.22);
        cr.rectangle(0., y, w, 2.);
        let _ = cr.fill();
        if length > 0. {
            cr.set_source_rgba(color.red(), color.green(), color.blue(), color.alpha());
            cr.rectangle(x, y, length.max(2.).round(), 2.);
            let _ = cr.fill();
        }
        let _ = cr.restore();
    }
}

#[derive(Default)]
struct TabProgress {
    state: Cell<Option<Progress>>,
    queued: Cell<bool>,
    ticking: Cell<bool>,
    ended: Cell<bool>,
}

impl TabProgress {
    fn sync(self: &Rc<Self>, title: &Label) {
        if let Some(accessible) = title.accessible() {
            accessible.set_description(
                &self
                    .state
                    .get()
                    .map(Progress::description)
                    .unwrap_or_default(),
            );
        }
        title.queue_draw();
        if self.animate() && !self.ticking.replace(true) {
            let track = self.clone();
            title.add_tick_callback(move |title, _| {
                if track.animate() {
                    title.queue_draw();
                    glib::ControlFlow::Continue
                } else {
                    track.ticking.set(false);
                    glib::ControlFlow::Break
                }
            });
        }
    }

    fn animate(&self) -> bool {
        self.state.get() == Some(Progress::Busy) && !finn_ui::preferences::reduced_motion()
    }

    fn bind(terminal: &Widget, title: &Label, api: ProgressApi) {
        let track = Rc::new(Self::default());
        title.connect_draw({
            let track = track.clone();
            move |label, cr| {
                if let Some(progress) = track.state.get() {
                    progress.draw(label, cr);
                }
                glib::Propagation::Proceed
            }
        });
        finn_ui::preferences::subscribe_widget(title, {
            let track = track.clone();
            move |title, _| track.sync(title)
        });
        for name in [
            "termprop-changed::vte.progress.value",
            "termprop-changed::vte.progress.hint",
        ] {
            let track = track.clone();
            let title = title.downgrade();
            let raw = terminal.as_ptr();
            terminal.connect_local(name, false, move |_| {
                if track.ended.get() {
                    return None;
                }
                // The emitter owns this callback. Only the termprop getters
                // are allowed during emission. Coalesce value/hint changes
                // and update GTK on the next main loop iteration.
                let new = unsafe { api.read(raw) };
                if track.state.replace(new) != new && !track.queued.replace(true) {
                    let track = track.clone();
                    let title = title.clone();
                    glib::idle_add_local_once(move || {
                        track.queued.set(false);
                        if let Some(title) = title.upgrade() {
                            track.sync(&title);
                        }
                    });
                }
                None
            });
        }
        let title = title.downgrade();
        terminal.connect_local("child-exited", false, move |_| {
            track.ended.set(true);
            track.state.set(None);
            if let Some(title) = title.upgrade() {
                track.sync(&title);
            }
            None
        });
    }
}

#[test]
fn progress_uses_only_supported_hints_and_real_percentages() {
    assert_eq!(Progress::reported(0, None), Some(Progress::Active(0)));
    assert_eq!(
        Progress::reported(100, Some(1)),
        Some(Progress::Active(100))
    );
    assert_eq!(Progress::reported(42, Some(2)), Some(Progress::Error));
    assert_eq!(Progress::reported(0, Some(3)), Some(Progress::Busy));
    assert_eq!(Progress::reported(17, Some(4)), Some(Progress::Paused(17)));
    assert_eq!(Progress::reported(101, None), None);
    assert_eq!(Progress::reported(1, Some(0)), None);
    assert_eq!(Progress::reported(1, Some(5)), None);
    assert_eq!(Progress::Paused(17).description(), "Paused at 17%");
}

// GTK 3 VTE searches the real scrollback and maintains selection and
// scroll position. Never send the query or search keystrokes to the PTY.
type VteRegex = *mut c_void;
type RegexCompile =
    unsafe extern "C" fn(*const c_char, isize, u32, *mut *mut glib::ffi::GError) -> VteRegex;
type RegexRelease = unsafe extern "C" fn(VteRegex) -> VteRegex;
type GdkEvent = *mut gtk::gdk::ffi::GdkEvent;
// VTE_REGEX_FLAGS_DEFAULT from vteregex.h, with PCRE2_MULTILINE for
// row boundaries. Both kinds of pattern are valid Rust UTF-8.
const VTE_REGEX_FLAGS: u32 = 0x0008_0000 | 0x4000_0000 | 0x0010_0000 | 0x400;
const CASELESS: u32 = 8;

#[derive(Clone, Copy)]
struct LinkApi {
    enable: unsafe extern "C" fn(Terminal, glib::ffi::gboolean),
    event: unsafe extern "C" fn(*const c_void) -> GdkEvent,
    target: unsafe extern "C" fn(Terminal, GdkEvent) -> *mut c_char,
    compile: RegexCompile,
    release: RegexRelease,
    check: unsafe extern "C" fn(
        Terminal,
        GdkEvent,
        *mut VteRegex,
        usize,
        u32,
        *mut *mut c_char,
    ) -> glib::ffi::gboolean,
}

impl LinkApi {
    fn load(lib: &Library) -> Option<Self> {
        // Only enable link handling when VTE can identify the event
        // that opened its context menu, including on scrollback rows.
        unsafe {
            Some(Self {
                enable: *lib.get(b"vte_terminal_set_allow_hyperlink\0").ok()?,
                event: *lib.get(b"vte_event_context_get_event\0").ok()?,
                target: *lib.get(b"vte_terminal_hyperlink_check_event\0").ok()?,
                compile: *lib.get(b"vte_regex_new_for_match\0").ok()?,
                release: *lib.get(b"vte_regex_unref\0").ok()?,
                check: *lib.get(b"vte_terminal_event_check_regex_simple\0").ok()?,
            })
        }
    }

    // Both arguments belong to this VTE's setup-context-menu signal.
    // Snapshot the target before the next screen update can move it.
    unsafe fn at(self, terminal: Terminal, context: *const c_void) -> Option<String> {
        let event = unsafe { (self.event)(context) };
        if event.is_null() {
            return None;
        }
        let mut value = unsafe { (self.target)(terminal, event) };
        let plain = value.is_null();
        if plain {
            // Matching only on request avoids scanning output while
            // scrolling. A URL-looking OSC 8 caption must never override
            // its actual target, even if that target is unsupported.
            const WEB: &str = r#"(?<![\w./:@-])(?:https?://|www\.)[^\s<>"'`]+"#;
            unsafe {
                let mut re = (self.compile)(
                    WEB.as_ptr().cast(),
                    WEB.len() as isize,
                    VTE_REGEX_FLAGS | CASELESS,
                    ptr::null_mut(),
                );
                if re.is_null() {
                    return None;
                }
                (self.check)(terminal, event, &mut re, 1, 0, &mut value);
                (self.release)(re);
            }
        }
        if value.is_null() {
            return None;
        }
        // VTE allocates both results with GLib. Treat the program's
        // escape sequence as bytes until its encoding has been checked.
        let text = unsafe { CStr::from_ptr(value) }
            .to_str()
            .ok()
            .and_then(|s| web_link(s, plain));
        unsafe { glib::ffi::g_free(value.cast()) };
        text
    }
}

// A pasted paragraph can contain "(https://host/path(v2)).".
// Keep balanced brackets and punctuation inside the destination.
fn trim_prose(text: &str) -> &str {
    let mut unmatched = [('(', ')'), ('[', ']'), ('{', '}')].map(|(open, close)| {
        (
            close,
            text.matches(close)
                .count()
                .saturating_sub(text.matches(open).count()),
        )
    });
    text.trim_end_matches(|c| {
        if matches!(c, '.' | ',' | ';' | '!' | '?' | ':') {
            return true;
        }
        if let Some((_, count)) = unmatched
            .iter_mut()
            .find(|(end, count)| *end == c && *count > 0)
        {
            *count -= 1;
            return true;
        }
        false
    })
}

fn web_link(raw: &str, plain: bool) -> Option<String> {
    use gtk::gio::prelude::NetworkAddressExt;

    if raw.len() > 4096
        || raw.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '\\' | '<' | '>' | '"' | '\u{ad}' | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
    {
        return None;
    }
    let raw = if plain { trim_prose(raw) } else { raw };
    let url = if plain && raw.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("www.")) {
        format!("https://{raw}")
    } else {
        raw.to_owned()
    };
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    if url.len() > 4096
        || !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
        || host.is_empty()
        || host.contains(['@', '%'])
        || host.ends_with(':')
    {
        return None;
    }
    // GNetworkAddress parses the authority without resolving the host.
    let addr = gtk::gio::NetworkAddress::parse_uri(&url, 80).ok()?;
    if addr.hostname().is_empty() || addr.port() == 0 {
        return None;
    }
    Some(url)
}

#[test]
fn terminal_web_links_preserve_explicit_destinations() {
    for (text, url) in [
        (
            "https://example.invalid/guide(v2)?x=1,2;y=3).",
            "https://example.invalid/guide(v2)?x=1,2;y=3",
        ),
        ("http://[::1]];", "http://[::1]"),
        (
            "https://docs.invalid/a(b(c))",
            "https://docs.invalid/a(b(c))",
        ),
    ] {
        assert_eq!(web_link(text, true).as_deref(), Some(url));
    }
    for link in [
        "https://docs.invalid/a?b=2&v=4#intro",
        "http://[::1]:8000/ok",
        "https://docs.invalid/Örnek.",
        "https://sample.invalid/a(b);x,y!",
        "https://example.invalid/%20",
    ] {
        assert_eq!(web_link(link, false).as_deref(), Some(link));
    }
    assert_eq!(
        web_link("www.docs.invalid.", true).as_deref(),
        Some("https://www.docs.invalid")
    );
    assert_eq!(
        web_link("https://example.invalid/ok!", true).as_deref(),
        Some("https://example.invalid/ok")
    );
    assert!(web_link("www.docs.invalid", false).is_none());
}

#[test]
fn terminal_ignores_non_web_and_ambiguous_links() {
    for bad in [
        "",
        "https://",
        "http:///missing",
        "http://:90",
        "https://example.invalid:99999",
        "file:///tmp/page",
        "ftp://example.invalid",
        "https://some\u{ad}thing.invalid",
        "https://name@host.invalid",
        "https://example.invalid/\n",
        "http://an example/",
        "https://ab\\cd/",
        "https://sample.invalid/\u{202e}xyz",
        "https://a.invalid/\0x",
    ] {
        for plain in [true, false] {
            assert!(web_link(bad, plain).is_none(), "{bad:?}");
        }
    }
    assert!(web_link(&format!("https://a.invalid/{}", "x".repeat(4096)), false).is_none());
}

type FindStep = unsafe extern "C" fn(Terminal) -> glib::ffi::gboolean;

#[derive(Clone, Copy)]
struct FindApi {
    compile: RegexCompile,
    release: RegexRelease,
    set: unsafe extern "C" fn(Terminal, VteRegex, u32),
    wrap: unsafe extern "C" fn(Terminal, glib::ffi::gboolean),
    clear: unsafe extern "C" fn(Terminal),
    selected: FindStep,
    next: FindStep,
    previous: FindStep,
}

impl FindApi {
    fn load(lib: &Library, selected: FindStep) -> Option<Self> {
        unsafe {
            Some(Self {
                compile: *lib.get(b"vte_regex_new_for_search\0").ok()?,
                release: *lib.get(b"vte_regex_unref\0").ok()?,
                set: *lib.get(b"vte_terminal_search_set_regex\0").ok()?,
                wrap: *lib.get(b"vte_terminal_search_set_wrap_around\0").ok()?,
                clear: *lib.get(b"vte_terminal_unselect_all\0").ok()?,
                selected,
                next: *lib.get(b"vte_terminal_search_find_next\0").ok()?,
                previous: *lib.get(b"vte_terminal_search_find_previous\0").ok()?,
            })
        }
    }

    fn pattern(text: &str) -> String {
        let mut literal = String::with_capacity(text.len());
        for c in text.chars() {
            if r"\.^$|?*+()[]{}".contains(c) {
                literal.push('\\');
            }
            literal.push(c);
        }
        literal
    }

    unsafe fn install(self, terminal: Terminal, text: &str, sensitive: bool) -> bool {
        let flags = VTE_REGEX_FLAGS | if sensitive { 0 } else { CASELESS };
        let literal = Self::pattern(text);
        unsafe {
            (self.clear)(terminal);
            let re = if literal.is_empty() {
                ptr::null_mut()
            } else {
                (self.compile)(
                    literal.as_ptr().cast(),
                    literal.len() as isize,
                    flags,
                    ptr::null_mut(),
                )
            };
            // VTE takes its own reference. Always replace a stale
            // pattern, including after a failed compilation.
            (self.set)(terminal, re, 0);
            if re.is_null() {
                return false;
            }
            (self.release)(re);
            (self.wrap)(terminal, 1);
        }
        true
    }
}

#[test]
fn scrollback_queries_are_literal_utf8() {
    assert_eq!(FindApi::pattern("Réseau 東京"), "Réseau 東京");
    assert_eq!(FindApi::pattern(r"[\E].+"), r"\[\\E\]\.\+");
    assert_eq!(FindApi::pattern("^(x|y)?*${3}"), r"\^\(x\|y\)\?\*\$\{3\}");
}

struct FindBar {
    panel: Panel,
    field: gtk::Entry,
    case: gtk::ToggleButton,
    previous: Button,
    next: Button,
    hint: Label,
    target: RefCell<Option<(Widget, FindApi)>>,
}

impl FindBar {
    fn new(overlay: &gtk::Overlay) -> Rc<Self> {
        let panel = Panel::new(Orientation::Vertical, 3);
        panel.set_halign(gtk::Align::End);
        panel.set_valign(gtk::Align::Start);
        finn_ui::style(&panel, "card");
        let row = Panel::new(Orientation::Horizontal, 3);
        let field = terminal_entry("Search scrollback", 512);
        field.set_placeholder_text(Some("Search scrollback…"));
        field.set_width_chars(12);
        field.set_max_width_chars(18);
        row.pack_start(&field, true, true, 0);
        let case = gtk::ToggleButton::with_label("Aa");
        let previous = Button::with_label("↑");
        let next = Button::with_label("↓");
        let close = Button::with_label("×");
        for (button, description) in [
            (case.upcast_ref::<Button>(), "Match case"),
            (&previous, "Previous match"),
            (&next, "Next match"),
            (&close, "Close search"),
        ] {
            if let Some(obj) = button.accessible() {
                obj.set_name(description);
            }
            row.add(button);
        }
        panel.add(&row);
        let hint = Label::new(None);
        finn_ui::style(&hint, "caption");
        panel.add(&hint);
        panel.show_all();
        panel.set_no_show_all(true);
        panel.hide();
        overlay.add_overlay(&panel);
        let bar = Rc::new(Self {
            panel,
            field,
            case,
            previous,
            next,
            hint,
            target: RefCell::new(None),
        });
        let owner = Rc::downgrade(&bar);
        bar.field.connect_changed(move |_| {
            if let Some(bar) = owner.upgrade() {
                bar.changed();
            }
        });
        let owner = Rc::downgrade(&bar);
        bar.case.connect_toggled(move |button| {
            if button.is_active() {
                finn_ui::style(button, "suggested-action");
            } else {
                button.style_context().remove_class("suggested-action");
            }
            if let Some(bar) = owner.upgrade().filter(|bar| bar.target.borrow().is_some()) {
                if !bar.field.text().is_empty() {
                    bar.changed();
                }
                bar.field.grab_focus_without_selecting();
            }
        });
        for (button, backward) in [(&bar.previous, true), (&bar.next, false)] {
            let owner = Rc::downgrade(&bar);
            button.connect_clicked(move |_| {
                if let Some(bar) = owner.upgrade() {
                    bar.step(backward);
                    bar.field.grab_focus_without_selecting();
                }
            });
        }
        let owner = Rc::downgrade(&bar);
        close.connect_clicked(move |_| {
            if let Some(bar) = owner.upgrade() {
                bar.close(true);
            }
        });
        bar
    }

    fn open(&self, terminal: &Widget, api: FindApi) {
        self.close(false);
        // Aa changes this search only. Restore the profile before attaching
        // the pane so the toggle cannot start a search or take focus.
        self.case.set_active(preferences::search_case_sensitive());
        self.target.replace(Some((terminal.clone(), api)));
        // Opening and cancelling an empty field must preserve any
        // existing selection, including a match from the last search.
        self.previous.set_sensitive(false);
        self.next.set_sensitive(false);
        self.hint.set_text("Search scrollback");
        self.panel.show();
        self.field.grab_focus();
    }

    fn close(&self, focus: bool) {
        let Some((terminal, api)) = self.target.take() else {
            return;
        };
        self.panel.hide();
        self.field.set_text("");
        // Drop the query, retaining a selected match for Copy.
        unsafe {
            (api.set)(terminal.as_ptr(), ptr::null_mut(), 0);
        }
        if focus && terminal.is_mapped() {
            terminal.grab_focus();
        }
    }

    fn changed(&self) {
        let Some((terminal, api)) = self.target.borrow().clone() else {
            return;
        };
        let text = self.field.text();
        let valid = unsafe { api.install(terminal.as_ptr(), &text, self.case.is_active()) };
        self.previous.set_sensitive(valid);
        self.next.set_sensitive(valid);
        if valid {
            self.step(true);
        } else {
            self.hint.set_text(if text.is_empty() {
                "Search scrollback"
            } else {
                "Search unavailable"
            });
        }
    }

    fn step(&self, backward: bool) {
        if !self.next.is_sensitive() {
            return;
        }
        let Some((terminal, api)) = self.target.borrow().clone() else {
            return;
        };
        let search = if backward { api.previous } else { api.next };
        let found = unsafe {
            let ptr = terminal.as_ptr();
            // VTE 0.80 excludes the selected row on wrap. With a single
            // match it clears the selection and reports a miss. Restart
            // only after stepping away from a real selection.
            let selected = (api.selected)(ptr) != 0;
            if search(ptr) != 0 {
                true
            } else if selected {
                (api.clear)(ptr);
                search(ptr) != 0
            } else {
                false
            }
        };
        self.hint.set_text(if found {
            "Enter for next · Shift+Enter for previous"
        } else {
            "No matches"
        });
    }
}

// The same choices and legacy aliases as the Rust Terminal's tab picker.
// Keep profile strings out of GTK markup and icon theme lookups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabIcon {
    Terminal,
    Code,
    Rocket,
    Server,
    Database,
    Globe,
    Folder,
    Branch,
    Package,
    Settings,
    Star,
    Sparkles,
    Shield,
    Cloud,
    Cpu,
    Activity,
    Wrench,
    Play,
    Layers,
    Zap,
    Bookmark,
    Search,
    Key,
    File,
}

impl TabIcon {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "terminal" | "💻" => Self::Terminal,
            "code" | "🐍" => Self::Code,
            "rocket" | "🚀" => Self::Rocket,
            "server" => Self::Server,
            "database" => Self::Database,
            "globe" | "🌐" => Self::Globe,
            "folder" | "📁" => Self::Folder,
            "git-branch" => Self::Branch,
            "package" => Self::Package,
            "settings" | "⚙" | "⚙️" => Self::Settings,
            "star" => Self::Star,
            "sparkles" | "✦" => Self::Sparkles,
            "shield" => Self::Shield,
            "cloud" => Self::Cloud,
            "cpu" => Self::Cpu,
            "activity" | "📊" => Self::Activity,
            "wrench" | "🛠" | "🛠️" => Self::Wrench,
            "play" => Self::Play,
            "layers" => Self::Layers,
            "zap" => Self::Zap,
            "bookmark" => Self::Bookmark,
            "search" => Self::Search,
            "key-round" => Self::Key,
            "file-text" => Self::File,
            _ => return None,
        })
    }

    fn widget(self, book: &gtk::Notebook, page: &Panel) -> Panel {
        // A windowless child keeps pointer events on the notebook,
        // including presses that begin a tab drag on the icon.
        let icon = Panel::new(Orientation::Horizontal, 0);
        icon.set_size_request(16, 16);
        icon.set_valign(gtk::Align::Center);
        let book = book.downgrade();
        let page = page.downgrade();
        icon.connect_draw(move |icon, cr| {
            if let (Some(book), Some(page)) = (book.upgrade(), page.upgrade()) {
                let vertical = book.tab_pos() == gtk::PositionType::Left;
                if book
                    .current_page()
                    .is_some_and(|n| book.page_num(&page) == Some(n))
                {
                    let (r, g, b, a) = finn_ui::preferences::accent_rgba();
                    cr.set_source_rgba(r, g, b, a * 0.95);
                } else {
                    let ink = icon.style_context().color(gtk::StateFlags::NORMAL);
                    cr.set_source_rgba(ink.red(), ink.green(), ink.blue(), ink.alpha() * 0.85);
                }
                self.draw(cr, if vertical { 15. } else { 14. });
            }
            glib::Propagation::Proceed
        });
        icon
    }

    // Draw in a 100-unit square. The 16 px slot stays the same when
    // switching from the 15 px rail symbols to the 14 px top strip.
    fn draw(self, cr: &gtk::cairo::Context, size: f64) {
        use std::f64::consts::{FRAC_PI_2, PI, TAU};
        cr.save().ok();
        cr.new_path();
        cr.translate((16. - size) / 2., (16. - size) / 2.);
        cr.scale(size / 100., size / 100.);
        cr.set_line_width(11.);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        let stroke = || {
            let _ = cr.stroke();
        };
        let path = |points: &[(i32, i32)]| {
            cr.new_sub_path();
            for &(x, y) in points {
                cr.line_to(f64::from(x), f64::from(y));
            }
        };
        let line = |points: &[_]| {
            path(points);
            stroke();
        };
        let polygon = |points: &[_]| {
            path(points);
            cr.close_path();
            stroke();
        };
        let rect = |x, y, w, h, r| {
            finn_ui::glass::rounded_rect_path(cr, x, y, w, h, r);
            stroke();
        };
        let ring = |x, y, r| {
            cr.arc(x, y, r, 0., TAU);
            stroke();
        };
        let dot = |x, y, r| {
            cr.arc(x, y, r, 0., TAU);
            let _ = cr.fill();
        };
        match self {
            Self::Terminal => {
                rect(14., 18., 72., 64., 10.);
                line(&[(32, 38), (46, 50), (32, 62)]);
                line(&[(54, 64), (70, 64)]);
            }
            Self::Code => {
                line(&[(38, 28), (16, 50), (38, 72)]);
                line(&[(62, 28), (84, 50), (62, 72)]);
                line(&[(56, 14), (44, 86)]);
            }
            Self::Rocket => {
                cr.move_to(50., 10.);
                cr.curve_to(74., 30., 74., 56., 60., 72.);
                cr.line_to(40., 72.);
                cr.curve_to(26., 56., 26., 30., 50., 10.);
                stroke();
                line(&[(40, 72), (30, 86), (42, 82)]);
                line(&[(60, 72), (70, 86), (58, 82)]);
                ring(50., 42., 7.5);
                line(&[(50, 82), (50, 95)]);
            }
            Self::Server => {
                for y in [30, 70] {
                    rect(16., f64::from(y - 14), 68., 28., 6.);
                    dot(28., f64::from(y), 3.);
                    line(&[(46, y), (72, y)]);
                }
            }
            Self::Database => {
                let ellipse = |y, end| {
                    cr.save().ok();
                    cr.translate(50., y);
                    cr.scale(1., 0.38);
                    cr.arc(0., 0., 32., 0., end);
                    cr.restore().ok();
                    stroke();
                };
                ellipse(28., TAU);
                for x in [18, 82] {
                    line(&[(x, 28), (x, 72)]);
                }
                ellipse(50., PI);
                ellipse(74., PI);
            }
            Self::Globe => {
                ring(50., 50., 36.);
                cr.save().ok();
                cr.translate(50., 50.);
                cr.scale(0.45, 1.);
                cr.arc(0., 0., 36., 0., TAU);
                cr.restore().ok();
                stroke();
                line(&[(16, 50), (84, 50)]);
            }
            Self::Folder => polygon(&[(14, 30), (42, 30), (50, 40), (86, 40), (86, 78), (14, 78)]),
            Self::Branch => {
                ring(28., 24., 9.);
                ring(28., 76., 9.);
                ring(72., 42., 9.);
                line(&[(28, 33), (28, 67)]);
                cr.move_to(28., 50.);
                cr.curve_to(28., 38., 72., 58., 72., 42.);
                stroke();
            }
            Self::Package => {
                polygon(&[(18, 30), (50, 16), (82, 30), (82, 70), (50, 84), (18, 70)]);
                line(&[(18, 30), (50, 46), (82, 30)]);
                line(&[(50, 46), (50, 84)]);
            }
            Self::Settings => {
                for (x, y) in [(62, 28), (36, 50), (70, 72)] {
                    line(&[(16, y), (84, y)]);
                    dot(f64::from(x), f64::from(y), 6.5);
                }
            }
            Self::Star => {
                for i in 0..10 {
                    let angle = -FRAC_PI_2 + f64::from(i) * PI / 5.;
                    let radius = if i % 2 == 0 { 38. } else { 16. };
                    cr.line_to(50. + radius * angle.cos(), 50. + radius * angle.sin());
                }
                cr.close_path();
                stroke();
            }
            Self::Sparkles => {
                for (x, y, r) in [(44., 52., 26.), (76., 26., 12.), (78., 74., 9.)] {
                    let d = r * 0.18;
                    cr.move_to(x, y - r);
                    cr.curve_to(x + d, y - d, x + d, y - d, x + r, y);
                    cr.curve_to(x + d, y + d, x + d, y + d, x, y + r);
                    cr.curve_to(x - d, y + d, x - d, y + d, x - r, y);
                    cr.curve_to(x - d, y - d, x - d, y - d, x, y - r);
                    let _ = cr.fill();
                }
            }
            Self::Shield => {
                path(&[(50, 12), (80, 26), (76, 58)]);
                cr.curve_to(72., 76., 58., 86., 50., 90.);
                cr.curve_to(42., 86., 28., 76., 24., 58.);
                cr.line_to(20., 26.);
                cr.close_path();
                stroke();
            }
            Self::Cloud => {
                ring(34., 56., 18.);
                ring(54., 44., 22.);
                ring(72., 60., 14.);
                line(&[(24, 72), (76, 72)]);
            }
            Self::Cpu => {
                rect(28., 28., 44., 44., 6.);
                rect(40., 40., 20., 20., 3.);
                for n in [30, 50, 70] {
                    path(&[(n, 16), (n, 28)]);
                    path(&[(n, 72), (n, 84)]);
                    path(&[(16, n), (28, n)]);
                    path(&[(72, n), (84, n)]);
                }
                stroke();
            }
            Self::Activity => line(&[(12, 50), (32, 50), (42, 24), (56, 76), (66, 50), (88, 50)]),
            Self::Wrench => {
                line(&[(26, 74), (62, 38)]);
                ring(70., 30., 14.);
                line(&[(78, 38), (62, 22)]);
            }
            Self::Play => polygon(&[(30, 20), (82, 50), (30, 80)]),
            Self::Layers => {
                polygon(&[(50, 18), (84, 44), (50, 70), (16, 44)]);
                line(&[(18, 62), (50, 84), (82, 62)]);
            }
            Self::Zap => polygon(&[(54, 12), (22, 56), (48, 56), (44, 88), (78, 42), (52, 42)]),
            Self::Bookmark => polygon(&[(30, 16), (70, 16), (70, 84), (50, 68), (30, 84)]),
            Self::Search => {
                ring(42., 42., 25.);
                line(&[(60, 60), (80, 80)]);
            }
            Self::Key => {
                ring(32., 50., 16.);
                line(&[(45, 50), (82, 50)]);
                line(&[(70, 50), (70, 66)]);
            }
            Self::File => {
                rect(22., 14., 56., 72., 6.);
                for y in [38, 52, 66] {
                    line(&[(34, y), (66, y)]);
                }
            }
        }
        cr.restore().ok();
    }
}

#[test]
fn terminal_tab_icons_are_distinct_in_both_layouts() {
    use gtk::cairo::{Context, Format, ImageSurface};
    for size in [14., 15.] {
        let mut shapes = std::collections::HashSet::new();
        for name in [
            "terminal",
            "code",
            "rocket",
            "server",
            "database",
            "globe",
            "folder",
            "git-branch",
            "package",
            "settings",
            "star",
            "sparkles",
            "shield",
            "cloud",
            "cpu",
            "activity",
            "wrench",
            "play",
            "layers",
            "zap",
            "bookmark",
            "search",
            "key-round",
            "file-text",
        ] {
            let mut surface = ImageSurface::create(Format::A8, 16, 16).unwrap();
            {
                let cr = Context::new(&surface).unwrap();
                TabIcon::parse(name).unwrap().draw(&cr, size);
                cr.status().unwrap();
            }
            let mask = surface.data().unwrap();
            assert!(mask.iter().filter(|&&v| v > 64).count() > 8, "{name}");
            assert!(shapes.insert(mask.to_vec()), "{name}");
        }
    }
}

// Read the existing Rust Terminal profile for each window, pane or Find
// session. Never resize a running shell's history on a preference change.
mod preferences {
    use std::{fs::File, io::Read, path::Path};

    const DEFAULT_ROWS: u32 = 5000;
    const MAX_BYTES: u64 = 64 * 1024;

    fn read(path: &Path) -> Option<String> {
        let info = path.metadata().ok()?;
        if !info.is_file() || info.len() > MAX_BYTES {
            return None;
        }
        let mut text = String::new();
        File::open(path)
            .ok()?
            .take(MAX_BYTES + 1)
            .read_to_string(&mut text)
            .ok()?;
        (text.len() as u64 <= MAX_BYTES).then_some(text)
    }

    fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
        // The last assignment wins, including a malformed one. An inline
        // comment starts only after whitespace in finn-terminal.conf.
        let value = text.lines().rev().find_map(|line| {
            let (k, v) = line.split_once('=')?;
            (k.trim() == key).then(|| v.trim())
        })?;
        let end = value
            .char_indices()
            .find(|&(i, ch)| matches!(ch, '#' | ';') && value[..i].ends_with(char::is_whitespace))
            .map_or(value.len(), |(i, _)| i);
        Some(value[..end].trim_end().trim_matches('"').trim_matches('\''))
    }

    fn rows(text: &str) -> u32 {
        value(text, "scrollbackLimit")
            .and_then(|s| s.parse::<i32>().ok())
            .map_or(DEFAULT_ROWS, |n| n.clamp(500, 50_000) as u32)
    }

    fn flag(text: &str, key: &str, default: bool) -> bool {
        match value(text, key).map(str::to_ascii_lowercase).as_deref() {
            Some("true" | "1" | "yes" | "on") => true,
            Some("false" | "0" | "no" | "off") => false,
            _ => default,
        }
    }

    fn load() -> String {
        let dir = gtk::glib::user_config_dir();
        if !dir.is_absolute() {
            return String::new();
        }
        read(&dir.join("finn/finn-terminal.conf")).unwrap_or_default()
    }

    // VteCursorShape, used as the default until the foreground program
    // chooses a different cursor. The FinnOS profile also accepts "beam".
    #[derive(Debug, PartialEq, Eq)]
    #[repr(i32)]
    pub(super) enum CursorShape {
        Block = 0,
        IBeam = 1,
        Underline = 2,
    }

    fn cursor_shape(text: &str) -> CursorShape {
        match value(text, "cursorStyle")
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("bar" | "beam") => CursorShape::IBeam,
            Some("underline") => CursorShape::Underline,
            _ => CursorShape::Block,
        }
    }

    fn color(raw: &str) -> Option<super::RGBA> {
        let raw = raw.trim();
        let hex = raw.strip_prefix('#').unwrap_or(raw);
        if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(rgb(u32::from_str_radix(hex, 16).ok()?))
    }

    fn rgb(rgb: u32) -> super::RGBA {
        let channel = |shift: u32| f64::from((rgb >> shift) & 255) / 255.;
        super::RGBA::new(channel(16), channel(8), channel(0), 1.)
    }

    fn ansi_bank(text: &str) -> Option<[super::RGBA; 8]> {
        // Reject malformed entries instead of shifting the later colors.
        let mut parts = text.split(',');
        let mut bank = [color(parts.next()?)?; 8];
        for c in &mut bank[1..] {
            *c = color(parts.next()?)?;
        }
        parts.next().is_none().then_some(bank)
    }

    // Stable profile order and grid colors from apps/terminal/src/theme.rs.
    // The standalone GTK build does not include that crate or its renderer.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Scheme {
        paper: u32,
        ink: u32,
        accent: u32,
        normal: [u32; 8],
        bright: [u32; 8],
    }

    const SCHEMES: [Scheme; 7] = [
        // 0 · FinnOS
        Scheme {
            paper: 0x070b10,
            ink: 0xe1e7f0,
            accent: 0x7fa8d4,
            normal: [
                0x0f1724, 0xdd8c8c, 0x72bda0, 0xd6b274, 0x7fa8d4, 0xa39bc6, 0x7ab2c6, 0xe1e7f0,
            ],
            bright: [
                0x3a4658, 0xf0a6a6, 0x8fd8bc, 0xe8c88f, 0xa3c4e8, 0xb9b2d8, 0x96cadb, 0xffffff,
            ],
        },
        // 1 · Dracula
        Scheme {
            paper: 0x252731,
            ink: 0xe8e9ee,
            accent: 0x82b7c4,
            normal: [
                0x272a35, 0xd27c7c, 0x74c48f, 0xd2a272, 0x7e9cd8, 0x9e92c5, 0x82b7c4, 0xe8e9ee,
            ],
            bright: [
                0x4a5064, 0xe89a9a, 0x95d8ac, 0xe4bc91, 0xa9bdeb, 0xb9afdb, 0xa5d1db, 0xffffff,
            ],
        },
        // 2 · Nord
        Scheme {
            paper: 0x2e3440,
            ink: 0xecefe4,
            accent: 0x88c0d0,
            normal: [
                0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
            ],
            bright: [
                0x4c566a, 0xd08770, 0xb9d0a0, 0xf2d79b, 0x8fbcbb, 0xc9a6c4, 0x9dd7e4, 0xf4f6f9,
            ],
        },
        // 3 · Gruvbox Dark
        Scheme {
            paper: 0x282828,
            ink: 0xebdbb2,
            accent: 0x83a598,
            normal: [
                0x3c3836, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
            ],
            bright: [
                0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2,
            ],
        },
        // 4 · Tokyo Night
        Scheme {
            paper: 0x1a1b26,
            ink: 0xc0caf5,
            accent: 0x7aa2f7,
            normal: [
                0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfdf, 0xa9b1d6,
            ],
            bright: [
                0x414868, 0xff7a93, 0xb9f27c, 0xff9e64, 0x7da6ff, 0xbb9af7, 0x0db9bd, 0xc0caf5,
            ],
        },
        // 5 · Solarized Light
        Scheme {
            paper: 0xf8f3e7,
            ink: 0x42545a,
            accent: 0x2f6b90,
            normal: [
                0x073642, 0xae4b44, 0x6a7b34, 0x8a6b24, 0x2f6b90, 0x984b71, 0x3d807b, 0xddd3bd,
            ],
            bright: [
                0x42545a, 0xc46a62, 0x8a9a54, 0xa98d4a, 0x4a8cb0, 0xb16c92, 0x5fa39e, 0xfffdf5,
            ],
        },
        // 6 · Hacker
        Scheme {
            paper: 0x061009,
            ink: 0xb8ffd4,
            accent: 0x39ff88,
            normal: [
                0x0a1a0f, 0x39ff88, 0x39ff88, 0x7dffb8, 0x39ff88, 0x57b985, 0x7dffb8, 0xb8ffd4,
            ],
            bright: [
                0x1e5e3a, 0x7dffb8, 0x7dffb8, 0xb8ffd4, 0x7dffb8, 0xb8ffd4, 0xb8ffd4, 0xffffff,
            ],
        },
    ];

    #[cfg(all(
        target_os = "linux",
        any(target_arch = "aarch64", target_arch = "x86_64")
    ))]
    mod local {
        use super::{read, Scheme, MAX_BYTES, SCHEMES};
        use std::{
            fs::{self, File},
            os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
            path::{Path, PathBuf},
        };

        const NAMES: [&str; SCHEMES.len()] = [
            "FinnOS",
            "Dracula",
            "Nord",
            "Gruvbox Dark",
            "Tokyo Night",
            "Solarized Light",
            "Hacker",
        ];
        // Loading a pane runs on the GTK thread. If we cannot consider the
        // whole directory within these limits, don't assign partial indices.
        const MAX_ENTRIES: usize = 128;
        const MAX_TOTAL: u64 = 1024 * 1024;

        fn hex(s: &str) -> Option<u32> {
            let h = s.trim().trim_start_matches('#');
            if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            u32::from_str_radix(h, 16).ok()
        }

        fn bank(s: &str) -> Option<[u32; 8]> {
            // Theme files count parsed colors, unlike inline overrides.
            let mut colors = s.split(',').filter_map(hex);
            let mut out = [0; 8];
            for value in &mut out {
                *value = colors.next()?;
            }
            colors.next().is_none().then_some(out)
        }

        fn parse(text: &str) -> Option<(&str, Scheme)> {
            let mut name = "";
            let (mut paper, mut ink, mut accent) = (None, None, None);
            let (mut normal, mut bright) = (None, None);
            for line in text.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                match key.trim() {
                    "name" => name = value.trim(),
                    "bg" => paper = hex(value),
                    "fg" => ink = hex(value),
                    "accent" => accent = hex(value),
                    "normal" => normal = bank(value),
                    "bright" => bright = bank(value),
                    _ => {}
                }
            }
            if name.is_empty() {
                return None;
            }
            let normal = normal?;
            Some((
                name,
                Scheme {
                    paper: paper?,
                    ink: ink?,
                    accent: accent.unwrap_or(normal[4]),
                    normal,
                    bright: bright?,
                },
            ))
        }

        // Pin the object without opening a FIFO or device for I/O. Reopen
        // only the checked regular file, even if its name is replaced.
        fn pin(path: &Path) -> Option<File> {
            const O_PATH: i32 = 0o10000000;
            #[cfg(target_arch = "x86_64")]
            const O_NOFOLLOW: i32 = 0x20000;
            #[cfg(target_arch = "aarch64")]
            const O_NOFOLLOW: i32 = 0x8000;
            File::options()
                .read(true)
                .custom_flags(O_PATH | O_NOFOLLOW)
                .open(path)
                .ok()
        }

        fn pinned(file: &File) -> PathBuf {
            PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
        }

        pub(super) fn lookup(root: &Path, index: usize) -> Option<Scheme> {
            if !root.is_absolute() || index >= NAMES.len() + MAX_ENTRIES {
                return None;
            }
            let finn = pin(&root.join("finn"))?;
            if !finn.metadata().ok()?.is_dir() {
                return None;
            }
            let dir = pin(&pinned(&finn).join("terminal-themes"))?;
            if !dir.metadata().ok()?.is_dir() {
                return None;
            }
            let mut files = Vec::new();
            for (i, entry) in fs::read_dir(pinned(&dir)).ok()?.enumerate() {
                if i == MAX_ENTRIES {
                    return None;
                }
                let path = entry.ok()?.path();
                if path.extension().is_some_and(|ext| ext == "conf") {
                    files.push(path);
                }
            }
            files.sort_unstable();
            let mut names = Vec::from(NAMES.map(str::to_owned));
            let mut selected = None;
            let mut budget = MAX_TOTAL;
            for path in files {
                let Some(file) = pin(&path) else { continue };
                let Ok(meta) = file.metadata() else { continue };
                if !meta.is_file() || meta.len() > MAX_BYTES {
                    continue;
                }
                let size = meta.len();
                if size > budget {
                    return None;
                }
                let contents = read(&pinned(&file));
                // Count an invalid or concurrently extended file as well.
                let bytes = contents.as_ref().map_or(size, |s| size.max(s.len() as u64));
                budget = budget.checked_sub(bytes)?;
                let Some(contents) = contents else { continue };
                let Some((name, scheme)) = parse(&contents) else {
                    continue;
                };
                // Replacements keep the slot of the first valid definition.
                let slot = names.iter().position(|n| n == name).unwrap_or_else(|| {
                    names.push(name.to_owned());
                    names.len() - 1
                });
                if slot == index {
                    selected = Some(scheme);
                }
            }
            selected
        }

        #[cfg(test)]
        mod tests {
            use super::super::{pane_colors, rgb, selected_scheme};
            use super::*;
            use std::os::unix::{fs::symlink, net::UnixListener};

            fn theme(name: &str, bg: &str) -> String {
                format!(
                    "# Local\n name = {name}  \r\nbg={bg}\nfg=#fffef3\n\
                         normal = #121212, ffb2a1, abf6c1, ffc07f, 90ccf8, bd94fe, 8acbee, e1f0fc\n\
                         bright = 103353, 764623, 57dbcf, d4a24e, 2a6097, 9a3f7b, 00929e, e7d9c2\n"
                )
            }

            #[test]
            fn local_theme_requires_named_complete_colors() {
                let s = theme("Garden", "33212e");
                let (name, g) = parse(&s).unwrap();
                assert_eq!(name, "Garden");
                assert_eq!(g.paper, 0x33212e);
                assert_eq!(g.ink, 0xfffef3);
                assert_eq!(g.accent, 0x90ccf8);
                assert_eq!(g.bright[7], 0xe7d9c2);
                assert_eq!(
                    parse(&format!("{s}accent=#e8a238")).unwrap().1.accent,
                    0xe8a238
                );
                assert_eq!(parse(&format!("{s}accent=oops")).unwrap().1, g);
                assert_eq!(parse(&s.replace("121212,", "121212,,")), Some((name, g)));
                for bad in [
                    theme(" ", "000000"),
                    theme("No", ""),
                    s.replace("ffb2a1", "oops"),
                    s.replace("e7d9c2", "e7d9c2,000000"),
                    format!("{s}fg=bad"),
                    format!("{s}name = "),
                    format!("{s}bright=000000"),
                ] {
                    assert!(parse(&bad).is_none());
                }
            }

            fn directory(check: impl FnOnce(&Path, &Path)) {
                let root = std::env::temp_dir().join(format!(
                    "finn-theme-{}-{:?}",
                    std::process::id(),
                    std::thread::current().id()
                ));
                fs::create_dir(&root).unwrap();
                let dir = root.join("finn/terminal-themes");
                fs::create_dir_all(&dir).unwrap();
                check(&root, &dir);
                fs::remove_dir_all(root).unwrap();
            }

            #[test]
            fn local_theme_slots_follow_sorted_files_and_last_valid_name() {
                directory(|root, dir| {
                    for (file, name, value) in [
                        ("60.conf", "Harbor", "33212e"),
                        ("55.conf", "Garden", "e1f7f3"),
                        ("30.conf", "Harbor", "551133"),
                        ("10.conf", "Nord", "202039"),
                        ("00.conf", "Early", ""),
                        ("20.txt", "Wrong", "111111"),
                        ("65.conf", "Harbor", "broken"),
                        ("70.conf", "garden", "121212"),
                    ] {
                        fs::write(dir.join(file), theme(name, value)).unwrap();
                    }
                    let get = |i: usize| selected_scheme(&format!("colorScheme={i}"), Some(root));
                    assert_eq!(get(0), Some(SCHEMES[0]));
                    assert_eq!(get(2).unwrap().paper, 0x202039);
                    assert_eq!(get(7).unwrap().paper, 0x33212e);
                    assert_eq!(get(8).unwrap().paper, 0xe1f7f3);
                    assert_eq!(get(9).unwrap().paper, 0x121212);
                    assert_eq!(get(10), None);
                    assert_eq!(get(usize::MAX), None);
                    assert_eq!(selected_scheme("", Some(root)), None);
                });
            }

            #[test]
            fn local_theme_overrides_and_panes_are_independent() {
                directory(|root, dir| {
                    let p = dir.join("test.conf");
                    fs::write(&p, theme("Garden", "33212e")).unwrap();
                    let earlier = pane_colors("colorScheme=7", Some(root));
                    fs::write(&p, theme("Garden", "000022")).unwrap();
                    let text="colorScheme=7\ncustomTheme=yes\ncustomInk=ff9900\ncustomBright=no\ncontrastGuard=0";
                    let later = pane_colors(text, Some(root));
                    assert_eq!(earlier.paper, Some(rgb(0x33212e)));
                    assert_eq!(earlier.ink, Some(rgb(0xfffef3)));
                    assert_eq!(later.ink, Some(rgb(0xff9900)));
                    assert_eq!(later.paper, Some(rgb(0x000022)));
                    assert_eq!(later.ansi.unwrap().entry(9, &rgb(0x000022)), rgb(0x764623));
                    assert_eq!(fs::read_to_string(p).unwrap(), theme("Garden", "000022"));
                });
            }

            #[test]
            fn local_theme_skips_links_nonfiles_and_invalid_data() {
                directory(|root, dir| {
                    let plain = root.join("other.conf");
                    fs::write(&plain, theme("Nord", "123456")).unwrap();
                    symlink(&plain, dir.join("0.conf")).unwrap();
                    fs::create_dir(dir.join("1.conf")).unwrap();
                    let _sock = UnixListener::bind(dir.join("2.conf")).unwrap();
                    fs::write(dir.join("3.conf"), [0xff]).unwrap();
                    fs::write(
                        dir.join("4.conf"),
                        format!(
                            "{}{}",
                            theme("Nord", "123456"),
                            " ".repeat(MAX_BYTES as usize)
                        ),
                    )
                    .unwrap();
                    fs::write(dir.join("5.conf"), theme("New", "654321")).unwrap();
                    assert_eq!(lookup(root, 2), None);
                    assert_eq!(lookup(root, 7).unwrap().paper, 0x654321);
                    assert_eq!(lookup(Path::new("."), 7), None);
                    let moved = root.join("other");
                    fs::rename(dir, &moved).unwrap();
                    symlink(&moved, dir).unwrap();
                    assert_eq!(lookup(root, 7), None);
                    assert_eq!(fs::read_to_string(plain).unwrap(), theme("Nord", "123456"));
                });
            }

            #[test]
            fn local_theme_refuses_partial_catalogs() {
                directory(|root, dir| {
                    let mut padded = theme("Nord", "123456").into_bytes();
                    padded.resize(MAX_BYTES as usize, b' ');
                    for i in 0..MAX_TOTAL / MAX_BYTES {
                        fs::write(dir.join(format!("{i}.conf")), &padded).unwrap();
                    }
                    assert_eq!(lookup(root, 2).unwrap().paper, 0x123456);
                    fs::write(dir.join("extra.conf"), "x").unwrap();
                    assert_eq!(
                        selected_scheme("colorScheme=2", Some(root)),
                        Some(SCHEMES[2])
                    );
                });
                directory(|root, dir| {
                    fs::write(dir.join("0.conf"), theme("New", "654321")).unwrap();
                    for i in 1..MAX_ENTRIES {
                        File::create(dir.join(i.to_string())).unwrap();
                    }
                    assert_eq!(lookup(root, 7).unwrap().paper, 0x654321);
                    File::create(dir.join("extra")).unwrap();
                    assert_eq!(lookup(root, 7), None);
                });
            }
        }
    }

    fn selected_scheme(text: &str, root: Option<&Path>) -> Option<Scheme> {
        let index = value(text, "colorScheme")?.parse::<usize>().ok()?;
        #[cfg(all(
            target_os = "linux",
            any(target_arch = "aarch64", target_arch = "x86_64")
        ))]
        if let Some(scheme) = root.and_then(|dir| local::lookup(dir, index)) {
            return Some(scheme);
        }
        SCHEMES.get(index).copied()
    }

    #[cfg(test)]
    fn colors(text: &str) -> super::PaneColors {
        pane_colors(text, None)
    }

    fn pane_colors(text: &str, root: Option<&Path>) -> super::PaneColors {
        let tint = |key, opacity, min, default| {
            let color = value(text, key).and_then(color);
            let alpha = value(text, opacity)
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|n| n.is_finite())
                .map(|n| n.clamp(min, 1.));
            (color.is_some() || alpha.is_some()).then_some(super::Tint {
                color,
                opacity: alpha.unwrap_or(default),
            })
        };
        let custom = flag(text, "customTheme", false);
        let saved = |key| if custom { value(text, key) } else { None };
        let scheme = selected_scheme(text, root);
        let normal = saved("customNormal")
            .and_then(ansi_bank)
            .or_else(|| scheme.map(|s| s.normal.map(rgb)));
        let bright = saved("customBright")
            .and_then(ansi_bank)
            .or_else(|| scheme.map(|s| s.bright.map(rgb)));
        super::PaneColors {
            ansi: (normal.is_some() || bright.is_some()).then(|| {
                super::Rc::new(super::AnsiPalette {
                    normal,
                    bright,
                    guard: flag(text, "contrastGuard", true),
                    previous: super::Cell::new(None),
                })
            }),
            ink: saved("customInk")
                .and_then(color)
                .or_else(|| scheme.map(|s| rgb(s.ink))),
            paper: saved("customBg")
                .and_then(color)
                .or_else(|| scheme.map(|s| rgb(s.paper))),
            accent: saved("customAccent")
                .and_then(color)
                .or_else(|| scheme.map(|s| rgb(s.accent))),
            cursor: tint("cursorColor", "cursorOpacity", 0.1, 0.95),
            selection: tint("selectionColor", "selectionOpacity", 0.05, 0.24),
        }
    }

    // Match the Terminal profile's splitRatio bounds. Reject non-finite
    // values before converting the fraction to a GTK divider position.
    fn split_ratio(text: &str) -> f64 {
        value(text, "splitRatio")
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|n| n.is_finite())
            .map_or(0.5, |n| n.clamp(0.15, 0.85))
    }

    fn scroll_speed(text: &str) -> f64 {
        value(text, "scrollSpeed")
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|n| n.is_finite())
            .map_or(1., |n| n.clamp(0.2, 4.))
    }

    pub(super) struct Pane {
        pub colors: super::PaneColors,
        pub split_ratio: f64,
        pub scrollback_rows: u32,
        pub scroll_speed: f64,
        pub show_scrollbar: bool,
        pub cursor_shape: CursorShape,
        pub cursor_blink: bool,
        pub copy_on_select: bool,
    }

    pub(super) fn pane() -> Pane {
        let text = load();
        Pane {
            colors: pane_colors(&text, Some(&gtk::glib::user_config_dir())),
            split_ratio: split_ratio(&text),
            scrollback_rows: rows(&text),
            scroll_speed: scroll_speed(&text),
            show_scrollbar: flag(&text, "showScrollbar", true),
            cursor_shape: cursor_shape(&text),
            cursor_blink: flag(&text, "cursorBlink", true),
            // Preserve PRIMARY-only selection unless the profile opts in.
            copy_on_select: flag(&text, "copyOnSelect", false),
        }
    }

    fn text_size(text: &str) -> super::Zoom {
        use super::{Zoom, DEFAULT_ZOOM, MIN_PX};
        const PROFILE_MAX: i32 = 28;
        match value(text, "fontSize").and_then(|s| s.parse::<i32>().ok()) {
            Some(px) => Zoom {
                initial: px.clamp(MIN_PX, PROFILE_MAX),
                max: PROFILE_MAX,
            },
            None => DEFAULT_ZOOM,
        }
    }

    fn requested_family(text: &str) -> Option<&str> {
        let name = value(text, "fontFamily")?.trim();
        // Pango treats commas as separators in a list of fallback families.
        (!name.is_empty()
            && name.chars().count() <= 80
            && !name.chars().any(char::is_control)
            && !name.contains([',', '"', '\'']))
        .then_some(name)
    }

    const DEFAULT_FAMILY: &str = "JetBrains Mono,monospace";

    fn family(text: &str, context: &gtk::pango::Context) -> String {
        use gtk::pango::prelude::FontFamilyExt;
        // Consult the current display's fonts only for a named preference.
        // A substituted proportional face can break the terminal cell grid.
        requested_family(text)
            .and_then(|name| {
                context
                    .list_families()
                    .into_iter()
                    .find(|f| f.name().eq_ignore_ascii_case(name) && f.is_monospace())
            })
            .map_or_else(|| DEFAULT_FAMILY.to_owned(), |f| f.name().to_string())
    }

    fn vertical_tabs(text: &str) -> bool {
        value(text, "tabPosition").is_some_and(|v| v.eq_ignore_ascii_case("vertical"))
    }

    #[test]
    fn vertical_tabs_require_an_explicit_preference() {
        for (profile, expected) in [
            ("", false),
            ("[Tabs]\ntabPosition=vertical", true),
            ("tabPosition = 'VeRTiCal' # left", true),
            ("tabPosition=vertical\ntabPosition=horizontal", false),
            ("tabPosition=vertical\ntabPosition=left", false),
        ] {
            assert_eq!(vertical_tabs(profile), expected, "{profile}");
        }
    }

    // Older profiles need only tabIcon. Without either preference,
    // leave the GTK preview's original label and dimensions intact.
    fn tab_icon(text: &str) -> Option<super::TabIcon> {
        let name = value(text, "tabIcon");
        match value(text, "tabShowIcons")
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("true" | "yes" | "on" | "1") => super::TabIcon::parse(name.unwrap_or("terminal")),
            None => super::TabIcon::parse(name?),
            _ => None,
        }
    }

    #[test]
    fn tab_icons_require_a_recognized_preference() {
        use super::TabIcon;
        for s in ["1", "True", "On", "YES"] {
            let profile = format!("[Tabs]\ntabShowIcons = '{s}' ; enabled");
            assert_eq!(tab_icon(&profile), Some(TabIcon::Terminal));
            assert_eq!(tab_icon(&format!("{profile}\ntabIcon=none")), None);
        }
        for s in ["false", "0", "OFF", "no", "invalid", ""] {
            let profile = format!("tabIcon=star\ntabShowIcons=true\ntabShowIcons={s}");
            assert_eq!(tab_icon(&profile), None);
        }
        for profile in [
            "",
            "tabIcon=none",
            "tabIcon=../icon",
            "tabShowIcons=1\ntabIcon=",
            "tabIcon=code\ntabIcon=unknown",
        ] {
            assert_eq!(tab_icon(profile), None);
        }
        assert_eq!(
            tab_icon("tabIcon=star\ntabIcon='git-branch' # selected"),
            Some(TabIcon::Branch)
        );
    }

    #[test]
    fn legacy_tab_icons_select_the_corresponding_symbols() {
        for (alias, name) in [
            ("💻", "terminal"),
            ("🐍", "code"),
            ("🚀", "rocket"),
            ("🌐", "globe"),
            ("📁", "folder"),
            ("⚙", "settings"),
            ("⚙️", "settings"),
            ("✦", "sparkles"),
            ("📊", "activity"),
            ("🛠", "wrench"),
            ("🛠️", "wrench"),
        ] {
            let icon = tab_icon(&format!("tabIcon={alias}")).unwrap();
            assert_eq!(Some(icon), tab_icon(&format!("tabIcon={name}")));
        }
    }

    // Keep VTE's natural spacing for a missing or malformed preference.
    fn line_height(text: &str) -> Option<f64> {
        value(text, "lineHeight")?
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| n.clamp(1., 2.4))
    }

    #[test]
    fn terminal_line_height_requires_a_finite_profile_value() {
        for profile in [
            "",
            "lineHeight=NaN",
            "lineHeight=-inf",
            "lineHeight=1.4\nlineHeight=oops",
        ] {
            assert_eq!(line_height(profile), None, "{profile}");
        }
        assert_eq!(line_height("lineHeight = '1.54' # note"), Some(1.54));
        assert_eq!(line_height("lineHeight=-0.5"), Some(1.));
        assert_eq!(line_height("lineHeight=1\nlineHeight=9"), Some(2.4));
    }

    // The Terminal profile uses logical pixels on each side. Split
    // panes keep four pixels even when the full-width pane uses none.
    fn padding(text: &str) -> Option<(i32, i32)> {
        let px = value(text, "paddingX")?
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())?
            .clamp(0., 80.);
        Some((px.round() as i32, (px * 0.8).max(4.).round() as i32))
    }

    #[test]
    fn horizontal_padding_respects_the_profile_and_split_minimum() {
        assert_eq!(padding("paddingX = '30' # saved"), Some((30, 24)));
        assert_eq!(padding("paddingX=40.7"), Some((41, 33)));
        assert_eq!(padding("paddingX=-1"), Some((0, 4)));
        assert_eq!(padding("paddingX=0"), Some((0, 4)));
        assert_eq!(padding("paddingX=3\npaddingX=99"), Some((80, 64)));
    }

    #[test]
    fn invalid_horizontal_padding_keeps_the_theme() {
        for text in [
            "",
            "paddingX=NaN",
            "paddingX=inf",
            "paddingX=1\npaddingX=20px",
        ] {
            assert_eq!(padding(text), None);
        }
    }

    fn status_bar(text: &str) -> Option<super::status_bar::Fields> {
        // Keep the existing GTK window geometry unless the saved
        // Terminal profile explicitly enables the bar.
        if !flag(text, "showStatusBar", false) {
            return None;
        }
        let enabled = |key| flag(text, key, true);
        let fields = super::status_bar::Fields {
            cpu: enabled("statusCpu"),
            ram: enabled("statusRam"),
            disk: enabled("statusDisk"),
            gpu: enabled("statusGpu"),
            clock: enabled("statusClock"),
            load: enabled("statusLoad"),
            cmd: enabled("statusCmd"),
        };
        (fields != Default::default()).then_some(fields)
    }

    #[test]
    fn status_bar_requires_an_explicit_profile_and_a_visible_field() {
        use super::status_bar::Fields;
        for disabled in [
            "",
            "statusCpu=true",
            "showStatusBar=off",
            "showStatusBar=2",
            "showStatusBar=1\nshowStatusBar=no",
        ] {
            assert_eq!(status_bar(disabled), None);
        }
        let fields = status_bar("[Status bar]\r\nshowStatusBar='yes' ; visible").unwrap();
        assert!(fields.cpu && fields.ram && fields.disk && fields.gpu);
        assert!(fields.cmd && fields.clock && fields.load);
        let only_time = "showStatusBar=1\nstatusCpu=0\nstatusRam=false\nstatusDisk=no\n\
                         statusGpu=off\nstatusLoad=0\nstatusCmd=0\nstatusClock=on";
        assert_eq!(
            status_bar(only_time),
            Some(Fields {
                clock: true,
                ..Fields::default()
            })
        );
        assert_eq!(status_bar(&format!("{only_time}\nstatusClock=0")), None);
    }

    pub(super) struct Window {
        pub zoom: super::Zoom,
        pub status_bar: Option<super::status_bar::Fields>,
        pub font: super::Font,
        pub vertical_tabs: bool,
        pub tab_icon: Option<super::TabIcon>,
        pub padding: Option<(i32, i32)>,
    }

    pub(super) fn window(context: &gtk::pango::Context) -> Window {
        let text = load();
        Window {
            zoom: text_size(&text),
            status_bar: status_bar(&text),
            font: super::Font {
                family: family(&text, context),
                line_height: line_height(&text),
            },
            vertical_tabs: vertical_tabs(&text),
            tab_icon: tab_icon(&text),
            padding: padding(&text),
        }
    }

    #[cfg(test)]
    pub(super) fn check_window_fonts(context: &gtk::pango::Context) {
        use gtk::pango::prelude::FontFamilyExt;
        assert_eq!(family("", context), DEFAULT_FAMILY);
        for fixed in [false, true] {
            let Some(face) = context.list_families().into_iter().find(|f| {
                f.is_monospace() == fixed
                    && requested_family(&format!("fontFamily={}", f.name())).is_some()
            }) else {
                continue;
            };
            let name = face.name();
            let profile = format!("fontFamily={name}");
            let expected = if fixed { name.as_str() } else { DEFAULT_FAMILY };
            assert_eq!(family(&profile, context), expected);
        }
    }

    #[test]
    fn profile_tints_accept_hex_and_finite_opacity() {
        let c = colors("cursorColor = '#A0b1C2' ; note\nselectionColor=002FF0");
        let cursor = c.cursor.unwrap();
        assert_eq!(cursor.color, color("a0B1c2"));
        assert_eq!(cursor.opacity, 0.95);
        let selection = c.selection.unwrap();
        assert_eq!(selection.color, color("#002ff0"));
        assert_eq!(selection.opacity, 0.24);
        for invalid in [
            "", "#fff", "ffeedd00", "gg0000", "##123456", "+00001", "éef01",
        ] {
            assert!(color(invalid).is_none());
        }
        for invalid in ["", "NaN", "inF", "1e1000", "25%"] {
            let c = colors(&format!(
                "cursorColor=abcdef\ncursorColor=\ncursorOpacity={invalid}"
            ));
            assert!(c.cursor.is_none() && c.selection.is_none());
        }
        let c = colors("cursorOpacity=2\ncursorOpacity=-1\nselectionOpacity=0");
        assert_eq!(c.cursor.unwrap().opacity, 0.1);
        assert_eq!(c.selection.unwrap().opacity, 0.05);
        assert_eq!(colors("selectionOpacity=2").selection.unwrap().opacity, 1.);
    }

    #[test]
    fn saved_schemes_require_a_known_index_and_preserve_desktop_defaults() {
        for text in [
            "",
            "colorScheme=",
            "colorScheme=Nord",
            "colorScheme=-1",
            "colorScheme=2.0",
            "colorScheme=7",
            "colorScheme=9999999999999999999999",
            "colorScheme=1\ncolorScheme=bad",
        ] {
            let pane = colors(text);
            assert!(
                pane.ansi.is_none()
                    && pane.paper.is_none()
                    && pane.ink.is_none()
                    && pane.accent.is_none()
            );
        }
        let pane = colors("colorScheme=0\n[General]\r\ncolorScheme = '5' ; Solarized Light");
        assert_eq!(pane.paper, color("#f8f3e7"));
        assert_eq!(pane.ink, color("#42545a"));
        assert_eq!(pane.accent, color("#2f6b90"));
    }

    #[test]
    fn saved_schemes_cover_all_grid_colors_and_both_ansi_banks() {
        let white = rgb(0xffffff);
        let black = rgb(0);
        for (i, scheme) in SCHEMES.iter().enumerate() {
            let text = format!("colorScheme={i}\ncontrastGuard=false");
            let pane = colors(&text);
            let grid = (rgb(scheme.ink), rgb(scheme.paper), rgb(scheme.accent));
            assert_eq!(pane.grid(black, white, black), grid);
            assert_eq!(pane.grid(white, black, white), grid);
            let palette = pane.ansi.unwrap();
            for (n, expected) in scheme.normal.iter().chain(&scheme.bright).enumerate() {
                assert_eq!(palette.entry(n, &grid.1), rgb(*expected));
            }
        }
    }

    #[test]
    fn saved_schemes_apply_contrast_after_selection() {
        // These are the entries raised by the Rust Terminal guard.
        let corrections: &[(usize, usize, u32)] = &[
            (0, 8, 0x757e8a),
            (1, 8, 0x9296a2),
            (2, 8, 0x9da2ad),
            (3, 1, 0xd13a34),
            (3, 8, 0x9d8f82),
            (4, 8, 0x84889d),
            (5, 7, 0x90897b),
            (5, 10, 0x839250),
            (5, 11, 0xa18646),
            (5, 14, 0x56938e),
            (5, 15, 0x8c8b87),
            (6, 8, 0x56866b),
        ];
        for (i, scheme) in SCHEMES.iter().enumerate() {
            let pane = colors(&format!("colorScheme={i}"));
            let palette = pane.ansi.unwrap();
            let bg = pane.paper.unwrap();
            for (n, original) in scheme.normal.iter().chain(&scheme.bright).enumerate() {
                let expected = corrections
                    .iter()
                    .find(|(s, c, _)| *s == i && *c == n)
                    .map_or(*original, |x| x.2);
                assert_eq!(
                    palette.entry(n, &bg),
                    rgb(expected),
                    "scheme {i}, color {n}"
                );
            }
        }
    }

    #[test]
    fn saved_schemes_keep_custom_and_cursor_precedence() {
        let text = "colorScheme=2\ncustomBg=#1a2233\ncustomAccent=00ffee\ncustomInk=xyz\n\
                  customNormal=101010,220000,003300,aa1111,7799ff,33ffaa,004488,cccccc\n\
                  customBright=broken\ncursorColor=ffffff\ncursorOpacity=1\ncontrastGuard=no";
        let base = colors(text);
        assert_eq!(base.paper, color("2e3440"));
        assert_eq!(base.accent, color("88c0d0"));
        let pane = colors(&format!("{text}\ncustomTheme=on"));
        let (ink, paper, accent) = pane.grid(rgb(0), rgb(0xffffff), rgb(0));
        assert_eq!(
            (ink, paper, accent),
            (rgb(0xecefe4), rgb(0x1a2233), rgb(0x00ffee))
        );
        assert_eq!(pane.highlights(&ink, &paper, accent).0, rgb(0xffffff));
        let palette = pane.ansi.unwrap();
        assert_eq!(palette.entry(1, &paper), rgb(0x220000));
        assert_eq!(palette.entry(9, &paper), rgb(0xd08770));
        assert_eq!(base.ansi.unwrap().entry(1, &paper), rgb(0xbf616a));
    }

    #[test]
    fn saved_schemes_keep_separate_palette_state_in_each_pane() {
        let a = colors("colorScheme=4");
        let b = colors("colorScheme=4");
        let x = a.ansi.unwrap();
        let y = b.ansi.unwrap();
        let paper = rgb(0x1a1b26);
        assert!(x.changed(&paper));
        assert!(!x.changed(&paper));
        assert!(y.changed(&paper));
        assert!(!y.changed(&paper));
    }

    #[test]
    fn custom_ansi_banks_keep_their_indices() {
        let values = "000001, 001102,002203,003304,004405,005506,006607,007708";
        let first = colors(&format!(
            "customTheme=true\ncontrastGuard=0\ncustomNormal={values}"
        ));
        let second = colors(&format!(
            "customTheme=1\ncontrastGuard=0\ncustomBright={values}"
        ));
        let black = color("000000").unwrap();
        for (profile, offset) in [(first, 0), (second, 8)] {
            let palette = profile.ansi.as_ref().unwrap();
            for i in 0..8 {
                let index = offset + i;
                let rgb = color(values.split(',').nth(i).unwrap()).unwrap();
                assert_eq!(palette.entry(index, &black), rgb);
                assert_eq!(
                    palette.entry(index ^ 8, &black),
                    super::AnsiPalette::default_entry(index ^ 8)
                );
            }
        }
    }

    #[test]
    fn custom_ansi_requires_whole_banks_and_an_explicit_theme() {
        let bank = "#110000,#220000,#330000,#440000,#550000,#660000,#770000,#880000";
        for setting in ["", "off", "false", "unknown", "true\ncustomTheme=no"] {
            let text = format!("customTheme={setting}\ncustomNormal={bank}\ncustomBright={bank}");
            assert!(colors(&text).ansi.is_none());
        }
        for invalid in [
            format!("{bank},#990000"),
            bank.replace("#330000", "broken"),
            bank.replace("#220000,", ""),
            bank.replace("#440000", ""),
            format!("{bank},"),
        ] {
            let text = format!("customTheme=yes\ncustomBright={bank}\ncustomBright={invalid}");
            assert!(colors(&text).ansi.is_none());
            let saved = colors(&format!("{text}\ncustomNormal={bank}"));
            assert!(saved.ansi.unwrap().normal.is_some());
        }
    }

    #[test]
    fn custom_ansi_lifts_unreadable_text_without_changing_normal_black() {
        for paper in ["0c1420", "ffffff", "757575", "808080"] {
            let bank = [paper; 8].join(",");
            let text = format!("customTheme=yes\ncustomNormal={bank}\ncustomBright={bank}");
            let palette = colors(&text).ansi.unwrap();
            let paper = color(paper).unwrap();
            assert_eq!(palette.entry(0, &paper), paper);
            for i in 1..16 {
                let fg = palette.entry(i, &paper);
                assert!(super::contrast(&fg, &paper) >= if i == 8 { 4.5 } else { 3.0 });
            }
        }
    }

    #[test]
    fn custom_ansi_can_keep_exact_user_colors() {
        let values = ["#161616"; 8].join(",");
        let text = format!("customTheme=on\ncustomNormal={values}\ncustomBright={values} # saved\ncontrastGuard=off");
        let saved = colors(&text).ansi.unwrap();
        let paper = color("161616").unwrap();
        for i in 0..16 {
            assert_eq!(saved.entry(i, &paper), paper);
        }
    }

    #[test]
    fn custom_ansi_rechecks_only_when_the_grid_background_changes() {
        let values = ["#ffffff"; 8].join(",");
        let text = format!("customTheme=on\ncustomBright={values}");
        let saved = colors(&text).ansi.unwrap();
        let light = color("ffffff").unwrap();
        let dark = color("101010").unwrap();
        assert!(saved.changed(&dark));
        assert!(!saved.changed(&dark));
        assert!(saved.changed(&light));
        assert!(!saved.changed(&light));
        assert!(saved.changed(&dark));
        assert_eq!(saved.entry(8, &dark), light);
        assert_ne!(saved.entry(8, &light), light);
    }

    #[test]
    fn custom_grid_requires_an_explicit_switch_and_valid_channels() {
        let ink = color("121212").unwrap();
        let paper = color("ffffff").unwrap();
        let accent = color("0044cc").unwrap();
        let live = (ink, paper, accent);
        let text = "customInk=fafafa\ncustomBg=#101010\ncustomAccent=ccbbaa";
        for setting in ["", "off", "invalid", "0", "yes\ncustomTheme=false"] {
            let pane = colors(&format!("{text}\ncustomTheme={setting}"));
            assert_eq!(pane.grid(ink, paper, accent), live);
        }
        let pane =
            colors("customTheme=true\ncustomInk=##000000\ncustomBg=88ff\ncustomAccent=not-a-color");
        assert_eq!(pane.grid(ink, paper, accent), live);
    }

    #[test]
    fn custom_grid_survives_theme_switches_and_preserves_cursor_overrides() {
        let text = "customTheme=YES\ncustomBg=#18263B # navy\ncustomInk='f5e2C0'\n\
                    customAccent=ffbe33\ncursorColor=ffffff\ncursorOpacity=1";
        let pane = colors(text);
        let black = color("000000").unwrap();
        let white = color("ffffff").unwrap();
        let amber = color("ffbe33").unwrap();
        for (fg, bg) in [(black, white), (white, black)] {
            let (ink, paper, accent) = pane.grid(fg, bg, fg);
            assert_eq!(ink, color("f5e2c0").unwrap());
            assert_eq!(paper, color("18263b").unwrap());
            assert_eq!(accent, amber);
            let (cursor, _, selection, _) = pane.highlights(&ink, &paper, accent);
            assert_eq!(cursor, white);
            let standard = colors("").highlights(&ink, &paper, amber);
            assert_eq!(standard.0, amber);
            assert_eq!(selection, standard.2);
        }
    }

    #[test]
    fn custom_grid_rechecks_partial_and_low_contrast_colors() {
        let black = color("000000").unwrap();
        let white = color("ffffff").unwrap();
        let blue = color("0044cc").unwrap();
        let pane = colors("customTheme=1\ncustomBg=123456\ncustomInk=\ncustomAccent=invalid");
        let navy = color("123456").unwrap();
        assert_eq!(pane.grid(white, black, blue), (white, navy, blue));
        assert_eq!(pane.grid(black, white, blue), (black, white, blue));
        let pane = colors("customTheme=on\ncustomInk=777777\ncustomBg=ffffff");
        assert_eq!(pane.grid(white, black, blue), (white, black, blue));
        let pane = colors("customTheme=on\ncustomInk=767676\ncustomBg=ffffff");
        assert_eq!(
            pane.grid(white, black, blue),
            (color("767676").unwrap(), white, blue)
        );
    }

    #[test]
    fn custom_grid_accent_uses_the_existing_visibility_and_opacity_rules() {
        let white = color("ffffff").unwrap();
        let black = color("000000").unwrap();
        let pane = colors(
            "customTheme=true\ncustomAccent=ffffff\ncustomAccent=cc2200\nselectionOpacity=.5",
        );
        let (ink, paper, accent) = pane.grid(black, white, white);
        let (cursor, _, selection, _) = pane.highlights(&ink, &paper, accent);
        assert_eq!(cursor, color("cc2200").unwrap());
        assert_eq!(selection.green(), (cursor.green() + 1.) / 2.);
        let pane = colors("customTheme=1\ncustomInk=767676\ncustomAccent=555555");
        let (ink, paper, accent) = pane.grid(black, white, black);
        let (cursor, glyph, selection, text) = pane.highlights(&ink, &paper, accent);
        assert!(super::contrast(&cursor, &glyph) >= 4.5);
        assert!(super::contrast(&selection, &text) >= 4.5);
        let pane = colors("customTheme=on\ncustomAccent=fefefe");
        let (ink, paper, accent) = pane.grid(black, white, black);
        assert_eq!(pane.highlights(&ink, &paper, accent).0, black);
    }

    #[test]
    fn profile_colors_follow_the_pane_and_live_surface() {
        let black = color("000000").unwrap();
        let white = color("ffffff").unwrap();
        let red = color("#cc0011").unwrap();
        let blue = color("#1122aa").unwrap();
        let saved = colors(
            "cursorColor=cc0011\ncursorOpacity=1\nselectionColor=000000\nselectionOpacity=1",
        );
        let (cur, text, bg, fg) = saved.highlights(&black, &white, blue);
        assert_eq!((cur, text, bg, fg), (red, white, black, white));
        let original = colors("").highlights(&black, &white, blue);
        let custom = colors("cursorColor=cc0011").highlights(&black, &white, blue);
        assert_ne!(custom.0, original.0);
        assert_eq!(custom.2, original.2);
        let bad = colors("cursorColor=ffffff\nselectionColor=ffffff");
        assert_eq!(bad.highlights(&black, &white, blue), original);
        let dark = bad.highlights(&white, &black, red);
        assert_eq!(dark.0.red(), 0.95);
        assert_eq!(dark.2.red(), 0.24);
        let overlay = colors("selectionOpacity=0.5");
        for (ink, paper, accent) in [(black, white, blue), (white, black, red)] {
            let (_, _, bg, _) = overlay.highlights(&ink, &paper, accent);
            assert_eq!(bg.blue(), (paper.blue() + accent.blue()) / 2.);
        }
    }

    #[test]
    fn select_all_keeps_the_cursor_visible_with_matching_colors() {
        for (ink, paper) in [("ffffff", "000000"), ("000000", "ffffff")] {
            let saved = colors(&format!(
                "cursorColor={ink}\ncursorOpacity=1\nselectionColor={ink}\nselectionOpacity=1"
            ));
            let ink = color(ink).unwrap();
            let paper = color(paper).unwrap();
            let (cur, _, bg, fg) = saved.highlights(&ink, &paper, ink);
            assert_eq!(cur, ink);
            assert!(super::contrast(&cur, &bg) >= 4.5);
            assert!(super::contrast(&paper, &bg) >= 2.);
            assert!(super::contrast(&fg, &bg) >= 4.5);
        }
    }

    #[test]
    fn split_ratio_matches_profile_bounds_and_uses_the_last_assignment() {
        for (text, expected) in [
            ("", 0.5),
            ("splitRatio=0.4\nsplitRatio = '0.65'  # panes", 0.65),
            ("splitRatio=-0.3", 0.15),
            ("splitRatio=0.85", 0.85),
            ("splitRatio=1", 0.85),
            ("splitRatio=0.65\nsplitRatio=65%", 0.5),
            ("splitRatio=NaN", 0.5),
            ("splitRatio=inf", 0.5),
            ("splitRatio=-1e999", 0.5),
        ] {
            assert_eq!(split_ratio(text), expected, "{text:?}");
        }
    }

    #[test]
    fn saved_font_names_require_one_bounded_family() {
        assert_eq!(
            requested_family("fontFamily=Hack\nfontFamily = \"Liberation Mono\"  # preferred\r\n"),
            Some("Liberation Mono")
        );
        assert_eq!(
            requested_family("fontFamily='Écriture 2'"),
            Some("Écriture 2")
        );
        for value in ["", "   ", "A,B", "A\"B", "A'B", "A\tB", "A\0B"] {
            assert_eq!(
                requested_family(&format!("fontFamily=Hack\nfontFamily={value}")),
                None
            );
        }
        let name = "字".repeat(80);
        assert_eq!(
            requested_family(&format!("fontFamily={name}")),
            Some(name.as_str())
        );
        assert_eq!(requested_family(&format!("fontFamily={name}字")), None);
    }

    #[test]
    fn saved_text_size_uses_the_profile_limits_and_reset_point() {
        use super::{ViewAction, Zoom};
        for text in [
            "",
            "# fontSize=18",
            "fontSize=18\nfontSize=17px",
            "fontSize=2147483648",
        ] {
            assert_eq!(
                text_size(text),
                Zoom {
                    initial: 13,
                    max: 24
                }
            );
        }
        for (text, initial) in [
            ("fontSize=-1", 10),
            ("fontSize=13", 13),
            (
                "fontSize=23\n[General]\r\nfontSize = \"16\" ; saved\r\n",
                16,
            ),
            ("fontSize=27", 27),
            ("fontSize=100", 28),
        ] {
            let zoom = text_size(text);
            assert_eq!(zoom, Zoom { initial, max: 28 });
            assert_eq!(ViewAction::Reset.size(20, zoom), initial);
            assert_eq!(ViewAction::Larger.size(28, zoom), 28);
            assert_eq!(ViewAction::Smaller.size(10, zoom), 10);
        }
    }

    pub(super) fn search_case_sensitive() -> bool {
        flag(&load(), "searchCaseSensitive", false)
    }

    #[test]
    fn terminal_switches_follow_profile_syntax_and_keep_per_key_defaults() {
        for value in ["True", "1", "'YES'", "\"on\" ; enabled"] {
            assert!(flag(
                &format!("searchCaseSensitive = {value}"),
                "searchCaseSensitive",
                false
            ));
        }
        for value in ["FALSE", "0", "\"no\"", "'Off' # disabled"] {
            assert!(!flag(
                &format!("[General]\r\ncursorBlink={value}\r\n"),
                "cursorBlink",
                true
            ));
        }
        for text in [
            "",
            "# cursorBlink=0\n; searchCaseSensitive=1",
            "cursorBlink=0\ncursorBlink=oops\nsearchCaseSensitive=1\nsearchCaseSensitive=true#bad",
        ] {
            assert!(flag(text, "cursorBlink", true));
            assert!(!flag(text, "searchCaseSensitive", false));
        }
    }

    #[test]
    fn pane_cursor_matches_finn_terminal_settings() {
        use CursorShape::*;
        for (profile, expected) in [
            ("cursorStyle=bar", IBeam),
            ("cursorStyle='BeAm' ; alias", IBeam),
            (
                "cursorStyle=bar\ncursorStyle = \"UNDERLINE\"  # last\r\n",
                Underline,
            ),
            ("cursorStyle=block", Block),
            ("cursorStyle=bar\ncursorStyle=line", Block),
            ("cursorStyle=underline\ncursorStyle=", Block),
            ("cursorStyle=bar#literal", Block),
            ("", Block),
        ] {
            assert_eq!(cursor_shape(profile), expected, "{profile:?}");
        }
    }

    #[test]
    fn scroll_speed_follows_the_terminal_profile() {
        assert_eq!(scroll_speed(""), 1.);
        assert_eq!(
            scroll_speed("[Behavior]\r\nscrollSpeed = '1.25' # fast"),
            1.25
        );
        assert_eq!(
            scroll_speed("scrollSpeed=.5\nscrollSpeed=\"2\" ; wheel"),
            2.
        );
        assert_eq!(scroll_speed("scrollSpeed=-3"), 0.2);
        assert_eq!(scroll_speed("scrollSpeed=8"), 4.);
        for bad in ["inf", "-inf", "NaN", "1e500", "0.5x", "", "2#no"] {
            assert_eq!(
                scroll_speed(&format!("scrollSpeed=2\nscrollSpeed={bad}")),
                1.
            );
        }
    }

    #[test]
    fn scrollback_limit_follows_finn_terminal_settings() {
        assert_eq!(rows(""), 5000);
        assert_eq!(rows("# scrollbackLimit=512\nother=500"), 5000);
        assert_eq!(
            rows("scrollbackLimit=600\nscrollbackLimit = \"8096\" ; rows"),
            8096
        );
        assert_eq!(rows("[Behavior]\r\nscrollbackLimit='732'  # keep\r\n"), 732);
        assert_eq!(rows("scrollbackLimit=900\nscrollbackLimit=2000#bad"), 5000);
        assert_eq!(rows("scrollbackLimit=-1"), 500);
        assert_eq!(rows("scrollbackLimit=50001"), 50_000);
        assert_eq!(rows("scrollbackLimit=999999999999"), 5000);
    }

    #[test]
    fn terminal_settings_read_is_bounded_and_read_only() {
        let dir = std::env::temp_dir().join(format!("finn-rows-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("finn-terminal.conf");
        assert!(read(&dir).is_none() && read(&file).is_none());
        let full = " ".repeat(MAX_BYTES as usize);
        std::fs::write(&file, &full).unwrap();
        assert_eq!(read(&file).unwrap(), full);
        std::fs::write(&file, format!("{full}x")).unwrap();
        assert!(read(&file).is_none());
        std::fs::write(&file, [0xff]).unwrap();
        assert!(read(&file).is_none());
        assert_eq!(std::fs::read(&file).unwrap(), [0xff]);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}

struct Api {
    links: Option<LinkApi>,
    find: Option<FindApi>,
    colors: Colors,
    new: unsafe extern "C" fn() -> Terminal,
    shell: unsafe extern "C" fn() -> *mut c_char,
    spawn: Spawn,
    copy: unsafe extern "C" fn(Terminal, c_int),
    selected_text: Option<SelectedText>,
    write_contents: Option<WriteContents>,
    paste: unsafe extern "C" fn(Terminal),
    paste_text: Option<PasteText>,
    set_font: unsafe extern "C" fn(Terminal, *const gtk::pango::ffi::PangoFontDescription),
    char_height: Option<unsafe extern "C" fn(Terminal) -> c_long>,
    set_cursor_shape: unsafe extern "C" fn(Terminal, c_int),
    set_cursor_blink_mode: unsafe extern "C" fn(Terminal, c_int),
    feed: unsafe extern "C" fn(Terminal, *const c_char, isize),
    select_all: unsafe extern "C" fn(Terminal),
    has_selection: unsafe extern "C" fn(Terminal) -> glib::ffi::gboolean,
    library: Library,
}

impl Api {
    fn load() -> Result<Self, libloading::Error> {
        // VTE 2.91 for GTK 3. The GTK 4 build uses a different SONAME and widget ABI.
        unsafe {
            let lib = Library::new("libvte-2.91.so.0")?;
            let has_selection = *lib.get(b"vte_terminal_get_has_selection\0")?;
            Ok(Self {
                links: LinkApi::load(&lib),
                find: FindApi::load(&lib, has_selection),
                colors: Colors::load(&lib)?,
                new: *lib.get(b"vte_terminal_new\0")?,
                shell: *lib.get(b"vte_get_user_shell\0")?,
                spawn: *lib.get(b"vte_terminal_spawn_async\0")?,
                copy: *lib.get(b"vte_terminal_copy_clipboard_format\0")?,
                // Older GTK 3 distributions predate this VTE 0.70 API.
                selected_text: lib
                    .get(b"vte_terminal_get_text_selected\0")
                    .ok()
                    .map(|f| *f),
                write_contents: lib
                    .get(b"vte_terminal_write_contents_sync\0")
                    .ok()
                    .map(|f| *f),
                paste: *lib.get(b"vte_terminal_paste_clipboard\0")?,
                paste_text: lib.get(b"vte_terminal_paste_text\0").ok().map(|f| *f),
                set_font: *lib.get(b"vte_terminal_set_font\0")?,
                char_height: lib.get(b"vte_terminal_get_char_height\0").ok().map(|f| *f),
                set_cursor_shape: *lib.get(b"vte_terminal_set_cursor_shape\0")?,
                set_cursor_blink_mode: *lib.get(b"vte_terminal_set_cursor_blink_mode\0")?,
                feed: *lib.get(b"vte_terminal_feed\0")?,
                select_all: *lib.get(b"vte_terminal_select_all\0")?,
                has_selection,
                library: lib,
            })
        }
    }

    unsafe fn offer_selection(&self, terminal: Terminal) -> bool {
        let Some(read) = self.selected_text else {
            unsafe { (self.copy)(terminal, VTE_FORMAT_TEXT) };
            return true;
        };
        unsafe { selection(terminal, read) }.is_some_and(offer_text)
    }
}

// VTE returns newly allocated UTF-8, or null for an empty selection.
unsafe fn selection(terminal: Terminal, read: SelectedText) -> Option<glib::GString> {
    let raw = unsafe { read(terminal, VTE_FORMAT_TEXT) };
    (!raw.is_null()).then(|| unsafe { from_glib_full(raw) })
}

const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;

// VTE writes the retained rows of the current screen, including scrollback.
// Keep the selection, PRIMARY and the scroll position untouched.
unsafe fn snapshot(
    terminal: Terminal,
    write: WriteContents,
) -> Result<glib::GString, &'static str> {
    use gtk::gio::{self, prelude::MemoryOutputStreamExt};

    // Fixed storage limits both work on the GTK thread and the clipboard
    // offer. An overfull stream must never replace the clipboard with a prefix.
    let mut bytes = vec![0u8; OUTPUT_LIMIT];
    let length = {
        // VTE writes synchronously and borrows the stream. No reallocator or
        // destructor is passed. Drop the stream before reading our buffer.
        let stream: gio::MemoryOutputStream = unsafe {
            from_glib_full(
                gio::ffi::g_memory_output_stream_new(
                    bytes.as_mut_ptr().cast(),
                    bytes.len(),
                    None,
                    None,
                )
                .cast(),
            )
        };
        let success = unsafe {
            write(
                terminal,
                stream.as_ptr().cast(),
                0, // VTE_WRITE_DEFAULT
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if success == 0 || stream.close(gio::Cancellable::NONE).is_err() {
            return Err("Could not copy all output (4 MiB limit)");
        }
        stream.data_size()
    };
    output_text(&mut bytes[..length])
}

fn output_text(bytes: &mut [u8]) -> Result<glib::GString, &'static str> {
    // VTE stores skipped columns as zeroes. Selection turns them into
    // spaces, and passing them directly to GTK would truncate the text.
    for byte in bytes.iter_mut() {
        if *byte == 0 {
            *byte = b' ';
        }
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Could not read terminal text")?
        .trim_end();
    if text.is_empty() {
        return Err("No output to copy");
    }
    let mut result = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index != 0 {
            result.push('\n');
        }
        result.push_str(line.trim_end());
    }
    Ok(result.into())
}

#[test]
fn copy_all_preserves_columns_and_blank_lines_without_end_padding() {
    let mut bytes = "  Öykü\t↗  \n\nA\0\0文  \n   \n".as_bytes().to_vec();
    assert_eq!(
        output_text(&mut bytes).unwrap().as_str(),
        "  Öykü\t↗\n\nA  文"
    );
    assert!(output_text(&mut [b'\n', b' ', 0]).is_err());
    assert!(output_text(&mut []).is_err());
    assert!(output_text(&mut [b'X', 0xff]).is_err());
}

#[test]
fn an_overfull_snapshot_never_offers_partial_output() {
    unsafe extern "C" fn overfill(
        _: Terminal,
        stream: *mut gtk::gio::ffi::GOutputStream,
        _: c_int,
        _: *mut gtk::gio::ffi::GCancellable,
        _: *mut *mut glib::ffi::GError,
    ) -> glib::ffi::gboolean {
        let mut bytes = vec![b'x'; OUTPUT_LIMIT + 1];
        unsafe {
            gtk::gio::ffi::g_output_stream_write_all(
                stream,
                bytes.as_mut_ptr(),
                bytes.len(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        }
    }

    // The test writer uses only the stream and ignores the widget.
    let result = unsafe { snapshot(ptr::null_mut(), overfill) };
    assert_eq!(
        result.unwrap_err(),
        "Could not copy all output (4 MiB limit)"
    );
}

// Draw over the edge of the grid, as in the Rust Terminal. A scrollbar
// widget alongside VTE would take columns away from the foreground job.
fn scroll_thumb(height: f64, total: f64, page: f64, offset: f64) -> Option<(f64, f64, f64)> {
    if height < 3. || page <= 0. || total <= page {
        return None;
    }
    let size = (height * page / total).max(24.).min(height);
    let progress = (offset / (total - page)).clamp(0., 1.);
    let alpha = if progress < 1. { 0.38 } else { 0.14 };
    Some(((height - size) * progress, size, alpha))
}

#[test]
fn history_thumb_tracks_the_page_and_stays_within_the_grid() {
    assert_eq!(scroll_thumb(300., 100., 20., 0.), Some((0., 60., 0.38)));
    assert_eq!(scroll_thumb(300., 100., 20., 40.), Some((120., 60., 0.38)));
    assert_eq!(scroll_thumb(300., 100., 20., 80.), Some((240., 60., 0.14)));
    assert_eq!(scroll_thumb(300., 50000., 20., -2.), Some((0., 24., 0.38)));
    assert_eq!(scroll_thumb(19., 100., 20., 81.), Some((0., 19., 0.14)));
    assert_eq!(scroll_thumb(300., 20., 20., 0.), None);
    assert_eq!(scroll_thumb(300., 20., 0., 0.), None);
    assert_eq!(scroll_thumb(0., 100., 20., 0.), None);
}

#[derive(Clone, Copy)]
struct ScrollStep {
    start: f64,
    bounds: [f64; 3],
    direction: f64,
}

impl ScrollStep {
    fn batch(self, previous: Option<Self>) -> Self {
        // VTE may already have updated its adjustment for the first
        // event even though this frame has not been painted yet.
        match previous {
            Some(first) if first.bounds == self.bounds && first.direction * self.direction > 0. => {
                first
            }
            _ => self,
        }
    }

    fn target(self, value: f64, bounds: [f64; 3], speed: f64) -> Option<f64> {
        let [lower, upper, page] = bounds;
        let delta = value - self.start;
        // Ignore output, reflow and unrelated movement. Keep a clipped
        // native step at the edge so a slower wheel can still reach it.
        if self.bounds != bounds
            || delta * self.direction <= 0.
            || value <= lower
            || value >= upper - page
        {
            return None;
        }
        Some((self.start + delta * speed).clamp(lower, upper - page))
    }
}

fn bind_scroll_speed(terminal: &Widget, range: &gtk::Adjustment, speed: f64) {
    let pending = Rc::new(Cell::new(None::<ScrollStep>));
    let bounds = |a: &gtk::Adjustment| [a.lower(), a.upper(), a.page_size()];
    terminal.connect_event({
        let pending = pending.clone();
        move |_, e| {
            use gtk::gdk::EventType::*;
            if matches!(
                e.event_type(),
                ButtonPress | KeyPress | FocusChange | GrabBroken
            ) {
                pending.set(None);
            }
            glib::Propagation::Proceed
        }
    });
    terminal.connect_scroll_event({
        let pending = pending.clone();
        let range = range.clone();
        move |_, event| {
            use gtk::gdk::ScrollDirection;
            if event.is_stop() {
                return glib::Propagation::Proceed;
            }
            let direction = match event.direction() {
                ScrollDirection::Up => -1.,
                ScrollDirection::Down => 1.,
                ScrollDirection::Smooth => event.delta().1,
                _ => 0.,
            };
            let modified = event.state() & gtk::accelerator_get_default_mod_mask();
            let valid = modified.is_empty()
                && direction.is_finite()
                && direction != 0.
                && range.upper() - range.lower() > range.page_size();
            let previous = pending.take();
            pending.set(valid.then(|| {
                ScrollStep {
                    start: range.value(),
                    bounds: bounds(&range),
                    direction,
                }
                .batch(previous)
            }));
            // Let VTE decide whether to forward the original event to a
            // mouse-aware program, send arrow keys or scroll history.
            glib::Propagation::Proceed
        }
    });
    // VTE can combine several events and update the adjustment after
    // dispatch. Consume the request on the next paint, even when a busy
    // system delays it. No timer or extra scroll events are needed.
    let range = range.clone();
    terminal.connect_unmap({
        let pending = pending.clone();
        move |_| pending.set(None)
    });
    terminal.connect_draw(move |_, _| {
        if let Some(step) = pending.take() {
            if let Some(target) = step.target(range.value(), bounds(&range), speed) {
                range.set_value(target);
            }
        }
        glib::Propagation::Proceed
    });
}

#[test]
fn scroll_speed_scales_the_motion_vte_accepted() {
    let bounds = [0., 195., 26.];
    let up = ScrollStep {
        start: 169.,
        bounds,
        direction: -1.,
    };
    assert_eq!(up.target(164.5, bounds, 2.), Some(160.));
    assert_eq!(up.target(164.5, bounds, 0.5), Some(166.75));
    // Several smooth events can land in a single frame.
    assert_eq!(up.target(140., bounds, 1.5), Some(125.5));
    let down = ScrollStep {
        direction: 1.,
        start: 130.,
        ..up
    };
    assert_eq!(down.target(137.25, bounds, 2.), Some(144.5));
}

#[test]
fn scroll_speed_keeps_the_edges_reachable() {
    let bounds = [7., 112., 25.];
    let up = ScrollStep {
        start: 12.,
        bounds,
        direction: -1.,
    };
    let down = ScrollStep {
        start: 82.,
        direction: 1.,
        ..up
    };
    assert_eq!(up.target(8., bounds, 2.), Some(7.));
    assert_eq!(down.target(86., bounds, 2.), Some(87.));
    assert_eq!(up.target(7., bounds, 0.2), None);
    assert_eq!(down.target(87., bounds, 0.5), None);
}

#[test]
fn scroll_speed_ignores_unrelated_movement() {
    let bounds = [0., 100., 20.];
    let up = ScrollStep {
        start: 30.,
        bounds,
        direction: -1.,
    };
    assert_eq!(up.target(30., bounds, 4.), None);
    assert_eq!(up.target(35., bounds, 4.), None);
    for changed in [[1., 100., 20.], [0., 103., 20.], [0., 100., 18.]] {
        assert_eq!(up.target(25., changed, 4.), None);
    }
}

#[test]
fn scroll_speed_batches_only_compatible_steps_before_paint() {
    let bounds = [0., 100., 20.];
    let first = ScrollStep {
        start: 45.,
        bounds,
        direction: -1.,
    };
    let next = ScrollStep {
        start: 42.,
        ..first
    };
    assert_eq!(next.batch(Some(first)).target(39., bounds, 2.), Some(33.));
    assert_eq!(next.batch(None).target(39., bounds, 2.), Some(36.));
    let reverse = ScrollStep {
        direction: 1.,
        ..next
    };
    assert_eq!(
        reverse.batch(Some(first)).target(45., bounds, 2.),
        Some(48.)
    );
    let resized = ScrollStep {
        bounds: [0., 100., 10.],
        ..next
    };
    assert_eq!(resized.batch(Some(first)).start, next.start);
}

fn bind_scrolling(terminal: &Widget, screen: &gtk::Overlay, speed: f64, show_scrollbar: bool) {
    let Some(range) = terminal
        .dynamic_cast_ref::<gtk::Scrollable>()
        .and_then(|vte| vte.vadjustment())
    else {
        return;
    };
    if speed != 1. {
        bind_scroll_speed(terminal, &range, speed);
    }
    if !show_scrollbar {
        return;
    }
    // A DrawingArea owns a GDK window that can intercept pointer
    // input even when the overlay itself is pass-through. Paint on a
    // windowless widget so VTE keeps the full mouse reporting area.
    let strip = Panel::new(Orientation::Vertical, 0);
    strip.set_halign(gtk::Align::End);
    strip.set_size_request(6, -1);
    screen.add_overlay(&strip);
    screen.set_overlay_pass_through(&strip, true);

    // Listen to both new lines and scrolling through existing history.
    let weak = strip.downgrade();
    let redraw = move |_: &gtk::Adjustment| {
        if let Some(area) = weak.upgrade() {
            area.queue_draw();
        }
    };
    range.connect_changed(redraw.clone());
    range.connect_value_changed(redraw);
    strip.connect_draw(move |area, cr| {
        let lower = range.lower();
        if let Some((top, size, alpha)) = scroll_thumb(
            f64::from(area.allocated_height()),
            range.upper() - lower,
            range.page_size(),
            range.value() - lower,
        ) {
            let ink = area.style_context().color(gtk::StateFlags::NORMAL);
            cr.set_source_rgba(ink.red(), ink.green(), ink.blue(), alpha);
            cr.set_line_width(3.);
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            cr.move_to(1.5, top + 1.5);
            cr.line_to(1.5, top + size - 1.5);
            let _ = cr.stroke();
        }
        glib::Propagation::Proceed
    });
}

// Showing an error in the shell status line would resize the running
// application and could replace the exit status of a closed shell.
struct CopyNotice {
    label: Label,
    expiry: Cell<Option<glib::SourceId>>,
}

impl CopyNotice {
    fn wrap(terminal: &Widget) -> (gtk::Overlay, Rc<Self>) {
        let screen = gtk::Overlay::new();
        screen.add(terminal);
        let label = Label::new(None);
        label.set_halign(gtk::Align::Center);
        label.set_valign(gtk::Align::Center);
        label.set_line_wrap(true);
        label.set_max_width_chars(25);
        label.set_no_show_all(true);
        finn_ui::style(&label, "card");
        screen.add_overlay(&label);
        screen.set_overlay_pass_through(&label, true);
        (
            screen,
            Rc::new(Self {
                label,
                expiry: Cell::new(None),
            }),
        )
    }

    fn clear(&self) {
        if let Some(timer) = self.expiry.take() {
            timer.remove();
        }
        self.label.hide();
    }

    fn show(self: &Rc<Self>, message: &str) {
        self.clear();
        self.label.set_text(message);
        self.label.show();
        let notice = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(std::time::Duration::from_secs(4), move || {
            if let Some(notice) = notice.upgrade() {
                notice.expiry.take();
                notice.label.hide();
            }
        });
        self.expiry.set(Some(timer));
    }
}

// VTE also changes its selection for Find and Select All. Only offer a
// fresh mouse selection, once, after VTE has handled the left release.
fn bind_drag_copy(terminal: &Widget, read: SelectedText, notice: Rc<CopyNotice>) {
    use gtk::gdk::{EventType, ModifierType};

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Drag {
        Idle,
        Pressed,
        Moving,
        Selected,
    }
    let drag = Rc::new(Cell::new(Drag::Idle));
    terminal.connect_event({
        let drag = drag.clone();
        move |_, event| {
            match event.event_type() {
                EventType::ButtonPress if event.button() == Some(1) => drag.set(Drag::Pressed),
                EventType::MotionNotify if drag.get() == Drag::Pressed => {
                    if event
                        .state()
                        .is_some_and(|s| s.contains(ModifierType::BUTTON1_MASK))
                    {
                        drag.set(Drag::Moving);
                    }
                }
                EventType::ButtonPress
                | EventType::DoubleButtonPress
                | EventType::TripleButtonPress
                | EventType::GrabBroken
                | EventType::KeyPress => drag.set(Drag::Idle),
                _ => {}
            }
            glib::Propagation::Proceed
        }
    });
    terminal.connect_focus_out_event({
        let drag = drag.clone();
        move |_, _| {
            drag.set(Drag::Idle);
            glib::Propagation::Proceed
        }
    });
    terminal.connect_local("selection-changed", false, {
        let drag = drag.clone();
        move |_| {
            if drag.get() == Drag::Moving {
                drag.set(Drag::Selected);
            }
            None
        }
    });
    terminal.connect_event_after(move |widget, event| {
        if event.event_type() == EventType::ButtonRelease
            && event.button() == Some(1)
            && drag.replace(Drag::Idle) == Drag::Selected
            && widget.has_focus()
            && widget.is_sensitive()
        {
            // This callback only runs on the VTE widget that installed it.
            if let Some(text) =
                unsafe { selection(widget.as_ptr(), read) }.filter(|s| !s.is_empty())
            {
                notice.clear();
                if !offer_text(text) {
                    notice.show("Cannot offer the selected terminal text");
                }
            }
        }
    });
}

fn offer_text(text: glib::GString) -> bool {
    // The GTK persistence hint appends SAVE_TARGETS to a source already
    // in use. Offer the immutable text once, without requesting storage.
    let targets = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"]
        .map(|name| gtk::TargetEntry::new(name, gtk::TargetFlags::empty(), 0));
    gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD).set_with_data(
        &targets,
        move |_, selection, _| {
            // All three advertised targets carry UTF-8. GTK's
            // set_text escapes non-ASCII in the plain text target.
            selection.set(&selection.target(), 8, text.as_bytes());
        },
    )
}

fn terminal_entry(label: &str, limit: i32) -> gtk::Entry {
    let field = gtk::Entry::new();
    if let Some(obj) = field.accessible() {
        obj.set_name(label);
    }
    field.set_max_length(limit);
    // Cover GTK's edit actions as well as the keyboard shortcuts.
    // GtkEditable offsets count characters, not UTF-8 bytes.
    let copy = |entry: &gtk::Entry| {
        EntryExt::is_visible(entry)
            && entry
                .selection_bounds()
                .and_then(|(start, end)| entry.chars(start, end))
                .is_some_and(offer_text)
    };
    field.connect_copy_clipboard(move |entry| {
        entry.stop_signal_emission_by_name("copy-clipboard");
        copy(entry);
    });
    field.connect_cut_clipboard(move |entry| {
        entry.stop_signal_emission_by_name("cut-clipboard");
        if entry.is_editable() && copy(entry) {
            entry.delete_selection();
        }
    });
    // GTK's default bindings can miss a non-Latin shortcut or a
    // virtual keyboard with a changing keymap. Emit the same entry
    // actions as the menu. Never intercept Ctrl+C on the VTE itself.
    field.connect_key_press_event(|entry, event| {
        use gtk::gdk::{keys::constants as k, ModifierType as Mod};
        let mods = event.state() & gtk::accelerator_get_default_mod_mask();
        if mods != Mod::CONTROL_MASK {
            return glib::Propagation::Proceed;
        }
        let key = command_letter(event.keyval(), event.hardware_keycode());
        let action: fn(&gtk::Entry) = match key {
            k::a | k::A => |e| e.select_region(0, -1),
            k::c | k::C => EntryExt::emit_copy_clipboard,
            k::x | k::X => EntryExt::emit_cut_clipboard,
            k::v | k::V => EntryExt::emit_paste_clipboard,
            _ => return glib::Propagation::Proceed,
        };
        if !entry.im_context_filter_keypress(event) {
            action(entry);
        }
        glib::Propagation::Stop
    });
    field
}

// GObject keeps class callbacks registered even after the last terminal closes.
static VTE: OnceLock<Result<Api, libloading::Error>> = OnceLock::new();

#[derive(Clone)]
struct Session {
    widget: Widget,
    split_ratio: f64,
    child: Rc<Child>,
    title: Rc<TabTitle>,
}

#[derive(Default)]
struct Child {
    exited: Cell<bool>,
    since: Cell<Option<std::time::Instant>>,
    outcome: Cell<Option<std::process::ExitStatus>>,
    process: RefCell<Option<File>>,
}

impl Child {
    fn started(&self, pid: c_int) {
        // Retain a handle to this VTE child only. Looking up its numeric
        // PID again later could resolve to an unrelated process after exit.
        if pid > 0 && !self.exited.get() {
            self.since.set(Some(std::time::Instant::now()));
            self.process
                .replace(File::open(format!("/proc/{pid}")).ok());
        }
    }

    fn ended(&self) {
        self.exited.set(true);
        self.process.take();
    }

    fn directory(&self) -> Option<CString> {
        // Use the live local shell, never a directory advertised in
        // terminal output. An SSH session may report a remote pathname.
        let process = self.process.borrow();
        let cwd = format!("/proc/self/fd/{}/cwd", process.as_ref()?.as_raw_fd());
        let path = fs::read_link(&cwd).ok()?;
        if !path.is_absolute() {
            return None;
        }
        // A deleted directory can appear with " (deleted)" appended, and
        // that name might actually exist. Check identity before using it.
        let live = fs::metadata(&cwd).ok()?;
        let named = fs::metadata(&path).ok()?;
        if !named.is_dir() || (live.dev(), live.ino()) != (named.dev(), named.ino()) {
            return None;
        }
        CString::new(path.as_os_str().as_bytes()).ok()
    }
}

#[cfg(target_os = "linux")]
#[test]
fn live_shell_directory_follows_renames_and_rejects_stale_names() {
    use std::{
        ffi::OsStr,
        io::{Read, Write},
        os::unix::fs::DirBuilderExt,
        process::{Command, Stdio},
    };

    let root = std::env::temp_dir().join(format!("finn-vte-cwd-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let project = root.join(OsStr::from_bytes(b"project with spaces \xff"));
    fs::create_dir(&project).unwrap();
    let mut process = Command::new("cat")
        .arg("-u")
        .current_dir(&project)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Under user-mode emulation the child can still be changing
    // directories when spawn returns. Wait until cat is reading.
    process.stdin.as_mut().unwrap().write_all(b"!").unwrap();
    let mut echo = [0];
    process
        .stdout
        .as_mut()
        .unwrap()
        .read_exact(&mut echo)
        .unwrap();
    assert_eq!(echo, *b"!");
    let child = Child::default();
    assert!(child.directory().is_none());
    child.started(process.id() as c_int);
    assert_eq!(
        child.directory().unwrap().as_bytes(),
        project.as_os_str().as_bytes()
    );
    let moved = root.join("moved");
    fs::rename(&project, &moved).unwrap();
    assert_eq!(
        child.directory().unwrap().as_bytes(),
        moved.as_os_str().as_bytes()
    );

    fs::remove_dir(&moved).unwrap();
    let collision = root.join("moved (deleted)");
    fs::create_dir(&collision).unwrap();
    assert!(child.directory().is_none());
    assert!(process.wait().unwrap().success());
    assert!(child.directory().is_none());
    child.ended();
    child.started(std::process::id() as c_int);
    assert!(child.process.borrow().is_none());
    fs::remove_dir(&collision).unwrap();
    fs::remove_dir(root).unwrap();
}

struct Launch {
    status: Label,
    paste: Button,
    child: Rc<Child>,
    directory: Option<CString>,
    shell: CString,
    argv: [*mut c_char; 2],
}

unsafe extern "C" fn completed(
    terminal: Terminal,
    pid: c_int,
    error: *mut glib::ffi::GError,
    data: *mut c_void,
) {
    // VTE calls the completion exactly once, with a null widget if it was destroyed.
    let launch = unsafe { Box::from_raw(data.cast::<Launch>()) };
    if terminal.is_null() || launch.child.exited.get() {
        return;
    }
    if !error.is_null() {
        let text = unsafe { CStr::from_ptr((*error).message) }.to_string_lossy();
        launch.status.set_text(&text);
    } else {
        launch.child.started(pid);
        launch.paste.set_sensitive(true);
        launch.status.set_text(&launch.shell.to_string_lossy());
    }
}

fn start(
    panel: &Panel,
    status: &Label,
    tabs: &Rc<Tabs>,
    title: Rc<TabTitle>,
) -> Result<Session, String> {
    let api = VTE
        .get_or_init(Api::load)
        .as_ref()
        .map_err(|e| format!("Cannot load VTE: {e}"))?;
    // vte_get_user_shell returns an owned GLib string from the user's account.
    let shell = unsafe {
        let raw = (api.shell)();
        if raw.is_null() {
            return Err("No login shell configured".into());
        }
        let value = CStr::from_ptr(raw).to_owned();
        glib::ffi::g_free(raw.cast());
        value
    };
    if !shell.as_bytes().starts_with(b"/") {
        return Err("The login shell path must be absolute".into());
    }
    let terminal: Widget = unsafe {
        let raw = (api.new)();
        if raw.is_null() {
            return Err("VTE could not create a terminal".into());
        }
        from_glib_none(raw)
    };
    let profile = preferences::pane();
    if let Some(style) = &tabs.padding {
        terminal
            .style_context()
            .add_provider(style, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
    terminal.set_property("scrollback-lines", profile.scrollback_rows);
    unsafe { (api.set_cursor_shape)(terminal.as_ptr(), profile.cursor_shape as c_int) };
    // Leave timing and the system-wide blink switch to GTK. VTE still
    // honors cursor styles requested by the foreground application.
    let update_cursor = move |w: &Widget, reduced: bool| {
        const VTE_CURSOR_BLINK_SYSTEM: c_int = 0;
        const VTE_CURSOR_BLINK_OFF: c_int = 2;
        let mode = if profile.cursor_blink && !reduced {
            VTE_CURSOR_BLINK_SYSTEM
        } else {
            VTE_CURSOR_BLINK_OFF
        };
        unsafe { (api.set_cursor_blink_mode)(w.as_ptr(), mode) };
    };
    update_cursor(&terminal, finn_ui::preferences::reduced_motion());
    let (screen, notice) = CopyNotice::wrap(&terminal);
    bind_scrolling(
        &terminal,
        &screen,
        profile.scroll_speed,
        profile.show_scrollbar,
    );
    if profile.copy_on_select {
        if let Some(read) = api.selected_text {
            bind_drag_copy(&terminal, read, notice.clone());
        }
    }
    let copy = Button::with_label("Copy");
    let paste = Button::with_label("Paste");
    let select_all = Button::with_label("Select All");
    copy.set_sensitive(false);
    paste.set_sensitive(false);
    terminal.connect_local("selection-changed", false, {
        let copy = copy.clone();
        let widget = terminal.downgrade();
        move |_| {
            if let Some(widget) = widget.upgrade() {
                // The weak reference always refers to the VTE instance above.
                copy.set_sensitive(unsafe { (api.has_selection)(widget.as_ptr()) != 0 });
            }
            None
        }
    });
    let bar = Panel::new(Orientation::Horizontal, 6);
    for (button, shortcut, action) in [
        (&copy, "Ctrl+Shift+C", ClipboardAction::Copy),
        (&paste, "Ctrl+Shift+V", ClipboardAction::Paste),
        (&select_all, "Ctrl+Shift+A", ClipboardAction::SelectAll),
    ] {
        button.set_tooltip_text(Some(shortcut));
        bar.add(button);
        let widget = terminal.downgrade();
        let notice = notice.clone();
        button.connect_clicked(move |button| {
            let Some(widget) = widget.upgrade().filter(|_| button.is_sensitive()) else {
                return;
            };
            // A local clipboard owner can respond synchronously.
            widget.grab_focus();
            // The signal refers only to the VTE instance returned by api.new.
            unsafe {
                match action {
                    ClipboardAction::Copy => {
                        notice.clear();
                        if !api.offer_selection(widget.as_ptr()) {
                            notice.show("Cannot offer the selected terminal text");
                        }
                    }
                    ClipboardAction::Paste => (api.paste)(widget.as_ptr()),
                    ClipboardAction::SelectAll => (api.select_all)(widget.as_ptr()),
                }
            }
        });
    }
    let (toolbar, clear) = View::toolbar(api, &terminal, &bar, tabs);
    panel.add(&toolbar);
    panel.pack_start(&screen, true, true, 0);
    context_actions(
        api,
        &terminal,
        tabs,
        [&copy, &paste, &select_all, &clear],
        notice,
        title.clone(),
    );
    // Share sensitivity and behavior with the toolbar. Ctrl+C belongs to the job.
    terminal.connect_key_press_event({
        let owner = Rc::downgrade(tabs);
        let paste = paste.clone();
        move |_, event| {
            let modifiers = event.state() & gtk::accelerator_get_default_mod_mask();
            let button = match clipboard_action(shortcut_key(event, modifiers), modifiers) {
                Some(ClipboardAction::Copy) => &copy,
                Some(ClipboardAction::Paste) => &paste,
                Some(ClipboardAction::SelectAll) => &select_all,
                None => return glib::Propagation::Proceed,
            };
            if let Some(tabs) = owner.upgrade() {
                tabs.held.set(Some(event.hardware_keycode()));
            }
            if button.is_sensitive() {
                button.emit_clicked();
            }
            glib::Propagation::Stop
        }
    });
    let child = Rc::new(Child::default());
    if let Some(send) = api.paste_text {
        Paste::bind(&terminal, tabs, &child, send);
    }
    terminal.connect_local("child-exited", false, {
        let label = status.clone();
        let paste = paste.clone();
        let child = child.clone();
        move |args| {
            use std::os::unix::process::ExitStatusExt;
            child.ended();
            paste.set_sensitive(false);
            let outcome = args
                .get(1)
                .and_then(|v| v.get::<i32>().ok())
                .map(std::process::ExitStatus::from_raw);
            child.outcome.set(outcome);
            let text = match outcome {
                Some(status) => format!("Shell ended ({status})"),
                None => "Shell ended".to_string(),
            };
            label.set_text(&text);
            None
        }
    });
    let colors = profile.colors.clone();
    finn_ui::preferences::subscribe_widget(&terminal, move |w, prefs| {
        update_cursor(w, prefs.reduced);
        api.colors.apply(w, &colors);
    });
    terminal.connect_map(move |w| {
        api.colors.apply(w, &profile.colors);
        w.grab_focus();
    });
    let launch = Box::new(Launch {
        status: status.clone(),
        paste,
        child: child.clone(),
        directory: tabs.active_directory(),
        argv: [shell.as_ptr().cast_mut(), ptr::null_mut()],
        shell,
    });
    let data = Box::into_raw(launch);
    // Keep argv and the directory alive through completion. A null path
    // retains the original launch behavior if the shell is unavailable.
    unsafe {
        (api.spawn)(
            terminal.as_ptr(),
            0,
            (*data)
                .directory
                .as_ref()
                .map_or(ptr::null(), |d| d.as_ptr()),
            (*data).argv.as_mut_ptr(),
            ptr::null_mut(),
            0,
            None,
            ptr::null_mut(),
            None,
            -1,
            ptr::null_mut(),
            completed,
            data.cast(),
        );
    }
    Ok(Session {
        widget: terminal,
        split_ratio: profile.split_ratio,
        child,
        title,
    })
}

// Without a saved Rust size, keep the Qt window's default and zoom limits.
const MIN_PX: i32 = 10;
const DEFAULT_ZOOM: Zoom = Zoom {
    initial: 13,
    max: 24,
};

// Each window owns one reset point and ceiling. New tabs and splits
// share the current size even when the profile changes on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Zoom {
    initial: i32,
    max: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViewAction {
    Smaller,
    Reset,
    Larger,
    Clear,
}

impl ViewAction {
    fn key(key: gtk::gdk::keys::Key, mods: gtk::gdk::ModifierType) -> Option<Self> {
        use gtk::gdk::{keys::constants as k, ModifierType as Mod};
        let ctrl = Mod::CONTROL_MASK;
        let both = ctrl | Mod::SHIFT_MASK;
        match key {
            k::equal | k::plus if mods == ctrl || mods == both => Some(Self::Larger),
            k::KP_Add if mods == ctrl => Some(Self::Larger),
            k::minus | k::KP_Subtract if mods == ctrl => Some(Self::Smaller),
            k::_0 | k::KP_0 if mods == ctrl => Some(Self::Reset),
            k::k | k::K if mods == both => Some(Self::Clear),
            _ => None,
        }
    }

    fn size(self, pixels: i32, zoom: Zoom) -> i32 {
        match self {
            Self::Smaller => (pixels - 1).max(MIN_PX),
            Self::Larger => (pixels + 1).min(zoom.max),
            Self::Reset => zoom.initial,
            Self::Clear => pixels,
        }
    }
}

#[derive(Clone)]
struct Font {
    family: String,
    line_height: Option<f64>,
}

// The Rust Terminal profile specifies a multiple of the requested font
// size. VTE 0.52+ scales the actual cell height and truncates to pixels.
// Never crowd the font or exceed VTE's range of 1 to 2.
fn row_scale(px: i32, ratio: f64, natural: c_long) -> f64 {
    let height = (f64::from(px) * ratio).round().max(14.);
    if natural <= 0 || height <= natural as f64 {
        return 1.;
    }
    // Avoid losing a pixel to floating point division, e.g. 29 / 25.
    (height / natural as f64).next_up().min(2.)
}

#[test]
fn terminal_row_scale_accounts_for_font_metrics_and_zoom() {
    for (px, ratio, natural, height) in [
        (13, 1.54, 17, 20),
        (13, 1., 17, 17),
        (10, 1., 12, 14),
        (14, 2., 17, 28),
        (20, 1.45, 25, 29),
        (28, 2.4, 32, 64),
    ] {
        let scale = row_scale(px, ratio, natural);
        assert!((1.0..=2.0).contains(&scale));
        assert_eq!((scale * natural as f64) as i32, height);
    }
    assert_eq!(row_scale(13, 2., 0), 1.);
    assert_eq!(row_scale(13, 2., -1), 1.);
}

struct View {
    zoom: Zoom,
    font: Font,
    smaller: Button,
    larger: Button,
    reset: Button,
    clear: Button,
}

impl View {
    fn button(&self, action: ViewAction) -> &Button {
        match action {
            ViewAction::Smaller => &self.smaller,
            ViewAction::Larger => &self.larger,
            ViewAction::Reset => &self.reset,
            ViewAction::Clear => &self.clear,
        }
    }

    fn resize(&self, api: &Api, terminal: &Widget, px: i32) {
        let mut font = gtk::pango::FontDescription::new();
        font.set_family(&self.font.family);
        font.set_absolute_size(f64::from(px * gtk::pango::SCALE));
        // The height getter includes the current scale. Measure each font
        // at 1× so repeated zoom and reset cannot compound the spacing.
        const SCALE: &str = "cell-height-scale";
        let spacing = self
            .font
            .line_height
            .zip(api.char_height)
            .filter(|_| terminal.find_property(SCALE).is_some());
        if spacing.is_some() && terminal.property::<f64>(SCALE) != 1. {
            terminal.set_property(SCALE, 1.0);
        }
        // VTE copies the description and updates the PTY grid on allocation.
        unsafe { (api.set_font)(terminal.as_ptr(), font.to_glib_none().0) };
        if let Some((ratio, measure)) = spacing {
            let natural = unsafe { measure(terminal.as_ptr()) };
            terminal.set_property(SCALE, row_scale(px, ratio, natural));
        }
        self.smaller.set_sensitive(px > MIN_PX);
        self.larger.set_sensitive(px < self.zoom.max);
        self.reset.set_label(&format!("{px} px"));
        if let Some(control) = self.reset.accessible() {
            control.set_name(&format!("Reset text size, {px} px"));
        }
        self.reset.set_sensitive(px != self.zoom.initial);
    }

    fn toolbar(
        api: &'static Api,
        terminal: &Widget,
        bar: &Panel,
        tabs: &Tabs,
    ) -> (gtk::Overlay, Button) {
        let size = &tabs.size;
        let view = Rc::new(Self {
            zoom: tabs.zoom,
            font: tabs.font.clone(),
            smaller: Button::with_label("−"),
            larger: Button::with_label("+"),
            reset: Button::new(),
            clear: Button::with_label("Clear"),
        });
        let zoom = Panel::new(Orientation::Horizontal, 6);
        bar.add(&view.clear);
        // The focus ring can outlive a tab switch if it lands just
        // outside the overlay. Include it in the existing six-pixel gap.
        const OUTSET: i32 = 2;
        view.smaller.set_margin_start(OUTSET);
        for button in [&view.smaller, &view.reset, &view.larger] {
            zoom.add(button);
        }
        // Keep the optional controls out of GTK's minimum width. Otherwise
        // the first wide allocation clamps a subsequent narrow configure.
        let toolbar = gtk::Overlay::new();
        toolbar.add(bar);
        zoom.set_halign(gtk::Align::End);
        zoom.set_valign(gtk::Align::Center);
        toolbar.add_overlay(&zoom);
        view.resize(api, terminal, size.value() as i32);
        let widget = terminal.downgrade();
        let owner = Rc::downgrade(&view);
        let handler = Cell::new(Some(size.connect_value_changed(move |size| {
            if let (Some(widget), Some(view)) = (widget.upgrade(), owner.upgrade()) {
                view.resize(api, &widget, size.value() as i32);
            }
        })));
        let adjustment = size.clone();
        terminal.connect_destroy(move |_| {
            if let Some(id) = handler.take() {
                adjustment.disconnect(id);
            }
        });
        zoom.show_all();
        let needed = zoom.preferred_width().1 + 6 - OUTSET;
        zoom.set_no_show_all(true);
        zoom.hide();
        bar.connect_size_allocate(move |row, rect| {
            zoom.set_visible(rect.width() >= 560.max(needed + row.preferred_width().1));
        });
        for (action, name, shortcut) in [
            (ViewAction::Smaller, "Zoom out", "Ctrl+-"),
            (ViewAction::Reset, "Reset text size", "Ctrl+0"),
            (ViewAction::Larger, "Zoom in", "Ctrl+="),
            (ViewAction::Clear, "Clear screen", "Ctrl+Shift+K"),
        ] {
            let button = view.button(action);
            button.set_tooltip_text(Some(&format!("{name} ({shortcut})")));
            if let Some(control) = button.accessible() {
                // The reset name follows the size of every open pane.
                if action != ViewAction::Reset {
                    control.set_name(name);
                }
                control.set_description(shortcut);
            }
            let size = size.clone();
            let widget = terminal.downgrade();
            let owner = Rc::downgrade(&view);
            button.connect_clicked(move |button| {
                let (Some(terminal), Some(view)) = (widget.upgrade(), owner.upgrade()) else {
                    return;
                };
                if !button.is_sensitive() {
                    return;
                }
                if action == ViewAction::Clear {
                    // Feed display control sequences only to VTE's renderer.
                    // Do not send a command or a keystroke to the running job.
                    let data = b"\x1b[2J\x1b[H";
                    unsafe {
                        (api.feed)(terminal.as_ptr(), data.as_ptr().cast(), data.len() as isize)
                    };
                } else {
                    size.set_value(f64::from(action.size(size.value() as i32, view.zoom)));
                }
                terminal.grab_focus();
            });
        }
        let clear = view.clear.clone();
        terminal.connect_key_press_event(move |_, event| {
            let modifiers = event.state() & gtk::accelerator_get_default_mod_mask();
            let Some(action) = ViewAction::key(shortcut_key(event, modifiers), modifiers) else {
                return glib::Propagation::Proceed;
            };
            let button = view.button(action);
            if button.is_sensitive() {
                button.emit_clicked();
            }
            glib::Propagation::Stop
        });
        (toolbar, clear)
    }
}

#[test]
fn view_shortcuts_and_bounds_match_the_existing_terminal() {
    use gtk::gdk::{keys::constants as k, ModifierType as Mod};
    let ctrl = Mod::CONTROL_MASK;
    let both = ctrl | Mod::SHIFT_MASK;
    for (key, mods, action) in [
        (k::plus, both, ViewAction::Larger),
        (k::equal, ctrl, ViewAction::Larger),
        (k::equal, both, ViewAction::Larger),
        (k::KP_Add, ctrl, ViewAction::Larger),
        (k::minus, ctrl, ViewAction::Smaller),
        (k::KP_Subtract, ctrl, ViewAction::Smaller),
        (k::_0, ctrl, ViewAction::Reset),
        (k::KP_0, ctrl, ViewAction::Reset),
        (k::K, both, ViewAction::Clear),
    ] {
        assert_eq!(ViewAction::key(key, mods), Some(action));
        assert_eq!(ViewAction::key(key, mods | Mod::MOD1_MASK), None);
        assert_eq!(ViewAction::key(key, Mod::empty()), None);
    }
    for key in [k::k, k::c, k::d, k::l, k::v] {
        assert_eq!(ViewAction::key(key, ctrl), None);
    }
    assert_eq!(ViewAction::Smaller.size(10, DEFAULT_ZOOM), 10);
    assert_eq!(ViewAction::Larger.size(24, DEFAULT_ZOOM), 24);
    assert_eq!(ViewAction::Reset.size(24, DEFAULT_ZOOM), 13);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClipboardAction {
    Copy,
    Paste,
    SelectAll,
}

fn shortcut_key(event: &gtk::gdk::EventKey, mods: gtk::gdk::ModifierType) -> gtk::gdk::keys::Key {
    terminal_key(event.keyval(), event.hardware_keycode(), mods)
}

// GDK on Linux reports XKB keycodes (evdev + 8). Only use a physical
// position for a Terminal command with a non-Latin letter. Leave the
// event intact so VTE and the foreground job still get the actual key
// whenever the command is unavailable or the modifiers don't match.
fn terminal_key(
    key: gtk::gdk::keys::Key,
    code: u16,
    mods: gtk::gdk::ModifierType,
) -> gtk::gdk::keys::Key {
    use gtk::gdk::ModifierType as Mod;
    if mods != (Mod::CONTROL_MASK | Mod::SHIFT_MASK) {
        return key;
    }
    command_letter(key, code)
}

fn command_letter(key: gtk::gdk::keys::Key, code: u16) -> gtk::gdk::keys::Key {
    use glib::{Unichar, UnicodeScript as Script};
    use gtk::gdk::keys::constants as k;
    let Some(ch) = key.to_unicode() else {
        return key;
    };
    if ch.is_ascii()
        || !ch.is_alphabetic()
        || matches!(
            ch.script(),
            Script::Latin
                | Script::Common
                | Script::Inherited
                | Script::Unknown
                | Script::InvalidCode
        )
    {
        return key;
    }
    match code {
        25 => k::W,
        28 => k::T,
        38 => k::A,
        40 => k::D,
        41 => k::F,
        45 => k::K,
        53 => k::X,
        54 => k::C,
        55 => k::V,
        _ => key,
    }
}

#[test]
fn terminal_shortcuts_accept_non_latin_letters_at_command_positions() {
    use gtk::gdk::{keys::constants as k, keys::Key, ModifierType as Mod};
    let both = Mod::CONTROL_MASK | Mod::SHIFT_MASK;
    for (letter, code, expected) in [
        ('Ц', 25, k::W),
        ('е', 28, k::T),
        ('Α', 38, k::A),
        ('В', 40, k::D),
        ('כ', 41, k::F),
        ('Л', 45, k::K),
        ('ч', 53, k::X),
        ('С', 54, k::C),
        ('м', 55, k::V),
    ] {
        let key = Key::from_unicode(letter);
        assert_eq!(terminal_key(key, code, both), expected);
        for mask in [Mod::CONTROL_MASK, Mod::SHIFT_MASK, both | Mod::MOD1_MASK] {
            assert_eq!(terminal_key(key, code, mask), key);
        }
    }
    for key in [
        k::Q,
        k::eacute,
        k::F10,
        k::dead_acute,
        Key::from_unicode('。'),
    ] {
        assert_eq!(terminal_key(key, 38, both), key);
    }
    let other = Key::from_unicode('Ж');
    assert_eq!(terminal_key(other, 47, both), other);
}

fn clipboard_action(
    key: gtk::gdk::keys::Key,
    modifiers: gtk::gdk::ModifierType,
) -> Option<ClipboardAction> {
    use gtk::gdk::{keys::constants, ModifierType as Mod};
    if modifiers != (Mod::CONTROL_MASK | Mod::SHIFT_MASK) {
        return None;
    }
    match key {
        constants::C | constants::c => Some(ClipboardAction::Copy),
        constants::V | constants::v => Some(ClipboardAction::Paste),
        constants::A | constants::a => Some(ClipboardAction::SelectAll),
        _ => None,
    }
}

#[test]
fn preserve_foreground_job_shortcuts() {
    use gtk::gdk::{keys::constants, ModifierType as Mod};
    let both = Mod::CONTROL_MASK | Mod::SHIFT_MASK;
    for (key, expected) in [
        (constants::c, ClipboardAction::Copy),
        (constants::V, ClipboardAction::Paste),
        (constants::a, ClipboardAction::SelectAll),
    ] {
        assert_eq!(clipboard_action(key, both), Some(expected));
        for mask in [Mod::CONTROL_MASK, Mod::SHIFT_MASK, both | Mod::MOD1_MASK] {
            assert_eq!(clipboard_action(key, mask), None);
        }
    }
    assert_eq!(clipboard_action(constants::D, both), None);
}

fn context_key(key: gtk::gdk::keys::Key, mods: gtk::gdk::ModifierType) -> bool {
    use gtk::gdk::{keys::constants as k, ModifierType as Mod};
    (key == k::Menu && mods.is_empty()) || (key == k::F10 && mods == Mod::SHIFT_MASK)
}

#[test]
fn menu_shortcuts_preserve_foreground_function_keys() {
    use gtk::gdk::{keys::constants as k, ModifierType as Mod};
    assert!(context_key(k::Menu, Mod::empty()));
    assert!(context_key(k::F10, Mod::SHIFT_MASK));
    assert!(!context_key(k::F10, Mod::empty()));
    assert!(!context_key(k::F10, Mod::SHIFT_MASK | Mod::CONTROL_MASK));
    assert!(!context_key(k::F9, Mod::SHIFT_MASK));
    assert!(!context_key(k::Menu, Mod::MOD1_MASK));
}

fn navigate_menu(
    tabs: &Tabs,
    rows: &Panel,
    key: gtk::gdk::keys::Key,
    mods: gtk::gdk::ModifierType,
    code: u16,
) -> glib::Propagation {
    use gtk::gdk::keys::constants as k;
    if !mods.is_empty() {
        return glib::Propagation::Proceed;
    }
    let items: Vec<_> = rows
        .children()
        .into_iter()
        .filter_map(|widget| widget.downcast::<Button>().ok())
        .filter(WidgetExt::is_sensitive)
        .collect();
    let count = items.len();
    if count == 0 {
        return glib::Propagation::Proceed;
    }
    let index = items.iter().position(WidgetExt::is_focus).unwrap_or(0);
    match key {
        k::Down | k::KP_Down => items[(index + 1) % count].grab_focus(),
        k::Up | k::KP_Up => items[(index + count - 1) % count].grab_focus(),
        k::Home => items[0].grab_focus(),
        k::End => items[count - 1].grab_focus(),
        k::Return | k::KP_Enter => {
            // The action can focus another dialog or the foreground job.
            tabs.held.set(Some(code));
            items[index].emit_clicked();
        }
        k::Escape => {
            tabs.held.set(Some(code));
            tabs.dismiss_menu();
        }
        _ => return glib::Propagation::Proceed,
    }
    glib::Propagation::Stop
}

enum MenuAnchor {
    Pointer(i32, i32),
    Tab(i32, i32),
}

fn menu_rows() -> Panel {
    // A GtkPopover uses a Wayland subsurface. Keep the actions in
    // the existing window even on seats without wl_subcompositor.
    let rows = Panel::new(Orientation::Vertical, 2);
    rows.set_halign(gtk::Align::Start);
    rows.set_valign(gtk::Align::Start);
    finn_ui::style(&rows, "card");
    rows
}

fn menu_item(rows: &Panel, name: &str, hint: &str) -> (Button, Label) {
    let row = Panel::new(Orientation::Horizontal, 20);
    let label = Label::new(Some(name));
    label.set_xalign(0.);
    let shortcut = Label::new(Some(hint));
    finn_ui::style(&shortcut, "caption");
    row.pack_start(&label, true, true, 0);
    row.add(&shortcut);
    let button = Button::new();
    button.set_relief(gtk::ReliefStyle::None);
    button.add(&row);
    rows.add(&button);
    (button, label)
}

// An in-window menu covers the terminal and disables its input. If
// the pointer leaves at the same instant, GTK can miss the crossing
// and VTE keeps the link underlined until the next pointer motion.
fn clear_covered_link(widget: &Widget) {
    use gtk::gdk::{Event, EventCrossing, EventType};
    if widget.is_sensitive()
        || widget.find_property("hyperlink-hover-uri").is_none()
        || widget
            .property::<Option<glib::GString>>("hyperlink-hover-uri")
            .is_none()
    {
        return;
    }
    let Some(window) = widget.window() else {
        return;
    };
    // Keep the crossing local to the covered widget. GDK releases the
    // event's reference to the window. No motion or button is generated.
    let mut leave = Event::new(EventType::LeaveNotify);
    let crossing = leave.downcast_mut::<EventCrossing>().unwrap().as_mut();
    crossing.window = window.to_glib_full();
    crossing.send_event = 1;
    crossing.time = gtk::current_event_time();
    crossing.x = -1.;
    crossing.y = -1.;
    let pointer = gtk::current_event().and_then(|event| event.device());
    leave.set_device(pointer.as_ref());
    widget.event(&leave);
}

fn context_actions(
    api: &'static Api,
    terminal: &Widget,
    tabs: &Rc<Tabs>,
    [copy, paste, select_all, clear]: [&Button; 4],
    notice: Rc<CopyNotice>,
    title: Rc<TabTitle>,
) {
    let rows = menu_rows();
    let item = |name: &str, hint: &str| {
        let (button, label) = menu_item(&rows, name, hint);
        let weak = Rc::downgrade(tabs);
        button.connect_clicked(move |_| {
            if let Some(tabs) = weak.upgrade() {
                tabs.dismiss_menu();
            }
        });
        (button, label)
    };
    let link = api.links.map(|links| {
        // Only a VTE created by api.new reaches this point.
        unsafe { (links.enable)(terminal.as_ptr(), 1) };
        let (button, _) = item("Copy Link", "");
        let link = Rc::new(RefCell::new(None::<String>));
        let stored = link.clone();
        let copied = notice.clone();
        button.connect_clicked(move |_| {
            if let Some(url) = stored.take() {
                copied.clear();
                if !offer_text(url.into()) {
                    copied.show("Could not copy link");
                }
            }
        });
        let (open, _) = item("Open Link…", "");
        let owner = Rc::downgrade(tabs);
        let stored = link.clone();
        let message = notice.clone();
        open.connect_clicked(move |_| {
            if let (Some(tabs), Some(url)) = (owner.upgrade(), stored.take()) {
                message.clear();
                tabs.ask(
                    Confirmation::Link(OpenLink {
                        url,
                        notice: message.clone(),
                    }),
                    "",
                );
            }
        });
        (button, open, link)
    });
    let action = |source: &Button, hint: &str| {
        let (button, _) = item(&source.label().unwrap_or_default(), hint);
        source
            .bind_property("sensitive", &button, "sensitive")
            .sync_create()
            .build();
        let source = source.downgrade();
        button.connect_clicked(move |_| {
            if let Some(source) = source.upgrade().filter(|source| source.is_sensitive()) {
                source.emit_clicked();
            }
        });
    };
    action(copy, "Ctrl+Shift+C");
    action(paste, "Ctrl+Shift+V");
    action(select_all, "Ctrl+Shift+A");
    let draft_notice = notice.clone();
    if let Some(write) = api.write_contents {
        let (all, _) = item("Copy All Output", "");
        let target = terminal.downgrade();
        all.connect_clicked(move |_| {
            // The menu's first handler restores focus. Never retarget a
            // request to another tab or to a now-hidden split.
            let Some(widget) = target
                .upgrade()
                .filter(|w| w.is_mapped() && w.has_focus() && w.is_sensitive())
            else {
                return;
            };
            notice.clear();
            // The weak reference points to this pane's VTE widget.
            match unsafe { snapshot(widget.as_ptr(), write) } {
                Ok(text) => {
                    if !offer_text(text) {
                        notice.show("Could not copy terminal output");
                    }
                }
                Err(message) => notice.show(message),
            }
        });
    }
    let (draft, _) = item("FinnIntelligence…", "Draft");
    let (summary, _) = item("Summarize…", "FinnIntelligence");
    for (button, intent) in [
        (&draft, draft::Intent::Draft),
        (&summary, draft::Intent::Summary),
    ] {
        let owner = Rc::downgrade(tabs);
        let target = terminal.downgrade();
        let notice = draft_notice.clone();
        button.connect_clicked(move |_| {
            if let (Some(tabs), Some(widget)) = (owner.upgrade(), target.upgrade()) {
                draft::review(api, &tabs, &widget, &notice, intent);
            }
        });
    }
    rows.add(&gtk::Separator::new(Orientation::Horizontal));
    let (new_tab, _) = item("New Tab", "Ctrl+Shift+T");
    let owner = Rc::downgrade(tabs);
    new_tab.connect_clicked(move |_| {
        if let Some(tabs) = owner.upgrade() {
            tabs.add();
        }
    });
    let (split, split_text) = item("Split Pane", "Ctrl+Shift+D");
    let owner = Rc::downgrade(tabs);
    split.connect_clicked(move |_| {
        if let Some(tabs) = owner.upgrade() {
            tabs.toggle_split();
        }
    });
    let (rename, _) = item("Rename Tab…", "");
    let owner = Rc::downgrade(tabs);
    rename.connect_clicked(move |_| {
        if let Some(tabs) = owner.upgrade() {
            tabs.edit_title(title.clone());
        }
    });
    rows.add(&gtk::Separator::new(Orientation::Horizontal));
    action(clear, "Ctrl+Shift+K");
    if let Some(api) = api.find {
        let (search, _) = item("Search", "Ctrl+Shift+F");
        let owner = Rc::downgrade(tabs);
        let target = terminal.downgrade();
        search.connect_clicked(move |_| {
            if let (Some(tabs), Some(widget)) = (owner.upgrade(), target.upgrade()) {
                tabs.find.open(&widget, api);
            }
        });
        let owner = Rc::downgrade(tabs);
        terminal.connect_key_press_event(move |widget, event| {
            use gtk::gdk::{keys::constants as k, ModifierType as Mod};
            let mods = event.state() & gtk::accelerator_get_default_mod_mask();
            if matches!(shortcut_key(event, mods), k::F | k::f)
                && mods == Mod::CONTROL_MASK | Mod::SHIFT_MASK
            {
                if let Some(tabs) = owner.upgrade() {
                    tabs.find.open(widget, api);
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
    }
    rows.show_all();

    let owner = Rc::downgrade(tabs);
    let open = move |widget: &Widget, at: Option<(f64, f64)>, url: Option<String>| {
        let Some(tabs) = owner.upgrade().filter(|tabs| !tabs.confirm.is_visible()) else {
            return;
        };
        if let Some((button, launch, target)) = &link {
            button.set_visible(url.is_some());
            button.set_sensitive(url.is_some());
            launch.set_visible(url.is_some());
            launch.set_sensitive(url.is_some() && opener().is_some());
            target.replace(url);
        }
        let show = draft::visible(api, widget);
        for item in [&draft, &summary] {
            item.set_visible(show);
            item.set_sensitive(show);
        }
        let point = at.map(|(x, y)| (x as i32, y as i32)).and_then(|(x, y)| {
            tabs.menu
                .parent()
                .and_then(|overlay| widget.translate_coordinates(&overlay, x, y))
        });
        split_text.set_text(&tabs.split_action());
        widget.grab_focus();
        tabs.show_menu(&rows, point.map(|(x, y)| MenuAnchor::Pointer(x, y)));
    };
    // Consume the keyboard request before VTE can also encode it as a
    // function key and write it to the foreground job.
    terminal.connect_key_press_event({
        let open = open.clone();
        move |widget, event| {
            let mods = event.state() & gtk::accelerator_get_default_mod_mask();
            if context_key(event.keyval(), mods) {
                open(widget, None, None);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    });
    if glib::subclass::SignalId::lookup("setup-context-menu", terminal.type_()).is_some() {
        // VTE 0.76+ decides whether the foreground job owns this click.
        // Its second emission, on dismissal, has a null VteEventContext.
        terminal.connect_local("setup-context-menu", false, move |args| {
            let widget = args[0].get::<Widget>().ok()?;
            // The boxed context and its triggering event belong to VTE
            // and are valid only for this signal emission.
            let context =
                unsafe { glib::gobject_ffi::g_value_peek_pointer(args[1].to_glib_none().0) };
            if !context.is_null() {
                let point = gtk::current_event().and_then(|e| e.coords());
                let url = point
                    .and(api.links)
                    .and_then(|links| unsafe { links.at(widget.as_ptr(), context) });
                open(&widget, point, url);
                if point.is_some() && api.links.is_some() {
                    clear_covered_link(&widget);
                }
            }
            None
        });
    } else {
        terminal.connect_popup_menu(move |widget| {
            open(widget, None, None);
            true
        });
    }
}

struct Tab {
    page: Widget,
    terminal: Option<Session>,
    close: Button,
}

fn tab_target(
    key: gtk::gdk::keys::Key,
    mods: gtk::gdk::ModifierType,
    current: u32,
    count: u32,
) -> Option<u32> {
    use gtk::gdk::{keys::constants as k, ModifierType as Mod};
    if count < 2 || current >= count {
        return None;
    }
    let ctrl = Mod::CONTROL_MASK;
    let previous = match key {
        k::Page_Down | k::Tab if mods == ctrl => false,
        k::Page_Up if mods == ctrl => true,
        k::Tab | k::ISO_Left_Tab if mods == ctrl | Mod::SHIFT_MASK => true,
        _ => return None,
    };
    Some(if previous {
        current.checked_sub(1).unwrap_or(count - 1)
    } else {
        (current + 1) % count
    })
}

#[test]
fn terminal_cycles_multiple_tabs_without_taking_shell_completion() {
    use gtk::gdk::{keys::constants as k, ModifierType as Mod};
    let ctrl = Mod::CONTROL_MASK;
    let shift = Mod::SHIFT_MASK;
    for (key, mods, start, next) in [
        (k::Tab, ctrl, 0, 1),
        (k::Tab, ctrl, 2, 0),
        (k::ISO_Left_Tab, ctrl | shift, 0, 2),
        (k::Tab, ctrl | shift, 2, 1),
        (k::Page_Down, ctrl, 1, 2),
        (k::Page_Up, ctrl, 0, 2),
    ] {
        assert_eq!(tab_target(key, mods, start, 3), Some(next));
        assert_eq!(tab_target(key, mods, 0, 1), None);
        assert_eq!(tab_target(key, mods | Mod::MOD1_MASK, start, 3), None);
    }
    for key in [k::Tab, k::ISO_Left_Tab, k::Page_Up, k::Page_Down] {
        assert_eq!(tab_target(key, Mod::empty(), 0, 3), None);
        assert_eq!(tab_target(key, shift, 0, 3), None);
    }
    assert_eq!(tab_target(k::Page_Down, ctrl | shift, 0, 3), None);
}

fn opener() -> Option<std::path::PathBuf> {
    glib::find_program_in_path("finn-open").or_else(|| glib::find_program_in_path("xdg-open"))
}

struct OpenLink {
    url: String,
    notice: Rc<CopyNotice>,
}

impl OpenLink {
    fn launch(self) {
        use gtk::gio::{Cancellable, Subprocess, SubprocessFlags};
        // Only the reviewed URL is passed to the opener, as one argument.
        // Never insert output or a link's caption into the foreground job.
        let process = opener().and_then(|path| {
            Subprocess::newv(
                &[path.as_os_str(), self.url.as_ref()],
                SubprocessFlags::STDOUT_SILENCE | SubprocessFlags::STDERR_SILENCE,
            )
            .ok()
        });
        let Some(process) = process else {
            self.notice.show("Could not start a link opener");
            return;
        };
        process.wait_check_async(Cancellable::NONE, move |result| {
            if result.is_err() {
                self.notice.show("Could not open link");
            }
        });
    }
}

// Terminal selections are read-only. Review an immutable snapshot before
// opening a draft or explicitly submitting a summary in FinnIntelligence.
mod draft {
    use super::*;
    use gtk::gio::{
        self,
        prelude::{FileExt, OutputStreamExt, OutputStreamExtManual},
    };
    use std::path::Path;

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(super) enum Intent {
        Draft,
        Summary,
    }

    fn program() -> Option<&'static Path> {
        // Both the integrated and standalone desktop carry this header.
        // Never search the shell's working directory or PATH.
        include_str!("../../../src/common/paths.hpp")
            .lines()
            .find_map(|line| {
                let value = line
                    .trim()
                    .strip_prefix("inline constexpr const char* kDeepSystemBinary = \"")?;
                Some(Path::new(value.strip_suffix("\";")?))
            })
            .filter(|path| path.is_absolute())
    }

    fn available(path: &Path) -> bool {
        path.is_absolute()
            && gio::File::for_path(path)
                .query_info(
                    "standard::type,access::can-execute",
                    gio::FileQueryInfoFlags::NONE,
                    gio::Cancellable::NONE,
                )
                .is_ok_and(|info| {
                    info.file_type() == gio::FileType::Regular
                        && info.boolean("access::can-execute")
                })
    }

    // The receiving Qt app reads up to 32768 bytes and keeps 7600 UTF-16
    // units. A valid selection within that UTF-16 bound fits both limits.
    fn checked(text: &str) -> Result<(), &'static str> {
        if text.encode_utf16().take(7601).count() > 7600 {
            Err("Select less text for FinnIntelligence")
        } else if text.trim().is_empty() {
            Err("Select text for FinnIntelligence")
        } else {
            Ok(())
        }
    }

    async fn open(binary: &Path, text: String, intent: Intent) -> Result<(), ()> {
        if !available(binary) || checked(&text).is_err() {
            return Err(());
        }
        use gio::SubprocessFlags as Flags;
        let launcher = gio::SubprocessLauncher::new(
            Flags::STDIN_PIPE | Flags::STDOUT_SILENCE | Flags::STDERR_SILENCE,
        );
        launcher.unsetenv("FINN_DEEPSYSTEM_INSTRUCTION");
        // The selection is data on stdin. Only the separately confirmed
        // summary can request an action. A draft stays in the composer.
        let mut args = vec![
            binary.as_os_str(),
            "--open".as_ref(),
            "chat".as_ref(),
            "--draft-stdin".as_ref(),
        ];
        if intent == Intent::Summary {
            args.push("--action".as_ref());
            args.push("summary".as_ref());
        }
        let app = launcher.spawn(&args).map_err(|_| ())?;
        let input = app.stdin_pipe().ok_or(())?;
        let sent = input
            .write_all_future(text.into_bytes(), glib::Priority::DEFAULT)
            .await;
        input
            .close_future(glib::Priority::DEFAULT)
            .await
            .map_err(|_| ())?;
        if !matches!(sent, Ok((ref bytes, n, None)) if n==bytes.len()) {
            return Err(());
        }
        drop(sent);
        app.wait_check_future().await.map_err(|_| ())
    }

    pub(super) struct Draft {
        pub text: String,
        pub intent: Intent,
        notice: Rc<CopyNotice>,
    }

    impl Draft {
        pub(super) fn launch(self) {
            let notice = Rc::downgrade(&self.notice);
            glib::MainContext::default().spawn_local(async move {
                let result = match program() {
                    Some(path) => open(path, self.text, self.intent).await,
                    None => Err(()),
                };
                if result.is_err() {
                    if let Some(notice) = notice.upgrade() {
                        notice.show("Could not open FinnIntelligence");
                    }
                }
            });
        }
    }

    pub(super) fn visible(api: &Api, widget: &Widget) -> bool {
        // The caller supplies this pane's VTE widget. Don't read terminal
        // output or the clipboard just to show the menu.
        api.selected_text.is_some()
            && unsafe { (api.has_selection)(widget.as_ptr()) != 0 }
            && program().is_some_and(available)
    }

    pub(super) fn review(
        api: &Api,
        tabs: &Tabs,
        widget: &Widget,
        notice: &Rc<CopyNotice>,
        intent: Intent,
    ) {
        if !widget.is_mapped()
            || !widget.has_focus()
            || !widget.is_sensitive()
            || tabs.confirm.is_visible()
        {
            return;
        }
        let Some(read) = api.selected_text else {
            return;
        };
        // Only this VTE's current selection, with no clipboard fallback.
        let Some(text) = (unsafe { selection(widget.as_ptr(), read) }) else {
            notice.show("Select text for FinnIntelligence");
            return;
        };
        if let Err(reason) = checked(&text) {
            notice.show(reason);
            return;
        }
        notice.clear();
        tabs.ask(
            Confirmation::Draft(Draft {
                text: text.to_string(),
                notice: notice.clone(),
                intent,
            }),
            match intent {
                Intent::Draft => "",
                Intent::Summary => "Your model may be online.",
            },
        );
    }

    #[test]
    fn draft_size_matches_the_receiver_without_splitting_characters() {
        assert!(program().unwrap().is_absolute());
        assert!(checked("\n\t \u{2002}").is_err());
        assert!(checked("  <code> & \"text\"\n").is_ok());
        assert!(checked(&"界".repeat(7600)).is_ok());
        assert!(checked(&"界".repeat(7601)).is_err());
        assert!(checked(&"🦀".repeat(3800)).is_ok());
        assert!(checked(&format!("{}🦀", "a".repeat(7599))).is_err());
    }

    #[test]
    fn only_the_reviewed_draft_goes_to_stdin() {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let root = std::env::temp_dir().join(format!("finn-draft-{}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let path = root.join("Private receiver");
        let body = root.join("Private receiver.txt");
        let deliver = |draft: &str, intent| {
            let context = glib::MainContext::new();
            context
                .with_thread_default(|| context.block_on(open(&path, draft.to_owned(), intent)))
                .unwrap()
        };
        let run = |text: &str| deliver(text, Intent::Draft);
        assert!(run("missing").is_err());
        let receiver = r#"#!/bin/sh
set -eu
test "$1" = --open
test "$2" = chat
test "$3" = --draft-stdin
test -z "${FINN_DEEPSYSTEM_INSTRUCTION+x}"
"#;
        fs::write(
            &path,
            format!("{receiver}test \"$#\" = 3\ncat > \"$0.txt\"\n"),
        )
        .unwrap();
        assert!(run("not executable").is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(run("  \r\n").is_err());
        assert!(run(&"🦀".repeat(3801)).is_err());
        assert!(!body.exists());
        for draft in [
            "\t--action  <label> Σ & 'Ö'\nsecond line \n".to_owned(),
            "界".repeat(7600),
        ] {
            run(&draft).unwrap();
            assert_eq!(fs::read(&body).unwrap(), draft.as_bytes());
        }
        fs::remove_file(&body).unwrap();
        fs::write(
            &path,
            format!(
                r#"{receiver}test "$#" = 5
test "$4" = --action
test "$5" = summary
cat > "$0.txt"
"#
            ),
        )
        .unwrap();
        assert!(deliver(" \n\t", Intent::Summary).is_err());
        assert!(deliver(&"界".repeat(7601), Intent::Summary).is_err());
        assert!(!body.exists());
        let sample = "  /snapshot\n--action rewrite <entry> & Σ\n";
        deliver(sample, Intent::Summary).unwrap();
        assert_eq!(fs::read(&body).unwrap(), sample.as_bytes());
        fs::write(&path, "#!/bin/sh\nexit 5\n").unwrap();
        assert!(run("failed").is_err());
        assert!(deliver("failed", Intent::Summary).is_err());
        fs::remove_file(body).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
}

enum Confirmation {
    Draft(draft::Draft),
    Link(OpenLink),
    CloseAll,
    CloseOthers { keep: u32, pages: Vec<Widget> },
    Paste(Paste),
    Rename(Rc<TabTitle>),
}

struct Paste {
    target: glib::WeakRef<Widget>,
    child: Rc<Child>,
    send: PasteText,
    text: CString,
}

fn paste_warning(text: &str) -> Option<String> {
    if !text.contains(['\r', '\n']) {
        return None;
    }
    let lines = text
        .split(['\r', '\n'])
        .filter(|s| !s.trim().is_empty())
        .count();
    Some(if lines > 1 {
        format!("Pasting {lines} lines may run commands in this shell.")
    } else {
        "This text includes a line break and may run a command.".into()
    })
}

#[test]
fn warn_on_line_breaks_including_a_single_trailing_return() {
    assert_eq!(paste_warning("plain\ttext 東京"), None);
    for text in ["line\n", "line\r", "line\r\n", "\n", "\r\r", "a\n \r"] {
        assert!(paste_warning(text).unwrap().contains("line break"));
    }
    for text in ["one\r\ntwo", "one\rtwo", "one\n\n  \ntwo\n"] {
        assert!(paste_warning(text).unwrap().contains("2 lines"));
    }
}

impl Paste {
    fn bind_middle_click(widget: &Widget, paste_primary: impl Fn(&Widget) + 'static) {
        use gtk::gdk::{EventType, ModifierType};

        // GTK dispatches "event" before the button-specific signal. VTE
        // normally reads PRIMARY itself, bypassing paste-clipboard. Let it
        // handle mouse reporting first without also starting that read.
        let shifted = Cell::new(false);
        widget.connect_event(move |widget, event| {
            use glib::Propagation::{Proceed, Stop};
            if event.button() != Some(2) {
                return Proceed;
            }
            match event.event_type() {
                EventType::ButtonRelease if shifted.replace(false) => return Stop,
                EventType::ButtonPress => shifted.set(false),
                _ => return Proceed,
            }
            let Some(settings) = widget.settings() else {
                return Stop;
            };
            if !settings.is_gtk_enable_primary_paste() {
                return Proceed;
            }
            if event
                .state()
                .is_some_and(|s| s.contains(ModifierType::SHIFT_MASK))
            {
                // Shift explicitly requests paste even in a mouse-aware
                // application. Don't send it an unmatched release.
                shifted.set(true);
                paste_primary(widget);
                return Stop;
            }
            let reported = {
                // This override is process-local and lasts only for the
                // synchronous button signal. Restore the desktop setting
                // before notifying observers or requesting any text.
                let _freeze = settings.freeze_notify();
                settings.set_gtk_enable_primary_paste(false);
                let handled = widget.emit_by_name::<bool>("button-press-event", &[event]);
                settings.reset_property("gtk-enable-primary-paste");
                handled
            };
            // VTE also declines mouse reports on scrollback rows. Don't
            // mistake an ignored report there for permission to paste.
            let at_bottom = widget
                .dynamic_cast_ref::<gtk::Scrollable>()
                .and_then(|s| s.vadjustment())
                .is_some_and(|a| a.value() + a.page_size() >= a.upper());
            if !reported && at_bottom {
                paste_primary(widget);
            }
            Stop
        });
    }

    // VTE 0.68+ can paste the exact text that was reviewed, including
    // its normal bracketed-paste handling. Never read the clipboard again
    // at confirmation time or move the paste to another tab or split.
    fn bind(widget: &Widget, tabs: &Rc<Tabs>, child: &Rc<Child>, send: PasteText) {
        let owner = Rc::downgrade(tabs);
        let job = child.clone();
        let request = Rc::new(move |widget: &Widget, source: gtk::gdk::Atom| {
            let Some(tabs) = owner.upgrade() else { return };
            if job.exited.get() || !widget.has_focus() || !widget.is_sensitive() {
                return;
            }
            let ticket = tabs.new_paste_ticket();
            let owner = owner.clone();
            let target = widget.downgrade();
            let child = job.clone();
            gtk::Clipboard::get(&source).request_text(move |_, text| {
                let Some(text) = text.filter(|s| !s.is_empty()) else {
                    return;
                };
                let Some(tabs) = owner.upgrade().filter(|t| t.paste_ticket.get() == ticket) else {
                    return;
                };
                let Ok(bytes) = CString::new(text) else {
                    return;
                };
                let paste = Paste {
                    target,
                    child,
                    send,
                    text: bytes,
                };
                if paste.focused().is_none() {
                    return;
                }
                if let Some(message) = paste_warning(text) {
                    tabs.ask(Confirmation::Paste(paste), &message);
                } else {
                    paste.deliver();
                }
            });
        });
        let middle = request.clone();
        Self::bind_middle_click(widget, move |w| middle(w, gtk::gdk::SELECTION_PRIMARY));
        let clipboard = request.clone();
        widget.connect_local("paste-clipboard", false, move |args| {
            let widget = args[0].get::<Widget>().ok()?;
            widget.stop_signal_emission_by_name("paste-clipboard");
            clipboard(&widget, gtk::gdk::SELECTION_CLIPBOARD);
            None
        });
        let owner = Rc::downgrade(tabs);
        widget.connect_key_press_event(move |widget, event| {
            use gtk::gdk::{keys::constants as k, ModifierType as Mod};
            let mods = event.state() & gtk::accelerator_get_default_mod_mask();
            // VTE's Shift+Insert requests PRIMARY directly, bypassing
            // paste-clipboard. Keep that selection distinct from Copy.
            if event.keyval() == k::Insert && mods == Mod::SHIFT_MASK {
                if let Some(tabs) = owner.upgrade() {
                    tabs.held.set(Some(event.hardware_keycode()));
                }
                request(widget, gtk::gdk::SELECTION_PRIMARY);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        let owner = Rc::downgrade(tabs);
        widget.connect_focus_out_event(move |_, _| {
            if let Some(tabs) = owner.upgrade() {
                tabs.new_paste_ticket();
            }
            glib::Propagation::Proceed
        });
        let owner = Rc::downgrade(tabs);
        let child = child.clone();
        widget.connect_local("child-exited", false, move |_| {
            if let Some(tabs) = owner.upgrade() {
                let pending = matches!(&*tabs.pending.borrow(),
                    Some(Confirmation::Paste(paste)) if Rc::ptr_eq(&paste.child, &child));
                if pending {
                    tabs.dismiss_confirmation();
                }
            }
            None
        });
    }

    fn focused(&self) -> Option<Widget> {
        self.target.upgrade().filter(|widget| {
            !self.child.exited.get()
                && widget.is_mapped()
                && widget.has_focus()
                && widget.is_sensitive()
        })
    }

    fn deliver(self) {
        if let Some(widget) = self.focused() {
            unsafe { (self.send)(widget.as_ptr(), self.text.as_ptr()) };
        }
    }
}

fn tab_rail(vertical: bool, split: bool, width: i32) -> i32 {
    const RAIL: i32 = 236;
    let content = if split { 640 } else { 480 };
    if vertical && width >= RAIL + content {
        RAIL
    } else {
        0
    }
}

#[test]
fn left_tabs_reserve_a_usable_grid_and_room_for_split_toolbars() {
    assert_eq!(tab_rail(false, false, 1600), 0);
    assert_eq!(tab_rail(true, false, 715), 0);
    assert_eq!(tab_rail(true, false, 716), 236);
    assert_eq!(tab_rail(true, true, 875), 0);
    assert_eq!(tab_rail(true, true, 876), 236);
}

// Apply padding inside VTE so the background reaches both edges and
// mouse coordinates, selection and the PTY use the same grid. Share one
// provider across all tabs, including those hidden during a split.
fn grid_padding(side: &gtk::Notebook, (full, split): (i32, i32)) -> gtk::CssProvider {
    let style = gtk::CssProvider::new();
    let provider = style.clone();
    let update = move |pane: &gtk::Notebook| {
        let px = if pane.is_visible() { split } else { full };
        let css = format!("* {{ padding-left: {px}px; padding-right: {px}px; }}");
        provider
            .load_from_data(css.as_bytes())
            .expect("integer padding");
    };
    update(side);
    side.connect_visible_notify(update);
    style
}

struct Tabs {
    book: gtk::Notebook,
    padding: Option<gtk::CssProvider>,
    vertical_tabs: bool,
    tab_icon: Option<TabIcon>,
    tabs: RefCell<Vec<Tab>>,
    pair: gtk::Paned,
    side: gtk::Notebook,
    side_terminal: RefCell<Option<Session>>,
    side_active: Cell<bool>,
    side_ended: Cell<bool>,
    split: Button,
    hide: Button,
    next_id: Cell<u64>,
    zoom: Zoom,
    font: Font,
    size: gtk::Adjustment,
    menu: gtk::EventBox,
    menu_scroll: gtk::ScrolledWindow,
    menu_view: gtk::Viewport,
    find: Rc<FindBar>,
    paste_ticket: Cell<u64>,
    pending: RefCell<Option<Confirmation>>,
    shade: gtk::EventBox,
    shade_press: Cell<Option<(u32, i32, i32)>>,
    confirm: Panel,
    heading: Label,
    preview: gtk::ScrolledWindow,
    address: Label,
    name: gtk::Entry,
    accept: Button,
    accept_label: Label,
    message: Label,
    cancel: Button,
    force_close: Cell<bool>,
    held: Cell<Option<u16>>,
}

const TITLE_LIMIT: usize = 120;

fn plain_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(TITLE_LIMIT)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn tab_title(title: Option<&str>, number: u64) -> String {
    let title = plain_title(title.unwrap_or_default());
    if title.is_empty() {
        format!("Shell {number}")
    } else {
        title
    }
}

// Keep following shell title notifications while a custom name is
// visible. Clearing the name should restore the latest shell title.
struct TabTitle {
    label: Label,
    caption: Widget,
    latest: RefCell<String>,
    custom: Cell<bool>,
}

impl TabTitle {
    fn show(&self, text: &str) {
        self.label.set_text(text);
        self.caption.set_tooltip_text(Some(text));
    }

    fn update(&self, text: String) {
        if !self.custom.get() {
            self.show(&text);
        }
        self.latest.replace(text);
    }

    fn rename(&self, text: &str) {
        let name = plain_title(text);
        self.custom.set(!name.is_empty());
        if name.is_empty() {
            self.show(&self.latest.borrow());
        } else {
            self.show(&name);
        }
    }

    fn contains(&self, at: (f64, f64)) -> bool {
        contains_root(&self.caption, at) == Some(true)
    }
}

// A release can arrive through a different GDK window after dragging.
// Compare both positions in one coordinate space, even on a split pane.
fn contains_root(widget: &impl IsA<Widget>, (x, y): (f64, f64)) -> Option<bool> {
    let widget = widget.as_ref();
    if !widget.is_mapped() {
        return None;
    }
    let top = widget.toplevel()?;
    let (_, left, top_y) = top.window()?.origin();
    let (x, y) = top.translate_coordinates(widget, x as i32 - left, y as i32 - top_y)?;
    Some((0..widget.allocated_width()).contains(&x) && (0..widget.allocated_height()).contains(&y))
}

// Stacked panes each need a header and toolbar before a single row
// fits. Share the space above those minimums so a low ratio still
// leaves room for output. Side by side, share the full width instead.
fn saved_divider(length: i32, inset: i32, ratio: f64) -> i32 {
    let inset = inset.min(length / 2);
    inset + (f64::from(length - 2 * inset) * ratio) as i32
}

#[test]
fn split_divider_distributes_usable_space_and_preserves_equal_halves() {
    assert_eq!(saved_divider(1000, 0, 0.65), 650);
    assert_eq!(saved_divider(680, 100, 0.15), 172);
    assert_eq!(saved_divider(680, 100, 0.85), 508);
    for length in [0, 1, 133, 200, 680, 681] {
        assert_eq!(saved_divider(length, 100, 0.5), length / 2);
    }
    assert_eq!(saved_divider(132, 100, 0.85), 66);
}

impl Tabs {
    fn split_action(&self) -> gtk::glib::GString {
        if self.side.is_visible() {
            self.hide.label().unwrap_or_else(|| "Hide Split".into())
        } else if self.side.n_pages() > 0 {
            "Show Split".into()
        } else {
            "Split Pane".into()
        }
    }

    fn tab_menu(self: &Rc<Self>, side: bool, at: (f64, f64)) -> bool {
        // Use the label under the pointer, including inactive and reordered
        // tabs. Opening or cancelling the menu must not switch sessions.
        let target = if side {
            self.side_terminal
                .borrow()
                .as_ref()
                .and_then(|s| {
                    self.side
                        .nth_page(Some(0))
                        .map(|page| (page, s.title.clone()))
                })
                .filter(|(_, title)| title.contains(at))
        } else {
            self.tabs.borrow().iter().find_map(|tab| {
                let title = &tab.terminal.as_ref()?.title;
                title
                    .contains(at)
                    .then(|| (tab.page.clone(), title.clone()))
            })
        };
        let Some((page, title)) = target else {
            return false;
        };
        let point =
            title
                .caption
                .translate_coordinates(&self.pair, 0, title.caption.allocated_height());
        let rows = menu_rows();
        enum Action {
            Rename,
            Split,
            CloseOthers,
            Close,
        }
        let add = |action, label: &str, shortcut: &str| {
            let (button, _) = menu_item(&rows, label, shortcut);
            let owner = Rc::downgrade(self);
            let child = page.downgrade();
            let title = title.clone();
            button.connect_clicked(move |_| {
                let (Some(tabs), Some(page)) = (owner.upgrade(), child.upgrade()) else {
                    return;
                };
                // Removing these one-use rows can destroy their buttons
                // before a second clicked handler runs.
                tabs.dismiss_menu();
                let strip = if side { &tabs.side } else { &tabs.book };
                let Some(index) = strip.page_num(&page) else {
                    return;
                };
                match action {
                    Action::Rename => {
                        strip.set_current_page(Some(index));
                        tabs.side_active.set(side);
                        tabs.edit_title(title.clone());
                    }
                    Action::Split => {
                        if !tabs.side.is_visible() {
                            strip.set_current_page(Some(index));
                            tabs.side_active.set(false);
                        }
                        tabs.toggle_split();
                    }
                    Action::CloseOthers => tabs.ask_close_others(index),
                    Action::Close if tabs.book.n_pages() > 1 => tabs.close_tab(index),
                    Action::Close => {}
                }
            });
            button
        };
        add(Action::Rename, "Rename Tab…", "");
        add(Action::Split, &self.split_action(), "Ctrl+Shift+D");
        if !side {
            let multiple = self.book.n_pages() > 1;
            add(Action::CloseOthers, "Close Other Tabs…", "").set_sensitive(multiple);
            add(Action::Close, "Close Tab", "Ctrl+Shift+W").set_sensitive(multiple);
        }
        rows.show_all();
        self.show_menu(&rows, point.map(|(x, y)| MenuAnchor::Tab(x, y)));
        true
    }

    fn show_menu(&self, rows: &Panel, anchor: Option<MenuAnchor>) {
        self.find.close(false);
        if self.menu.is_visible() {
            return;
        }
        let area = self.pair.allocation();
        self.menu_view.add(rows);
        rows.set_focus_vadjustment(&self.menu_scroll.vadjustment());
        let width = rows.preferred_width().1.min(area.width());
        let height = rows.preferred_height().1.min(area.height());
        let left = area.width() - width;
        let top = area.height() - height;
        let (x, y) = match anchor {
            Some(MenuAnchor::Pointer(x, y)) => (x + 8, y - height / 2),
            // Keep the tab name visible above its menu.
            Some(MenuAnchor::Tab(x, y)) => (x, y + 4),
            None => (left / 2, top / 2),
        };
        let (x, y) = (x.clamp(0, left), y.clamp(0, top));
        self.menu_scroll.set_margin_start(x);
        self.menu_scroll.set_margin_top(y);
        self.menu_scroll.set_size_request(width, height);
        self.menu_scroll.vadjustment().set_value(0.);
        self.pair.set_sensitive(false);
        self.menu.show();
        if let Some(first) = rows
            .children()
            .into_iter()
            .find(|w| w.is::<Button>() && w.is_sensitive())
        {
            first.grab_focus();
        }
    }

    fn dismiss_menu(&self) {
        if let Some(rows) = self.menu_view.child() {
            self.menu.hide();
            self.menu_view.remove(&rows);
            self.pair.set_sensitive(true);
            self.restore_focus();
        }
    }

    // The notebook owns the visible order. A drag can move a page
    // without changing its shell, close button or working directory.
    fn current_session(&self) -> Option<Session> {
        let page = self.book.nth_page(Some(self.book.current_page()?))?;
        self.tabs
            .borrow()
            .iter()
            .find(|tab| tab.page == page)?
            .terminal
            .clone()
    }

    fn active_child(&self) -> Option<Rc<Child>> {
        if self.side.is_visible() && self.side_active.get() {
            return Some(self.side_terminal.borrow().as_ref()?.child.clone());
        }
        Some(self.current_session()?.child)
    }

    fn active_directory(&self) -> Option<CString> {
        self.active_child()?.directory()
    }

    fn shell(self: &Rc<Self>, side: bool) -> (Panel, Panel, Option<Session>) {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let pane = Panel::new(Orientation::Vertical, 6);
        let label = Panel::new(Orientation::Horizontal, 6);
        let title = Label::new(Some(&tab_title(None, id)));
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        // Scrollable notebooks allocate the minimum width, which for an
        // ellipsized label defaults to just the ellipsis.
        title.set_width_chars(8);
        title.set_max_width_chars(16);
        title.set_xalign(0.);
        // Right-click and double-click include the icon and the gap
        // before the text. Keep the close button outside that target.
        let caption: Widget = if let Some(icon) = self.tab_icon {
            let book = if side { &self.side } else { &self.book };
            let row = Panel::new(Orientation::Horizontal, 6);
            row.pack_start(&icon.widget(book, &pane), false, false, 0);
            row.pack_start(&title, true, true, 0);
            row.upcast()
        } else {
            title.clone().upcast()
        };
        if self.vertical_tabs && !side {
            label.pack_start(&caption, true, true, 0);
        } else {
            label.add(&caption);
        }
        let status = Label::new(Some("Starting shell…"));
        status.set_no_show_all(true);
        status.show();
        status.set_ellipsize(gtk::pango::EllipsizeMode::End);
        status.connect_label_notify({
            let label = label.downgrade();
            move |s| {
                let text = s.text();
                s.set_visible(!text.starts_with('/'));
                s.set_tooltip_text(Some(&text));
                if let Some(label) = label.upgrade() {
                    label.set_tooltip_text(Some(&text));
                }
            }
        });
        finn_ui::style(&status, "caption");
        // Hiding the last close button should not resize the PTY or
        // reflow the foreground job when opening and closing tabs.
        if let Some(add) = self.book.action_widget(gtk::PackType::End) {
            let row = gtk::SizeGroup::new(gtk::SizeGroupMode::Vertical);
            row.add_widget(&title);
            row.add_widget(&add);
        }
        let name = Rc::new(TabTitle {
            label: title.clone(),
            caption,
            latest: RefCell::new(title.text().to_string()),
            custom: Cell::new(false),
        });
        let terminal = match start(&pane, &status, self, name.clone()) {
            Ok(session) => {
                let terminal = &session.widget;
                if let Some(Ok(api)) = VTE.get() {
                    if let Some(progress) = ProgressApi::load(&api.library) {
                        TabProgress::bind(terminal, &title, progress);
                    }
                }
                if terminal.find_property("window-title").is_some() {
                    terminal.connect_notify_local(Some("window-title"), move |w, _| {
                        let text = w.property::<Option<String>>("window-title");
                        name.update(tab_title(text.as_deref(), id));
                    });
                }
                let owner = Rc::downgrade(self);
                terminal.connect_focus_in_event(move |_, _| {
                    if let Some(tabs) = owner.upgrade() {
                        tabs.side_active.set(side);
                        tabs.find.close(false);
                    }
                    glib::Propagation::Proceed
                });
                Some(session)
            }
            Err(message) => {
                status.set_text("Unavailable");
                let error = Label::new(Some(&message));
                error.set_line_wrap(true);
                pane.add(&error);
                None
            }
        };
        pane.add(&status);
        (pane, label, terminal)
    }

    fn add(self: &Rc<Self>) {
        self.find.close(false);
        let (pane, label, terminal) = self.shell(false);
        let close = Button::with_label("×");
        close.set_tooltip_text(Some("Close tab (Ctrl+Shift+W)"));
        if let Some(control) = close.accessible() {
            control.set_name("Close tab");
            control.set_description("Ctrl+Shift+W");
        }
        close.set_no_show_all(true);
        label.add(&close);
        let book = Rc::downgrade(self);
        let child = pane.downgrade();
        close.connect_clicked(move |_| {
            if let (Some(tabs), Some(pane)) = (book.upgrade(), child.upgrade()) {
                if let Some(index) = tabs.book.page_num(&pane) {
                    tabs.close_tab(index);
                }
            }
        });

        self.tabs.borrow_mut().push(Tab {
            page: pane.clone().upcast(),
            terminal,
            close,
        });
        label.show_all();
        pane.show_all();
        let at = self.book.append_page(&pane, Some(&label));
        self.book.set_tab_reorderable(&pane, true);
        self.update_close_buttons();
        self.book.set_current_page(Some(at));
        self.focus();
    }

    fn toggle_split(self: &Rc<Self>) {
        self.find.close(false);
        // Like the Qt split, keep one independent shell across tab
        // switches and hide/show. Only start it on explicit request.
        if self.side.is_visible() {
            self.side.hide();
            // Paned applies shrink along its current axis. After a bottom
            // split, let the notebook narrow again on the next resize.
            self.pair.set_orientation(Orientation::Horizontal);
            self.pair.set_size_request(-1, -1);
            if self.side_ended.get() {
                self.side_terminal.take();
                self.side.remove_page(Some(0));
            }
            self.side_active.set(false);
            self.focus();
        } else {
            if self.side.n_pages() == 0 {
                let (pane, label, terminal) = self.shell(true);
                self.side_ended.set(terminal.is_none());
                self.hide.set_label(if terminal.is_some() {
                    "Hide Split"
                } else {
                    "Close Split"
                });
                if let Some(term) = terminal.as_ref() {
                    let owner = Rc::downgrade(self);
                    term.widget.connect_local("child-exited", false, move |_| {
                        if let Some(tabs) = owner.upgrade() {
                            tabs.side_ended.set(true);
                            tabs.hide.set_label("Close Split");
                        }
                        None
                    });
                }
                self.side_terminal.replace(terminal);
                label.show_all();
                pane.show_all();
                self.side.append_page(&pane, Some(&label));
            }
            self.side.show();
            self.arrange(self.pair.allocation(), true);
            // The VTE map handler grabs focus. The paned child is not
            // realized until allocation, so focusing it here could send
            // the shortcut's key release to an unrealized widget.
        }
        self.split.set_label(if self.side.n_pages() > 0 {
            "Show Split"
        } else {
            "Split"
        });
        self.update_split_button();
        if !self.side.is_visible() {
            // Update the width before GTK reports the new window minimum.
            self.arrange(self.pair.allocation(), false);
        }
    }

    fn update_split_button(&self) {
        self.split
            .set_visible(!self.side.is_visible() && self.pair.allocated_width() >= 480);
    }

    fn arrange(&self, rect: gtk::Allocation, reset: bool) {
        // Keep the 236 px rail from the FinnOS Terminal when both the
        // tabs and the grid fit. Moving the strip leaves the VTEs and
        // their foreground processes in the same notebook.
        let rail = tab_rail(self.vertical_tabs, self.side.is_visible(), rect.width());
        let changed = (rail > 0) != (self.book.tab_pos() == gtk::PositionType::Left);
        // Both the rail and Show Split can disappear on the next
        // allocation. Their width must not constrain that first resize.
        let shrink = rail > 0 || (!self.side.is_visible() && self.split.is_visible());
        let shrink_changed = self.pair.child_shrinks(&self.book) != shrink;
        if shrink_changed {
            self.pair.set_child_shrink(&self.book, shrink);
        }
        if changed {
            self.book.set_tab_pos(if rail > 0 {
                gtk::PositionType::Left
            } else {
                gtk::PositionType::Top
            });
            if let Some(strip) = self.book.action_widget(gtk::PackType::End) {
                strip.set_width_request(if rail > 0 { rail } else { -1 });
            }
        }
        if changed || shrink_changed {
            // GTK can coalesce a resize requested inside allocation.
            // Measure the tab strip again after moving it or hiding
            // Show Split, even when this was the last resize.
            let book = self.book.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(book) = book.upgrade() {
                    book.queue_resize();
                }
            });
        }
        if !self.side.is_visible() {
            let width = if shrink {
                self.book
                    .children()
                    .iter()
                    .map(|pane| pane.preferred_width().0)
                    .max()
                    .unwrap_or(-1)
            } else {
                -1
            };
            self.pair.set_size_request(width, -1);
            return;
        }
        // Reserve the rail before dividing the space between PTYs.
        let available = rect.width() - rail;
        let width = (self.book.preferred_width().0 - rail).max(self.side.preferred_width().0);
        let height = self
            .book
            .preferred_height()
            .0
            .max(self.side.preferred_height().0);
        self.pair.set_size_request(width, 2 * height + 1);
        let (axis, length, minimum) = if available >= 640.max(2 * width + 1) {
            (Orientation::Horizontal, available, width)
        } else {
            (Orientation::Vertical, rect.height(), height)
        };
        let offset = if axis == Orientation::Horizontal {
            rail
        } else {
            0
        };
        let balance = reset || changed || self.pair.orientation() != axis;
        if balance {
            // GTK scales an existing divider position relative to the
            // last allocation, which belongs to the other axis here.
            self.pair.set_orientation(axis);
            self.pair.set_position(-1);
        }
        let desired = if balance {
            // Read the side pane's original preference even on reveal.
            // Ordinary size changes keep the user's divider adjustment.
            let ratio = self
                .side_terminal
                .borrow()
                .as_ref()
                .map_or(0.5, |s| s.split_ratio);
            let inset = if axis == Orientation::Vertical {
                minimum
            } else {
                0
            };
            saved_divider(length, inset, ratio)
        } else {
            self.pair.position() - offset
        };
        let pos = offset
            + if length > minimum * 2 {
                desired.clamp(minimum, length - minimum - 1)
            } else {
                length / 2
            };
        if balance || self.pair.position() != pos {
            let pair = self.pair.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(pair) = pair.upgrade() {
                    pair.set_position(pos);
                }
            });
        }
    }

    // GtkPaned may keep the original terminal focused until the next
    // allocation. Don't send keys to that shell while the new terminal
    // is waiting to map. The map handler will focus it when it is ready.
    fn split_pending(&self) -> bool {
        self.side.is_visible()
            && self.book.is_mapped()
            && self
                .side_terminal
                .borrow()
                .as_ref()
                .is_some_and(|s| !s.widget.is_mapped())
    }

    fn focus_side(&self) {
        if let Some(session) = self.side_terminal.borrow().as_ref() {
            if session.widget.is_mapped() {
                session.widget.grab_focus();
            }
        } else {
            self.hide.grab_focus();
        }
    }

    fn update_close_buttons(&self) {
        let multiple = self.book.n_pages() > 1;
        for tab in self.tabs.borrow().iter() {
            tab.close.set_visible(multiple);
        }
    }

    fn ask_close_others(&self, keep: u32) {
        let count = self.book.n_pages();
        if count < 2 || keep >= count {
            return;
        }
        // Labels can change while the sheet is open. Use the visible
        // order for the message and page identities for confirmation.
        let Some(pages) = (0..count)
            .map(|i| self.book.nth_page(Some(i)))
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        let other = if count == 2 { "tab" } else { "tabs" };
        let split = if self.side.n_pages() > 0 {
            " The split stays open."
        } else {
            ""
        };
        self.ask(
            Confirmation::CloseOthers { keep, pages },
            &format!(
                "Keep tab {} and close {} other {other}.{split}",
                keep + 1,
                count - 1
            ),
        );
    }

    fn close_others(&self, keep: u32, pages: &[Widget]) {
        let count = self.book.n_pages();
        if count < 2
            || keep >= count
            || count as usize != pages.len()
            || pages
                .iter()
                .enumerate()
                .any(|(i, page)| self.book.page_num(page) != Some(i as u32))
        {
            return;
        }
        self.side_active.set(false);
        self.book.set_current_page(Some(keep));
        // Close from the end so indices below the removed page stay
        // valid. The split belongs to a different notebook.
        for i in (0..count).rev() {
            if i != keep {
                self.close_tab(i);
            }
        }
    }

    fn close_tab(&self, index: u32) {
        self.find.close(false);
        if self.book.n_pages() == 1 {
            if let Some(window) = self.book.toplevel().and_downcast::<gtk::Window>() {
                window.close();
            }
        } else if let Some(page) = self.book.nth_page(Some(index)) {
            self.tabs.borrow_mut().retain(|tab| tab.page != page);
            self.book.remove_page(Some(index));
            self.update_close_buttons();
            self.focus();
        }
    }

    fn focus(&self) {
        // A double-click on another tab can open Rename before the
        // switch-page idle callback runs. Let the sheet keep its focus.
        if self.confirm.is_visible() {
            return;
        }
        if let Some(session) = self.current_session() {
            if session.widget.is_mapped() {
                session.widget.grab_focus();
            }
        }
    }

    fn new_paste_ticket(&self) -> u64 {
        let next = self.paste_ticket.get().wrapping_add(1);
        self.paste_ticket.set(next);
        next
    }

    fn edit_title(&self, title: Rc<TabTitle>) {
        if self.confirm.is_visible() {
            return;
        }
        self.find.close(false);
        self.name.set_text(&title.label.text());
        self.ask(
            Confirmation::Rename(title),
            "Leave blank to use the shell title.",
        );
        self.name.grab_focus();
        self.name.select_region(0, -1);
    }

    fn outside_close(&self, at: (f64, f64)) -> bool {
        contains_root(&self.shade, at) == Some(true)
            && contains_root(&self.confirm, at) == Some(false)
    }

    fn size_close(&self, width: i32) {
        // The GTK content area already has 16 px side insets. Keep
        // the Qt sheet's 20 px clearance without resizing the PTYs.
        self.confirm.set_width_request((width - 8).clamp(1, 340));
    }

    fn ask(&self, action: Confirmation, message: &str) {
        self.new_paste_ticket();
        let editing = matches!(action, Confirmation::Rename(_));
        let summary =
            matches!(&action, Confirmation::Draft(draft) if draft.intent == draft::Intent::Summary);
        let (heading, label, style) = match action {
            Confirmation::Draft(_) if summary => (
                "Summarize selection?",
                "Send for Summary",
                "suggested-action",
            ),
            Confirmation::Draft(_) => ("FinnIntelligence", "Open Draft", "suggested-action"),
            Confirmation::Link(_) => ("Open this link?", "Open", "suggested-action"),
            Confirmation::CloseAll => ("Close Terminal?", "Close All", "destructive-action"),
            Confirmation::CloseOthers { .. } => {
                ("Close Other Tabs?", "Close Others", "destructive-action")
            }
            Confirmation::Paste(_) => ("Paste into Terminal?", "Paste", "suggested-action"),
            Confirmation::Rename(_) => ("Rename Tab", "Save", "suggested-action"),
        };
        self.name.set_visible(editing);
        if !editing {
            self.name.set_text("");
        }
        let preview = match &action {
            Confirmation::Link(link) => Some(link.url.as_str()),
            Confirmation::Draft(draft) => Some(draft.text.as_str()),
            _ => None,
        };
        self.message.set_visible(preview.is_none() || summary);
        // Leave room for the sending notice even in a compact window.
        self.confirm.set_spacing(if summary { 6 } else { 12 });
        self.preview
            .set_size_request(270, if summary { 44 } else { 62 });
        // Wrapping should never add hyphens to a URL or a draft.
        if let Some(text) = preview.filter(|_| gtk::pango::version() >= 14400) {
            self.address.set_markup(&format!(
                r#"<span insert_hyphens="false">{}</span>"#,
                glib::markup_escape_text(text)
            ));
        } else {
            self.address.set_text(preview.unwrap_or_default());
        }
        self.preview.set_visible(preview.is_some());
        self.preview.vadjustment().set_value(0.);
        let closing = matches!(
            action,
            Confirmation::CloseAll | Confirmation::CloseOthers { .. }
        );
        self.shade_press.set(None);
        self.shade.set_visible(closing);
        if closing {
            self.size_close(self.pair.allocated_width());
        } else {
            self.confirm.set_width_request(-1);
        }
        self.heading.set_xalign(if closing { 0. } else { 0.5 });
        self.message.set_xalign(if closing { 0. } else { 0.5 });
        self.message.set_margin_bottom(if closing { 12 } else { 0 });
        if closing {
            self.heading
                .set_markup(&format!("<b>{}</b>", glib::markup_escape_text(heading)));
        } else {
            self.heading.set_text(heading);
        }
        self.message.set_text(message);
        self.accept_label.set_text(label);
        for class in ["suggested-action", "destructive-action"] {
            self.accept.style_context().remove_class(class);
        }
        finn_ui::style(&self.accept, style);
        self.pending.replace(Some(action));
        self.pair.set_sensitive(false);
        self.confirm.show();
        if !editing {
            self.cancel.grab_focus();
        }
    }

    fn dismiss_confirmation(&self) {
        self.pending.take();
        self.shade_press.set(None);
        self.shade.hide();
        self.confirm.hide();
        self.address.set_text("");
        self.name.set_text("");
        self.pair.set_sensitive(true);
        self.restore_focus();
    }

    fn accept_confirmation(&self) {
        let action = self.pending.take();
        match action {
            Some(Confirmation::Draft(draft)) => {
                self.dismiss_confirmation();
                draft.launch();
            }
            Some(Confirmation::Link(link)) => {
                self.dismiss_confirmation();
                link.launch();
            }
            Some(Confirmation::Rename(title)) => {
                title.rename(&self.name.text());
                self.dismiss_confirmation();
            }
            Some(Confirmation::Paste(paste)) => {
                self.dismiss_confirmation();
                paste.deliver();
            }
            Some(Confirmation::CloseOthers { keep, pages }) => {
                self.close_others(keep, &pages);
                self.dismiss_confirmation();
            }
            Some(Confirmation::CloseAll) => {
                if let Some(window) = self.book.toplevel().and_downcast::<gtk::Window>() {
                    self.force_close.set(true);
                    window.close();
                }
            }
            None => {}
        }
    }

    fn restore_focus(&self) {
        if self.side_active.get() && self.side.is_visible() {
            self.focus_side();
        } else {
            self.focus();
        }
    }

    fn request_close(&self) -> glib::Propagation {
        self.new_paste_ticket();
        self.pending.take();
        self.find.close(false);
        self.dismiss_menu();
        let count = self.book.n_pages() + self.side.n_pages();
        if self.force_close.get() || count <= 1 {
            return glib::Propagation::Proceed;
        }
        let suffix = if self.side.n_pages() > 0 && !self.side.is_visible() {
            ", including the hidden split"
        } else {
            ""
        };
        self.ask(
            Confirmation::CloseAll,
            &format!("{count} terminal sessions will be closed{suffix}."),
        );
        glib::Propagation::Stop
    }

    fn key(
        self: &Rc<Self>,
        key: gtk::gdk::keys::Key,
        mods: gtk::gdk::ModifierType,
        code: u16,
    ) -> glib::Propagation {
        use gtk::gdk::{keys::constants as k, ModifierType as Mod};
        // Ignore repeats before invalidating a pending clipboard read.
        // Only a new key press should cancel it or start another paste.
        if self.held.get() == Some(code) || self.split_pending() {
            return glib::Propagation::Stop;
        }
        self.new_paste_ticket();
        if let Some(rows) = self.menu_view.child().and_downcast::<Panel>() {
            return navigate_menu(self, &rows, key, mods, code);
        }
        if self.confirm.is_visible() {
            // Keep focus in the sheet. Only the name field receives text.
            // Every other confirmation starts on Cancel.
            match key {
                k::Escape => {
                    self.held.set(Some(code));
                    self.dismiss_confirmation();
                }
                k::Tab | k::ISO_Left_Tab if mods.is_empty() || mods == Mod::SHIFT_MASK => {
                    let buttons: [&Widget; 3] = [
                        self.name.upcast_ref(),
                        self.cancel.upcast_ref(),
                        self.accept.upcast_ref(),
                    ];
                    let controls = if WidgetExt::is_visible(&self.name) {
                        &buttons[..]
                    } else {
                        &buttons[1..]
                    };
                    let current = controls.iter().position(|w| w.has_focus()).unwrap_or(0);
                    let step = if mods == Mod::SHIFT_MASK {
                        controls.len() - 1
                    } else {
                        1
                    };
                    controls[(current + step) % controls.len()].grab_focus();
                }
                k::Down | k::Up | k::Page_Down | k::Page_Up | k::Home | k::End
                    if self.preview.is_visible() && mods.is_empty() =>
                {
                    let scroll = self.preview.vadjustment();
                    let page = scroll.page_size();
                    let top = scroll.value();
                    scroll.set_value(match key {
                        k::Down => top + scroll.step_increment(),
                        k::Up => top - scroll.step_increment(),
                        k::Page_Down => top + page,
                        k::Page_Up => top - page,
                        k::Home => scroll.lower(),
                        _ => scroll.upper() - page,
                    });
                }
                _ if self.name.has_focus() => return glib::Propagation::Proceed,
                k::Return | k::KP_Enter | k::space if mods.is_empty() => {
                    self.held.set(Some(code));
                    if self.accept.has_focus() {
                        self.accept_confirmation();
                    } else {
                        self.dismiss_confirmation();
                    }
                }
                _ => {}
            }
            return glib::Propagation::Stop;
        }
        let both = Mod::CONTROL_MASK | Mod::SHIFT_MASK;
        if self.find.panel.is_visible() {
            match key {
                k::Escape => {
                    self.held.set(Some(code));
                    self.find.close(true);
                }
                k::F | k::f if mods == both => {
                    self.find.field.grab_focus();
                    self.find.field.select_region(0, -1);
                }
                k::Return | k::KP_Enter
                    if self.find.field.has_focus()
                        && (mods.is_empty() || mods == Mod::SHIFT_MASK) =>
                {
                    self.find.step(mods == Mod::SHIFT_MASK);
                }
                _ => return glib::Propagation::Proceed,
            }
            return glib::Propagation::Stop;
        }
        if matches!(key, k::T | k::t | k::W | k::w | k::D | k::d) && mods == both {
            self.held.set(Some(code));
        }
        match key {
            k::T | k::t if mods == both => self.add(),
            k::D | k::d if mods == both => self.toggle_split(),
            k::W | k::w if mods == both => {
                if self.side_active.get() && self.side.is_visible() {
                    self.toggle_split();
                } else if let Some(index) = self.book.current_page() {
                    self.close_tab(index);
                }
            }
            k::Tab | k::ISO_Left_Tab | k::Page_Up | k::Page_Down => {
                let Some(next) = self
                    .book
                    .current_page()
                    .and_then(|current| tab_target(key, mods, current, self.book.n_pages()))
                else {
                    return glib::Propagation::Proceed;
                };
                self.book.set_current_page(Some(next));
                self.focus();
            }
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }
}

// The review compositor exposes xdg_wm_base but lacks popup roles.
// GTK implements even a short tooltip as a separate xdg_popup. Keep
// those hints inside this Terminal window on that compositor only.
mod hints {
    use super::*;

    fn limited(display: &gtk::gdk::Display) -> bool {
        if display.type_().name() != "GdkWaylandDisplay" {
            return false;
        }
        // GTK's Wayland backend exposes the globals of the same connection.
        // The pair below identifies the minimal FinnOS review environment.
        // Wayland does not advertise xdg_popup as a separate global.
        type Query = unsafe extern "C" fn(*mut gtk::gdk::ffi::GdkDisplay, *const c_char) -> c_int;
        let process = libloading::os::unix::Library::this();
        // The runtime type above is the Wayland subtype required by
        // gdk_wayland_display_query_registry. GDK borrows both arguments.
        unsafe {
            let Ok(has) = process.get::<Query>(b"gdk_wayland_display_query_registry\0") else {
                return false;
            };
            has(display.as_ptr(), c"finn_desktop_v1".as_ptr()) != 0
                && has(display.as_ptr(), c"wl_subcompositor".as_ptr()) == 0
        }
    }

    // Moving to the window edge can leave GTK querying the
    // previous widget for one event. Check the seat's current position
    // before keeping a hint over a control the pointer already left.
    fn stale(window: &gtk::Window, x: i32, y: i32) -> bool {
        let device = WidgetExt::display(window)
            .default_seat()
            .and_then(|s| s.pointer());
        let (Some(surface), Some(device)) = (window.window(), device) else {
            return false;
        };
        let (_, px, py, _) = surface.device_position(&device);
        // Allow for rounding at fractional coordinates.
        x.abs_diff(px) > 1 || y.abs_diff(py) > 1
    }

    fn position(
        (x, y, width, height): (i32, i32, i32, i32),
        (room_w, room_h): (i32, i32),
        (w, h): (i32, i32),
    ) -> (i32, i32) {
        let left = x + (width - w) / 2;
        let below = y + height + 6;
        let top = if below + h <= room_h {
            below
        } else {
            y - h - 6
        };
        (left.min(room_w - w - 4).max(4), top.max(4))
    }

    #[test]
    fn hints_fit_below_the_header_and_above_the_bottom_edge() {
        let room = (320, 220);
        let hint = (94, 28);
        assert_eq!(position((300, -48, 28, 28), room, hint), (222, 4));
        assert_eq!(position((0, 10, 30, 36), room, hint), (4, 52));
        assert_eq!(position((80, 188, 64, 28), room, hint), (65, 154));
        assert_eq!(position((1, 1, 20, 20), (45, 10), hint), (4, 4));
    }

    struct Hints {
        label: Label,
        delay: Cell<Option<glib::SourceId>>,
        source: glib::WeakRef<Widget>,
        candidate: glib::WeakRef<Widget>,
        pointer: Cell<Option<(i32, i32)>>,
    }

    impl Hints {
        fn hide(&self) {
            if let Some(delay) = self.delay.take() {
                delay.remove();
            }
            self.source.set(None);
            self.candidate.set(None);
            self.label.hide();
        }

        fn request(self: &Rc<Self>, control: &Widget) {
            if self.source.upgrade().as_ref() == Some(control) {
                return;
            }
            self.hide();
            self.source.set(Some(control));
            let hints = self.clone();
            self.delay.set(Some(glib::timeout_add_local_once(
                std::time::Duration::from_millis(500),
                move || {
                    hints.delay.take();
                    hints.show();
                },
            )));
        }

        fn show(&self) {
            let Some(control) = self.source.upgrade().filter(|w| w.is_mapped()) else {
                return;
            };
            let (Some(layer), Some(text)) = (self.label.parent(), control.tooltip_text()) else {
                return;
            };
            let Some((x, y)) = control.translate_coordinates(&layer, 0, 0) else {
                return;
            };
            self.label.set_text(&text);
            self.label.set_margin_start(0);
            self.label.set_margin_top(0);
            self.label.show();
            let (_, size) = self.label.preferred_size();
            let (left, top) = position(
                (x, y, control.allocated_width(), control.allocated_height()),
                (layer.allocated_width(), layer.allocated_height()),
                (size.width, size.height),
            );
            self.label.set_margin_start(left);
            self.label.set_margin_top(top);
        }

        fn watch(self: &Rc<Self>, widget: &Widget) {
            // Keep the tooltip property for assistive technology and
            // for changing labels such as the shell title.
            if widget.has_tooltip() || widget.is::<Label>() || widget.is::<Panel>() {
                let hints = self.clone();
                widget.connect_query_tooltip(move |w, _, _, _, _| {
                    w.stop_signal_emission_by_name("query-tooltip");
                    if hints.candidate.upgrade().is_none() && w.tooltip_text().is_some() {
                        hints.candidate.set(Some(w));
                    }
                    false
                });
                // Buttons can consume the press before the window sees it.
                let hints = self.clone();
                widget.connect_button_press_event(move |_, _| {
                    hints.hide();
                    glib::Propagation::Proceed
                });
                let hints = self.clone();
                widget.connect_unmap(move |w| {
                    if hints.source.upgrade().as_ref() == Some(w) {
                        hints.hide();
                    }
                });
            }
            if let Some(container) = widget.downcast_ref::<gtk::Container>() {
                container.forall(|child| self.watch(child));
            }
        }
    }

    pub(super) fn install(
        window: &gtk::Window,
        overlay: &gtk::Overlay,
        books: [&gtk::Notebook; 2],
    ) {
        if !limited(&WidgetExt::display(window)) {
            return;
        }
        let label = Label::new(None);
        label.set_halign(gtk::Align::Start);
        label.set_valign(gtk::Align::Start);
        label.set_max_width_chars(32);
        label.set_line_wrap(true);
        label.set_line_wrap_mode(gtk::pango::WrapMode::WordChar);
        label.set_lines(6);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_no_show_all(true);
        finn_ui::style(&label, "card");
        let size = gtk::CssProvider::new();
        if size
            .load_from_data(b"label.card { min-height: 0; padding: 4px 8px; }")
            .is_ok()
        {
            label
                .style_context()
                .add_provider(&size, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }
        let hints = Rc::new(Hints {
            label,
            delay: Cell::new(None),
            source: glib::WeakRef::new(),
            candidate: glib::WeakRef::new(),
            pointer: Cell::new(None),
        });
        hints.watch(window.upcast_ref());
        overlay.add_overlay(&hints.label);
        overlay.set_overlay_pass_through(&hints.label, true);
        // GTK queries the deepest widget first and works up to the window.
        // A tab's close button wins over its parent label. A query over
        // empty space dismisses the previous hint, including windowless labels.
        window.set_has_tooltip(true);
        let current = hints.clone();
        window.connect_query_tooltip(move |window, x, y, keyboard, _| {
            let target = current.candidate.upgrade();
            current.candidate.set(None);
            if !keyboard && target.is_some() && stale(window, x, y) {
                current.pointer.set(None);
                current.hide();
                return false;
            }
            // Tab creation can cause a second query at the same position
            // after a click. Wait for movement before showing it again.
            if keyboard || current.pointer.replace(Some((x, y))) != Some((x, y)) {
                if let Some(w) = target {
                    current.request(&w);
                } else {
                    current.hide();
                }
            }
            false
        });
        for book in books {
            let hints = hints.clone();
            book.connect_page_added(move |book, page, _| {
                hints.watch(page);
                if let Some(tab) = book.tab_label(page) {
                    hints.watch(&tab);
                }
            });
        }
        window.connect_event(move |_, event| {
            use gtk::gdk::EventType;
            if event.event_type() == EventType::LeaveNotify {
                hints.pointer.set(None);
            }
            if matches!(
                event.event_type(),
                EventType::ButtonPress
                    | EventType::KeyPress
                    | EventType::Scroll
                    | EventType::FocusChange
                    | EventType::LeaveNotify
            ) {
                hints.hide();
            }
            glib::Propagation::Proceed
        });
    }
}

// Window-wide status. Only the active shell contributes its lifetime
// and exit status. Never interpret arbitrary PTY output as system data.
mod status_bar {
    use super::*;
    use gtk::{gio, pango};
    use std::time::{Duration, Instant};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct Fields {
        pub cpu: bool,
        pub ram: bool,
        pub disk: bool,
        pub gpu: bool,
        pub clock: bool,
        pub load: bool,
        pub cmd: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Cpu {
        total: u64,
        idle: u64,
    }

    impl Cpu {
        fn parse(text: &str) -> Option<Self> {
            let mut fields = text.lines().next()?.split_whitespace();
            if fields.next()? != "cpu" {
                return None;
            }
            // Guest ticks already count toward user and nice.
            let mut total = 0u64;
            let mut idle = None;
            for (i, field) in fields.take(8).enumerate() {
                let ticks = field.parse().ok()?;
                total = total.checked_add(ticks)?;
                match i {
                    3 => idle = Some(ticks),
                    4 => idle = Some(idle?.checked_add(ticks)?),
                    _ => {}
                }
            }
            Some(Self { total, idle: idle? })
        }

        fn usage(self, previous: Self) -> Option<f64> {
            percent_used(
                self.total.checked_sub(previous.total)?,
                self.idle.checked_sub(previous.idle)?,
            )
        }
    }

    fn percent_used(total: u64, free: u64) -> Option<f64> {
        if total == 0 {
            return None;
        }
        let used = total.checked_sub(free)?;
        Some(used as f64 * 100. / total as f64)
    }

    fn memory(text: &str) -> Option<(u64, u64)> {
        let kib = |key: &str| {
            let mut fields = text
                .lines()
                .find_map(|s| s.strip_prefix(key))?
                .split_whitespace();
            let value = fields.next()?.parse::<u64>().ok()?;
            (fields.next()? == "kB").then_some(value)
        };
        let total = kib("MemTotal:")?;
        let used = total.checked_sub(kib("MemAvailable:")?)?;
        (total != 0).then_some((used, total))
    }

    fn disk() -> Option<f64> {
        let root = gio::File::for_path("/");
        let info = root
            .query_filesystem_info("filesystem::size,filesystem::free", gio::Cancellable::NONE)
            .ok()?;
        let bytes = |name| {
            info.has_attribute(name)
                .then(|| info.attribute_uint64(name))
        };
        percent_used(bytes("filesystem::size")?, bytes("filesystem::free")?)
    }

    fn gpu_busy(text: &str) -> Option<f64> {
        text.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| (0.0..=100.).contains(v))
    }

    fn one_minute(text: &str) -> Option<f64> {
        text.split_whitespace()
            .next()?
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.)
    }

    #[derive(Default)]
    struct Sample {
        cpu: Option<Cpu>,
        ram: Option<(u64, u64)>,
        disk: Option<f64>,
        gpu: Option<f64>,
        load: Option<f64>,
    }

    impl Fields {
        fn sample(self) -> Sample {
            use std::io::Read;
            fn read(path: &str) -> Option<String> {
                let mut text = String::new();
                File::open(path)
                    .ok()?
                    .take(4096)
                    .read_to_string(&mut text)
                    .ok()?;
                Some(text)
            }
            let mut s = Sample::default();
            if self.cpu {
                s.cpu = read("/proc/stat").as_deref().and_then(Cpu::parse);
            }
            if self.ram {
                s.ram = read("/proc/meminfo").as_deref().and_then(memory);
            }
            if self.disk {
                s.disk = disk();
            }
            if self.gpu {
                s.gpu = (0..=1).find_map(|card| {
                    let path = format!("/sys/class/drm/card{card}/device/gpu_busy_percent");
                    gpu_busy(&read(&path)?)
                });
            }
            if self.load {
                s.load = read("/proc/loadavg").as_deref().and_then(one_minute);
            }
            s
        }
    }

    #[test]
    fn status_bar_cpu_requires_two_valid_samples() {
        let a = Cpu::parse("cpu 20 0 0 80 0 0 0 0 5 0\ncpu0 4 1 3 0").unwrap();
        let b = Cpu::parse("cpu 30 0 2 83 1 0 0 0 11 0").unwrap();
        assert_eq!(
            a,
            Cpu {
                total: 100,
                idle: 80
            }
        );
        assert_eq!(b.usage(a), Some(75.));
        assert_eq!(a.usage(b), None);
        assert_eq!(a.usage(a), None);
        for bad in [
            "cpu0 1 2 3 4",
            "cpu 1 2 3",
            "cpu 4 3 2 ?",
            "cpu 0 0 1 18446744073709551615",
        ] {
            assert!(Cpu::parse(bad).is_none());
        }
    }

    #[test]
    fn status_bar_memory_and_disk_use_available_capacity() {
        assert_eq!(
            memory("MemTotal: 1024 kB\nMemFree: 1 kB\nMemAvailable: 256 kB"),
            Some((768, 1024))
        );
        for bad in [
            "",
            "MemTotal: 8 kB",
            "MemTotal: 8 kB\nMemAvailable: 10 kB",
            "MemTotal: 0 kB\nMemAvailable: 0 kB",
            "MemTotal: 2 MB\nMemAvailable: 1 kB",
        ] {
            assert_eq!(memory(bad), None);
        }
        assert_eq!(percent_used(1024, 256), Some(75.));
        assert_eq!(percent_used(100, 0), Some(100.));
        assert_eq!(percent_used(0, 0), None);
        assert_eq!(percent_used(49, 50), None);
    }

    #[test]
    fn status_bar_rejects_malformed_gpu_and_load_samples() {
        assert_eq!(one_minute("1.25 1.50 2.00 1/30 203"), Some(1.25));
        assert_eq!(one_minute("121 99 80"), Some(121.));
        assert_eq!(gpu_busy("100\n"), Some(100.));
        assert_eq!(gpu_busy("0"), Some(0.));
        assert_eq!(gpu_busy("101"), None);
        for invalid in ["", "NaN", "inf", "-1", "97%", "missing"] {
            assert!(one_minute(invalid).is_none() && gpu_busy(invalid).is_none());
        }
    }

    fn pct(v: Option<f64>) -> String {
        v.map_or_else(|| "n/a".into(), |n| format!("{n:.0}%"))
    }

    impl Fields {
        fn resources(self, sample: &Sample) -> String {
            let mut parts = Vec::new();
            if self.ram {
                const GIB: f64 = 1024. * 1024.;
                let value = sample.ram.map_or_else(
                    || "n/a".into(),
                    |(used, total)| {
                        format!("{:.1}/{:.1} GiB", used as f64 / GIB, total as f64 / GIB)
                    },
                );
                parts.push(format!("RAM {value}"));
            }
            if self.disk {
                parts.push(format!("DISK {}", pct(sample.disk)));
            }
            if self.gpu {
                parts.push(format!("GPU {}", pct(sample.gpu)));
            }
            parts.join("  ")
        }
    }

    fn shell(child: &Child, now: Instant) -> String {
        use std::os::unix::process::ExitStatusExt;
        if let Some(status) = child.outcome.get() {
            if let Some(code) = status.code() {
                return format!("Exit {code}");
            }
            if let Some(signal) = status.signal() {
                return format!("Signal {signal}");
            }
        }
        match child.since.get() {
            Some(start) if !child.exited.get() => {
                format!("Shell {} s", now.saturating_duration_since(start).as_secs())
            }
            _ => "Shell n/a".into(),
        }
    }

    #[test]
    fn status_bar_respects_individual_metrics_and_unavailable_data() {
        let mut fields = Fields {
            ram: true,
            gpu: true,
            ..Fields::default()
        };
        let mut s = Sample::default();
        assert_eq!(fields.resources(&s), "RAM n/a  GPU n/a");
        s.ram = Some((3 << 19, 4 << 20));
        s.disk = Some(85.4);
        s.gpu = Some(0.);
        assert_eq!(fields.resources(&s), "RAM 1.5/4.0 GiB  GPU 0%");
        fields.gpu = false;
        fields.disk = true;
        assert_eq!(fields.resources(&s), "RAM 1.5/4.0 GiB  DISK 85%");
        assert!(Fields::default().resources(&s).is_empty());
    }

    #[test]
    fn status_bar_reports_the_shell_without_assuming_a_successful_command() {
        use std::os::unix::process::ExitStatusExt;
        let start = Instant::now();
        let child = Child::default();
        assert_eq!(shell(&child, start), "Shell n/a");
        child.since.set(Some(start));
        assert_eq!(
            shell(&child, start + Duration::from_millis(2100)),
            "Shell 2 s"
        );
        child.ended();
        assert_eq!(shell(&child, start), "Shell n/a");
        for (raw, expected) in [(0, "Exit 0"), (7 << 8, "Exit 7"), (15, "Signal 15")] {
            child
                .outcome
                .set(Some(std::process::ExitStatus::from_raw(raw)));
            assert_eq!(shell(&child, start), expected);
        }
    }

    // Keep units and numbers together. Drop trailing fields before
    // abbreviating the first one. The full reading stays on the label.
    fn fit(text: &str, short: &str, room: i32, width: impl Fn(&str) -> i32) -> String {
        if width(text) <= room {
            return text.to_owned();
        }
        let mut prefix = text;
        while let Some((head, _)) = prefix.rsplit_once("  ") {
            let candidate = format!("{head}…");
            if width(&candidate) <= room {
                return candidate;
            }
            prefix = head;
        }
        if !short.is_empty() && width(short) <= room {
            short.to_owned()
        } else {
            "…".to_owned()
        }
    }

    #[test]
    fn status_bar_narrow_readings_keep_complete_numbers() {
        let width = |s: &str| s.chars().count() as i32;
        let full = "RAM 1.5/4.0 GiB  DISK 90%  GPU n/a";
        let compact = "RAM 38%…";
        assert_eq!(fit(full, compact, width(full), width), full);
        assert_eq!(fit(full, compact, 28, width), "RAM 1.5/4.0 GiB  DISK 90%…");
        assert_eq!(fit(full, compact, 17, width), "RAM 1.5/4.0 GiB…");
        assert_eq!(fit(full, compact, 9, width), compact);
        assert_eq!(fit(full, compact, 4, width), "…");
        assert_eq!(fit("Exit 17  Load 2.75", "", 8, width), "Exit 17…");
        assert_eq!(fit("Shell 3 s", "", 9, width), "Shell 3 s");
    }

    pub(super) struct Bar {
        fields: Fields,
        cpu: Label,
        meter: gtk::ProgressBar,
        resources: Label,
        activity: Label,
        clock: Label,
    }

    impl Bar {
        pub(super) fn attach(parent: &Panel, fields: Fields, family: &str) -> Self {
            let row = Panel::new(Orientation::Horizontal, 14);
            row.set_height_request(28);
            row.set_margin_start(14);
            row.set_margin_end(14);
            row.connect_draw(|w, cr| {
                let ink = w.style_context().color(gtk::StateFlags::NORMAL);
                cr.set_source_rgba(ink.red(), ink.green(), ink.blue(), 0.14);
                cr.rectangle(0., 0., f64::from(w.allocated_width()), 1.);
                let _ = cr.fill();
                glib::Propagation::Proceed
            });
            let label = |right: bool| {
                let l = Label::new(None);
                let mut font = pango::FontDescription::new();
                font.set_family(family);
                font.set_absolute_size(11. * f64::from(pango::SCALE));
                let attrs = pango::AttrList::new();
                attrs.insert(pango::AttrFontDesc::new(&font));
                l.set_attributes(Some(&attrs));
                l.set_single_line_mode(true);
                l.set_xalign(if right { 1. } else { 0. });
                l
            };
            let cpu = label(false);
            let meter = gtk::ProgressBar::new();
            if fields.cpu {
                cpu.set_text("CPU n/a");
                cpu.set_width_chars(8);
                let group = Panel::new(Orientation::Horizontal, 5);
                group.add(&cpu);
                meter.set_valign(gtk::Align::Center);
                if let Some(a) = meter.accessible() {
                    a.set_name("CPU usage");
                }
                let css = gtk::CssProvider::new();
                css.load_from_data(b"progressbar.horizontal trough { min-width:38px; min-height:4px; } progressbar.horizontal progress { min-height:4px; }").expect("CPU meter style");
                meter
                    .style_context()
                    .add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
                group.add(&meter);
                row.add(&group);
            }
            let resources = label(false);
            resources.set_ellipsize(pango::EllipsizeMode::End);
            if fields.ram || fields.disk || fields.gpu {
                row.pack_start(&resources, true, true, 0);
            }
            let clock = label(true);
            if fields.clock {
                clock.set_text("--:--");
                row.pack_end(&clock, false, false, 0);
            }
            let activity = label(true);
            activity.set_ellipsize(pango::EllipsizeMode::End);
            if fields.cmd || fields.load {
                row.pack_end(&activity, true, true, 0);
            }
            parent.pack_end(&row, false, false, 0);
            Self {
                fields,
                cpu,
                meter,
                resources,
                activity,
                clock,
            }
        }

        fn update(&self, tabs: &Tabs, s: Sample, previous: Option<Cpu>) {
            let fields = self.fields;
            if fields.cpu {
                let busy = previous.and_then(|old| s.cpu?.usage(old));
                self.cpu.set_text(&format!("CPU {}", pct(busy)));
                self.meter.set_fraction(busy.unwrap_or(0.) / 100.);
            }
            let mut activity = Vec::new();
            if fields.cmd {
                let value = tabs.active_child().map(|c| shell(&c, Instant::now()));
                activity.push(value.unwrap_or_else(|| "Shell n/a".into()));
            }
            if fields.load {
                let load = s.load.map_or_else(|| "n/a".into(), |v| format!("{v:.2}"));
                activity.push(format!("Load {load}"));
            }
            let resources = fields.resources(&s);
            let activity = activity.join("  ");
            self.readings(&resources, &activity, s.ram);
            if fields.clock {
                let time = glib::DateTime::now_local().and_then(|t| t.format("%H:%M"));
                self.clock.set_text(time.as_deref().unwrap_or("--:--"));
            }
        }

        fn readings(&self, left: &str, right: &str, ram: Option<(u64, u64)>) {
            if left.is_empty() && right.is_empty() {
                return;
            }
            let layout = pango::Layout::new(&self.activity.pango_context());
            layout.set_attributes(self.activity.attributes().as_ref());
            let width = |s: &str| {
                layout.set_text(s);
                layout.pixel_size().0
            };
            let room: i32 = [&self.resources, &self.activity]
                .iter()
                .filter(|l| l.is_visible())
                .map(|l| l.allocated_width())
                .sum();
            let mut right_room = room - width(left).min(room / 2);
            if !right.is_empty() && width(right) > right_room {
                let first = right
                    .split_once("  ")
                    .map_or_else(|| right.to_owned(), |(s, _)| format!("{s}…"));
                right_room = right_room.max(width(&first).min(room - width("…")));
            }
            let status = fit(right, "", right_room, width);
            let short = ram
                .map(|(used, total)| format!("RAM {:.0}%…", used as f64 * 100. / total as f64))
                .unwrap_or_default();
            let values = fit(left, &short, room - width(&status), width);
            for (label, text, full) in [
                (&self.resources, values, left),
                (&self.activity, status, right),
            ] {
                if label.text() != text {
                    label.set_text(&text);
                }
                if !full.is_empty() && label.tooltip_text().as_deref() != Some(full) {
                    label.set_tooltip_text(Some(full));
                    if let Some(a) = label.accessible() {
                        a.set_description(full);
                    }
                }
            }
        }

        pub(super) fn watch(self, tabs: &Rc<Tabs>) {
            let owner = Rc::downgrade(tabs);
            let fields = self.fields;
            // At most one sample in flight. Never hold a tab or the
            // window across a wait, or block GTK on driver reads.
            glib::MainContext::default().spawn_local(async move {
                let mut previous = None;
                while let Some(visible) = owner.upgrade().map(|t| t.book.is_mapped()) {
                    if visible {
                        let sample =
                            if fields.cpu || fields.ram || fields.disk || fields.gpu || fields.load
                            {
                                gio::spawn_blocking(move || fields.sample())
                                    .await
                                    .unwrap_or_default()
                            } else {
                                Sample::default()
                            };
                        let cpu = sample.cpu;
                        let Some(tabs) = owner.upgrade() else {
                            break;
                        };
                        if tabs.book.is_mapped() {
                            self.update(&tabs, sample, previous);
                        }
                        previous = cpu;
                    } else {
                        previous = None;
                    }
                    glib::timeout_future(Duration::from_secs(1)).await;
                }
            });
        }
    }
}

fn sessions() -> (Panel, Rc<Tabs>) {
    let root = Panel::new(Orientation::Vertical, 0);
    let overlay = gtk::Overlay::new();
    root.pack_start(&overlay, true, true, 0);
    let book = gtk::Notebook::new();
    book.set_scrollable(true);
    book.set_show_border(false);
    let add = Button::with_label("+");
    add.set_tooltip_text(Some("New tab (Ctrl+Shift+T)"));
    if let Some(control) = add.accessible() {
        control.set_name("New tab");
        control.set_description("Ctrl+Shift+T");
    }
    // GTK 3 can omit the action widget and close buttons from the
    // notebook's accessible children. Keep both shortcuts discoverable.
    if let Some(tabs) = book.accessible() {
        tabs.set_name("Terminal tabs");
        tabs.set_description("New tab (Ctrl+Shift+T). Close tab (Ctrl+Shift+W).");
    }
    let strip = Panel::new(Orientation::Horizontal, 6);
    let split = Button::with_label("Split");
    split.set_tooltip_text(Some("Split pane (Ctrl+Shift+D)"));
    split.set_no_show_all(true);
    strip.add(&split);
    strip.add(&add);
    book.set_action_widget(&strip, gtk::PackType::End);
    strip.show_all();
    let side = gtk::Notebook::new();
    if let Some(tabs) = side.accessible() {
        tabs.set_name("Split pane");
        tabs.set_description("Toggle split pane (Ctrl+Shift+D)");
    }
    side.set_no_show_all(true);
    side.set_show_border(false);
    let hide = Button::with_label("Hide Split");
    hide.set_tooltip_text(Some("Toggle split pane (Ctrl+Shift+D)"));
    side.set_action_widget(&hide, gtk::PackType::End);
    hide.show();
    let pair = gtk::Paned::new(Orientation::Horizontal);
    pair.pack1(&book, true, false);
    pair.pack2(&side, true, true);
    let preferences::Window {
        zoom,
        status_bar,
        font,
        vertical_tabs,
        tab_icon,
        padding,
    } = preferences::window(&book.pango_context());
    let bar = if let Some(fields) = status_bar {
        let content = Panel::new(Orientation::Vertical, 0);
        content.pack_start(&pair, true, true, 0);
        let bar = status_bar::Bar::attach(&content, fields, &font.family);
        overlay.add(&content);
        Some(bar)
    } else {
        overlay.add(&pair);
        None
    };
    let find = FindBar::new(&overlay);
    let menu = gtk::EventBox::new();
    menu.set_visible_window(false);
    let menu_scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    menu_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    menu_scroll.set_halign(gtk::Align::Start);
    menu_scroll.set_valign(gtk::Align::Start);
    let menu_view = gtk::Viewport::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    menu_view.set_shadow_type(gtk::ShadowType::None);
    menu_scroll.add(&menu_view);
    menu.add(&menu_scroll);
    menu_scroll.show_all();
    menu.set_no_show_all(true);
    overlay.add_overlay(&menu);

    // TerminalApp.qml dims the content by 36% while confirming Close
    // All. Keep the sheet above the shade, in the same Wayland surface.
    let shade = gtk::EventBox::new();
    shade.set_visible_window(false);
    shade.set_no_show_all(true);
    shade.add_events(
        gtk::gdk::EventMask::BUTTON_PRESS_MASK | gtk::gdk::EventMask::BUTTON_RELEASE_MASK,
    );
    shade.connect_draw(|_, cr| {
        cr.set_source_rgba(0., 0., 0., 0.36);
        let _ = cr.paint();
        glib::Propagation::Proceed
    });
    overlay.add_overlay(&shade);

    let confirm = Panel::new(Orientation::Vertical, 12);
    confirm.set_halign(gtk::Align::Center);
    confirm.set_valign(gtk::Align::Center);
    finn_ui::style(&confirm, "card");
    let heading = Label::new(None);
    finn_ui::style(&heading, "heading");
    confirm.add(&heading);
    let name = terminal_entry("Tab name", TITLE_LIMIT as i32);
    name.set_placeholder_text(Some("Tab name"));
    name.set_truncate_multiline(true);
    name.set_width_chars(18);
    // Handle Return by keysym even when the virtual keyboard changes
    // its keymap. Let IME composition consume it first.
    name.connect_key_press_event(|entry, event| {
        use gtk::gdk::keys::constants as k;
        let mods = event.state() & gtk::accelerator_get_default_mod_mask();
        if matches!(event.keyval(), k::Return | k::KP_Enter) && mods.is_empty() {
            if !entry.im_context_filter_keypress(event) {
                entry.emit_activate();
            }
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    name.set_no_show_all(true);
    confirm.add(&name);
    let message = Label::new(None);
    message.set_line_wrap(true);
    message.set_max_width_chars(30);
    confirm.add(&message);
    // Long destinations wrap inside the confirmation. The buttons must
    // stay visible and opening the sheet must not resize the PTY.
    let address = Label::new(None);
    address.set_line_wrap(true);
    address.set_line_wrap_mode(gtk::pango::WrapMode::WordChar);
    address.set_xalign(0.);
    address.set_yalign(0.);
    let preview = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    preview.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    preview.add(&address);
    confirm.add(&preview);
    let actions = Panel::new(Orientation::Horizontal, 8);
    let cancel = Button::with_label("Cancel");
    let accept = Button::new();
    let accept_label = Label::new(None);
    accept.add(&accept_label);
    // The generic app button background masks GTK's destructive
    // state. Limit the override to this button and its own label.
    let danger = gtk::CssProvider::new();
    danger.load_from_data(b"
        button.destructive-action { background: @error_color; }
        button.destructive-action:hover, button.destructive-action:focus { background: shade(@error_color, .86); }
        button.destructive-action:active { background: shade(@error_color, .78); }
        button.destructive-action label { color: @theme_selected_fg_color; }
    ").expect("Close action style");
    for style in [accept.style_context(), accept_label.style_context()] {
        style.add_provider(&danger, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
    }
    actions.add(&cancel);
    actions.add(&accept);
    actions.set_halign(gtk::Align::End);
    confirm.add(&actions);
    confirm.show_all();
    confirm.set_no_show_all(true);
    confirm.hide();
    overlay.add_overlay(&confirm);
    let tabs = Rc::new(Tabs {
        book: book.clone(),
        padding: padding.map(|widths| grid_padding(&side, widths)),
        vertical_tabs,
        tab_icon,
        tabs: RefCell::new(Vec::new()),
        pair: pair.clone(),
        menu: menu.clone(),
        menu_scroll,
        menu_view,
        find,
        side,
        side_terminal: RefCell::new(None),
        side_active: Cell::new(false),
        side_ended: Cell::new(false),
        split: split.clone(),
        hide: hide.clone(),
        next_id: Cell::new(1),
        zoom,
        font,
        size: gtk::Adjustment::new(
            zoom.initial.into(),
            MIN_PX.into(),
            zoom.max.into(),
            1.,
            1.,
            0.,
        ),
        paste_ticket: Cell::new(0),
        pending: RefCell::new(None),
        shade: shade.clone(),
        shade_press: Cell::new(None),
        confirm,
        heading,
        preview,
        address,
        name: name.clone(),
        accept: accept.clone(),
        accept_label,
        message,
        cancel: cancel.clone(),
        force_close: Cell::new(false),
        held: Cell::new(None),
    });
    let owner = Rc::downgrade(&tabs);
    shade.connect_button_press_event(move |_, event| {
        if let Some(tabs) = owner.upgrade() {
            let button = event.button();
            let at = event.root();
            tabs.shade_press.set(
                (matches!(button, 1 | 3) && tabs.outside_close(at)).then_some((
                    button,
                    at.0 as i32,
                    at.1 as i32,
                )),
            );
        }
        glib::Propagation::Stop
    });
    let owner = Rc::downgrade(&tabs);
    shade.connect_button_release_event(move |_, event| {
        if let Some(tabs) = owner.upgrade() {
            // Consume the whole click, including its release. Don't
            // activate a tab or deliver a mouse report to the shell.
            if let Some((button, x, y)) = tabs.shade_press.take() {
                let at = event.root();
                if event.button() == button
                    && tabs.outside_close(at)
                    && !tabs
                        .shade
                        .drag_check_threshold(x, y, at.0 as i32, at.1 as i32)
                {
                    tabs.dismiss_confirmation();
                }
            }
        }
        glib::Propagation::Stop
    });
    let owner = Rc::downgrade(&tabs);
    menu.connect_button_press_event(move |_, _| {
        if let Some(tabs) = owner.upgrade() {
            tabs.dismiss_menu();
        }
        glib::Propagation::Stop
    });
    for button in [&split, &hide] {
        let owner = Rc::downgrade(&tabs);
        button.connect_clicked(move |_| {
            if let Some(tabs) = owner.upgrade() {
                tabs.toggle_split();
            }
        });
    }
    let owner = Rc::downgrade(&tabs);
    pair.connect_size_allocate(move |_, rect| {
        if let Some(tabs) = owner.upgrade() {
            tabs.update_split_button();
            tabs.arrange(*rect, false);
            if tabs.shade.is_visible() {
                tabs.size_close(rect.width());
            }
        }
    });
    let owner = Rc::downgrade(&tabs);
    add.connect_clicked(move |_| {
        if let Some(tabs) = owner.upgrade() {
            tabs.add();
        }
    });
    let owner = Rc::downgrade(&tabs);
    name.connect_activate(move |_| {
        if let Some(tabs) = owner.upgrade() {
            tabs.held
                .set(gtk::current_event().and_then(|e| e.keycode()));
            tabs.accept_confirmation();
        }
    });
    let owner = Rc::downgrade(&tabs);
    cancel.connect_clicked(move |_| {
        if let Some(tabs) = owner.upgrade() {
            tabs.dismiss_confirmation();
        }
    });
    let owner = Rc::downgrade(&tabs);
    accept.connect_clicked(move |_| {
        if let Some(tabs) = owner.upgrade() {
            tabs.accept_confirmation();
        }
    });
    // Only the text label opens tab actions. Leave the close buttons,
    // scroll arrows, strip background and VTE selections alone.
    for strip in [&book, &tabs.side] {
        let owner = Rc::downgrade(&tabs);
        strip.connect_button_press_event(move |strip, event| {
            if event.button() == 3 && event.event_type() == gtk::gdk::EventType::ButtonPress {
                if let Some(tabs) = owner.upgrade() {
                    if tabs.tab_menu(strip == &tabs.side, event.root()) {
                        return glib::Propagation::Stop;
                    }
                }
            }
            if event.button() == 1 && event.event_type() == gtk::gdk::EventType::DoubleButtonPress {
                if let Some(tabs) = owner.upgrade() {
                    let session = if strip == &tabs.side {
                        tabs.side_terminal.borrow().clone()
                    } else {
                        tabs.current_session()
                    };
                    if let Some(s) = session.filter(|s| s.title.contains(event.root())) {
                        tabs.side_active.set(strip == &tabs.side);
                        tabs.edit_title(s.title);
                        return glib::Propagation::Stop;
                    }
                }
            }
            glib::Propagation::Proceed
        });
        // GTK can focus either notebook without switching pages when
        // clicking its current label. Return typing to that pane after
        // the gesture, unless a button or the rename sheet took focus.
        let owner = Rc::downgrade(&tabs);
        strip.connect_event_after(move |strip, event| {
            if event.event_type() == gtk::gdk::EventType::ButtonRelease
                && event.button() == Some(1)
                && strip.has_focus()
            {
                if let Some(tabs) = owner.upgrade() {
                    if strip == &tabs.side {
                        tabs.focus_side();
                    } else {
                        tabs.focus();
                    }
                }
            }
        });
    }
    let owner = Rc::downgrade(&tabs);
    book.connect_switch_page(move |_, _, _| {
        // GTK finishes mapping and changing focus after the switch signal.
        let owner = owner.clone();
        glib::idle_add_local_once(move || {
            if let Some(tabs) = owner.upgrade() {
                tabs.find.close(false);
                // Opening a split from an inactive tab also switches pages.
                // The newly mapped split can already have input focus.
                if !tabs.side.is_visible() || !tabs.side_active.get() {
                    tabs.focus();
                }
            }
        });
    });
    let active = tabs.clone();
    let connected = Cell::new(false);
    root.connect_realize(move |panel| {
        let Some(window) = panel.toplevel().and_downcast::<gtk::Window>() else {
            return;
        };
        if connected.replace(true) {
            return;
        }
        hints::install(&window, &overlay, [&active.book, &active.side]);
        let owner = Rc::downgrade(&active);
        window.connect_delete_event(move |_, _| {
            owner
                .upgrade()
                .map_or(glib::Propagation::Proceed, |tabs| tabs.request_close())
        });
        let owner = Rc::downgrade(&active);
        window.connect_key_press_event(move |_, event| {
            let mods = event.state() & gtk::accelerator_get_default_mod_mask();
            owner.upgrade().map_or(glib::Propagation::Proceed, |tabs| {
                tabs.key(shortcut_key(event, mods), mods, event.hardware_keycode())
            })
        });
        let owner = Rc::downgrade(&active);
        window.connect_key_release_event(move |_, event| {
            if let Some(tabs) = owner.upgrade() {
                if tabs.held.get() == Some(event.hardware_keycode()) {
                    tabs.held.set(None);
                }
                if tabs.split_pending() {
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
        let owner = Rc::downgrade(&active);
        window.connect_focus_out_event(move |_, _| {
            if let Some(tabs) = owner.upgrade() {
                tabs.held.set(None);
                tabs.shade_press.set(None);
                tabs.dismiss_menu();
                tabs.new_paste_ticket();
                if matches!(
                    *tabs.pending.borrow(),
                    Some(Confirmation::Paste(_) | Confirmation::Link(_) | Confirmation::Draft(_))
                ) {
                    tabs.dismiss_confirmation();
                }
            }
            glib::Propagation::Proceed
        });
    });
    tabs.add();
    if let Some(bar) = bar {
        bar.watch(&tabs);
    }
    (root, tabs)
}

pub fn page() -> Panel {
    sessions().0
}

#[test]
fn tab_titles_are_plain_bounded_text_with_a_local_fallback() {
    assert_eq!(tab_title(None, 3), "Shell 3");
    assert_eq!(tab_title(Some(" \t "), 4), "Shell 4");
    assert_eq!(tab_title(Some("Şehir\u{202e}\n"), 2), "Şehir");
    assert_eq!(plain_title("  <Build>\u{2028}\u{2066}  "), "<Build>");
    assert!(plain_title("\u{2029}\r\n ").is_empty());
    assert_eq!(tab_title(Some(&"α".repeat(300)), 1).chars().count(), 120);
}

#[test]
#[ignore = "requires GTK display and VTE, starts the user's login shell"]
fn launch_shell() {
    gtk::init().unwrap();
    let context = glib::MainContext::default();
    let display = gtk::gdk::Display::default().expect("GTK display unavailable");
    let seat_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while std::time::Instant::now() < seat_deadline {
        context.iteration(false);
        display.sync();
        if display.default_seat().is_some_and(|seat| {
            seat.capabilities()
                .contains(gtk::gdk::SeatCapabilities::KEYBOARD)
                && seat.keyboard().is_some()
        }) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let seat = display
        .default_seat()
        .expect("GTK Wayland seat unavailable");
    assert!(
        seat.capabilities()
            .contains(gtk::gdk::SeatCapabilities::KEYBOARD),
        "GTK seat lacks keyboard capability: {:?}",
        seat.capabilities()
    );
    assert!(seat.keyboard().is_some(), "GTK seat has no keyboard device");

    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title("Terminal");
    window.set_default_size(800, 500);
    preferences::check_window_fonts(&window.pango_context());
    let (panel, tabs) = sessions();
    let pane = tabs
        .book
        .nth_page(Some(0))
        .unwrap()
        .downcast::<Panel>()
        .unwrap();
    let status = pane.children()[2].clone().downcast::<Label>().unwrap();
    let toolbar = pane.children()[0]
        .clone()
        .downcast::<gtk::Overlay>()
        .unwrap();
    let bar = toolbar.child().unwrap().downcast::<Panel>().unwrap();
    let buttons = bar.children();
    assert_eq!(buttons.len(), 4);
    assert!(!buttons[0].is_sensitive() && !buttons[1].is_sensitive());
    window.add(&panel);
    window.show_all();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while status.text() == "Starting shell…" && std::time::Instant::now() < deadline {
        context.iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(status.text().starts_with('/'), "{}", status.text());
    assert!(!buttons[0].is_sensitive());
    assert!(buttons[1].is_sensitive() && buttons[2].is_sensitive());

    if let Some(sentinel) = std::env::var_os("FINN_TERMINAL_SENTINEL") {
        let path = std::path::PathBuf::from(sentinel);
        let wait = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while std::time::Instant::now() < wait {
            context.iteration(false);
            if std::fs::read_to_string(&path).is_ok_and(|text| text.trim() == "finn-seat-ok") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let content = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("Sentinel {} missing: {err}", path.display()));
        assert_eq!(content.trim(), "finn-seat-ok");
        if let Ok(expected) = std::env::var("FINN_TERMINAL_EXPECT_COPY") {
            let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
            assert_eq!(
                clipboard.wait_for_text().as_deref(),
                Some(expected.as_str())
            );
        }
    }

    let zoom = toolbar.children()[1].clone().downcast::<Panel>().unwrap();
    let controls: Vec<_> = zoom
        .children()
        .into_iter()
        .map(|w| w.downcast::<Button>().unwrap())
        .collect();
    let [smaller, reset, larger] = controls.as_slice() else {
        panic!("Expected the three text size controls")
    };
    assert!(zoom.is_visible());
    assert_eq!(toolbar.preferred_width().0, bar.preferred_width().0);
    let check_control = |button: &Button, name: &str, shortcut: &str| {
        let accessible = button.accessible().expect("GTK button accessible");
        assert_eq!(accessible.name().as_deref(), Some(name));
        assert_eq!(accessible.description().as_deref(), Some(shortcut));
    };
    let check_size = |px| {
        assert_eq!(reset.label().unwrap().as_str(), format!("{px} px"));
        check_control(reset, &format!("Reset text size, {px} px"), "Ctrl+0");
    };
    check_control(smaller, "Zoom out", "Ctrl+-");
    check_control(larger, "Zoom in", "Ctrl+=");
    check_control(&tabs.tabs.borrow()[0].close, "Close tab", "Ctrl+Shift+W");
    let actions = tabs
        .book
        .action_widget(gtk::PackType::End)
        .unwrap()
        .downcast::<Panel>()
        .unwrap();
    let new_tab = actions
        .children()
        .into_iter()
        .find_map(|w| {
            w.downcast::<Button>()
                .ok()
                .filter(|b| b.label().as_deref() == Some("+"))
        })
        .unwrap();
    check_control(&new_tab, "New tab", "Ctrl+Shift+T");
    assert_eq!(
        tabs.book.accessible().unwrap().name().as_deref(),
        Some("Terminal tabs")
    );
    assert_eq!(
        tabs.side.accessible().unwrap().name().as_deref(),
        Some("Split pane")
    );
    check_size(13);
    assert!(!reset.is_sensitive());
    for _ in 0..4 {
        smaller.emit_clicked();
    }
    check_size(10);
    assert!(!smaller.is_sensitive());
    for _ in 0..15 {
        larger.emit_clicked();
    }
    check_size(24);
    assert!(!larger.is_sensitive());
    reset.emit_clicked();
    check_size(13);
    assert!(larger.is_sensitive() && smaller.is_sensitive());
    assert!(!reset.is_sensitive());

    // Close and Rename reuse the sheet and action button.
    let action = tabs.accept.accessible().expect("GTK action accessible");
    tabs.ask(Confirmation::CloseAll, "Test sessions");
    assert!(tabs.shade.is_visible() && !tabs.pair.is_sensitive());
    assert_eq!(action.name().as_deref(), Some("Close All"));
    assert!(tabs.accept.style_context().has_class("destructive-action"));
    tabs.cancel.emit_clicked();
    assert!(!tabs.shade.is_visible() && tabs.pair.is_sensitive());
    tabs.ask_close_others(0);
    assert!(!tabs.shade.is_visible());
    // Simulate a page replacement while the sheet is pending. The
    // count is the same but the earlier confirmation no longer applies.
    let extra = Label::new(None);
    tabs.book.append_page(&extra, None::<&Label>);
    tabs.ask_close_others(0);
    assert!(tabs.shade.is_visible() && !tabs.pair.is_sensitive());
    assert_eq!(action.name().as_deref(), Some("Close Others"));
    assert!(tabs.accept.style_context().has_class("destructive-action"));
    assert_eq!(tabs.message.text(), "Keep tab 1 and close 1 other tab.");
    tabs.book.remove_page(Some(1));
    let replacement = Label::new(None);
    tabs.book.append_page(&replacement, None::<&Label>);
    tabs.accept.emit_clicked();
    assert_eq!(tabs.book.page_num(&replacement), Some(1));
    assert!(!tabs.shade.is_visible() && tabs.pair.is_sensitive());
    tabs.book.remove_page(Some(1));
    tabs.edit_title(tabs.current_session().unwrap().title);
    assert_eq!(action.name().as_deref(), Some("Save"));
    assert!(!tabs.shade.is_visible());
    assert!(!tabs.accept.style_context().has_class("destructive-action"));
    assert_eq!(tabs.confirm.width_request(), -1);
    tabs.cancel.emit_clicked();
    window.close();
    for _ in 0..10 {
        context.iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    display.sync();
}
