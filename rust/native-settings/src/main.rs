//! Independently runnable native client during the staged Settings migration.
#![forbid(unsafe_code)]
mod appearance;
#[cfg(feature = "sdk-preferences")]
mod assistant;
mod bluetooth;
#[cfg(feature = "sdk-preferences")]
mod brightness;
mod choice_list;
#[cfg(feature = "sdk-preferences")]
mod compatibility;
mod details;
mod display;
#[cfg(feature = "sdk-preferences")]
use display::modes;
mod facts;
#[cfg(feature = "sdk-preferences")]
mod form;
mod general;
#[cfg(feature = "sdk-preferences")]
mod hostname;
mod i18n;
#[cfg(feature = "sdk-preferences")]
mod language;
#[cfg(feature = "sdk-preferences")]
mod mouse;
mod navigation;
mod network;
mod power;
mod probe;
#[cfg(feature = "sdk-preferences")]
mod proxy;
mod radio;
mod sampling;
#[cfg(feature = "sdk-preferences")]
mod scale;
#[cfg(feature = "sdk-preferences")]
mod schedules;
mod search;
#[cfg(feature = "sdk-preferences")]
mod security;
mod sidebar;
mod sound;
mod users;
#[cfg(feature = "sdk-preferences")]
mod wallpaper;
mod wifi;
use facts::Facts;
use finn_native::{
    tokens::*,
    window::{self, Action, Client, Input, Key, NamedKey},
    Area, Frame, Renderer, Theme,
};
use std::{
    error::Error,
    sync::mpsc::{self, Receiver},
};

const PAGES: [(&str, &str, &str, Pair); 15] = [
    ("Wi-Fi", "wifi", "Wifi2", NETWORK_BADGE),
    ("Bluetooth", "bluetooth", "Bluetooth", NETWORK_BADGE),
    ("Network", "network", "Globe", NETWORK_BADGE),
    ("General", "general", "Cog", GENERAL_BADGE),
    ("Appearance", "appearance", "SwatchBook", APPEARANCE_BADGE),
    ("Display", "displays", "SunDim", NETWORK_BADGE),
    ("Sound", "sound", "Volume3", SOUND_BADGE),
    ("About", "about", "Info", NETWORK_BADGE),
    // Preserve the initial sidebar and keep the General links available.
    ("Language & Keyboard", "language", "Cog", GENERAL_BADGE),
    ("Mouse & Touchpad", "mouse", "Cog", GENERAL_BADGE),
    ("Users", "users", "Cog", GENERAL_BADGE),
    ("FinnIntelligence", "deepsystem", "Cog", GENERAL_BADGE),
    ("Power", "power", "Cog", GENERAL_BADGE),
    ("Compatibility", "compat", "Cog", GENERAL_BADGE),
    ("Software Update", "updates", "Cog", GENERAL_BADGE),
];
const SEARCH: usize = PAGES.len();
const WIFI: usize = 0;
const BLUETOOTH: usize = 1;
const NETWORK: usize = 2;
const GENERAL: usize = 3;
const APPEARANCE: usize = 4;
const DISPLAY: usize = 5;
const SOUND: usize = 6;
const ABOUT: usize = 7;
const LANGUAGE: usize = 8;
const MOUSE: usize = 9;
const USERS: usize = 10;
const INTELLIGENCE: usize = 11;
const POWER: usize = 12;
#[cfg(any(feature = "sdk-preferences", test))]
const COMPAT: usize = 13;
const MENU: usize = SEARCH + 1;
const COPY_DETAILS: usize = 269;

impl Settings {
    fn badge(&self, f: &mut Frame, id: usize, y: f32) {
        let (_, _, icon, color) = PAGES[id];
        #[cfg(feature = "sdk-preferences")]
        let (icon, color) = match id {
            LANGUAGE => ("Language", NETWORK_BADGE),
            POWER => ("Power", SUCCESS),
            USERS => return f.icon("Profile", 17., y + 5.),
            INTELLIGENCE => return f.icon("Intelligence", 17., y + 5.),
            _ => (icon, color),
        };
        f.rect(Area(17., y + 5., 26., 26.), R_PILL, color, None);
        // Never poll a device just to paint its sidebar icon. Hidden pages
        // may have stale readings until the next visit.
        #[cfg(feature = "sdk-preferences")]
        if id == self.page {
            let status = match id {
                SOUND => self.audio.icon(),
                POWER => self.lists[POWER]
                    .as_ref()
                    .and_then(details::List::summary)
                    .and_then(power::icon),
                _ => None,
            };
            // FinnIcon centers an odd glyph in an even badge by rounding
            // the origin down in logical pixels, before applying scale.
            if status.is_some_and(|name| f.status_icon(name, 19., y + 7., 21., FILL)) {
                return;
            }
        }
        if id == MOUSE {
            // The shell mouse outline uses a 14×20 body and a 1.5px stroke.
            f.rect(Area(22.25, y + 7.25, 15.5, 21.5), R_PILL, FILL, None);
            f.rect(Area(23.75, y + 8.75, 12.5, 18.5), R_PILL, color, None);
            f.rect(Area(29.25, y + 11.25, 1.5, 5.5), R_PILL, FILL, None);
        } else if icon == "Info" {
            #[cfg(feature = "sdk-preferences")]
            f.icon(icon, 22.5, y + 10.5);
            #[cfg(not(feature = "sdk-preferences"))]
            {
                // The pinned SDK does not register Info. Draw the same disc
                // with its controls, without asking it for an unknown asset.
                f.rect(Area(23.5, y + 11.5, 13., 13.), R_PILL, FILL, None);
                f.rect(Area(29.2, y + 14.8, 1.6, 1.6), R_PILL, color, None);
                f.rect(Area(29.35, y + 17.2, 1.3, 3.7), R_PILL, color, None);
            }
        } else {
            f.icon(icon, 19.5, y + 7.5);
        }
    }
}

fn source(page: usize) -> Option<details::Source> {
    Some(match page {
        WIFI => wifi::SOURCE,
        BLUETOOTH => bluetooth::SOURCE,
        NETWORK => network::SOURCE,
        DISPLAY => display::SOURCE,
        USERS => users::SOURCE,
        #[cfg(feature = "sdk-preferences")]
        COMPAT => compatibility::SOURCE,
        POWER => power::SOURCE,
        _ => return None,
    })
}

fn is_native(page: usize) -> bool {
    matches!(page, GENERAL | ABOUT | SOUND | APPEARANCE)
        || source(page).is_some()
        || (cfg!(feature = "sdk-preferences") && matches!(page, LANGUAGE | MOUSE | INTELLIGENCE))
}

// Keep the existing Settings registration until every destination is native.
// Only forward known page keys, never a raw argument from the command line.
fn launch_full(page: &str) -> std::io::Result<()> {
    finn_session_client::launch("settings", Some(&format!("--page={page}")))
}

#[derive(Debug, PartialEq)]
enum Start {
    Native(usize),
    #[cfg(feature = "sdk-preferences")]
    Handshake,
    Full(&'static str),
    Snapshot(String, bool),
    NativePages,
    Version,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Start, &'static str> {
    let Some(first) = args.next() else {
        return Ok(Start::Native(ABOUT));
    };
    let start = match first.as_str() {
        "--version" => Start::Version,
        "--list-native-pages" => Start::NativePages,
        // Exact positional IDs from the GTK client. Shell search also
        // sends "display" through APP.LAUNCH. Never forward bare words.
        "wifi" => Start::Native(WIFI),
        "bluetooth" => Start::Native(BLUETOOTH),
        "network" => Start::Native(NETWORK),
        #[cfg(feature = "sdk-preferences")]
        "handshake" => Start::Handshake,
        "general" => Start::Native(GENERAL),
        "appearance" => Start::Native(APPEARANCE),
        "display" => Start::Native(DISPLAY),
        "sound" => Start::Native(SOUND),
        "about" => Start::Native(ABOUT),
        "--snapshot" => {
            let path = args
                .next()
                .filter(|s| !s.is_empty())
                .ok_or("Missing PNG path")?;
            let dark = match args.next().as_deref() {
                None => false,
                Some("--dark") => true,
                _ => return Err("Expected --snapshot OUTPUT.png [--dark]"),
            };
            Start::Snapshot(path, dark)
        }
        arg => {
            let key = match arg {
                "--page" | "-p" => args.next().ok_or("Missing page key")?,
                _ => arg
                    .strip_prefix("--page=")
                    .ok_or("Expected --page=KEY or --snapshot OUTPUT.png [--dark]")?
                    .to_owned(),
            };
            let key = key.trim().to_ascii_lowercase();
            if key == "display" {
                Start::Native(DISPLAY)
            } else if key == "handshake" {
                #[cfg(not(feature = "sdk-preferences"))]
                return Err("Unknown Settings page");
                #[cfg(feature = "sdk-preferences")]
                {
                    Start::Handshake
                }
            } else if let Some(id) = PAGES.iter().position(|p| p.1 == key) {
                if is_native(id) {
                    Start::Native(id)
                } else {
                    Start::Full(PAGES[id].1)
                }
            } else {
                // These keys share a page with their canonical destination
                // in full Settings. The pinned SDK lacks both the language
                // editor and General's Security controls.
                let (alias, target) = [("keyboard", LANGUAGE), ("privacy", GENERAL)]
                    .into_iter()
                    .find(|&(alias, _)| alias == key)
                    .ok_or("Unknown Settings page")?;
                if cfg!(feature = "sdk-preferences") {
                    Start::Native(target)
                } else {
                    Start::Full(alias)
                }
            }
        }
    };
    if args.next().is_some() {
        return Err("Unexpected extra argument");
    }
    Ok(start)
}

fn request_result(rx: &Receiver<Result<(), String>>) -> Option<Result<(), String>> {
    match rx.try_recv() {
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => Some(Err("Session request interrupted".into())),
        Ok(result) => Some(result),
    }
}

#[derive(PartialEq)]
enum Operation {
    OpenSettings,
    #[cfg(feature = "sdk-preferences")]
    OpenSignIn,
    SaveAppearance(Option<appearance::Saved>),
    #[cfg(feature = "sdk-preferences")]
    TrashPhoto,
    #[cfg(feature = "sdk-preferences")]
    SaveSecurity,
    #[cfg(feature = "sdk-preferences")]
    SaveMode,
    #[cfg(feature = "sdk-preferences")]
    SaveForm,
    #[cfg(feature = "sdk-preferences")]
    SaveProfile,
    #[cfg(feature = "sdk-preferences")]
    ChangeVpn,
    #[cfg(feature = "sdk-preferences")]
    ChangeWifi,
    #[cfg(feature = "sdk-preferences")]
    OpenAssistant,
}

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    // Before the first paint a focus ID alone cannot establish that a
    // detail control is visible alongside the sidebar.
    Unmeasured,
    Split,
    Compact,
    // The sidebar is open only to keep a control visible on resize.
    CompactForFocus,
}

struct Settings {
    labels: i18n::Language,
    #[cfg(feature = "sdk-preferences")]
    next_preference_check: Option<std::time::Instant>,
    facts: Facts,
    about_report: Option<String>,
    #[cfg(feature = "sdk-preferences")]
    report_feedback: Option<(usize, i18n::Language)>,
    page: usize,
    history: navigation::History,
    audio: sound::Sound,
    power_updates: details::OverviewUpdates,
    network_updates: details::OverviewUpdates,
    #[cfg(feature = "sdk-preferences")]
    assistant: assistant::Page,
    #[cfg(feature = "sdk-preferences")]
    draft: Option<Receiver<Result<(), String>>>,
    #[cfg(feature = "sdk-preferences")]
    language: language::Page,
    #[cfg(feature = "sdk-preferences")]
    pending_panel: Option<usize>,
    #[cfg(feature = "sdk-preferences")]
    mouse: mouse::Page,
    #[cfg(feature = "sdk-preferences")]
    scale: scale::Panel,
    #[cfg(feature = "sdk-preferences")]
    brightness: brightness::Panel,
    #[cfg(feature = "sdk-preferences")]
    modes: modes::Panel,
    #[cfg(feature = "sdk-preferences")]
    schedules: Option<schedules::Editor>,
    #[cfg(feature = "sdk-preferences")]
    wallpaper: Option<wallpaper::Editor>,
    #[cfg(feature = "sdk-preferences")]
    security: Option<security::Editor>,
    #[cfg(feature = "sdk-preferences")]
    form: Option<Box<dyn form::Form>>,
    #[cfg(feature = "sdk-preferences")]
    network: Option<network::Panel>,
    lists: [Option<details::List>; PAGES.len()],
    general: general::Overview,
    search: search::Search,
    sidebar: sidebar::Sidebar,
    deferred_focus: Option<usize>,
    #[cfg(feature = "sdk-preferences")]
    saved_appearance: Option<appearance::Saved>,
    menu: bool,
    layout: Layout,
    operation: Operation,
    pending: Option<Receiver<Result<(), String>>>,
    error: Option<String>,
}
impl Settings {
    fn new() -> Self {
        Self {
            labels: i18n::Language::English,
            #[cfg(feature = "sdk-preferences")]
            next_preference_check: None,
            facts: Facts::read(),
            about_report: None,
            #[cfg(feature = "sdk-preferences")]
            report_feedback: None,
            page: ABOUT,
            history: navigation::History::default(),
            audio: sound::Sound::default(),
            power_updates: details::OverviewUpdates::default(),
            network_updates: details::OverviewUpdates::default(),
            #[cfg(feature = "sdk-preferences")]
            assistant: assistant::Page::default(),
            #[cfg(feature = "sdk-preferences")]
            draft: None,
            #[cfg(feature = "sdk-preferences")]
            language: language::Page::default(),
            #[cfg(feature = "sdk-preferences")]
            pending_panel: None,
            #[cfg(feature = "sdk-preferences")]
            mouse: mouse::Page::default(),
            #[cfg(feature = "sdk-preferences")]
            scale: scale::Panel::default(),
            #[cfg(feature = "sdk-preferences")]
            brightness: brightness::Panel::default(),
            #[cfg(feature = "sdk-preferences")]
            modes: modes::Panel::default(),
            #[cfg(feature = "sdk-preferences")]
            schedules: None,
            #[cfg(feature = "sdk-preferences")]
            wallpaper: None,
            #[cfg(feature = "sdk-preferences")]
            security: None,
            #[cfg(feature = "sdk-preferences")]
            form: None,
            #[cfg(feature = "sdk-preferences")]
            network: None,
            lists: std::array::from_fn(|n| source(n).map(details::List::new)),
            general: general::Overview::default(),
            search: search::Search::default(),
            sidebar: sidebar::Sidebar::default(),
            deferred_focus: None,
            #[cfg(feature = "sdk-preferences")]
            saved_appearance: None,
            menu: false,
            layout: Layout::Unmeasured,
            operation: Operation::OpenSettings,
            pending: None,
            error: None,
        }
    }
    fn desktop() -> Self {
        let mut settings = Self::new();
        settings.labels = i18n::Language::session();
        #[cfg(feature = "sdk-preferences")]
        {
            settings.language.set_language(settings.labels);
            settings.next_preference_check = Some(std::time::Instant::now());
            settings.refresh_preferences();
        }
        settings
    }

    #[cfg(feature = "sdk-preferences")]
    fn refresh_preferences(&mut self) -> bool {
        use finn_native::preferences::language::{Keyboard, Locale};

        let now = std::time::Instant::now();
        if self.next_preference_check.is_none_or(|next| next > now) {
            return false;
        }
        self.next_preference_check = Some(now + std::time::Duration::from_millis(500));
        // The locale and the page preferences live in independent files.
        let page_changed = match self.page {
            GENERAL if !self.menu => {
                Keyboard::load().is_ok_and(|saved| self.general.observe_keyboard(saved))
            }
            LANGUAGE if !self.menu => self.language.check_keyboard(),
            MOUSE if !self.menu => self.mouse.check_preferences(),
            _ => false,
        };
        let Ok(locale) = Locale::load() else {
            // Retain the last good locale while a file is unreadable.
            return page_changed;
        };
        let labels = i18n::Language::desktop(&locale);
        let changed = labels != self.labels;
        self.labels = labels;
        if changed {
            self.about_report = None;
            self.language.set_language(labels);
        }
        // Different preferences can share one translation, including
        // both English regions. Refresh the value even in that case.
        let preference_changed = self.page == LANGUAGE && self.language.observe_locale(locale);
        changed || preference_changed || page_changed
    }

    fn results(&self) -> sidebar::Results {
        sidebar::filter(self.search.text(), self.labels)
    }
    #[cfg(test)]
    fn matches(&self, id: usize) -> bool {
        self.results().pages.contains(&id)
    }
    fn list(&mut self) -> Option<&mut details::List> {
        #[cfg(feature = "sdk-preferences")]
        if let Some(panel) = &mut self.network {
            return Some(&mut panel.list);
        }
        self.lists[self.page].as_mut()
    }
    #[cfg(feature = "sdk-preferences")]
    fn edit_accounts(&mut self, edit: impl FnOnce(&mut search::Search)) -> bool {
        self.page == USERS
            && !self.menu
            && self.pending.is_none()
            && self.list().is_some_and(|list| list.edit_accounts(edit))
    }
    #[cfg(feature = "sdk-preferences")]
    fn clock(&mut self, control: usize) -> Option<&mut search::Clock> {
        if self.menu || self.pending.is_some() {
            return None;
        }
        self.schedules.as_mut()?.field(control)
    }
    #[cfg(feature = "sdk-preferences")]
    fn paste_into(&mut self, control: usize, insert: impl Fn(&mut search::Search)) {
        if control == SEARCH {
            insert(&mut self.search);
            return;
        }
        if self.menu || self.pending.is_some() {
            return;
        }
        if control == users::directory::FILTER {
            self.edit_accounts(insert);
        } else if let Some(editor) = &mut self.form {
            editor.paste_into(control, &insert);
        } else if let Some(field) = self.network.as_mut().and_then(|panel| panel.field(control)) {
            insert(field);
        } else if self.page == LANGUAGE {
            self.language.paste_into(control, insert);
        }
    }

    fn subpage_open(&self) -> bool {
        match self.page {
            SOUND => self.audio.choosing(),
            #[cfg(feature = "sdk-preferences")]
            LANGUAGE => self.language.editing(),
            #[cfg(feature = "sdk-preferences")]
            USERS => self.lists[USERS]
                .as_ref()
                .is_some_and(details::List::account_detail),
            _ => false,
        }
    }

    fn close_subpage(&mut self, i: &mut Input) {
        match self.page {
            SOUND => {
                self.audio.key(NamedKey::Escape, i);
            }
            #[cfg(feature = "sdk-preferences")]
            LANGUAGE => {
                self.language.key(&Key::Named(NamedKey::Escape), i);
            }
            #[cfg(feature = "sdk-preferences")]
            USERS => {
                if let Some(list) = self.list() {
                    list.account_action(users::directory::CLOSE, i);
                }
            }
            _ => {}
        }
    }

    #[cfg(feature = "sdk-preferences")]
    fn editing_draft(&self, action: usize) -> bool {
        match action {
            security::OPEN => self.security.is_some(),
            schedules::OPEN => self.schedules.is_some(),
            wallpaper::OPEN => self.wallpaper.is_some(),
            modes::OPEN => self.modes.visible,
            _ => self
                .form
                .as_ref()
                .is_some_and(|form| form.opener() == action),
        }
    }

    #[cfg(not(feature = "sdk-preferences"))]
    fn detail_editor_open(&self) -> bool {
        self.subpage_open()
    }

    #[cfg(feature = "sdk-preferences")]
    fn detail_editor_open(&self) -> bool {
        self.subpage_open()
            || self.schedules.is_some()
            || self.form.is_some()
            || self.network.is_some()
            || self.security.is_some()
            || self.mouse.sizing
            || self.wallpaper.is_some()
            || self.scale.visible
            || self.modes.visible
            || self.brightness.visible
    }

    fn visit(&mut self, page: usize, i: &mut Input) {
        self.error = None;
        self.history.visit(self.page, page);
        self.open(page);
        i.focus = Action::None;
    }
    fn open(&mut self, page: usize) {
        self.deferred_focus = None;
        self.about_report = None;
        #[cfg(feature = "sdk-preferences")]
        {
            self.schedules = None;
            self.wallpaper = None;
            self.security = None;
            self.form = None;
            self.network = None;
            self.scale.visible = false;
            self.brightness.visible = false;
            self.modes.visible = false;
            self.mouse.leave();
            self.pending_panel = None;
            self.language.leave();
        }
        self.page = page;
        self.menu = false;
        self.search.clear();
        if let Some(list) = self.list() {
            list.refresh();
        }
        match page {
            #[cfg(feature = "sdk-preferences")]
            DISPLAY => {
                self.brightness.refresh();
                self.modes.refresh();
            }
            #[cfg(feature = "sdk-preferences")]
            LANGUAGE => self.language.refresh(),
            #[cfg(feature = "sdk-preferences")]
            MOUSE => self.mouse.refresh(),
            #[cfg(feature = "sdk-preferences")]
            INTELLIGENCE => self.assistant.refresh(),
            SOUND => self.audio.refresh(),
            GENERAL => self.general = general::read(),
            ABOUT => self.facts = Facts::read(),
            _ => {}
        }
    }
    fn defer_focus(&mut self, id: usize, input: &mut Input) {
        // Refresh and Save disappear while their workers run. A fast reply
        // can arrive before that frame, so treat both timings alike.
        self.deferred_focus = (input.focus == Action::Control(id)).then_some(id);
        if self.deferred_focus.is_some() {
            input.focus = Action::None;
        }
    }
    fn save_appearance(
        &mut self,
        id: usize,
        input: &mut Input,
        notice: Option<appearance::Saved>,
        change: impl FnOnce() -> std::io::Result<()> + Send + 'static,
    ) {
        self.defer_focus(id, input);
        let (tx, rx) = mpsc::channel();
        self.error = None;
        self.operation = Operation::SaveAppearance(notice);
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(change().map_err(|e| format!("Cannot save appearance — {e}")));
        });
    }
    fn focus_search(&mut self, i: &mut Input) {
        // An explicit request survives a return to the split layout.
        if self.layout == Layout::CompactForFocus {
            self.layout = Layout::Compact;
        }
        self.menu = true;
        i.focus = Action::Control(SEARCH);
    }

    fn sync_detail_focus(&mut self, i: &Input) {
        // In a split view Tab can leave Search without visiting a
        // result. Keep the filter, but give the visible page its keys
        // back. The compact sidebar still covers the entire page.
        if self.layout == Layout::Split
            && matches!(i.focus, Action::Control(id) if id > search::CLEAR)
        {
            self.menu = false;
        }
    }

    fn reflow(&mut self, compact: bool, i: &mut Input) {
        // Tab moves focus without activating a row. Keep its pane
        // visible when the other pane has to go. An ordinary repaint
        // must never reopen the sidebar over an active detail page.
        if compact && matches!(self.layout, Layout::Unmeasured | Layout::Split) {
            self.layout = Layout::Compact;
            if let Action::Control(id) = i.focus {
                let sidebar = id <= SEARCH || id == search::CLEAR;
                if sidebar && !self.menu {
                    self.layout = Layout::CompactForFocus;
                }
                self.menu = sidebar;
            }
        } else if !compact && self.layout != Layout::Split {
            if self.layout == Layout::CompactForFocus {
                self.menu = false;
            }
            self.layout = Layout::Split;
            if i.focus == Action::Control(MENU) {
                // The compact Settings button leads to Search.
                i.focus = Action::Control(SEARCH);
            }
        }
    }

    fn sidebar(&mut self, f: &mut Frame, i: &mut Input, sidebar: f32, height: f32, compact: bool) {
        let width = sidebar - 2. * SP_3;
        self.search.paint(f, i, width, self.labels);
        let results = self.results();
        self.sidebar.measure(f, self.labels, &results, width - 50.);
        let grouped = self.search.text().trim().is_empty();
        // The pinned SDK has only the first eight sidebar rows. General
        // is the parent of the extra destinations in that build.
        let active = if !cfg!(feature = "sdk-preferences") && grouped && self.page > ABOUT {
            GENERAL
        } else {
            self.page
        };
        self.sidebar
            .layout(results.pages, grouped, sidebar, height, active, i.focus);
        self.sidebar
            .indicator(f, compact, self.pending.is_none().then_some(&mut *i));
        #[cfg(feature = "sdk-preferences")]
        if self.pending.is_none() {
            if let Some(area) = self.sidebar.drag_area() {
                i.drag_scroll_area(area);
            }
        }
        for sidebar::Row { id, area, hit } in self.sidebar.rows() {
            let action = Action::Control(id);
            let paint = |f: &mut Frame, area: Area| {
                let y = area.1;
                let fill = i
                    .highlight(action)
                    .or_else(|| (id == active).then_some(WINDOW_SELECTION));
                let focus = (i.focus == action).then(|| f.theme.focus());
                if fill.is_some() || focus.is_some() {
                    f.rect(area, R_NAV, fill.unwrap_or(SURFACE_HOVER), focus)
                }
                self.badge(f, id, y + (area.3 - sidebar::HEIGHT) * 0.5);
                self.sidebar.paint_text(f, id, y);
            };
            #[cfg(feature = "sdk-preferences")]
            if area != hit {
                // Only the two cut edges need an intermediate layer. Keep
                // offscreen ink and input out of Search and the footer.
                let clip = Area(0., hit.1, sidebar, hit.3);
                let local = Area(area.0, area.1 - hit.1, area.2, area.3);
                if !f.viewport(clip, |layer| paint(layer, local)) {
                    continue;
                }
            } else {
                paint(f, area);
            }
            #[cfg(not(feature = "sdk-preferences"))]
            paint(f, area);
            if self.pending.is_none() {
                i.register(hit, action);
            }
        }
        if self.sidebar.targets().next().is_none() {
            f.label(
                self.labels.text("No results"),
                SP_3,
                130.,
                BODY,
                width,
                WINDOW_CAPTION,
            );
        }
    }
    #[cfg(feature = "sdk-preferences")]
    fn report_requested(&mut self, input: &mut Input, id: usize) {
        // A clipboard request can be queued without a recipient.
        // Keep both the message and its timing independent of the data.
        if input.can_copy() {
            self.report_feedback = Some((id, self.labels));
            input.show_toast(
                self.labels.text("Copy requested").into(),
                window::ToastKind::Info,
            );
        }
    }
    #[cfg(feature = "sdk-preferences")]
    fn update_report_feedback(&mut self, input: &mut Input) {
        let Some((id, language)) = self.report_feedback else {
            return;
        };
        let current = match id {
            COPY_DETAILS => self.page == ABOUT && self.about_report.is_some(),
            network::COPY_REPORT => {
                self.page == NETWORK
                    && self.form.is_none()
                    && self.network.as_ref().is_some_and(|panel| {
                        !panel.list.stale_action(id) && panel.report().is_some()
                    })
            }
            _ => false,
        };
        if !current
            || language != self.labels
            || input.focus != Action::Control(id)
            || !input.can_copy()
            || self.menu
            || self.pending.is_some()
            || self.error.is_some()
        {
            input.dismiss_toast();
            self.report_feedback = None;
        } else if id == network::COPY_REPORT {
            input.toast_below(436.);
        }
    }
    fn about(&mut self, f: &mut Frame, i: &mut Input, left: f32, width: f32) {
        let first = left + SP_3;
        let full = width - SP_3 * 2.;
        // A held click belongs to the displayed readings. F5 or a locale
        // change between press and release must not replace the selection.
        if !i.can_copy() || self.menu || self.pending.is_some() {
            self.about_report = None;
        } else if self.about_report.is_none() {
            if i.pressed == Action::Control(COPY_DETAILS) {
                i.pressed = Action::None;
            }
            self.about_report = self.facts.report(self.labels);
        }
        if self.about_report.is_some() {
            let caption = self.labels.text("Copy details");
            let button_width = (f.measure(caption, BODY).ceil() + SP_6).max(106.);
            i.button(
                f,
                Area(first + full - button_width, 36., button_width, 26.),
                COPY_DETAILS,
                caption,
                false,
            );
        }
        let single = full < 420.;
        // In a single column the GPU reading is on the last line at y=437.
        #[cfg(feature = "sdk-preferences")]
        if single && self.report_feedback.is_some() {
            i.toast_below(450.);
        }
        let col = if single { full } else { (full - 10.) * 0.5 };
        let second = first + col + 10.;
        let height = if single { 70. } else { 150. };
        f.card(Area(first, 64., col, height), true);
        let cy = 64. + height * 0.5;
        let (name, version) = &self.facts.system;
        let is_finn = name.eq_ignore_ascii_case("FinnOS");
        let mark = if is_finn { 32. } else { 0. };
        let suffix = if version.is_empty() {
            0.
        } else {
            4. + f.measure(version, SECTION)
        };
        let group = mark + f.measure(name, SECTION) + suffix;
        let x = first + ((col - group) * 0.5).max(10.);
        let text_x = if is_finn {
            f.icon("Light", x, cy - 11.);
            x + mark
        } else {
            x
        };
        let remaining = first + col - text_x - 10.;
        let brand_y = i18n::label_center(cy, SECTION);
        let len = f.label(name, text_x, brand_y, SECTION, remaining, WINDOW_INK);
        if !version.is_empty() {
            f.label(
                version,
                text_x + len + 4.,
                brand_y,
                SECTION,
                remaining - len - 4.,
                WINDOW_CAPTION,
            );
        }
        let data = &self.facts;
        let ram = self.labels.capacity(&data.ram.0);
        let storage = self.labels.capacity(&data.storage.0);
        let available = self.labels.capacity(&data.ram.1);
        let free = self.labels.capacity(&data.storage.1);
        let (model, detail) = data.processor(self.labels);
        let (graphics, other) = data.graphics(self.labels);
        let cards = [
            ("RAM", ram.as_str(), available.as_str(), second, 64.),
            ("Storage", storage.as_str(), free.as_str(), second, 144.),
            ("CPU", model, detail.as_str(), first, 224.),
            ("GPU", graphics.as_str(), other.as_str(), second, 224.),
        ];
        for (n, (title, value, detail, x, y)) in cards.into_iter().enumerate() {
            let (x, y) = if single {
                (first, 144. + n as f32 * 80.)
            } else {
                (x, y)
            };
            f.card(Area(x, y, col, 70.), false);
            f.label(
                self.labels.text(title),
                x + 10.,
                i18n::label_center(y + 16., LABEL),
                LABEL,
                col - 20.,
                WINDOW_CAPTION,
            );
            let value = if value == "Unavailable" {
                self.labels.text("Unavailable")
            } else {
                value
            };
            // Keep a CPU suffix on its baseline when it fits. Separate
            // graphics adapters get the same emphasis on different lines.
            let stacked = !detail.is_empty()
                && (title == "GPU"
                    || (title == "CPU"
                        && f.measure(value, BODY) + 4. + f.measure(detail, BODY) > col - 20.));
            let line_y = if stacked { 34. } else { 53. };
            let len = f.label(
                value,
                x + 10.,
                i18n::label_center(y + line_y, BODY),
                BODY,
                col - 20.,
                WINDOW_INK,
            );
            if !detail.is_empty() {
                let offset = if stacked { 0. } else { len + 4. };
                f.label(
                    detail,
                    x + 10. + offset,
                    i18n::label_center(y + 53., BODY),
                    BODY,
                    col - 20. - offset,
                    if title == "GPU" {
                        WINDOW_INK
                    } else {
                        WINDOW_CAPTION
                    },
                );
            }
        }
    }
}
impl Client for Settings {
    #[cfg(feature = "sdk-preferences")]
    fn history_buttons(&self) -> Option<(usize, usize)> {
        // The previous frame can still show navigation when a keyboard
        // action just opened an editor. Don't discard that new draft.
        if self.menu || self.pending.is_some() || self.detail_editor_open() {
            return None;
        }
        Some((navigation::BACK, navigation::FORWARD))
    }

    #[cfg(feature = "sdk-preferences")]
    fn wants_output_mode(&self) -> bool {
        self.page == DISPLAY
    }

    #[cfg(feature = "sdk-preferences")]
    fn window_title(&self) -> Option<&'static str> {
        Some(self.labels.text("Settings"))
    }

    #[cfg(feature = "sdk-preferences")]
    fn open_assistant(&mut self) -> bool {
        // Opening a draft must not disable the active field, drop its
        // selection or take over a pending save's reply channel.
        if self.pending.is_none() && self.draft.is_none() {
            self.draft = self.assistant.draft(self.labels, self.page);
            self.error = self
                .draft
                .is_none()
                .then(|| "FinnIntelligence unavailable".into());
        }
        // Consume Space even when busy to avoid activating a focused row.
        true
    }

    #[cfg(feature = "sdk-preferences")]
    fn work_pending(&self) -> bool {
        self.pending.is_some()
            || self.draft.is_some()
            || self.scale.pending()
            || self.brightness.work_pending()
            || self.modes.pending()
            || self.language.work_pending()
            || self.form.as_ref().is_some_and(|form| form.pending())
            || self.network.as_ref().is_some_and(network::Panel::pending)
            || self.mouse.pending()
            || self
                .security
                .as_ref()
                .is_some_and(security::Editor::pending)
            || self
                .schedules
                .as_ref()
                .is_some_and(schedules::Editor::pending)
            || self
                .wallpaper
                .as_ref()
                .is_some_and(wallpaper::Editor::pending)
            || self.audio.pending()
            || self.power_updates.pending()
            || self.network_updates.pending()
            || self.lists.iter().flatten().any(details::List::work_pending)
    }

    fn wants_clipboard(&self) -> bool {
        true
    }
    #[cfg(feature = "sdk-preferences")]
    fn wants_paste(&self) -> bool {
        true
    }
    #[cfg(feature = "sdk-preferences")]
    fn primary_paste_limit(&self) -> Option<usize> {
        Some(search::LIMIT)
    }
    #[cfg(all(feature = "sdk-preferences", target_os = "linux"))]
    fn file_dropped(&mut self, path: std::path::PathBuf, i: &mut Input) {
        if self.page == APPEARANCE
            && self.pending.is_none()
            && self
                .wallpaper
                .as_mut()
                .is_some_and(|editor| editor.drop_photo(path))
        {
            self.error = None;
            i.focus = Action::None;
        }
    }
    #[cfg(feature = "sdk-preferences")]
    fn paste_at(&mut self, control: usize, at: usize, text: &str) {
        if let Some(clock) = self.clock(control) {
            return clock.paste(text, Some(at));
        }
        self.paste_into(control, |field| field.paste_at(at, text));
    }
    #[cfg(feature = "sdk-preferences")]
    fn edit_state(&mut self, control: usize, _: window::EditState) -> Option<window::EditState> {
        if let Some(clock) = self.clock(control) {
            return Some(clock.edit_state());
        }
        if control == SEARCH {
            return Some(self.search.edit_state());
        }
        if self.pending.is_some() || self.menu {
            return None;
        }
        if control == users::directory::FILTER {
            let mut state = None;
            self.edit_accounts(|field| state = Some(field.edit_state()));
            return state;
        }
        let field = if let Some(editor) = &mut self.form {
            if editor.pending() {
                return None;
            }
            editor.field(control)?
        } else if let Some(panel) = &mut self.network {
            panel.field(control)?
        } else if self.page == LANGUAGE {
            self.language.field(control)?
        } else {
            return None;
        };
        Some(field.edit_state())
    }
    #[cfg(feature = "sdk-preferences")]
    fn select_text(&mut self, control: usize, selection: window::TextSelection) {
        if control == SEARCH {
            self.search.select(selection);
        } else if control == users::directory::FILTER {
            self.edit_accounts(|field| field.select(selection));
        } else if let Some(clock) = self
            .schedules
            .as_mut()
            .filter(|_| self.pending.is_none())
            .and_then(|panel| panel.field(control))
        {
            self.menu = false;
            clock.select(selection);
        } else if let Some(editor) = &mut self.form {
            self.menu = false;
            editor.select_text(control, selection);
        } else if let Some(field) = self
            .network
            .as_mut()
            .filter(|_| self.pending.is_none())
            .and_then(|panel| panel.field(control))
        {
            self.menu = false;
            field.select(selection);
        } else if self.page == LANGUAGE && self.pending.is_none() {
            self.menu = false;
            self.language.select_text(control, selection);
        }
    }
    #[cfg(feature = "sdk-preferences")]
    fn commit_text(&mut self, control: usize, text: &str) {
        if let Some(clock) = self.clock(control) {
            return clock.commit(text);
        }
        self.paste(control, text);
    }
    #[cfg(feature = "sdk-preferences")]
    fn paste(&mut self, control: usize, text: &str) {
        if let Some(clock) = self.clock(control) {
            return clock.paste(text, None);
        }
        self.paste_into(control, |field| field.paste(text));
    }
    fn paint(&mut self, f: &mut Frame, i: &mut Input, w: f32, h: f32) {
        let compact = w < 620.;
        self.reflow(compact, i);
        self.sync_detail_focus(i);
        #[cfg(feature = "sdk-preferences")]
        self.update_report_feedback(i);
        #[cfg(feature = "sdk-preferences")]
        if self.error.is_some()
            || (self.pending.is_some()
                && matches!(
                    self.operation,
                    Operation::SaveAppearance(_) | Operation::TrashPhoto
                ))
        {
            self.saved_appearance = None;
            i.dismiss_toast();
        } else if let Some(saved) = self.saved_appearance.take() {
            let (message, kind) = saved.message(self.labels);
            i.show_toast(message, kind);
        }
        // The sidebar badge and Sound controls must use the same reading.
        if self.page == SOUND && !self.menu {
            self.audio.present(i);
        }
        // Wait only for the chosen row's probe. Use normal activation so
        // missing capabilities and disabled controls stay unavailable.
        #[cfg(feature = "sdk-preferences")]
        if let Some(target) = self.pending_panel {
            let waiting = match (self.page, target) {
                (LANGUAGE, _) => self.language.waiting_for(target),
                (SOUND, _) => self.audio.reading_outputs(),
                (DISPLAY, modes::OPEN) => self.modes.pending(),
                (DISPLAY, brightness::OPEN) => self.brightness.pending(),
                (WIFI, network::SAVED) | (USERS, users::directory::FILTER) => {
                    self.list().is_some_and(|list| list.pending())
                }
                _ => false,
            };
            if self.menu || self.pending.is_some() || i.focus != Action::None {
                self.pending_panel = None;
            } else if !waiting {
                self.pending_panel = None;
                if self.page == SOUND {
                    self.audio.open_result(target, i);
                } else {
                    self.activate(target, i);
                }
            }
        }
        // Refresh runs in the editor, independent of the save worker.
        // A new keyboard destination supersedes the pending return.
        let waiting = self.pending.is_some();
        #[cfg(feature = "sdk-preferences")]
        let waiting = waiting
            || self
                .security
                .as_ref()
                .is_some_and(security::Editor::pending)
            || self
                .schedules
                .as_ref()
                .is_some_and(schedules::Editor::pending);
        if self.menu || i.focus != Action::None {
            self.deferred_focus = None;
        } else if !waiting {
            if let Some(id) = self.deferred_focus.take() {
                if matches!(self.page, APPEARANCE | USERS | GENERAL | NETWORK) {
                    i.focus = Action::Control(id);
                }
            }
        }
        let sidebar = if compact {
            0.
        } else {
            (w * 0.3125).round().min(250.)
        };
        let show_nav = !compact || self.menu;
        let detail = (!compact || !self.menu).then_some(sidebar);
        #[cfg(feature = "sdk-preferences")]
        f.window_background(w, h, detail);
        #[cfg(not(feature = "sdk-preferences"))]
        f.window_glass(w, h, detail);
        i.chrome(f, w);
        #[cfg(feature = "sdk-preferences")]
        i.edit_labels(window::EditLabels {
            cut: self.labels.text("Cut"),
            copy: self.labels.text("Copy"),
            paste: self.labels.text("Paste"),
            select_all: self.labels.text("Select All"),
        });
        if show_nav {
            f.label(
                self.labels.text("Settings"),
                SP_3,
                i18n::label_center(43., SECTION),
                SECTION,
                sidebar.max(150.),
                WINDOW_INK,
            );
            self.sidebar(f, i, if compact { w } else { sidebar }, h, compact);
        } else {
            self.sidebar.hide();
        }
        if compact && !self.menu {
            let title = format!("‹ {}", self.labels.text("Settings"));
            let width = (f.measure(&title, BODY).ceil() + 20.).clamp(104., 174.);
            let area = Area(8., 6., width, 28.);
            i.register(area, Action::Control(MENU));
            f.rect(
                area,
                R_SM,
                i.highlight(Action::Control(MENU)).unwrap_or(TILE),
                Some(if i.focus == Action::Control(MENU) {
                    f.theme.focus()
                } else {
                    HAIR_SOFT
                }),
            );
            f.label(&title, 18., 20., BODY, width - 14., WINDOW_INK);
        }
        if !compact || !self.menu {
            let heading = if self.page == ABOUT {
                "About this device"
            } else {
                PAGES[self.page].0
            };
            #[cfg(feature = "sdk-preferences")]
            let heading = self.network.as_ref().map_or(heading, |panel| panel.title);
            let busy = self.pending.is_some();
            let editing = self.detail_editor_open();
            let title = self.labels.text(heading);
            #[cfg(feature = "sdk-preferences")]
            let replaced = self.page == APPEARANCE
                && !editing
                && appearance::confirmation_in_heading(f, i, sidebar, w - sidebar, h, title);
            #[cfg(not(feature = "sdk-preferences"))]
            let replaced = false;
            if !replaced {
                f.label(
                    title,
                    sidebar + SP_3,
                    i18n::label_center(if compact { 49. } else { 43. }, SECTION),
                    SECTION,
                    w - sidebar - 24.,
                    WINDOW_INK,
                );
            }
            if !editing {
                self.history.paint(f, i, w, busy);
            }
            let page = self.page;
            let labels = self.labels;
            if page == DISPLAY {
                if !editing {
                    #[cfg(feature = "sdk-preferences")]
                    let extra =
                        self.modes
                            .available()
                            .then_some((modes::OPEN, "Display mode", true));
                    if let Some(list) = self.list() {
                        #[cfg(feature = "sdk-preferences")]
                        list.set_extra(extra);
                        #[cfg(feature = "sdk-preferences")]
                        list.set_summary(
                            i.output_mode().map(|mode| display::summary(mode, labels)),
                        );
                        list.paint(f, i, sidebar, w - sidebar, busy, labels);
                    }
                }
                #[cfg(feature = "sdk-preferences")]
                {
                    let width = w - sidebar;
                    if self.modes.visible {
                        self.modes.paint(f, i, sidebar, width, busy, labels);
                    } else if !self.brightness.visible {
                        let other = if !self.scale.visible && self.brightness.available() {
                            129.
                        } else {
                            0.
                        };
                        self.scale
                            .paint(f, i, sidebar, width - other, busy, self.labels);
                    }
                    if !self.scale.visible && !self.modes.visible {
                        self.brightness
                            .paint(f, i, sidebar, width, busy, self.labels);
                    }
                }
            } else if matches!(page, NETWORK | WIFI) && editing {
                #[cfg(feature = "sdk-preferences")]
                if let Some(editor) = &self.form {
                    editor.paint(f, i, sidebar, w - sidebar, busy, labels);
                } else if let Some(panel) = &mut self.network {
                    panel.paint(f, i, sidebar, w - sidebar, busy, labels);
                }
            } else if let Some(list) = self.list() {
                if page == USERS {
                    list.paint_with(f, i, (sidebar, w - sidebar), busy, labels, users::paint);
                } else {
                    #[cfg(feature = "sdk-preferences")]
                    if page == NETWORK {
                        i.button_enabled(
                            f,
                            Area(w - SP_3 - 110., 36., 110., 26.),
                            network::sharing::OPEN,
                            "Handshake",
                            false,
                            !busy,
                        );
                    }
                    list.paint(f, i, sidebar, w - sidebar, busy, labels);
                    #[cfg(feature = "sdk-preferences")]
                    if page == NETWORK && !busy {
                        network::links(f, i, sidebar, w - sidebar, labels);
                    }
                    #[cfg(feature = "sdk-preferences")]
                    if page == WIFI && !busy && list.footer_available() {
                        network::saved_link(f, i, sidebar, w - sidebar, labels);
                    }
                }
            } else if self.page == GENERAL {
                if !editing {
                    general::paint(f, i, sidebar, w - sidebar, busy, &self.general, labels);
                }
                #[cfg(feature = "sdk-preferences")]
                if let Some(editor) = &self.form {
                    editor.paint(f, i, sidebar, w - sidebar, busy, labels);
                } else if let Some(editor) = &self.security {
                    editor.paint(f, i, sidebar, w - sidebar, busy, labels);
                }
            } else if self.page == APPEARANCE {
                #[cfg(feature = "sdk-preferences")]
                if let Some(editor) = &mut self.schedules {
                    editor.paint(f, i, sidebar, w - sidebar, busy, labels);
                } else if let Some(editor) = &mut self.wallpaper {
                    editor.paint(f, i, sidebar, w - sidebar, busy, labels);
                }
                if !editing {
                    appearance::paint(f, i, sidebar, w - sidebar, busy, self.labels);
                    #[cfg(feature = "sdk-preferences")]
                    if !busy && self.error.is_none() {
                        appearance::schedule_notice(f, sidebar, w - sidebar, h, self.labels);
                    }
                }
            } else if self.page == SOUND {
                self.audio.paint(
                    f,
                    i,
                    (sidebar, w - sidebar),
                    self.pending.is_some(),
                    self.error.is_some(),
                    labels,
                );
            } else if self.page == LANGUAGE {
                #[cfg(feature = "sdk-preferences")]
                self.language.paint(f, i, sidebar, w - sidebar, busy);
            } else if self.page == MOUSE {
                #[cfg(feature = "sdk-preferences")]
                self.mouse
                    .paint(f, i, sidebar, w - sidebar, busy, self.labels);
            } else if self.page == INTELLIGENCE {
                #[cfg(feature = "sdk-preferences")]
                self.assistant
                    .paint(f, i, sidebar, w - sidebar, busy, labels);
            } else {
                self.about(f, i, sidebar, w - sidebar);
            }
        }
        let error = self.error.as_deref().map(|msg| self.labels.failure(msg));
        if let Some(msg) = error.as_deref().or_else(|| {
            self.pending.as_ref()?;
            Some(self.labels.text(match self.operation {
                Operation::SaveAppearance(_) => "Saving appearance…",
                #[cfg(feature = "sdk-preferences")]
                Operation::TrashPhoto => return None,
                #[cfg(feature = "sdk-preferences")]
                Operation::SaveSecurity => return None, // shown in the editor
                #[cfg(feature = "sdk-preferences")]
                Operation::SaveMode => return None,
                #[cfg(feature = "sdk-preferences")]
                Operation::SaveForm => return None,
                #[cfg(feature = "sdk-preferences")]
                Operation::SaveProfile => return None,
                #[cfg(feature = "sdk-preferences")]
                Operation::ChangeVpn => "Checking VPN connection…",
                #[cfg(feature = "sdk-preferences")]
                Operation::ChangeWifi => "Checking Wi-Fi connection…",
                Operation::OpenSettings => "Opening Settings…",
                #[cfg(feature = "sdk-preferences")]
                Operation::OpenSignIn => "Opening sign-in page…",
                #[cfg(feature = "sdk-preferences")]
                Operation::OpenAssistant => "Opening FinnIntelligence…",
            }))
        }) {
            let color = if self.error.is_some() {
                DANGER
            } else {
                WINDOW_HINT
            };
            if compact && self.menu {
                f.label(msg, 120., 43., LABEL, w - 132., color);
            } else {
                let x = sidebar + SP_3;
                let available = w - x - SP_3;
                let y = if f.measure(msg, LABEL) > available {
                    h - 17.
                } else {
                    h - 14.
                };
                i18n::wrapped(f, msg, x, y, LABEL, available, color);
            }
        }
    }
    fn activate(&mut self, id: usize, i: &mut Input) {
        self.sync_detail_focus(i);
        #[cfg(feature = "sdk-preferences")]
        if self.pending_panel.take().is_some() && id == navigation::BACK {
            return;
        }
        // A second input event may be queued before a page change or a
        // replacement snapshot has reached the screen.
        if self.list().is_some_and(|list| list.stale_action(id)) {
            return;
        }
        if id == wifi::OPEN_NETWORK {
            if self.page == WIFI
                && !self.menu
                && self.pending.is_none()
                && self
                    .list()
                    .is_some_and(|list| !list.pending() && list.editable(id))
            {
                self.visit(NETWORK, i);
            }
            return;
        }
        if id == COPY_DETAILS {
            if self.page == ABOUT && !self.menu && self.pending.is_none() {
                if let Some(text) = self.about_report.as_deref() {
                    i.copy(text);
                    #[cfg(feature = "sdk-preferences")]
                    self.report_requested(i, id);
                }
            }
            return;
        }
        #[cfg(feature = "sdk-preferences")]
        if id == network::COPY_REPORT {
            if self.page == NETWORK && !self.menu && self.pending.is_none() && self.form.is_none() {
                if let Some(report) = self.network.as_ref().and_then(network::Panel::report) {
                    i.copy(report);
                    self.report_requested(i, id);
                }
            }
            return;
        }
        #[cfg(feature = "sdk-preferences")]
        if matches!(self.page, NETWORK | WIFI) && self.pending.is_none() && self.form.is_none() {
            if let Some(panel) = &mut self.network {
                if matches!(panel.entry, network::VPN | network::ADAPTERS)
                    && details::is_connection_target(id)
                {
                    if let Some(result) = panel.request_connection(id) {
                        self.error = None;
                        self.operation = if panel.entry == network::VPN {
                            Operation::ChangeVpn
                        } else {
                            Operation::ChangeWifi
                        };
                        self.pending = Some(result);
                    }
                    return;
                }
                if id > MENU && id != search::CLEAR && panel.handles(id) {
                    self.menu = false;
                    self.error = None;
                    if let Some(result) = panel.edit(id, i) {
                        self.operation = Operation::SaveProfile;
                        self.pending = Some(result);
                    }
                    return;
                }
                if id == details::REFRESH {
                    self.error = None;
                }
                match id {
                    network::BACK | navigation::BACK => {
                        self.error = None;
                        self.network = panel.back(i, self.lists[self.page].as_mut());
                        return;
                    }
                    navigation::FORWARD
                    | network::DETAILS
                    | network::APPLE_WIFI
                    | network::VPN
                    | network::SAVED
                    | proxy::OPEN => return,
                    _ if panel.open_item(id) => {
                        self.error = None;
                        i.focus = Action::None;
                        return;
                    }
                    _ => {}
                }
            } else if self.page == NETWORK && id == details::REFRESH {
                self.error = None;
            } else if self.page == NETWORK && id == network::SIGN_IN {
                if !self.menu && self.list().is_some_and(|list| list.editable(id)) {
                    self.error = None;
                    self.operation = Operation::OpenSignIn;
                    self.pending = Some(network::open_sign_in());
                    i.focus = Action::None;
                }
                return;
            } else if (self.page == NETWORK
                && (matches!(id, network::DETAILS | network::VPN)
                    || (id == network::APPLE_WIFI
                        && !self.menu
                        && self.list().is_some_and(|list| list.editable(id)))))
                || (self.page == WIFI
                    && id == network::SAVED
                    && self.list().is_some_and(|list| list.footer_available()))
            {
                self.menu = false;
                self.error = None;
                self.network = network::Panel::open(id);
                i.focus = Action::None;
                return;
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.pending.is_none()
            && id > MENU
            && id != search::CLEAR
            && (self.form.is_some()
                || (id == network::IMPORT
                    && self
                        .network
                        .as_ref()
                        .is_some_and(network::Panel::can_import))
                || (self.page == NETWORK
                    && matches!(id, proxy::OPEN | network::sharing::OPEN)
                    && self.network.is_none())
                || (self.page == GENERAL
                    && matches!(id, hostname::OPEN | general::system::OPEN)
                    && self.security.is_none()))
        {
            self.menu = false;
            self.error = None;
            if matches!(id, navigation::BACK | form::CANCEL) {
                if let Some(form) = self.form.take() {
                    i.focus = Action::Control(form.opener());
                }
                if self.page == GENERAL {
                    self.general = general::read();
                }
            } else if let Some(editor) = &mut self.form {
                if let Some(result) = editor.activate(id, i) {
                    if editor.opener() == network::sharing::OPEN {
                        if let Action::Control(target) = i.focus {
                            self.defer_focus(target, i);
                        }
                    }
                    self.operation = Operation::SaveForm;
                    self.pending = Some(result);
                }
            } else {
                self.form = Some(if id == network::IMPORT {
                    Box::new(network::Import::default())
                } else if id == hostname::OPEN {
                    Box::new(hostname::Editor::open())
                } else if id == general::system::OPEN {
                    Box::new(general::system::Info::read())
                } else if id == network::sharing::OPEN {
                    Box::new(network::sharing::Sharing::open())
                } else {
                    Box::new(proxy::Editor::open())
                });
                i.focus = Action::None;
            }
            return;
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == GENERAL && self.pending.is_none() && id > MENU && id != search::CLEAR {
            if let Some(editor) = &mut self.security {
                if matches!(id, security::CANCEL | navigation::BACK) {
                    self.error = None;
                    self.deferred_focus = None;
                    self.security = None;
                    i.focus = Action::Control(security::OPEN);
                } else if id == security::WALLPAPER && editor.can_open_wallpaper() {
                    self.error = None;
                    self.history.visit(GENERAL, APPEARANCE);
                    self.open(APPEARANCE);
                    self.wallpaper = Some(wallpaper::Editor::for_lock());
                    i.focus = Action::None;
                } else if id == security::REFRESH && !editor.pending() {
                    self.error = None;
                    *editor = security::Editor::open();
                    self.defer_focus(id, i);
                } else if let Some(rx) = editor.activate(id) {
                    self.error = None;
                    self.pending = Some(rx);
                    self.operation = Operation::SaveSecurity;
                    self.defer_focus(id, i);
                }
                return;
            }
            if id == security::OPEN {
                self.menu = false;
                self.error = None;
                self.security = Some(security::Editor::open());
                i.focus = Action::None;
                return;
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == DISPLAY
            && self.pending.is_none()
            && !self.scale.visible
            && id > MENU
            && id != search::CLEAR
        {
            if self.modes.visible || (!self.brightness.visible && id == modes::OPEN) {
                self.menu = false;
                self.error = None;
                if let Some(result) = self.modes.activate(id, i) {
                    self.operation = Operation::SaveMode;
                    self.pending = Some(result);
                }
                return;
            }
            if self.brightness.visible || id == brightness::OPEN {
                self.menu = false;
                self.error = None;
                self.brightness.activate(
                    if id == navigation::BACK {
                        brightness::CLOSE
                    } else {
                        id
                    },
                    i,
                );
                if !self.brightness.visible {
                    if let Some(list) = self.list() {
                        list.refresh();
                    }
                }
                return;
            }
            if id == details::REFRESH {
                self.brightness.refresh();
                self.modes.refresh();
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == DISPLAY
            && self.pending.is_none()
            && id > MENU
            && id != search::CLEAR
            && (self.scale.visible || id == scale::OPEN)
        {
            self.menu = false;
            self.error = None;
            self.scale.activate(
                if id == navigation::BACK {
                    scale::CLOSE
                } else {
                    id
                },
                i,
            );
            return;
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == LANGUAGE
            && self.pending.is_none()
            && id >= language::OPEN
            && id != language::MORE
        {
            self.menu = false;
            self.error = None;
            self.language.activate(id, i);
            return;
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == APPEARANCE && self.pending.is_none() && id > MENU && id != search::CLEAR {
            if let Some(editor) = &mut self.wallpaper {
                self.error = None;
                if matches!(id, wallpaper::CANCEL | navigation::BACK) {
                    if let Some(previous) = editor.dismiss_review() {
                        i.focus = Action::Control(previous);
                    } else if editor.dismiss_picker() {
                        i.focus = Action::Control(wallpaper::ADD);
                    } else {
                        self.wallpaper = None;
                        i.focus = Action::Control(wallpaper::OPEN);
                    }
                } else if id == wallpaper::CONFIRM {
                    if let Some(request) = editor.removal() {
                        let (tx, rx) = mpsc::channel();
                        i.dismiss_toast();
                        self.operation = Operation::TrashPhoto;
                        self.pending = Some(rx);
                        i.focus = Action::None;
                        std::thread::spawn(move || {
                            let _ = tx.send(request.submit());
                        });
                    }
                } else if let Some(change) = editor.activate(id) {
                    let notice = change.notice().map(appearance::Saved::Wallpaper);
                    i.dismiss_toast();
                    self.save_appearance(id, i, notice, move || change.save());
                } else if editor.reviewing() || id == wallpaper::OPTIONS {
                    i.focus = Action::Control(wallpaper::CANCEL);
                } else if editor.pending() {
                    // Refresh can replace the assignments behind a reset.
                    if id == wallpaper::REFRESH {
                        self.saved_appearance = None;
                        i.dismiss_toast();
                    }
                    i.focus = Action::None;
                }
                return;
            }
            if let Some(editor) = &mut self.schedules {
                self.error = None;
                if matches!(id, schedules::CANCEL | navigation::BACK) {
                    self.deferred_focus = None;
                    self.schedules = None;
                    i.focus = Action::Control(schedules::OPEN);
                } else if id == schedules::REFRESH && !editor.pending() {
                    *editor = schedules::Editor::open();
                    self.defer_focus(id, i);
                } else if let Some((before, after)) = editor.activate(id) {
                    self.save_appearance(id, i, None, move || before.save(after).map(|_| ()));
                }
                return;
            }
            if id == wallpaper::OPEN {
                i.dismiss_toast();
                self.error = None;
                self.wallpaper = Some(wallpaper::Editor::open());
                i.focus = Action::None;
                return;
            }
            if id == schedules::OPEN {
                i.dismiss_toast();
                self.error = None;
                self.schedules = Some(schedules::Editor::open());
                i.focus = Action::None;
                return;
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == MOUSE && self.pending.is_none() && !self.menu && self.mouse.navigate(id, i)
        {
            return;
        }
        if matches!(id, navigation::BACK | navigation::FORWARD) {
            if self.pending.is_some() {
                return;
            }
            // Close one level just as Escape would. A queued Forward
            // must not replace a newly opened picker or account.
            if self.subpage_open() {
                if id == navigation::BACK && !self.menu {
                    self.close_subpage(i);
                }
            } else if let Some(page) = self.history.take(self.page, id) {
                self.error = None;
                self.open(page);
                i.focus = Action::None;
            }
            return;
        }
        if id == search::CLEAR {
            self.search.clear();
            i.focus = Action::Control(SEARCH);
            return;
        }
        if id == MENU {
            self.focus_search(i);
            return;
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == USERS && self.pending.is_none() && !self.menu {
            if users::directory::handles(id) {
                if let Some(list) = self.list() {
                    list.account_action(id, i);
                }
                return;
            }
            if id == users::directory::FILTER {
                // A short or unavailable account list has no filter. Keep
                // an existing query intact when returning through search.
                if self.edit_accounts(|_| {}) {
                    i.focus = Action::Control(id);
                }
                return;
            }
            if id == users::directory::CLEAR && self.edit_accounts(search::Search::clear) {
                i.focus = Action::Control(users::directory::FILTER);
                return;
            }
            if let Some(avatar) = users::avatar::choice(id) {
                if self.list().is_some_and(|list| list.avatar_visible()) {
                    self.save_appearance(id, i, None, move || avatar.save());
                }
                return;
            }
        }
        if id > MENU && id != details::MORE && self.pending.is_none() {
            if let Some(list) = self.list() {
                list.activate(id);
                return;
            }
        }
        if self.page == SOUND
            && !self.menu
            && id > MENU
            && id != sound::MORE
            && self.pending.is_none()
        {
            self.audio.control(id, i);
            return;
        }
        if self.page == APPEARANCE && self.pending.is_none() {
            if let Some(preference) = appearance::preference(id) {
                let accent = match preference {
                    finn_native::preferences::Preference::Accent(rgb) => {
                        Some(appearance::Saved::Accent(rgb))
                    }
                    _ => None,
                };
                self.save_appearance(id, i, accent, move || preference.save());
                return;
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == MOUSE && id > MENU && id != mouse::MORE && self.pending.is_none() {
            if !self.menu {
                self.mouse.activate(id, i);
            }
            return;
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == INTELLIGENCE && id > MENU && id != assistant::MORE && self.pending.is_none()
        {
            if !self.menu {
                self.error = None;
                self.pending = self.assistant.activate(id);
                self.operation = Operation::OpenAssistant;
            }
            return;
        }
        let more = (self.list().is_some() && id == details::MORE)
            || matches!(
                (self.page, id),
                (GENERAL, general::MORE) | (SOUND, sound::MORE) | (APPEARANCE, appearance::MORE)
            );
        #[cfg(feature = "sdk-preferences")]
        let more = more
            || (self.page == MOUSE && id == mouse::MORE && !self.mouse.sizing && !self.menu)
            || (self.page == INTELLIGENCE && id == assistant::MORE && !self.menu)
            || (self.page == LANGUAGE
                && !self.language.editing()
                && !self.language.pending()
                && id == language::MORE);
        let link = if self.page == GENERAL {
            general::target(id)
        } else {
            None
        };
        if self.pending.is_some() {
            return;
        }
        // Resolve the visible caption before visit clears the search.
        // General links and the full Settings button are not search rows.
        let results = (!more && link.is_none()).then(|| self.results());
        if results.as_ref().is_some_and(|r| !r.pages.contains(&id)) {
            return;
        }
        let id = link.unwrap_or(id);
        if is_native(id) && !more {
            #[cfg(feature = "sdk-preferences")]
            let editor = results.and_then(|r| r.editor(id));
            // Different search captions can name the same editor.
            // Starting another read would discard its unsaved choices.
            #[cfg(feature = "sdk-preferences")]
            if id == self.page && editor.is_some_and(|action| self.editing_draft(action)) {
                if let Some(gallery) = &mut self.wallpaper {
                    gallery.return_from_search();
                }
                self.menu = false;
                self.search.clear();
                i.focus = Action::None;
                return;
            }
            // Refocus the visible sample without leaving the page. A fresh
            // visit would discard the text and start another layout read.
            #[cfg(feature = "sdk-preferences")]
            if id == LANGUAGE
                && self.page == LANGUAGE
                && editor == Some(language::TEST)
                && self.language.can_test()
            {
                self.search.clear();
                return self.activate(language::TEST, i);
            }
            self.visit(id, i);
            #[cfg(feature = "sdk-preferences")]
            if let Some(action) = editor {
                // Never attach a search to a pending save.
                match (id, action) {
                    (LANGUAGE, _) => {
                        self.pending_panel = self.language.loading_for(action).then_some(action);
                    }
                    (SOUND, _) => {
                        self.pending_panel = self.audio.reading_outputs().then_some(action);
                    }
                    (WIFI, network::SAVED) => {
                        self.pending_panel = self.lists[WIFI]
                            .as_ref()
                            .is_some_and(details::List::reading_wifi_inventory)
                            .then_some(action);
                    }
                    (DISPLAY, modes::OPEN) | (USERS, users::directory::FILTER) => {
                        self.pending_panel = Some(action);
                    }
                    (DISPLAY, brightness::OPEN) => {
                        self.pending_panel = (!self.brightness.saving()).then_some(action);
                    }
                    _ => self.activate(action, i),
                }
            }
            return;
        }
        self.error = None;
        let (tx, rx) = mpsc::channel();
        self.operation = Operation::OpenSettings;
        self.pending = Some(rx);
        let page = PAGES[if more { self.page } else { id }].1;
        std::thread::spawn(move || {
            let _ = tx.send(launch_full(page).map_err(|e| format!("Cannot open Settings — {e}")));
        });
    }
    fn poll(&mut self) -> bool {
        let mut device_changed = self.audio.poll(self.page == SOUND && !self.menu);
        // Check before List::poll consumes a manual refresh, even if its
        // worker has already finished.
        let active = self.lists[POWER]
            .as_mut()
            .filter(|_| self.page == POWER && !self.menu);
        let now = std::time::Instant::now();
        device_changed |= self.power_updates.poll(active, now);
        #[cfg(feature = "sdk-preferences")]
        {
            device_changed |= self.refresh_preferences();
            if let Some(result) = self.draft.as_ref().and_then(request_result) {
                self.draft = None;
                if let Err(message) = result {
                    self.assistant.refresh();
                    if self.pending.is_none() && self.error.is_none() {
                        self.error = Some(message);
                    }
                }
                device_changed = true;
            }
            device_changed |= self.mouse.poll() && self.page == MOUSE;
            device_changed |= self.scale.poll() && self.page == DISPLAY;
            device_changed |=
                self.brightness.poll(self.page == DISPLAY && !self.menu) && self.page == DISPLAY;
            device_changed |= self.modes.poll() && self.page == DISPLAY;
            device_changed |=
                self.language.poll(self.page == LANGUAGE && !self.menu) && self.page == LANGUAGE;
            if let Some(editor) = &mut self.form {
                device_changed |= editor.poll();
            }
            if let Some(panel) = &mut self.network {
                device_changed |= panel.poll();
            }
            if let Some(editor) = &mut self.schedules {
                device_changed |= editor.poll();
            }
            if let Some(editor) = &mut self.wallpaper {
                device_changed |= editor.poll();
            }
            if let Some(editor) = &mut self.security {
                device_changed |= editor.poll();
            }
        }
        let visible = !self.menu && self.pending.is_none();
        #[cfg(feature = "sdk-preferences")]
        let visible = visible && self.network.is_none() && self.form.is_none();
        let active = self.lists[NETWORK]
            .as_mut()
            .filter(|_| visible && self.page == NETWORK);
        device_changed |= self.network_updates.poll(active, now);
        for (index, list) in self.lists.iter_mut().enumerate() {
            if let Some(list) = list {
                device_changed |= list.poll_radio(visible && index == self.page, now);
                device_changed |= list.poll() && index == self.page;
            }
        }
        let Some(result) = self.pending.as_ref().and_then(request_result) else {
            return device_changed;
        };
        self.error = result.err();
        #[cfg(feature = "sdk-preferences")]
        if let Operation::SaveAppearance(notice) = self.operation {
            if self.error.is_none() {
                self.saved_appearance = notice;
                // Successful editor saves return to the parent. On failure
                // the draft stays open, so the original Save is still valid.
                self.deferred_focus = self.deferred_focus.map(|id| {
                    if self.wallpaper.is_some() {
                        wallpaper::OPEN
                    } else if self.schedules.is_some() {
                        schedules::OPEN
                    } else {
                        id
                    }
                });
                self.schedules = None;
                self.wallpaper = None;
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.operation == Operation::TrashPhoto {
            if let Some(editor) = &mut self.wallpaper {
                self.saved_appearance = editor
                    .removed(self.error.take())
                    .map(appearance::Saved::Wallpaper);
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.operation == Operation::SaveSecurity {
            let target =
                if let (Some(editor), Some(error)) = (&mut self.security, self.error.take()) {
                    editor.save_failed(error);
                    // A conflicting interval must be reloaded before another save.
                    security::REFRESH
                } else {
                    self.security = None;
                    security::OPEN
                };
            self.deferred_focus = self.deferred_focus.map(|_| target);
        }
        #[cfg(feature = "sdk-preferences")]
        if self.operation == Operation::SaveMode {
            self.modes.finished(self.error.take());
        }
        #[cfg(feature = "sdk-preferences")]
        if self.operation == Operation::SaveForm {
            if let Some(editor) = &mut self.form {
                editor.finished(self.error.take());
            }
            if let Some(panel) = &mut self.network {
                // An import can finish after the service timed out.
                panel.list.refresh();
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if matches!(
            self.operation,
            Operation::SaveProfile | Operation::ChangeVpn | Operation::ChangeWifi
        ) {
            if let Some(panel) = &mut self.network {
                panel.finished(self.error.is_none());
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.operation == Operation::OpenAssistant && self.error.is_some() {
            self.assistant.refresh();
        }
        #[cfg(feature = "sdk-preferences")]
        if self.operation == Operation::OpenSignIn {
            if let Some(list) = &mut self.lists[NETWORK] {
                list.refresh();
            }
        }
        self.pending = None;
        true
    }
    #[cfg(feature = "sdk-preferences")]
    fn scroll_pixels(&mut self, at: (f32, f32), distance: f32, i: &mut Input) -> bool {
        if self.pending.is_some() {
            return false;
        }
        self.sidebar.scroll_by(at, distance, &mut i.focus)
            || (!self.menu && self.page == SOUND && self.audio.scroll_by(at, distance, i))
            || (!self.menu && self.page == LANGUAGE && self.language.scroll_by(at, distance, i))
            || (!self.menu && self.page == DISPLAY && self.modes.scroll_by(at, distance, i))
            || (!self.menu && self.page == DISPLAY && self.brightness.scroll_by(at, distance, i))
            || (!self.menu
                && self.form.is_none()
                && !self.network.as_ref().is_some_and(network::Panel::editing)
                && !self.scale.visible
                && !self.modes.visible
                && !self.brightness.visible
                && matches!(
                    self.page,
                    WIFI | BLUETOOTH | NETWORK | DISPLAY | POWER | COMPAT | USERS
                )
                && self
                    .list()
                    .is_some_and(|list| list.scroll_pixels(at, distance, i)))
    }
    #[cfg(feature = "sdk-preferences")]
    fn scroll_page(&mut self, at: (f32, f32), page: NamedKey, i: &mut Input) {
        if self.pending.is_none()
            && !self
                .sidebar
                .scroll(at, page == NamedKey::PageDown, &mut i.focus)
        {
            // The pointer is over the detail pane. A keyboard focus
            // ring in the sidebar must not redirect this wheel step.
            self.handle_key(&Key::Named(page), i);
        }
    }
    fn key(&mut self, key: &Key, i: &mut Input) {
        // Another key may follow Tab before the next frame.
        self.sync_detail_focus(i);
        if let (Key::Named(k), Action::Control(id)) = (key, i.focus) {
            // Shift+Space types a space in a field. It must not activate
            // the selected row or apply a setting such as a manual theme.
            if *k == NamedKey::Space && i.shift && id != SEARCH {
                #[cfg(feature = "sdk-preferences")]
                if self.edit_state(id, window::EditState::Empty).is_some() {
                    self.handle_key(key, i);
                }
                return;
            }
            if !i.shortcut && self.pending.is_none() {
                if id <= SEARCH && self.sidebar_key(*k, id, i) {
                    return;
                }
                if *k == NamedKey::Space && self.page_space(id, i) {
                    return;
                }
            }
        }
        self.handle_key(key, i);
    }
}

impl Settings {
    fn list_button_enabled(&mut self, id: usize) -> bool {
        // A network subpage has its own list. Forms and display
        // editors replace the list even before the next frame.
        #[cfg(feature = "sdk-preferences")]
        if self.form.is_some()
            || self.network.as_ref().is_some_and(network::Panel::editing)
            || (self.page == DISPLAY && self.detail_editor_open())
        {
            return false;
        }
        self.list().is_some_and(|list| list.page_button_enabled(id))
    }

    fn page_space(&mut self, id: usize, i: &mut Input) -> bool {
        // Consume stale navigation keys too. A form could otherwise
        // interpret a previous frame's Back button as Cancel.
        let split = self.layout == Layout::Split;
        let overview = (split || !self.menu) && !self.detail_editor_open();
        let visible = match id {
            MENU => matches!(self.layout, Layout::Compact | Layout::CompactForFocus) && !self.menu,
            search::CLEAR => (split || self.menu) && !self.search.text().is_empty(),
            navigation::BACK | navigation::FORWARD => overview,
            details::PREVIOUS | details::NEXT | details::REFRESH | details::MORE => {
                (split || !self.menu) && self.list_button_enabled(id)
            }
            appearance::MORE => self.page == APPEARANCE && overview,
            #[cfg(feature = "sdk-preferences")]
            network::DETAILS | proxy::OPEN | network::VPN | network::sharing::OPEN => {
                self.page == NETWORK && overview
            }
            #[cfg(feature = "sdk-preferences")]
            network::SAVED => {
                self.page == WIFI
                    && overview
                    && self.list().is_some_and(|list| list.footer_available())
            }
            #[cfg(feature = "sdk-preferences")]
            network::BACK => {
                matches!(self.page, WIFI | NETWORK)
                    && !self.menu
                    && self.form.is_none()
                    && self.network.as_ref().is_some_and(|panel| !panel.editing())
            }
            #[cfg(feature = "sdk-preferences")]
            _ if self.assistant.space_button(id) => self.page == INTELLIGENCE && overview,
            #[cfg(feature = "sdk-preferences")]
            _ if self.page == MOUSE && self.mouse.space_button(id) => !self.menu,
            sound::MORE => self.page == SOUND && !self.menu && !self.audio.choosing(),
            #[cfg(feature = "sdk-preferences")]
            language::MORE => self.page == LANGUAGE && overview && !self.language.pending(),
            #[cfg(feature = "sdk-preferences")]
            hostname::OPEN | general::system::OPEN | security::OPEN => {
                self.page == GENERAL && overview
            }
            #[cfg(feature = "sdk-preferences")]
            schedules::OPEN | wallpaper::OPEN => self.page == APPEARANCE && overview,
            #[cfg(feature = "sdk-preferences")]
            scale::OPEN => self.page == DISPLAY && overview && !self.scale.pending(),
            #[cfg(feature = "sdk-preferences")]
            modes::OPEN => self.page == DISPLAY && overview && self.modes.available(),
            #[cfg(feature = "sdk-preferences")]
            brightness::OPEN if self.page == DISPLAY => {
                overview && !self.brightness.pending() && self.brightness.available()
            }
            _ if id == general::MORE || general::target(id).is_some() => {
                self.page == GENERAL && overview
            }
            _ => return false,
        };
        if !visible || i.shift {
            return true;
        }
        // Also require an enabled target in the presented frame on SDKs
        // with keyboard choice support. Cancel any held pointer press.
        #[cfg(feature = "sdk-preferences")]
        if i.choice_key(NamedKey::Space, id..id + 1).is_none() {
            return true;
        }
        #[cfg(not(feature = "sdk-preferences"))]
        {
            i.pressed = Action::None;
        }
        self.activate(id, i);
        true
    }

    // Handle a focused row before an open detail editor can consume
    // its keys. Search itself keeps Space, Home and End for editing.
    fn sidebar_key(&mut self, key: NamedKey, id: usize, i: &mut Input) -> bool {
        use NamedKey::{ArrowDown, ArrowUp, End, Enter, Home, PageDown, PageUp, Space};
        let next = match key {
            Enter | Space if id < SEARCH => {
                self.activate(id, i);
                return true;
            }
            ArrowDown | ArrowUp => {
                // A filter can change before the new targets are painted.
                let pages = self.results().pages;
                let row = pages.iter().position(|&page| page == id);
                match (row, key) {
                    (None, ArrowUp) => pages.last(),
                    (None, _) => pages.first(),
                    (Some(n), ArrowUp) => pages[..n].last(),
                    (Some(n), _) => pages.get(n + 1),
                }
                .copied()
            }
            Home if id < SEARCH => self.results().pages.first().copied(),
            End if id < SEARCH => self.results().pages.last().copied(),
            PageDown | PageUp if id < SEARCH => {
                self.sidebar
                    .page(&self.results().pages, id, key == PageDown)
            }
            _ => return false,
        };
        i.focus = Action::Control(next.unwrap_or(SEARCH));
        true
    }

    fn handle_key(&mut self, key: &Key, i: &mut Input) {
        if let Some(action) = navigation::shortcut(key, i) {
            self.activate(action, i);
            return;
        }
        #[cfg(feature = "sdk-preferences")]
        if matches!(key, Key::Named(NamedKey::Escape) | Key::Character(_)) {
            self.pending_panel = None;
        }
        #[cfg(feature = "sdk-preferences")]
        if self.network.is_some()
            && self.form.is_none()
            && !self.menu
            && i.focus != Action::Control(SEARCH)
            && self.pending.is_none()
            && matches!(key, Key::Named(NamedKey::Escape))
        {
            return self.activate(network::BACK, i);
        }
        #[cfg(feature = "sdk-preferences")]
        if !self.menu
            && self.pending.is_none()
            && (search::edits_text(key)
                || (self.schedules.is_some()
                    && matches!(key, Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown))))
            && !(i.shortcut && matches!(key,Key::Character(s) if s.eq_ignore_ascii_case("f")))
        {
            if let Action::Control(id) = i.focus {
                if let Some(clock) = self.clock(id) {
                    clock.key(key, i);
                    return;
                }
                if id == users::directory::FILTER && self.edit_accounts(|field| field.edit(key, i))
                {
                    return;
                }
                if let Some(field) = self.network.as_mut().and_then(|panel| panel.field(id)) {
                    field.edit(key, i);
                    return;
                }
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if !self.menu && self.pending.is_none() && !i.shortcut && i.focus != Action::Control(SEARCH)
        {
            if let (Some(panel), Key::Named(k)) = (&mut self.network, key) {
                if panel.editing() {
                    if let Some(id) = panel.key(*k, i) {
                        return self.activate(id, i);
                    }
                    if panel.navigate(*k, i) || matches!(k, NamedKey::PageUp | NamedKey::PageDown) {
                        return;
                    }
                } else if *k == NamedKey::F5 {
                    self.error = None;
                }
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if let Some(editor) = &mut self.form {
            if !self.menu
                && self.pending.is_none()
                && i.focus != Action::Control(SEARCH)
                && !(i.shortcut && matches!(key, Key::Character(s) if s.eq_ignore_ascii_case("f")))
            {
                if let Some(id) = editor.key(key, i) {
                    return self.activate(id, i);
                }
                if !matches!(key, Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown)) {
                    return;
                }
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == LANGUAGE
            && !self.menu
            && self.pending.is_none()
            && i.focus != Action::Control(SEARCH)
            && !(i.shortcut && matches!(key, Key::Character(s) if s.eq_ignore_ascii_case("f")))
            && self.language.key(key, i)
        {
            return;
        }
        if i.shortcut {
            if matches!(key, Key::Character(s) if s.eq_ignore_ascii_case("f")) {
                self.focus_search(i);
                self.search.select_all();
            } else if i.focus == Action::Control(SEARCH) {
                self.search.edit(key, i);
            }
            return;
        }
        #[cfg(feature = "sdk-preferences")]
        if self.security.is_some()
            && !self.menu
            && self.pending.is_none()
            && i.focus != Action::Control(SEARCH)
        {
            let action = match key {
                Key::Named(NamedKey::Escape) => Some(security::CANCEL),
                Key::Named(NamedKey::F5) => Some(security::REFRESH),
                Key::Named(k) => security::button_key(*k, i),
                _ => None,
            };
            if let Some(action) = action {
                return self.activate(action, i);
            }
        }
        if matches!(self.page, WIFI | BLUETOOTH | NETWORK) && !self.menu && self.pending.is_none() {
            if let (Key::Named(NamedKey::Space), Action::Control(id)) = (key, i.focus) {
                #[cfg(feature = "sdk-preferences")]
                if self
                    .network
                    .as_ref()
                    .is_some_and(|p| !p.editing() && p.list.interface(id).is_some())
                {
                    return self.activate(id, i);
                }
                if details::is_radio_target(id) {
                    return self.activate(id, i);
                }
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == APPEARANCE
            && !self.menu
            && self.pending.is_none()
            && i.focus != Action::Control(SEARCH)
        {
            if let Some(editor) = &self.wallpaper {
                match key {
                    Key::Named(NamedKey::Delete) => {
                        if let Some(id) = editor.delete_target(i.focus) {
                            return self.activate(id, i);
                        }
                    }
                    Key::Named(NamedKey::Escape) => return self.activate(wallpaper::CANCEL, i),
                    Key::Named(NamedKey::F5) => return self.activate(wallpaper::REFRESH, i),
                    Key::Named(NamedKey::Backspace) => return self.activate(wallpaper::UP, i),
                    Key::Named(NamedKey::PageDown) => return self.activate(wallpaper::NEXT, i),
                    Key::Named(NamedKey::PageUp) => return self.activate(wallpaper::PREV, i),
                    Key::Named(NamedKey::Home) => return self.activate(wallpaper::HOME, i),
                    Key::Named(NamedKey::End) => return self.activate(wallpaper::END, i),
                    Key::Named(
                        k @ (NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Space),
                    ) => {
                        if let Some(id) = editor.key(*k, i) {
                            self.activate(id, i);
                        }
                        return;
                    }
                    _ => {}
                }
            }
            if self.schedules.is_some() {
                match key {
                    Key::Named(NamedKey::Escape) => return self.activate(schedules::CANCEL, i),
                    Key::Named(NamedKey::F5) => return self.activate(schedules::REFRESH, i),
                    Key::Named(NamedKey::Space) => {
                        if let Some(id) = schedules::Editor::space_button(i) {
                            self.activate(id, i);
                        }
                        return;
                    }
                    _ => {}
                }
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == USERS && !self.menu && self.pending.is_none() && !i.shortcut {
            if matches!(key, Key::Named(NamedKey::Escape))
                && i.focus != Action::Control(SEARCH)
                && self
                    .list()
                    .is_some_and(|list| list.account_action(users::directory::CLOSE, i))
            {
                return;
            }
            if let (Key::Named(k), Action::Control(id)) = (key, i.focus) {
                if *k == NamedKey::F5 && users::directory::handles(id) {
                    // A new snapshot can put another user under the same
                    // row index, even if the read finishes before repaint.
                    i.focus = Action::Control(details::REFRESH);
                    return self.activate(details::REFRESH, i);
                }
                if id == users::directory::FILTER && *k == NamedKey::Escape {
                    self.edit_accounts(search::Search::clear);
                    i.focus = Action::None;
                    return;
                }
                if self
                    .list()
                    .is_some_and(|list| list.navigate_accounts(*k, i))
                {
                    return;
                }
                if users::avatar::navigate(*k, i) {
                    return;
                }
                if *k == NamedKey::Space
                    && (users::avatar::choice(id).is_some()
                        || users::directory::handles(id)
                        || id == users::directory::CLEAR)
                {
                    // The detail takes the row's focus before its Close
                    // button appears. Require the new target on screen.
                    if i.choice_key(*k, id..id + 1).is_some() {
                        self.activate(id, i);
                    }
                    return;
                }
            }
        }
        if self.page == APPEARANCE && !self.menu && self.pending.is_none() && !i.shortcut {
            if let (Key::Named(k), Action::Control(id)) = (key, i.focus) {
                if appearance::navigate(*k, i) {
                    return;
                }
                if *k == NamedKey::Space && appearance::preference(id).is_some() {
                    #[cfg(feature = "sdk-preferences")]
                    if i.choice_key(*k, id..id + 1).is_none() {
                        return;
                    }
                    return self.activate(id, i);
                }
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == DISPLAY
            && !self.menu
            && self.pending.is_none()
            && i.focus != Action::Control(SEARCH)
        {
            if let Key::Named(k) = key {
                if self.modes.visible {
                    if self.modes.navigate(*k, i) {
                        return;
                    }
                    if let Some(id) = self.modes.key(*k, i) {
                        return self.activate(id, i);
                    }
                }
                if self.scale.key(*k, i) {
                    return;
                }
                if self.brightness.key(*k, i) {
                    if !self.brightness.visible {
                        if let Some(list) = self.list() {
                            list.refresh();
                        }
                    }
                    return;
                }
                if *k == NamedKey::F5 {
                    self.brightness.refresh();
                    self.modes.refresh();
                }
            }
        }
        #[cfg(feature = "sdk-preferences")]
        if self.page == MOUSE && !self.menu && self.pending.is_none() {
            if let Key::Named(k) = key {
                if self.mouse.key(*k, i) {
                    return;
                }
            }
        }
        if self.page == SOUND && !self.menu && self.pending.is_none() {
            if let Key::Named(k) = key {
                if self.audio.key(*k, i) {
                    return;
                }
            }
        }
        match key {
            #[cfg(feature = "sdk-preferences")]
            Key::Named(NamedKey::Space)
                if !i.shortcut && i.focus == Action::Control(network::COPY_REPORT) =>
            {
                self.activate(network::COPY_REPORT, i);
            }
            Key::Named(NamedKey::Space)
                if !i.shortcut && i.focus == Action::Control(COPY_DETAILS) =>
            {
                self.activate(COPY_DETAILS, i);
            }
            Key::Named(k @ (NamedKey::PageDown | NamedKey::PageUp | NamedKey::F5))
                if !self.menu && self.pending.is_none() =>
            {
                if self.page == ABOUT && *k == NamedKey::F5 {
                    self.about_report = None;
                    self.facts = Facts::read();
                    return;
                }
                if self.page == GENERAL && *k == NamedKey::F5 {
                    self.general = general::read();
                    return;
                }
                #[cfg(feature = "sdk-preferences")]
                if self.page == NETWORK && self.network.is_none() && *k == NamedKey::F5 {
                    return self.activate(details::REFRESH, i);
                }
                if let Some(list) = self.list() {
                    list.key(*k);
                }
                #[cfg(feature = "sdk-preferences")]
                if self.page == INTELLIGENCE && *k == NamedKey::F5 {
                    self.error = None;
                    self.assistant.refresh();
                }
            }
            Key::Named(NamedKey::Escape) => {
                self.deferred_focus = None;
                self.search.clear();
                self.menu = false;
                self.error = None;
                i.focus = Action::None;
            }
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) => {
                i.traverse(*key == Key::Named(NamedKey::ArrowUp))
            }
            Key::Named(NamedKey::Enter) => {
                if let Action::Control(id) = i.focus {
                    if id == SEARCH {
                        if let Some(&n) = self.results().pages.first() {
                            self.activate(n, i)
                        }
                    } else {
                        self.activate(id, i)
                    }
                }
            }
            Key::Character(s) if !s.is_empty() && !s.chars().any(char::is_control) => {
                self.focus_search(i);
                self.search.edit(key, i);
            }
            _ if i.focus == Action::Control(SEARCH) => self.search.edit(key, i),
            _ => {}
        }
    }
}
fn main() -> Result<(), Box<dyn Error>> {
    match parse_args(std::env::args().skip(1))? {
        Start::Full(page) => launch_full(page)?,
        Start::NativePages => {
            for (page, (_, key, ..)) in PAGES.iter().enumerate() {
                if is_native(page) {
                    println!("{key}");
                }
            }
        }
        Start::Version => println!("finn-settings-native {}", env!("CARGO_PKG_VERSION")),
        #[cfg(feature = "sdk-preferences")]
        Start::Handshake => {
            let mut settings = Settings::desktop();
            settings.open(NETWORK);
            settings.activate(network::sharing::OPEN, &mut Input::default());
            return window::run(settings.labels.text("Settings"), settings);
        }
        Start::Native(page) => {
            let mut settings = Settings::desktop();
            if page != ABOUT {
                settings.open(page);
            }
            return window::run(settings.labels.text("Settings"), settings);
        }
        Start::Snapshot(output, dark) => {
            let mut renderer = Renderer::new()?;
            let mut f = renderer
                .frame(
                    800,
                    500,
                    1.,
                    Theme {
                        dark,
                        ..Default::default()
                    },
                )
                .ok_or("Cannot allocate frame")?;
            Settings::new().paint(&mut f, &mut Input::default(), 800., 500.);
            f.pixels.save_png(output)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn start(args: &[&str]) -> Result<Start, &'static str> {
        parse_args(args.iter().map(|s| s.to_string()))
    }
    #[test]
    fn launch_routes_are_normalized_and_keep_unported_pages() {
        assert_eq!(start(&["--list-native-pages"]), Ok(Start::NativePages));
        assert_eq!(is_native(MOUSE), cfg!(feature = "sdk-preferences"));
        assert_eq!(is_native(LANGUAGE), cfg!(feature = "sdk-preferences"));
        assert_eq!(is_native(INTELLIGENCE), cfg!(feature = "sdk-preferences"));
        assert_eq!(start(&[]), Ok(Start::Native(ABOUT)));
        assert_eq!(start(&["--page", " Sound "]), Ok(Start::Native(SOUND)));
        assert_eq!(start(&["-p", "APPEARANCE"]), Ok(Start::Native(APPEARANCE)));
        for (id, page) in PAGES.iter().enumerate() {
            let route = if is_native(id) {
                Start::Native(id)
            } else {
                Start::Full(page.1)
            };
            assert_eq!(start(&[&format!("--page={}", page.1)]), Ok(route));
        }
        assert_eq!(
            start(&["--snapshot", "a.png", "--dark"]),
            Ok(Start::Snapshot("a.png".into(), true))
        );
    }
    #[test]
    fn classic_shortcut_opens_every_legacy_settings_page_locally() {
        for page in [
            WIFI, BLUETOOTH, NETWORK, GENERAL, APPEARANCE, DISPLAY, SOUND, ABOUT,
        ] {
            let key = if page == DISPLAY {
                "display"
            } else {
                PAGES[page].1
            };
            assert_eq!(start(&[key]), Ok(Start::Native(page)), "{key}");
            assert!(start(&[key, "about"]).is_err());
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn classic_shortcut_recognizes_the_handshake_forms() {
        for args in [
            &["handshake"][..],
            &["--page=handshake"],
            &["--page", "Handshake"],
            &["-p", " HANDSHAKE "],
        ] {
            assert_eq!(start(args), Ok(Start::Handshake), "{args:?}");
        }
    }

    #[cfg(not(feature = "sdk-preferences"))]
    #[test]
    fn missing_sharing_panel_cannot_be_delegated() {
        assert!(start(&["handshake"]).is_err());
        assert!(start(&["--page=handshake"]).is_err());
    }

    #[test]
    fn shell_display_shortcut_targets_the_canonical_native_page() {
        for args in [
            &["display"][..],
            &["--page=display"],
            &["--page", "Display"],
            &["-p", "displays"],
        ] {
            assert_eq!(start(args), Ok(Start::Native(DISPLAY)), "{args:?}");
        }
        assert_eq!(PAGES[DISPLAY].1, "displays");
    }

    #[test]
    fn shortcuts_require_the_native_keyboard_and_security_controls() {
        for (alias, target) in [("keyboard", LANGUAGE), ("privacy", GENERAL)] {
            let key = format!(" {} ", alias.to_ascii_uppercase());
            let route = if cfg!(feature = "sdk-preferences") {
                Ok(Start::Native(target))
            } else {
                Ok(Start::Full(alias))
            };
            assert_eq!(start(&[&format!("--page={key}")]), route);
            assert_eq!(start(&["--page", &key]), route);
            assert_eq!(start(&["-p", &key]), route);
        }
    }

    #[test]
    fn invalid_options_never_reach_the_session_or_write_a_snapshot() {
        for invalid in [
            &["--page"][..],
            &["--page="],
            &["display", "--page=sound"],
            &["display-extra"],
            &["display\nsound"],
            &["updates"],
            &["Sound"],
            &[" network "],
            &["wifi\n"],
            &["users"],
            &["handshake", "--share"],
            &["--page=handshake", "--pair-show"],
            &["--page=handshake\nabout"],
            &["handshake/extra"],
            &["--page=display-extra"],
            &["--page=missing"],
            &["--page=wifi\nsound"],
            &["--page=wifi", "--page=sound"],
            &["--page=keyboard", "--page=privacy"],
            &["--page=privacy-extra"],
            &["--dark"],
            &["--snapshot"],
            &["--snapshot", "image", "--page=wifi"],
            &["--snapshot", "image", "--dark", "--bad"],
        ] {
            assert!(start(invalid).is_err(), "{invalid:?}");
        }
    }
    #[test]
    fn layout_scales_once_and_uses_matching_hit_targets() {
        let mut r = Renderer::new().unwrap();
        let mut s = Settings::new();
        s.facts.system = ("FinnOS".into(), "One Preview".into());
        let mut i = Input::default();
        for scale in [1., 1.25, 2.] {
            let w = (800. * scale) as u32;
            let h = (500. * scale) as u32;
            let mut f = r.frame(w, h, scale, Theme::default()).unwrap();
            s.paint(&mut f, &mut i, 800., 500.);
            let px = |x: f32, y: f32| {
                f.pixels
                    .pixel((x * scale) as u32, (y * scale) as u32)
                    .unwrap()
            };
            assert_eq!(px(5., 100.).alpha(), 179);
            assert!(px(275., 360.).alpha().abs_diff(232) <= 1);
            assert_eq!(px(275., 100.).alpha(), 255);
            assert!(px(275., 200.).red() < px(275., 130.).red());
            assert_eq!(px(799., 0.).alpha(), 0);
            for (id, y) in [114., 155., 196., 252., 293., 334., 375., 431.]
                .iter()
                .enumerate()
            {
                assert_eq!(i.hit(12., *y), Action::Control(id));
                assert_eq!(i.hit(237., y + 35.), Action::Control(id));
                assert_eq!(i.hit(237., y + 36.), Action::None);
            }
            assert_eq!(i.hit(710., 17.), Action::Maximize);
            assert_eq!(i.hit(750., 17.), Action::Minimize);
            assert_eq!(i.hit(785., 17.), Action::Close);
            assert_eq!(i.hit(22., 79.), Action::Control(SEARCH));
        }
    }
    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn every_native_destination_has_a_visible_keyboard_and_pointer_target() {
        let mut renderer = Renderer::new().unwrap();
        let mut s = Settings::new();
        let mut i = Input::default();
        for (width, height, scale) in [(800., 500., 1.), (620., 480., 1.25), (360., 480., 2.)] {
            let mut f = renderer
                .frame(
                    (width * scale) as u32,
                    (height * scale) as u32,
                    scale,
                    Theme {
                        dark: scale > 1.,
                        ..Theme::default()
                    },
                )
                .unwrap();
            s.activate(MENU, &mut i);
            for id in (0..PAGES.len()).filter(|&id| is_native(id)) {
                s.key(&Key::Named(NamedKey::ArrowDown), &mut i);
                assert_eq!(i.focus, Action::Control(id));
                s.paint(&mut f, &mut i, width, height);
                let (_, area) = s
                    .sidebar
                    .targets()
                    .find(|(n, _)| *n == id)
                    .expect("focused page offscreen");
                assert_eq!(i.hit(30., area.1 + 18.), i.focus);
                assert_eq!(i.hit(area.0 + area.2 - 1., area.1 + 18.), i.focus);
                assert_eq!(s.page, ABOUT);
                assert!(s.pending.is_none());
            }
            // Only native pages appear outside the existing filtered links.
            s.key(&Key::Named(NamedKey::ArrowDown), &mut i);
            assert_eq!(i.focus, Action::Control(SEARCH));
            s.key(&Key::Named(NamedKey::ArrowUp), &mut i);
            assert_eq!(i.focus, Action::Control(COMPAT));
            s.key(&Key::Named(NamedKey::Home), &mut i);
            assert_eq!(i.focus, Action::Control(WIFI));
            s.key(&Key::Named(NamedKey::End), &mut i);
            assert_eq!(i.focus, Action::Control(COMPAT));
            s.key(&Key::Character("vol".into()), &mut i);
            s.paint(&mut f, &mut i, width, height);
            assert_eq!(i.hit(30., 132.), Action::Control(SOUND));
            assert_eq!(i.hit(30., 434.), Action::None);
            s.key(&Key::Named(NamedKey::Escape), &mut i);
            s.paint(&mut f, &mut i, width, height);
            assert_eq!(s.sidebar.visible(WIFI), width >= 620.);
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn compact_thumb_sits_clear_of_the_window_resize_edge() {
        let mut renderer = Renderer::new().unwrap();
        for (width, compact, focus, inset) in [
            (250, false, Action::None, None),
            (250, false, Action::Control(WIFI), Some(6)),
            (360, true, Action::None, Some(10)),
            (360, true, Action::Control(WIFI), Some(10)),
        ] {
            for scale in [1, 2] {
                let mut frame = renderer
                    .frame(width * scale, 480 * scale, scale as f32, Theme::default())
                    .unwrap();
                let mut s = Settings::new();
                s.page = WIFI;
                let mut input = Input::default();
                input.focus = focus;
                s.sidebar(&mut frame, &mut input, width as f32, 480., compact);
                // The split gutter is empty at rest. When visible, the
                // thumb still occupies exactly three logical pixels.
                let thumb = inset.map(|inset| {
                    let x = (width - inset) * scale;
                    x..x + 3 * scale
                });
                for col in (width - 11) * scale..width * scale {
                    assert_eq!(
                        frame.pixels.pixel(col, 150 * scale).unwrap().alpha() > 0,
                        thumb.as_ref().is_some_and(|span| span.contains(&col)),
                        "column {col} at {scale}x with {focus:?}"
                    );
                }
            }
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn sidebar_touchpad_clips_paint_and_input_without_moving_search() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [0.75, 1., 1.25, 2.] {
            let mut settings = Settings::new();
            settings.page = WIFI;
            let mut draw = |s: &mut Settings| {
                let mut f = renderer
                    .frame(
                        (250. * scale) as u32,
                        (500. * scale) as u32,
                        scale,
                        Theme::default(),
                    )
                    .unwrap();
                let mut input = Input::default();
                s.sidebar(&mut f, &mut input, 250., 500., false);
                (input, f.pixels)
            };
            let (mut input, initial) = draw(&mut settings);
            assert!(!settings.scroll_pixels((252., 180.), 24., &mut input));
            assert!(settings.scroll_pixels((40., 180.), 24., &mut input));
            let (mut input, moved) = draw(&mut settings);
            assert_eq!(input.hit(70., 80.), Action::Control(SEARCH));
            assert_eq!(input.hit(70., 108.), Action::None);
            assert_eq!(input.hit(70., 118.), Action::Control(WIFI));
            assert_eq!(input.hit(70., 460.), Action::Control(LANGUAGE));
            assert_eq!(input.hit(70., 478.), Action::None);
            assert_eq!(settings.page, WIFI);
            // The first pixel intersecting the viewport can contain
            // part of a rounded selection edge at fractional scale.
            let stride = moved.width() as usize;
            let above = (114. * scale).floor() as usize * stride;
            let below = (472. * scale).ceil() as usize * stride;
            assert!(initial.pixels()[..above] == moved.pixels()[..above]);
            // Exclude the independent indicator near the right edge.
            for (old, new) in initial.pixels()[below..]
                .chunks_exact(stride)
                .zip(moved.pixels()[below..].chunks_exact(stride))
            {
                let end = (240. * scale) as usize;
                assert!(old[..end] == new[..end]);
            }
            assert!(initial.pixels() != moved.pixels());
            assert!(settings.scroll_pixels((40., 180.), -24., &mut input));
            assert!(draw(&mut settings).1.pixels() == initial.pixels());
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn sidebar_reveals_a_direct_route_without_highlighting_general() {
        let mut renderer = Renderer::new().unwrap();
        let mut s = Settings::new();
        s.page = POWER;
        for height in [500., 760., 480.] {
            let mut f = renderer
                .frame(800, height as u32, 1., Theme::default())
                .unwrap();
            let mut input = Input::default();
            s.sidebar(&mut f, &mut input, 250., height, false);
            let row = s
                .sidebar
                .targets()
                .find(|(id, _)| *id == POWER)
                .expect("Power offscreen")
                .1;
            assert_eq!(input.hit(40., row.1 + 18.), Action::Control(POWER));
            assert_eq!(input.focus, Action::None);
            let selected = f.pixels.pixel(220, row.1 as u32 + 18).unwrap();
            assert_ne!(selected.alpha(), 0);
            if let Some((_, general)) = s.sidebar.targets().find(|(id, _)| *id == GENERAL) {
                assert_eq!(
                    f.pixels.pixel(220, general.1 as u32 + 18).unwrap().alpha(),
                    0
                );
            }
        }
    }

    #[test]
    fn about_badge_has_an_information_stem_inside_a_disc() {
        let mut renderer = Renderer::new().unwrap();
        let mut settings = Settings::new();
        for scale in [1., 1.25, 2.] {
            for dark in [false, true] {
                let mut f = renderer
                    .frame(
                        (800. * scale) as u32,
                        (500. * scale) as u32,
                        scale,
                        Theme {
                            dark,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                let mut i = Input::default();
                settings.paint(&mut f, &mut i, 800., 500.);
                // The installed information glyph has a blue stem cut
                // out of a white disc. Check both sides and the cutout.
                for y in [449., 450.] {
                    let red = |x: u32| f.pixels.pixel(x, (y * scale) as u32).unwrap().red();
                    for x in [25., 27., 32., 34.] {
                        assert!(red((x * scale) as u32) > 215, "scale {scale} at {x},{y}");
                    }
                    assert!(((28. * scale) as u32..(32. * scale) as u32).any(|x| red(x) < 170));
                }
                assert_eq!(i.hit(30., 449.), Action::Control(ABOUT));
            }
        }
    }

    #[test]
    fn about_copy_fits_the_smallest_header_and_needs_a_clipboard_and_current_data() {
        use i18n::Language::{English, German, Turkish};
        let mut settings = Settings::new();
        let mut renderer = Renderer::new().unwrap();
        let mut input = Input::default();
        let mut frame = renderer.frame(450, 600, 1.25, Theme::default()).unwrap();
        for lang in [English, German, Turkish] {
            let heading = frame.measure(lang.text("About this device"), SECTION);
            let button = (frame.measure(lang.text("Copy details"), BODY).ceil() + SP_6).max(106.);
            assert!(heading + SP_3 + button <= 360. - 2. * SP_3);
            settings.labels = lang;
            settings.about_report = Some("old".into());
            settings.about(&mut frame, &mut input, 0., 360.);
            assert!(settings.about_report.is_none());
            assert_eq!(input.hit(291., 49.), Action::None);
        }
        settings.about_report = Some("before refresh".into());
        settings.key(&Key::Named(NamedKey::F5), &mut input);
        assert!(settings.about_report.is_none());
        settings.about_report = Some("before navigation".into());
        settings.open(GENERAL);
        assert!(settings.about_report.is_none());
    }

    #[test]
    fn about_centers_the_actual_system_label_at_each_scale() {
        let mut renderer = Renderer::new().unwrap();
        let mut settings = Settings::new();
        for (name, version) in [("FinnOS", "rolling"), ("Guest", ""), ("Guest", "Preview")] {
            settings.facts.system = (name.into(), version.into());
            for scale in [1., 1.25, 2.] {
                let mut frame = renderer
                    .frame(
                        (800. * scale) as u32,
                        (500. * scale) as u32,
                        scale,
                        Theme::default(),
                    )
                    .unwrap();
                settings.about(&mut frame, &mut Input::default(), 250., 550.);
                let mut ink = ((270. * scale) as u32..(512. * scale) as u32).filter(|&x| {
                    ((122. * scale) as u32..(156. * scale) as u32)
                        .any(|y| frame.pixels.pixel(x, y).unwrap().red() < 150)
                });
                let left = ink.next().unwrap();
                let right = ink.next_back().unwrap();
                let center = (left + right + 1) as f32 / (2. * scale);
                assert!(
                    (center - 391.).abs() < 3.,
                    "{name} {version} at {scale} centered on {center}"
                );
            }
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn menu_reads_only_the_active_fields_latest_selection() {
        use window::EditState::*;
        let mut s = Settings::new();
        let mut i = Input::default();
        i.shortcut = true;
        s.key(&Key::Character("f".into()), &mut i);
        assert_eq!(s.edit_state(SEARCH, Selected), Some(Empty));
        s.commit_text(SEARCH, "hello");
        assert_eq!(s.edit_state(SEARCH, Empty), Some(Filled));
        s.key(&Key::Character("a".into()), &mut i);
        assert_eq!(s.edit_state(SEARCH, Filled), Some(Selected));
        s.select_text(SEARCH, window::TextSelection::Place(2));
        assert_eq!(s.edit_state(SEARCH, Selected), Some(Filled));
        assert_eq!(s.edit_state(users::directory::FILTER, Selected), None);
        s.open(GENERAL);
        assert_eq!(s.edit_state(SEARCH, Selected), Some(Empty));
        assert_eq!(s.edit_state(usize::MAX, Filled), None);
    }

    #[test]
    fn compact_search_and_keyboard_return_to_detail() {
        let mut r = Renderer::new().unwrap();
        let mut s = Settings::new();
        let mut i = Input::default();
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        s.paint(&mut f, &mut i, 360., 480.);
        assert_eq!(i.hit(40., 12.), Action::Control(MENU));
        s.activate(MENU, &mut i);
        s.key(&Key::Character("ab".into()), &mut i);
        s.paint(&mut f, &mut i, 360., 480.);
        assert_eq!(i.hit(80., 128.), Action::Control(ABOUT));
        assert_eq!(i.hit(80., 170.), Action::None);
        s.key(&Key::Named(NamedKey::Enter), &mut i);
        assert!(s.search.text().is_empty() && !s.menu);
        s.key(&Key::Character("wi fi".into()), &mut i);
        assert!(s.matches(0));
        s.activate(6, &mut i);
        assert!(s.pending.is_none());
    }
    #[test]
    fn page_space_opens_the_compact_menu_and_clears_only_a_focused_button() {
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut s = Settings::new();
        let mut i = Input::default();
        s.paint(&mut frame, &mut i, 360., 480.);
        i.traverse(false);
        assert_eq!(i.focus, Action::Control(MENU));
        let space = Key::Named(NamedKey::Space);
        s.key(&space, &mut i);
        assert!(s.menu);
        assert_eq!(i.focus, Action::Control(SEARCH));
        s.key(&Key::Character("ge".into()), &mut i);
        s.key(&space, &mut i);
        assert_eq!(s.search.text(), "ge ");
        let mut sidebar = Input::default();
        sidebar.focus = i.focus;
        s.paint(&mut frame, &mut sidebar, 360., 480.);
        sidebar.traverse(false);
        assert_eq!(sidebar.focus, Action::Control(search::CLEAR));
        s.key(&space, &mut sidebar);
        assert_eq!(sidebar.focus, Action::Control(SEARCH));
        assert!(s.search.text().is_empty() && s.menu);
        assert_eq!(s.page, ABOUT);
    }

    #[test]
    fn page_space_follows_a_general_link_and_both_history_buttons() {
        let mut renderer = Renderer::new().unwrap();
        let mut s = Settings::new();
        s.open(GENERAL);
        for (x, y, expected) in [(62., 299., POWER), (210., 20., GENERAL), (242., 20., POWER)] {
            let mut i = Input::default();
            let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            s.paint(&mut frame, &mut i, 360., 480.);
            i.focus = i.hit(x, y);
            assert!(matches!(i.focus, Action::Control(_)));
            i.pressed = Action::Control(MENU);
            s.key(&Key::Named(NamedKey::Space), &mut i);
            assert_eq!(s.page, expected);
            assert_eq!(i.focus, Action::None);
            assert_eq!(i.pressed, Action::None);
            assert!(s.pending.is_none());
        }
    }

    #[test]
    fn full_link_space_consumes_stale_controls_without_opening_another_page() {
        let mut s = Settings::new();
        let mut i = Input::default();
        let ids = [
            appearance::MORE,
            details::MORE,
            #[cfg(feature = "sdk-preferences")]
            assistant::MORE,
        ];
        for id in ids {
            i.focus = Action::Control(id);
            assert!(s.page_space(id, &mut i));
            assert!(s.pending.is_none());
        }
    }

    #[test]
    fn page_space_ignores_modifiers_pending_work_and_a_hidden_page() {
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut s = Settings::new();
        let mut i = Input::default();
        s.open(GENERAL);
        s.paint(&mut frame, &mut i, 360., 480.);
        let link = i.hit(62., 299.);
        assert!(matches!(link, Action::Control(_)));
        let space = Key::Named(NamedKey::Space);
        i.focus = link;
        i.shift = true;
        s.key(&space, &mut i);
        i.shift = false;
        i.shortcut = true;
        s.key(&space, &mut i);
        i.shortcut = false;
        let (_tx, rx) = mpsc::channel();
        s.pending = Some(rx);
        s.key(&space, &mut i);
        s.pending = None;
        s.activate(MENU, &mut i);
        i.focus = link;
        s.key(&space, &mut i);
        assert!(s.menu && s.page == GENERAL);
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn nearby_sharing_search_opens_only_the_network_panel() {
        use i18n::Language::*;
        let target = sidebar::filter("Handshake", English)
            .editor(NETWORK)
            .unwrap();
        for lang in [English, German, Turkish] {
            for name in [
                "Handshake",
                "Nearby sharing",
                "Quick Share",
                "AirDrop",
                "LocalSend",
            ] {
                for text in [name, lang.text(name)] {
                    let found = sidebar::filter(text, lang);
                    assert_eq!(found.pages.first(), Some(&NETWORK), "{text}");
                    assert_eq!(found.editor(NETWORK), Some(target));
                }
            }
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn nearby_sharing_link_stays_clear_of_the_window_controls_and_footer() {
        let mut s = Settings::new();
        s.page = NETWORK;
        s.lists[NETWORK] = Some(details::List::new(network::SOURCE));
        let mut renderer = Renderer::new().unwrap();
        for (width, scale) in [(360, 1.), (620, 1.25), (800, 2.)] {
            let mut input = Input::default();
            let mut f = renderer.frame(width, 480, scale, Theme::default()).unwrap();
            s.paint(&mut f, &mut input, width as f32, 480.);
            let hit = input.hit(width as f32 - 60., 50.);
            let entry = sidebar::filter("Nearby sharing", s.labels)
                .editor(NETWORK)
                .unwrap();
            assert_eq!(hit, Action::Control(entry), "{width}");
            assert_eq!(
                input.hit(width as f32 - 60., 418.),
                Action::Control(network::VPN)
            );
            input.focus = hit;
            input.shift = true;
            s.key(&Key::Named(NamedKey::Space), &mut input);
            assert!(s.form.is_none() && s.pending.is_none());
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn system_info_search_reaches_general_without_reading_live_values() {
        use i18n::Language::*;
        for lang in [English, German, Turkish] {
            for key in ["Operating system", "Kernel", "Uptime", "Load average"] {
                for query in [key, lang.text(key)] {
                    let results = sidebar::filter(query, lang);
                    assert_eq!(results.captions[GENERAL], Some(key), "{query}");
                    assert!(results.editor(GENERAL).is_some(), "{query}");
                }
            }
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn system_info_header_opens_and_returns_without_a_save() {
        let mut renderer = Renderer::new().unwrap();
        for width in [360, 620, 800] {
            let mut s = Settings::new();
            let mut i = Input::default();
            s.visit(GENERAL, &mut i);
            let mut frame = renderer.frame(width, 480, 1., Theme::default()).unwrap();
            s.paint(&mut frame, &mut i, width as f32, 480.);
            let open = i.hit(width as f32 - 60., 50.);
            assert!(matches!(open, Action::Control(_)), "{width}");
            i.focus = open;
            i.shortcut = true;
            s.key(&Key::Named(NamedKey::Space), &mut i);
            assert!(s.form.is_none());
            i.shortcut = false;
            s.key(&Key::Named(NamedKey::Space), &mut i);
            assert_eq!(Action::Control(s.form.as_ref().unwrap().opener()), open);
            assert!(s.pending.is_none() && s.security.is_none());
            s.key(&Key::Named(NamedKey::F5), &mut i);
            assert!(s.form.is_some() && s.pending.is_none());
            s.key(&Key::Named(NamedKey::Escape), &mut i);
            assert!(s.form.is_none() && s.pending.is_none());
            assert_eq!(i.focus, open);
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn page_space_opens_general_editors_and_protects_their_drafts() {
        let mut renderer = Renderer::new().unwrap();
        for button in [hostname::OPEN, security::OPEN] {
            let mut s = Settings::new();
            let mut i = Input::default();
            s.visit(GENERAL, &mut i);
            let mut frame = renderer.frame(800, 500, 1., Theme::default()).unwrap();
            s.focus_search(&mut i);
            s.paint(&mut frame, &mut i, 800., 500.);
            i.focus = Action::Control(button);
            s.key(&Key::Named(NamedKey::Space), &mut i);
            assert!(s.editing_draft(button) && !s.menu);
            // These controls were registered on the previous frame.
            for stale in [navigation::BACK, general::MORE] {
                i.focus = Action::Control(stale);
                s.key(&Key::Named(NamedKey::Space), &mut i);
                assert!(s.editing_draft(button));
                assert!(s.pending.is_none());
            }
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn editor_space_opens_both_appearance_panels_without_replacing_a_draft() {
        let mut renderer = Renderer::new().unwrap();
        for (button, other) in [
            (schedules::OPEN, wallpaper::OPEN),
            (wallpaper::OPEN, schedules::OPEN),
        ] {
            let mut s = Settings::new();
            s.open(APPEARANCE);
            let mut i = Input::default();
            let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            s.paint(&mut frame, &mut i, 360., 480.);
            i.focus = Action::Control(button);
            i.pressed = Action::Control(other);
            i.shift = true;
            let space = Key::Named(NamedKey::Space);
            s.key(&space, &mut i);
            assert!(!s.detail_editor_open());
            i.shift = false;
            s.key(&space, &mut i);
            assert!(s.editing_draft(button));
            assert_eq!((i.focus, i.pressed), (Action::None, Action::None));
            // Tab can still see the other opener until the next paint.
            i.focus = Action::Control(other);
            s.key(&space, &mut i);
            assert!(s.editing_draft(button) && !s.editing_draft(other));
            assert!(s.pending.is_none());
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn editor_space_requires_the_presented_display_button() {
        let mut s = Settings::new();
        s.page = DISPLAY;
        let mut i = Input::default();
        i.focus = Action::Control(scale::OPEN);
        let space = Key::Named(NamedKey::Space);
        s.key(&space, &mut i);
        assert!(!s.scale.visible);
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        s.paint(&mut frame, &mut i, 360., 480.);
        i.focus = i.hit(90., 420.);
        assert_eq!(i.focus, Action::Control(scale::OPEN));
        i.pressed = Action::Control(MENU);
        s.menu = true;
        s.key(&space, &mut i);
        assert!(!s.scale.visible);
        s.menu = false;
        s.key(&space, &mut i);
        assert!(s.scale.visible && s.scale.pending());
        assert_eq!((i.focus, i.pressed), (Action::None, Action::None));
    }

    #[test]
    fn sidebar_focus_survives_collapsing_before_activation() {
        let mut s = Settings::new();
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        let mut frame = r.frame(620, 480, 1., Theme::default()).unwrap();
        s.paint(&mut frame, &mut i, 620., 480.);
        i.traverse(false);
        assert_eq!(i.focus, Action::Control(SEARCH));
        for _ in 0..4 {
            s.key(&Key::Named(NamedKey::ArrowDown), &mut i);
        }
        assert_eq!(i.focus, Action::Control(GENERAL));
        let mut compact = Input::default();
        compact.focus = i.focus;
        let mut frame = r.frame(619, 480, 1., Theme::default()).unwrap();
        s.paint(&mut frame, &mut compact, 619., 480.);
        assert_eq!(compact.hit(80., 270.), compact.focus);
        assert_eq!(s.page, ABOUT);
        assert!(s.menu && s.sidebar.visible(GENERAL));
        s.key(&Key::Named(NamedKey::Space), &mut compact);
        assert_eq!(s.page, GENERAL);
        assert!(!s.menu);
    }

    #[test]
    fn pane_return_releases_search_when_tab_reaches_a_visible_detail() {
        let mut r = Renderer::new().unwrap();
        for width in [620, 800] {
            let mut s = Settings::new();
            let mut i = Input::default();
            s.page = GENERAL;
            s.search.edit(&Key::Character("kernel".into()), &mut i);
            s.focus_search(&mut i);
            let mut frame = r.frame(width, 480, 1., Theme::default()).unwrap();
            s.paint(&mut frame, &mut i, width as f32, 480.);
            assert!(s.menu);
            i.traverse(true);
            let detail = i.focus;
            assert!(matches!(detail, Action::Control(n) if n > search::CLEAR));
            let mut after = Input::default();
            after.focus = detail;
            s.paint(&mut frame, &mut after, width as f32, 480.);
            assert!(!s.menu);
            assert_eq!(after.focus, detail);
            assert_eq!(s.search.text(), "kernel");
            assert_eq!(s.page, GENERAL);
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn pane_return_accepts_space_after_reverse_tab_without_waiting_for_paint() {
        let mut r = Renderer::new().unwrap();
        let mut s = Settings::new();
        let mut i = Input::default();
        s.page = GENERAL;
        s.form = Some(Box::new(general::system::Info::default()));
        let mut frame = r.frame(800, 480, 1., Theme::default()).unwrap();
        s.paint(&mut frame, &mut i, 800., 480.);
        i.shortcut = true;
        s.key(&Key::Character("f".into()), &mut i);
        i.shortcut = false;
        assert_eq!(i.focus, Action::Control(SEARCH));
        i.traverse(true);
        assert_eq!(i.focus, Action::Control(form::CANCEL));
        s.key(&Key::Named(NamedKey::Space), &mut i);
        assert!(s.form.is_none());
        assert_eq!(i.focus, Action::Control(general::system::OPEN));
        assert!(!s.menu && s.pending.is_none());
    }

    #[test]
    fn sidebar_search_yields_to_a_focused_detail_when_narrowed() {
        let mut s = Settings::new();
        s.page = GENERAL;
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        s.activate(MENU, &mut i);
        let mut frame = r.frame(800, 480, 1., Theme::default()).unwrap();
        s.paint(&mut frame, &mut i, 800., 480.);
        i.traverse(true);
        #[cfg(feature = "sdk-preferences")]
        assert_eq!(i.focus, Action::Control(security::OPEN));
        #[cfg(not(feature = "sdk-preferences"))]
        assert_eq!(i.focus, Action::Control(general::MORE));
        let mut compact = Input::default();
        compact.focus = i.focus;
        let mut frame = r.frame(360, 480, 1., Theme::default()).unwrap();
        s.paint(&mut frame, &mut compact, 360., 480.);
        assert_eq!(compact.hit(300., 425.), i.focus);
        assert_eq!(compact.focus, i.focus);
        assert_eq!(s.page, GENERAL);
        assert!(!s.menu);
    }

    #[test]
    fn sidebar_resize_restores_the_split_view_unless_search_was_requested() {
        let mut r = Renderer::new().unwrap();
        for explicit in [false, true] {
            let mut s = Settings::new();
            let mut i = Input::default();
            let mut paint = |s: &mut Settings, i: &mut Input, width: u32| {
                let mut frame = r.frame(width, 480, 1., Theme::default()).unwrap();
                s.paint(&mut frame, i, width as f32, 480.);
            };
            paint(&mut s, &mut i, 800);
            i.traverse(false);
            s.key(&Key::Named(NamedKey::ArrowDown), &mut i);
            paint(&mut s, &mut i, 360);
            assert!(s.menu && s.sidebar.visible(WIFI));
            if explicit {
                i.shortcut = true;
                s.key(&Key::Character("f".into()), &mut i);
                i.shortcut = false;
            }
            paint(&mut s, &mut i, 420);
            paint(&mut s, &mut i, 800);
            assert_eq!(s.menu, explicit);
            assert_eq!(
                i.focus,
                Action::Control(if explicit { SEARCH } else { WIFI })
            );
            assert_eq!(s.page, ABOUT);
        }
    }

    #[test]
    fn sidebar_menu_button_gives_focus_to_search_on_expansion() {
        let mut s = Settings::new();
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        let mut frame = r.frame(360, 480, 1., Theme::default()).unwrap();
        s.paint(&mut frame, &mut i, 360., 480.);
        i.traverse(false);
        assert_eq!(i.focus, Action::Control(MENU));
        let mut wide = Input::default();
        wide.focus = i.focus;
        let mut frame = r.frame(620, 480, 1., Theme::default()).unwrap();
        s.paint(&mut frame, &mut wide, 620., 480.);
        assert_eq!(wide.focus, Action::Control(SEARCH));
        assert_eq!(wide.hit(60., 78.), wide.focus);
        assert_eq!(s.page, ABOUT);
        assert!(!s.menu);
    }

    #[test]
    fn sidebar_page_keys_reveal_whole_rows_without_opening_them() {
        use NamedKey::{ArrowDown, PageDown, PageUp};
        let mut s = Settings::new();
        let mut i = Input::default();
        let mut r = Renderer::new().unwrap();
        s.activate(MENU, &mut i);
        let last = if cfg!(feature = "sdk-preferences") {
            COMPAT
        } else {
            ABOUT
        };
        for (key, row) in [
            (ArrowDown, WIFI),
            (PageDown, ABOUT),
            (PageDown, last),
            (PageDown, last),
            (PageUp, if last == ABOUT { WIFI } else { SOUND }),
            (PageUp, WIFI),
            (PageUp, WIFI),
        ] {
            s.key(&Key::Named(key), &mut i);
            assert_eq!(i.focus, Action::Control(row));
            let mut frame = r.frame(360, 480, 1., Theme::default()).unwrap();
            s.paint(&mut frame, &mut i, 360., 480.);
            assert!(s.sidebar.visible(row));
            assert_eq!(s.page, ABOUT);
            assert!(s.menu);
        }
    }

    #[test]
    fn shifted_space_edits_search_but_does_not_open_a_result() {
        let mut s = Settings::new();
        let mut i = Input::default();
        s.key(&Key::Character("General".into()), &mut i);
        i.shift = true;
        s.key(&Key::Named(NamedKey::Space), &mut i);
        assert_eq!(s.search.text(), "General ");
        i.shift = false;
        s.key(&Key::Named(NamedKey::ArrowDown), &mut i);
        assert_eq!(i.focus, Action::Control(GENERAL));
        i.shift = true;
        s.key(&Key::Named(NamedKey::Space), &mut i);
        assert_eq!(s.page, ABOUT);
        assert_eq!(s.search.text(), "General ");
        assert_eq!(i.focus, Action::Control(GENERAL));
        i.shift = false;
        s.key(&Key::Named(NamedKey::Space), &mut i);
        assert_eq!(s.page, GENERAL);
    }

    #[test]
    fn sidebar_space_uses_current_results_and_keeps_search_editable() {
        use NamedKey::{ArrowDown, Space};
        let mut s = Settings::new();
        let mut i = Input::default();
        s.key(&Key::Character("General".into()), &mut i);
        s.key(&Key::Named(Space), &mut i);
        assert_eq!(s.search.text(), "General ");
        s.key(&Key::Named(ArrowDown), &mut i);
        assert_eq!(i.focus, Action::Control(GENERAL));
        i.shortcut = true;
        s.key(&Key::Named(Space), &mut i);
        assert_eq!(s.page, ABOUT);
        i.shortcut = false;
        s.key(&Key::Named(Space), &mut i);
        assert_eq!(s.page, GENERAL);
        assert_eq!(i.focus, Action::None);
        assert!(s.search.text().is_empty() && !s.menu);
        s.key(&Key::Named(Space), &mut i);
        s.key(&Key::Named(NamedKey::BrowserBack), &mut i);
        assert_eq!(s.page, ABOUT);
    }

    #[test]
    fn single_character_search_includes_visible_labels_and_skips_hidden_routes() {
        use i18n::Language::{English, German, Turkish};
        let mut s = Settings::new();
        let mut i = Input::default();
        let last = if cfg!(feature = "sdk-preferences") {
            COMPAT
        } else {
            ABOUT
        };
        for (labels, query, mut expected) in [
            (
                English,
                " p ",
                vec![APPEARANCE, DISPLAY, MOUSE, POWER, COMPAT],
            ),
            (German, "Ä", vec![COMPAT]),
            (German, "A\u{308}", vec![COMPAT]),
            (English, "&", vec![LANGUAGE, MOUSE]),
            (English, "-", vec![WIFI]),
            (Turkish, "ü", vec![APPEARANCE, MOUSE, POWER]),
            (Turkish, "U\u{308}", vec![APPEARANCE, MOUSE, POWER]),
            (English, " ", (0..=last).collect()),
        ] {
            expected.retain(|&page| page <= last);
            s.labels = labels;
            s.search.clear();
            s.key(&Key::Character(query.into()), &mut i);
            let results: Vec<_> = (0..PAGES.len()).filter(|&id| s.matches(id)).collect();
            assert_eq!(results, expected, "{query}");
            s.key(&Key::Named(NamedKey::ArrowUp), &mut i);
            assert_eq!(
                i.focus,
                Action::Control(*expected.last().unwrap_or(&SEARCH))
            );
            assert!(s.pending.is_none());
        }
    }

    #[test]
    fn a_wrapped_result_keeps_one_hit_target_and_releases_its_extra_lines() {
        let mut renderer = Renderer::new().unwrap();
        let mut s = Settings::new();
        s.labels = i18n::Language::German;
        let mut input = Input::default();
        s.activate(MENU, &mut input);
        s.key(&Key::Character("two-f".into()), &mut input);
        assert_eq!(s.results().pages, [MOUSE]);
        for (sidebar_width, height) in [(194., 68.), (360., 36.), (194., 68.)] {
            let mut f = renderer.frame(800, 600, 1.25, Theme::default()).unwrap();
            let mut i = Input::default();
            s.sidebar(&mut f, &mut i, sidebar_width, 480., sidebar_width == 360.);
            for y in [114.5, 124., 140., 114. + height - 1.] {
                assert_eq!(i.hit(74., y), Action::Control(MOUSE));
            }
            assert_eq!(i.hit(74., 114. + height + 1.), Action::None);
            assert_eq!(i.hit(74., 78.), Action::Control(SEARCH));
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn exact_wallpaper_translations_lead_partial_results_in_visual_and_key_order() {
        use i18n::Language::German;
        use NamedKey::{ArrowDown, ArrowUp, End, Home};
        let mut s = Settings::new();
        let mut input = Input::default();
        let mut r = Renderer::new().unwrap();
        s.labels = German;
        s.key(&Key::Character("Hintergrund".into()), &mut input);
        // A partial query still uses sidebar order for the two matches.
        assert_eq!(s.results().pages, [GENERAL, APPEARANCE]);
        s.key(&Key::Character("bild".into()), &mut input);
        let results = s.results();
        assert_eq!(results.pages, [APPEARANCE, GENERAL]);
        assert_eq!(results.captions[APPEARANCE], Some("Wallpaper"));
        assert_eq!(results.captions[GENERAL], Some("Lock screen wallpaper"));
        // Traverse before painting the updated list. Page IDs decrease
        // on the second Down, and increase on the way back up.
        for (key, id) in [
            (ArrowDown, APPEARANCE),
            (ArrowDown, GENERAL),
            (ArrowUp, APPEARANCE),
            (ArrowUp, SEARCH),
            (ArrowUp, GENERAL),
            (ArrowDown, SEARCH),
            (ArrowDown, APPEARANCE),
            (End, GENERAL),
            (Home, APPEARANCE),
        ] {
            s.key(&Key::Named(key), &mut input);
            assert_eq!(input.focus, Action::Control(id));
        }
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        s.paint(&mut f, &mut input, 360., 480.);
        let visible: Vec<_> = s.sidebar.targets().collect();
        assert_eq!(visible.len(), 2);
        for ((id, rect), expected) in visible.into_iter().zip([APPEARANCE, GENERAL]) {
            assert_eq!(id, expected);
            for y in [rect.1 + 6., rect.1 + rect.3 - 6.] {
                assert_eq!(input.hit(65., y), Action::Control(expected));
            }
        }
        assert_eq!(s.page, ABOUT);
        assert!(s.pending.is_none());
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn search_opens_the_named_editor_without_selecting_a_control() {
        use i18n::Language::{English, German, Turkish};
        for (language, query, page, editor) in [
            (German, "Hintergrundbild", APPEARANCE, wallpaper::OPEN),
            (
                German,
                "Hintergrundbild des Sperrbildschirms",
                GENERAL,
                security::OPEN,
            ),
            (Turkish, "duvar kagidi", APPEARANCE, wallpaper::OPEN),
            (
                English,
                "dim wallpaper in dark mode",
                APPEARANCE,
                wallpaper::OPEN,
            ),
            (German, "Augenschonen", APPEARANCE, schedules::OPEN),
            (
                Turkish,
                "goz konforunu zamanla",
                APPEARANCE,
                schedules::OPEN,
            ),
            (English, "Schedule Dark", APPEARANCE, schedules::OPEN),
            (English, "Auto-lock", GENERAL, security::OPEN),
            (English, "pointer size", MOUSE, mouse::SIZE),
            (Turkish, "İmleç boyutu", MOUSE, mouse::SIZE),
            (German, "Zeigergröße", MOUSE, mouse::SIZE),
            (German, "Datenschutz", GENERAL, security::OPEN),
            (Turkish, "Güvenlik", GENERAL, security::OPEN),
        ] {
            let mut s = Settings::new();
            let mut input = Input::default();
            s.labels = language;
            s.key(&Key::Character(query.into()), &mut input);
            assert_eq!(s.results().editor(page), Some(editor), "{query}");
            s.key(&Key::Named(NamedKey::Enter), &mut input);
            assert_eq!(s.page, page, "{query}");
            assert_eq!(s.wallpaper.is_some(), editor == wallpaper::OPEN);
            assert_eq!(s.security.is_some(), editor == security::OPEN);
            assert_eq!(s.schedules.is_some(), editor == schedules::OPEN);
            assert_eq!(s.mouse.sizing, editor == mouse::SIZE);
            assert!(!s.menu && s.search.text().is_empty());
            assert_eq!(input.focus, Action::None);
            assert!(s.pending.is_none());
            s.key(&Key::Named(NamedKey::Escape), &mut input);
            assert_eq!(s.page, page);
            assert_eq!(input.focus, Action::Control(editor));
            assert!(!s.mouse.sizing);
            assert!(s.wallpaper.is_none() && s.security.is_none() && s.schedules.is_none());
            assert!(s.pending.is_none());
            s.activate(navigation::BACK, &mut input);
            assert_eq!(s.page, ABOUT);
            s.activate(navigation::FORWARD, &mut input);
            assert_eq!(s.page, page);
            assert!(s.wallpaper.is_none() && s.security.is_none() && s.schedules.is_none());
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn a_search_link_follows_the_selected_row_and_respects_pending_changes() {
        use NamedKey::{ArrowDown, Enter};
        let mut s = Settings::new();
        let mut input = Input::default();
        s.labels = i18n::Language::German;
        s.key(&Key::Character("Hintergrundbild".into()), &mut input);
        s.key(&Key::Named(ArrowDown), &mut input);
        s.key(&Key::Named(ArrowDown), &mut input);
        assert_eq!(input.focus, Action::Control(GENERAL));
        let (_tx, rx) = std::sync::mpsc::channel();
        s.pending = Some(rx);
        s.key(&Key::Named(Enter), &mut input);
        s.activate(APPEARANCE, &mut input);
        assert!(s.pending.is_some() && !s.detail_editor_open());
        assert_eq!(s.page, ABOUT);
        s.pending = None;
        s.key(&Key::Named(Enter), &mut input);
        assert!(s.security.is_some() && s.wallpaper.is_none());
        assert_eq!(s.page, GENERAL);
        s.key(&Key::Named(NamedKey::Escape), &mut input);
        s.key(&Key::Character("Datenschutz".into()), &mut input);
        // A queued click from an earlier, wider filter is no longer valid.
        s.activate(APPEARANCE, &mut input);
        assert_eq!(s.search.text(), "Datenschutz");
        assert!(s.pending.is_none() && !s.detail_editor_open());
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn page_titles_aliases_and_inline_controls_still_open_the_page() {
        for (query, page) in [
            ("Appearance", APPEARANCE),
            ("accent color", APPEARANCE),
            ("dark mode", APPEARANCE),
            ("General", GENERAL),
            ("Device name", GENERAL),
        ] {
            let mut s = Settings::new();
            let mut input = Input::default();
            s.key(&Key::Character(query.into()), &mut input);
            s.activate(page, &mut input);
            assert_eq!(s.page, page);
            assert!(s.wallpaper.is_none() && s.security.is_none() && s.schedules.is_none());
            assert!(s.pending.is_none());
        }
    }

    #[test]
    fn search_caption_and_title_open_only_the_page_shown() {
        use i18n::Language::{English, German, Turkish};
        let mut renderer = Renderer::new().unwrap();
        for (labels, query, caption) in [
            (English, "outPut-volUme", "Output volume"),
            (German, "Ausgangslautstärke", "Output volume"),
            (German, "ausgangslautstaerke", "Output volume"),
            (Turkish, "cikis sesi duzeyi", "Output volume"),
            (Turkish, "Output volume", "Output volume"),
            (Turkish, "UYARI SESİ", "Alert sound"),
            (English, "alert volume", "Alert volume"),
            (German, "Signallautstaerke", "Alert volume"),
            (Turkish, "uyari sesi duzeyi", "Alert volume"),
            (English, "play UI sound effects", "Play UI sound effects"),
            (
                German,
                "Oberflaechentoene abspielen",
                "Play UI sound effects",
            ),
            (Turkish, "Arayuz seslerini cal", "Play UI sound effects"),
        ] {
            let mut s = Settings::new();
            let mut i = Input::default();
            s.labels = labels;
            for (width, scale) in [(360., 1.), (620., 1.25), (800., 2.)] {
                let mut f = renderer
                    .frame(
                        (width * scale) as u32,
                        (480. * scale) as u32,
                        scale,
                        Theme {
                            dark: scale > 1.,
                            ..Theme::default()
                        },
                    )
                    .unwrap();
                s.activate(MENU, &mut i);
                s.key(&Key::Character(query.into()), &mut i);
                let results = s.results();
                assert_eq!(results.pages, [SOUND]);
                assert_eq!(results.captions[SOUND], Some(caption));
                s.paint(&mut f, &mut i, width, 480.);
                for y in [124., 140.] {
                    assert_eq!(i.hit(65., y), Action::Control(SOUND));
                }
                let targets: Vec<_> = s.sidebar.targets().collect();
                let [(SOUND, area)] = targets.as_slice() else {
                    panic!("expected only Sound for {query}");
                };
                let bottom = area.1 + area.3;
                assert_eq!(i.hit(65., bottom - 1.), Action::Control(SOUND));
                assert_eq!(i.hit(65., bottom + 1.), Action::None);
                if matches!(caption, "Output volume" | "Alert sound") {
                    assert_eq!(i.hit(65., 160.), Action::None);
                }
                // A queued click from the unfiltered list must not open About.
                s.activate(ABOUT, &mut i);
                assert_eq!(s.search.text(), query);
                s.key(&Key::Named(NamedKey::Escape), &mut i);
            }
            s.key(&Key::Character(query.into()), &mut i);
            s.key(&Key::Named(NamedKey::Enter), &mut i);
            assert_eq!(s.page, SOUND);
            assert!(!s.menu && s.search.text().is_empty() && s.pending.is_none());
        }
    }

    #[test]
    fn translated_search_preserves_english_aliases_and_fixed_page_keys() {
        use i18n::Language::{German, Turkish};
        for (labels, query, page) in [
            (German, "über", ABOUT),
            (German, "u\u{308}ber", ABOUT),
            (German, "UBER", ABOUT),
            (German, "ueber", ABOUT),
            (German, "groesse von text und apps", DISPLAY),
            (German, "grosse von text", DISPLAY),
            (German, "geratename", GENERAL),
            (German, "geraetename", GENERAL),
            (German, "gera\u{308}tename", GENERAL),
            (German, "WLAN", WIFI),
            (German, "Helligkeit", DISPLAY),
            (German, "Bildschirmzoom", DISPLAY),
            (German, "Avatarfarbe", USERS),
            (German, "Avatar colour", USERS),
            (German, "Gerätename", GENERAL),
            (Turkish, "Aygıt adı", GENERAL),
            (German, "Darstellung", APPEARANCE),
            (German, "Sprache", LANGUAGE),
            (German, "Aktive Schnittstelle", NETWORK),
            (Turkish, "HAKKINDA", ABOUT),
            (Turkish, "DİL VE KLAVYE", LANGUAGE),
            (Turkish, "Görünüm", APPEARANCE),
            (Turkish, "GORUNUM", APPEARANCE),
            (Turkish, "duvar kagidi", APPEARANCE),
            (Turkish, "Duvar ka\u{302}g\u{306}ıdı", APPEARANCE),
            (Turkish, "go\u{308}ru\u{308}nu\u{308}m", APPEARANCE),
            (Turkish, "guc", POWER),
            (Turkish, "GU\u{308}C\u{327}", POWER),
            (Turkish, "ag", NETWORK),
            (Turkish, "Ag\u{306}", NETWORK),
            (Turkish, "klavye duzeni", LANGUAGE),
            (Turkish, "C\u{327}IKIS\u{327} SESI DU\u{308}ZEYI", SOUND),
            (Turkish, "Ekran yakınlaştırma", DISPLAY),
            (Turkish, "Screen zoom", DISPLAY),
            (Turkish, "Avatar rengi", USERS),
            (Turkish, "Ağ", NETWORK),
            (Turkish, "Etkin IPv4 adresi", NETWORK),
            (Turkish, "Yazılım", 14),
            (Turkish, "high contrast", APPEARANCE),
            (German, "About", ABOUT),
        ] {
            let mut s = Settings::new();
            s.labels = labels;
            let mut input = Input::default();
            s.key(&Key::Character(query.into()), &mut input);
            assert!(s.matches(page), "{query}");
            assert_eq!(s.search.text(), query);
            s.key(&Key::Named(NamedKey::ArrowDown), &mut input);
            assert_eq!(input.focus, Action::Control(page), "{query}");
            assert!(s.pending.is_none());
        }
    }

    #[test]
    fn compact_localized_menu_and_history_remain_separate() {
        let mut r = Renderer::new().unwrap();
        for labels in [i18n::Language::German, i18n::Language::Turkish] {
            let mut s = Settings::new();
            let mut i = Input::default();
            s.activate(GENERAL, &mut i);
            s.labels = labels;
            let mut frame = r.frame(360, 480, 1., Theme::default()).unwrap();
            s.paint(&mut frame, &mut i, 360., 480.);
            assert_eq!(i.hit(18., 20.), Action::Control(MENU));
            assert_eq!(i.hit(210., 20.), Action::Control(navigation::BACK));
            assert_eq!(i.hit(340., 20.), Action::Close);
            assert_eq!(s.page, GENERAL);
            assert!(s.pending.is_none());
        }
    }

    #[test]
    fn keyboard_uses_current_results_before_repaint_and_clear_restores_all_pages() {
        let mut s = Settings::new();
        let mut i = Input::default();
        s.key(&Key::Character("volume".into()), &mut i);
        s.key(&Key::Named(NamedKey::ArrowDown), &mut i);
        assert_eq!(i.focus, Action::Control(SOUND));
        s.key(&Key::Named(NamedKey::ArrowUp), &mut i);
        assert_eq!(i.focus, Action::Control(SEARCH));
        i.shortcut = true;
        s.key(&Key::Character("f".into()), &mut i);
        i.shortcut = false;
        s.key(&Key::Character("dark".into()), &mut i);
        assert_eq!(s.search.text(), "dark");
        s.key(&Key::Named(NamedKey::ArrowUp), &mut i);
        assert_eq!(i.focus, Action::Control(APPEARANCE));
        s.key(&Key::Named(NamedKey::Enter), &mut i);
        assert_eq!(s.page, APPEARANCE);
        s.key(&Key::Character("missing".into()), &mut i);
        s.key(&Key::Named(NamedKey::ArrowDown), &mut i);
        assert_eq!(i.focus, Action::Control(SEARCH));
        s.activate(search::CLEAR, &mut i);
        assert!((0..=ABOUT).all(|id| s.matches(id)));
        assert!((ABOUT + 1..PAGES.len())
            .all(|id| s.matches(id) == (cfg!(feature = "sdk-preferences") && is_native(id))));
        assert!(s.pending.is_none());
    }
    #[test]
    fn power_opens_from_search_and_general_without_a_session_request() {
        let mut s = Settings::new();
        let mut i = Input::default();
        s.key(&Key::Character("battery".into()), &mut i);
        s.key(&Key::Named(NamedKey::Enter), &mut i);
        assert_eq!(s.page, POWER);
        s.activate(GENERAL, &mut i);
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        s.paint(&mut frame, &mut i, 360., 480.);
        let Action::Control(button) = i.hit(62., 299.) else {
            panic!("Power missing")
        };
        s.activate(button, &mut i);
        assert_eq!(s.page, POWER);
        assert!(s.pending.is_none());
    }
    #[test]
    fn page_navigation_resets_search_and_cannot_repeat_a_session_request() {
        use navigation::{BACK, FORWARD};
        let mut s = Settings::new();
        let mut i = Input::default();
        // A deep link opens directly, with no synthesized About visit.
        s.open(APPEARANCE);
        s.key(&Key::Named(NamedKey::BrowserBack), &mut i);
        assert_eq!(s.page, APPEARANCE);
        s.activate(GENERAL, &mut i);
        s.key(&Key::Character("about".into()), &mut i);
        let (tx, rx) = mpsc::channel();
        s.pending = Some(rx);
        s.activate(BACK, &mut i);
        assert_eq!(s.page, GENERAL);
        tx.send(Err("Service unavailable".into())).unwrap();
        assert!(s.poll());
        assert!(s.error.is_some());
        i.shortcut = true;
        s.key(&Key::Character("[".into()), &mut i);
        assert_eq!(s.page, APPEARANCE);
        assert!(!s.menu && s.error.is_none() && s.search.text().is_empty());
        assert_eq!(i.focus, Action::None);
        s.key(&Key::Character("]".into()), &mut i);
        assert_eq!(s.page, GENERAL);
        i.shortcut = false;
        s.key(&Key::Named(NamedKey::BrowserBack), &mut i);
        s.key(&Key::Named(NamedKey::BrowserForward), &mut i);
        assert_eq!(s.page, GENERAL);
        s.activate(BACK, &mut i);
        s.activate(ABOUT, &mut i);
        s.activate(FORWARD, &mut i);
        assert_eq!(s.page, ABOUT);
        assert!(s.pending.is_none());
    }
    #[cfg(feature = "sdk-preferences")]
    // A detail view owns Back until it returns to the page. Keep both
    // history stacks intact even before painting the new controls.
    pub(super) fn check_detail_history(s: &mut Settings, i: &mut Input, target: usize) {
        use navigation::{BACK, FORWARD};

        let page = s.page;
        s.history.visit(GENERAL, page);
        s.history.visit(page, APPEARANCE);
        assert_eq!(s.history.take(APPEARANCE, BACK), Some(page));
        assert_eq!(s.history_buttons(), None);
        s.key(&Key::Named(NamedKey::BrowserForward), i);
        assert_eq!(s.page, page);
        assert_eq!(s.history_buttons(), None);

        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(800, 500, 1., Theme::default()).unwrap();
        s.paint(&mut frame, i, 800., 500.);
        assert_ne!(i.hit(650., 20.), Action::Control(BACK));
        assert_ne!(i.hit(682., 20.), Action::Control(FORWARD));
        s.key(&Key::Named(NamedKey::BrowserBack), i);
        assert_eq!(s.page, page);
        assert_eq!(i.focus, Action::Control(target));
        assert_eq!(s.history_buttons(), Some((BACK, FORWARD)));
        s.paint(&mut frame, i, 800., 500.);
        assert_eq!(i.hit(650., 20.), Action::Control(BACK));
        assert_eq!(i.hit(682., 20.), Action::Control(FORWARD));
        assert_eq!(s.history.take(page, FORWARD), Some(APPEARANCE));
        assert_eq!(s.history.take(APPEARANCE, BACK), Some(page));
        assert_eq!(s.history.take(page, BACK), Some(GENERAL));
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn mouse_history_does_not_close_a_new_panel_before_the_next_frame() {
        let mut s = Settings::new();
        let mut i = Input::default();
        s.activate(APPEARANCE, &mut i);
        let pair = Some((navigation::BACK, navigation::FORWARD));
        assert_eq!(s.history_buttons(), pair);
        s.menu = true;
        assert_eq!(s.history_buttons(), None);
        s.menu = false;
        let (_tx, rx) = mpsc::channel();
        s.pending = Some(rx);
        assert_eq!(s.history_buttons(), None);
        s.pending = None;
        s.scale.visible = true;
        assert_eq!(s.history_buttons(), None);
        s.scale.visible = false;
        assert_eq!(s.history_buttons(), pair);
    }

    #[test]
    fn history_targets_respect_compact_menu_and_window_controls() {
        let mut r = Renderer::new().unwrap();
        let mut s = Settings::new();
        let mut i = Input::default();
        s.activate(APPEARANCE, &mut i);
        for (w, scale) in [(360., 1.), (620., 1.25), (800., 2.)] {
            let mut f = r
                .frame(
                    (w * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            s.paint(&mut f, &mut i, w, 480.);
            assert_eq!(i.hit(w - 150., 20.), Action::Control(navigation::BACK));
            assert_eq!(i.hit(w - 118., 20.), Action::None);
            assert_eq!(i.hit(w - 82., 20.), Action::Maximize);
            s.activate(navigation::BACK, &mut i);
            s.paint(&mut f, &mut i, w, 480.);
            assert_eq!(i.hit(w - 150., 20.), Action::None);
            assert_eq!(i.hit(w - 118., 20.), Action::Control(navigation::FORWARD));
            if w < 620. {
                s.activate(MENU, &mut i);
                s.paint(&mut f, &mut i, w, 480.);
                assert_eq!(i.hit(w - 118., 20.), Action::Drag);
                s.key(&Key::Named(NamedKey::Escape), &mut i);
            }
            s.activate(navigation::FORWARD, &mut i);
        }
    }
    #[test]
    fn horizontal_navigation_keeps_scheme_and_motion_separate_without_saving() {
        let mut s = Settings::new();
        let mut i = Input::default();
        s.activate(APPEARANCE, &mut i);
        for first in [20, 22] {
            i.focus = Action::Control(first);
            for (key, expected) in [
                (NamedKey::ArrowRight, first + 1),
                (NamedKey::ArrowRight, first + 1),
                (NamedKey::Home, first),
                (NamedKey::End, first + 1),
                (NamedKey::ArrowLeft, first),
                (NamedKey::ArrowLeft, first),
            ] {
                s.key(&Key::Named(key), &mut i);
                assert_eq!(i.focus, Action::Control(expected));
                assert!(s.pending.is_none());
            }
        }
        i.focus = Action::Control(appearance::MORE);
        assert!(!appearance::navigate(NamedKey::ArrowRight, &mut i));
    }
    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn only_successful_appearance_changes_request_a_confirmation() {
        let mut s = Settings::new();
        s.page = APPEARANCE;
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        let blue = Some(appearance::Saved::Accent([0, 123, 255]));
        let picture = Some(appearance::Saved::Wallpaper(wallpaper::Notice::Applied(
            finn_native::preferences::wallpaper::Target::Desktop,
        )));
        for (notice, result, confirmed) in [
            (None, Ok(()), None),
            (blue, Err("Save failed".to_owned()), None),
            (picture, Err("Picture changed".to_owned()), None),
            (blue, Ok(()), blue),
            (picture, Ok(()), picture),
        ] {
            let (tx, rx) = mpsc::channel();
            s.pending = Some(rx);
            s.operation = Operation::SaveAppearance(notice);
            s.poll();
            assert!(s.saved_appearance.is_none());
            tx.send(result.clone()).unwrap();
            assert!(s.poll());
            assert_eq!(s.saved_appearance, confirmed);
            assert_eq!(s.error, result.err());
            let mut f = r.frame(800, 540, 1., Theme::default()).unwrap();
            s.paint(&mut f, &mut i, 800., 540.);
            assert!(s.saved_appearance.is_none());
            s.poll();
            assert!(s.saved_appearance.is_none());
        }
    }

    #[test]
    fn appearance_uses_live_theme_and_disables_controls_while_saving() {
        use finn_native::preferences::Preference;
        let mut r = Renderer::new().unwrap();
        let mut s = Settings::new();
        let mut i = Input::default();
        s.activate(APPEARANCE, &mut i);
        assert!(s.pending.is_none());
        for width in [360., 800.] {
            let mut f = r.frame(width as u32, 480, 1., Theme::default()).unwrap();
            s.paint(&mut f, &mut i, width, 480.);
            assert_eq!(i.hit(width - 60., 120.), Action::Control(21));
            assert_eq!(i.hit(width - 60., 220.), Action::Control(23));
            assert_eq!(appearance::preference(21), Some(Preference::Dark(true)));
            assert_eq!(
                appearance::preference(23),
                Some(Preference::ReducedMotion(true))
            );
            assert_eq!(appearance::preference(appearance::MORE), None);
            #[cfg(feature = "sdk-preferences")]
            for on in [false, true, false] {
                f.theme.high_contrast = on;
                i.focus = Action::Control(appearance::INCREASE_CONTRAST);
                s.paint(&mut f, &mut i, width, 480.);
                let hit = i.hit(width - 45., 84.);
                assert_eq!(hit, i.focus);
                let Action::Control(id) = hit else {
                    panic!("Missing contrast switch");
                };
                assert_eq!(
                    appearance::preference(id),
                    Some(Preference::HighContrast(!on))
                );
            }
            let (_tx, rx) = mpsc::channel();
            s.pending = Some(rx);
            s.paint(&mut f, &mut i, width, 480.);
            assert_eq!(i.hit(width - 45., 84.), Action::None);
            assert_eq!(i.hit(width - 60., 120.), Action::None);
            s.deferred_focus = Some(21);
            i.focus = Action::None;
            s.pending = None;
            s.paint(&mut f, &mut i, width, 480.);
            assert_eq!(i.focus, Action::Control(21));
            s.deferred_focus = Some(21);
            i.focus = Action::Control(23);
            s.paint(&mut f, &mut i, width, 480.);
            assert_eq!(i.focus, Action::Control(23));
        }
    }
    #[test]
    fn dark_window_controls_keep_visible_ink() {
        let mut r = Renderer::new().unwrap();
        let mut f = r
            .frame(
                800,
                500,
                1.,
                Theme {
                    dark: true,
                    ..Default::default()
                },
            )
            .unwrap();
        Settings::new().paint(&mut f, &mut Input::default(), 800., 500.);
        for x in [720, 750, 780] {
            assert!(
                (x - 9..x + 9).any(|a| (11..29).any(|b| f.pixels.pixel(a, b).unwrap().red() > 140))
            );
        }
    }
}
