//! Network details, saved Wi-Fi options and VPN profiles.
mod active;
mod adapters;
mod forget;
mod interfaces;
mod manager;
mod options;
mod profile;
mod saved;
mod vpn;
use super::{apple, APPLE_WIFI};
use crate::{
    details::{Cell, List, Reader, Source},
    i18n::Language,
    proxy,
};
use active::address;
pub use active::Link;
pub use adapters::Binding;
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};
pub use interfaces::Interface;
pub use options::Profile;
use std::sync::mpsc::Receiver;
pub use vpn::{Import, Tunnel, IMPORT};

pub const DETAILS: usize = 260;
pub const VPN: usize = DETAILS + 1;
pub const BACK: usize = VPN + 1;
pub const SAVED: usize = BACK + 1;
pub const ADAPTERS: usize = SAVED + 1;
const INTERFACES: usize = ADAPTERS + 1;

pub fn saved_link(f: &mut Frame, i: &mut Input, left: f32, width: f32, labels: Language) {
    i.button(
        f,
        Area(left + SP_3, 400., width - SP_6, 36.),
        SAVED,
        labels.text("Saved networks"),
        false,
    );
}

pub fn links(f: &mut Frame, i: &mut Input, left: f32, width: f32, labels: Language) {
    let w = (width - SP_6 - 2. * SP_2) / 3.;
    for (n, (id, text)) in [(DETAILS, "Details"), (proxy::OPEN, "Proxy"), (VPN, "VPN")]
        .into_iter()
        .enumerate()
    {
        i.button(
            f,
            Area(left + SP_3 + n as f32 * (w + SP_2), 400., w, 36.),
            id,
            labels.text(text),
            false,
        );
    }
}

enum Editor {
    Saved(options::Editor),
    Forget(Box<forget::Review>),
    Active(Box<active::Editor>),
    Address(Box<address::Editor>),
    Interface(usize, Box<Interface>),
}

impl Editor {
    fn target(&self) -> usize {
        match self {
            Self::Address(editor) => editor.id,
            Self::Interface(id, _) => *id,
            _ => options::OPEN,
        }
    }
}

enum Refresh {
    Profile(String),
    Interfaces,
}

pub struct Panel {
    pub entry: usize,
    pub title: &'static str,
    pub list: List,
    previous: Option<Box<Panel>>,
    editor: Option<Editor>,
    restore_options: Option<usize>,
    pending_connection: Option<String>,
    refresh_back: Option<Refresh>,
}

impl Panel {
    pub fn open(entry: usize) -> Option<Self> {
        let (title, source) = match entry {
            APPLE_WIFI => (
                "Apple Wi-Fi",
                Source {
                    read: Reader::Rows(apple::rows),
                    loading: "Reading Wi-Fi status…",
                    empty: "No Apple Broadcom Wi-Fi card was found.",
                    more: super::SOURCE.more,
                },
            ),
            SAVED => (
                "Saved networks",
                Source {
                    read: Reader::Links(saved::list),
                    loading: "Reading saved networks…",
                    empty: "No saved networks",
                    more: crate::wifi::SOURCE.more,
                },
            ),
            INTERFACES => (
                "Wi-Fi management",
                Source {
                    read: Reader::Rows(interfaces::rows),
                    loading: "Reading Wi-Fi status…",
                    empty: "No Wi-Fi adapter reported",
                    more: super::SOURCE.more,
                },
            ),
            DETAILS => (
                "Network Details",
                Source {
                    read: Reader::Rows(active::snapshot),
                    loading: "Reading connection details…",
                    empty: "No active Ethernet or Wi-Fi connection",
                    more: super::SOURCE.more,
                },
            ),
            VPN => (
                "VPN",
                Source {
                    read: Reader::Rows(vpn::profiles),
                    loading: "Reading VPN profiles…",
                    empty: "No VPN profiles",
                    more: super::SOURCE.more,
                },
            ),
            _ => return None,
        };
        let mut list = List::new(source);
        list.refresh();
        Some(Self {
            entry,
            title,
            list,
            previous: None,
            editor: None,
            restore_options: None,
            pending_connection: None,
            refresh_back: None,
        })
    }

    pub fn open_item(&mut self, id: usize) -> bool {
        if id == INTERFACES && self.entry == DETAILS && self.list.footer_available() {
            let previous = std::mem::replace(self, Self::open(INTERFACES).unwrap());
            self.previous = Some(Box::new(previous));
            return true;
        }
        let (title, query): (_, crate::details::Query) = if id == ADAPTERS && self.list.editable(id)
        {
            let Some(Cell::Saved(p)) = self.list.first_detail() else {
                return false;
            };
            let selected = p.clone();
            (
                "Wi-Fi devices",
                std::sync::Arc::new(move || adapters::rows(&selected)),
            )
        } else {
            let Some(query) = self.list.item(id) else {
                return false;
            };
            ("Saved network", query)
        };
        let mut list = List::new(Source {
            read: Reader::Item(query),
            loading: "Reading profile…",
            empty: "Could not read the saved network.",
            more: crate::wifi::SOURCE.more,
        });
        list.refresh();
        let old = std::mem::replace(
            self,
            Self {
                entry: id,
                title,
                list,
                previous: None,
                editor: None,
                restore_options: None,
                pending_connection: None,
                refresh_back: None,
            },
        );
        self.previous = Some(Box::new(old));
        true
    }

    pub fn back(&mut self, input: &mut Input, overview: Option<&mut List>) -> Option<Self> {
        let mut previous = self.previous.take().map(|panel| *panel);
        input.focus = Action::Control(self.entry);
        if self.entry == APPLE_WIFI {
            // A new driver or a missing card can remove the notice.
            if let Some(page) = overview {
                page.refresh();
            }
            input.focus = Action::Control(crate::details::REFRESH);
            return None;
        }
        // Re-read suspended pages on return after any link request. An
        // active profile may have moved to a different page of the list.
        if let Some(refresh) = self.refresh_back.take() {
            match &mut previous {
                Some(parent) => {
                    input.focus = Action::None;
                    match &refresh {
                        Refresh::Profile(uuid) if parent.entry == SAVED => {
                            parent.list.refresh_connection(uuid.clone())
                        }
                        Refresh::Profile(_) => {
                            parent.list.refresh();
                            parent.restore_options = Some(ADAPTERS);
                        }
                        Refresh::Interfaces => {
                            parent.list.refresh();
                            parent.restore_options = Some(INTERFACES);
                        }
                    }
                    parent.refresh_back = Some(refresh);
                }
                None => {
                    if let Some(page) = overview {
                        page.refresh();
                    }
                }
            }
        }
        previous
    }

    pub fn handles(&self, id: usize) -> bool {
        matches!(id, options::OPEN | address::DNS | address::IPV4)
            || self.editor.is_some()
            || self.list.interface(id).is_some()
    }

    pub fn can_import(&self) -> bool {
        self.entry == VPN && self.list.loaded() && !rustix::process::geteuid().is_root()
    }

    pub fn report(&self) -> Option<&str> {
        if self.entry != APPLE_WIFI || self.editor.is_some() || !self.list.loaded() {
            return None;
        }
        match self.list.first_detail()? {
            Cell::AppleWifi { report, .. } => Some(report),
            _ => None,
        }
    }

    pub fn request_connection(&mut self, id: usize) -> Option<Receiver<Result<(), String>>> {
        if self.pending_connection.is_some() {
            return None;
        }
        match (self.entry, self.list.connection(id)?) {
            (VPN, Cell::Tunnel(t)) => {
                self.pending_connection = Some(t.uuid.clone());
                Some(t.as_ref().clone().start())
            }
            (ADAPTERS, Cell::Binding(b)) => {
                self.pending_connection = Some(b.key().to_owned());
                self.refresh_back = Some(Refresh::Profile(b.uuid().to_owned()));
                Some(b.as_ref().clone().start())
            }
            _ => None,
        }
    }

    pub fn key(&mut self, key: NamedKey, i: &mut Input) -> Option<usize> {
        let editor = self.editor.as_ref()?;
        match key {
            NamedKey::Space => match editor {
                Editor::Address(editor) => editor.space(i),
                _ => options::Editor::space(i),
            },
            NamedKey::F5 => Some(crate::details::REFRESH),
            _ => None,
        }
    }

    pub fn editing(&self) -> bool {
        self.editor.is_some()
    }

    pub fn pending(&self) -> bool {
        self.list.pending()
            || matches!(&self.editor, Some(Editor::Forget(review)) if review.pending())
    }

    pub fn poll(&mut self) -> bool {
        match &mut self.editor {
            Some(Editor::Forget(review)) => review.poll(),
            _ => self.list.poll(),
        }
    }

    pub fn field(&mut self, id: usize) -> Option<&mut crate::search::Search> {
        match self.editor.as_mut()? {
            Editor::Active(editor) => editor.field(id),
            Editor::Address(editor) => editor.field(id),
            Editor::Saved(_) | Editor::Forget(_) | Editor::Interface(_, _) => None,
        }
    }

    pub fn navigate(&self, key: NamedKey, i: &mut Input) -> bool {
        match &self.editor {
            Some(Editor::Address(editor)) => editor.navigate(key, i),
            Some(_) => options::Editor::key(key, i),
            None => false,
        }
    }

    pub fn edit(&mut self, id: usize, i: &mut Input) -> Option<Receiver<Result<(), String>>> {
        if let Some(editor) = &mut self.editor {
            if let Editor::Forget(review) = editor {
                if options::Editor::cancel(id) {
                    self.editor = Some(Editor::Saved(options::Editor::new(&review.profile)));
                    i.focus = Action::Control(forget::OPEN);
                    return None;
                }
            }
            if options::Editor::cancel(id) || id == crate::details::REFRESH {
                if let (crate::details::REFRESH, Editor::Interface(_, device)) = (id, &*editor) {
                    self.list.refresh_connection(device.key());
                    self.editor = None;
                    i.focus = Action::None;
                    return None;
                }
                let target = editor.target();
                self.editor = None;
                if id == crate::details::REFRESH {
                    self.list.refresh();
                    self.restore_options = Some(target);
                }
                i.focus = Action::Control(target);
                return None;
            }
            return match editor {
                Editor::Saved(saved) if id == forget::OPEN => {
                    let review = forget::Review::open(saved.removable()?);
                    self.editor = Some(Editor::Forget(Box::new(review)));
                    i.focus = Action::Control(options::CANCEL);
                    None
                }
                Editor::Forget(review) if id == forget::CONFIRM => review.confirm(),
                Editor::Forget(_) => None,
                Editor::Interface(_, device) if id == options::SAVE => {
                    self.refresh_back = Some(Refresh::Interfaces);
                    Some(device.start())
                }
                Editor::Interface(_, _) => None,
                Editor::Saved(saved) => saved.activate(id),
                Editor::Active(active) => active.activate(id, i),
                Editor::Address(editor) => editor.activate(id, i),
            };
        }
        if let Some(device) = self.list.interface(id) {
            self.editor = Some(Editor::Interface(id, Box::new(device.clone())));
            i.focus = Action::Control(options::CANCEL);
        } else if self.list.editable(id) {
            if let Some(Cell::Link(link)) = self.list.first_detail() {
                self.editor = Some(Editor::Address(Box::new(address::Editor::new(link, id)?)));
                i.focus = Action::None;
            }
        } else if id == options::OPEN {
            self.editor = Some(match self.list.first_detail()? {
                Cell::Saved(profile) => Editor::Saved(options::Editor::new(profile)),
                Cell::Link(link) => Editor::Active(Box::new(active::Editor::new(link))),
                _ => return None,
            });
            i.focus = Action::None;
        }
        None
    }

    pub fn finished(&mut self, confirmed: bool) {
        if let Some(key) = self.pending_connection.take() {
            self.list.refresh_connection(key);
            return;
        }
        if let Some(editor) = self.editor.take() {
            if let Editor::Interface(_, device) = &editor {
                self.list.refresh_connection(device.key());
                return;
            }
            if let Editor::Forget(review) = &editor {
                // A timeout can follow a completed action. Always return to
                // a new listing. Never re-enable an old confirmation.
                if let Some(parent) = self.previous.take() {
                    *self = *parent;
                    let id = review.profile.uuid().to_owned();
                    self.list.refresh_connection(id.clone());
                    self.refresh_back = Some(Refresh::Profile(id));
                } else {
                    self.list.refresh();
                }
                return;
            }
            self.restore_options = Some(editor.target());
            if let (true, Editor::Saved(editor), Some(parent)) =
                (confirmed, editor, &mut self.previous)
            {
                // The previous page is suspended. Its selected link has
                // not moved and the service confirmed this exact profile.
                parent.list.update_item(
                    self.entry,
                    if editor.automatic() {
                        "Connects automatically"
                    } else {
                        "Manual"
                    }
                    .into(),
                );
            }
            self.list.refresh();
        }
    }

    pub fn paint(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    ) {
        if let Some(editor) = &mut self.editor {
            match editor {
                Editor::Interface(_, device) => device.paint(
                    f,
                    i,
                    Area(left + SP_3, 64., width - SP_6, 372.),
                    busy,
                    labels,
                ),
                Editor::Forget(review) => review.paint(
                    f,
                    i,
                    Area(left + SP_3, 64., width - SP_6, 372.),
                    busy,
                    labels,
                ),
                Editor::Saved(saved) => saved.paint(f, i, left, width, busy, labels),
                Editor::Active(active) => active.paint(f, i, left, width, busy, labels),
                Editor::Address(editor) => editor.paint(f, i, left, width, busy, labels),
            }
            return;
        }
        let editable = matches!(
            self.list.first_detail(),
            Some(Cell::Saved(_) | Cell::Link(_))
        );
        self.list.set_extra(if self.entry == APPLE_WIFI {
            let enabled = i.can_copy() && self.report().is_some();
            Some((apple::COPY_REPORT, "Copy report", enabled))
        } else if self.can_import() {
            Some((IMPORT, "Import…", true))
        } else {
            editable.then_some((options::OPEN, "Options", true))
        });
        if self.entry == VPN && self.list.pending() {
            // The user may close the form while the post-import read
            // is still in flight. Its button is absent until then.
            if i.focus == Action::Control(IMPORT) {
                self.restore_options = Some(IMPORT);
            } else if i.focus != Action::None {
                self.restore_options = None;
            }
        } else if !self.list.pending() && !busy {
            if let Some(target) = self
                .restore_options
                .take()
                .filter(|_| i.focus == Action::None)
            {
                let available = if target == IMPORT {
                    self.can_import()
                } else if target == INTERFACES {
                    self.entry == DETAILS && self.list.footer_available()
                } else {
                    editable && (target == options::OPEN || self.list.reveal_edit(target))
                };
                if available {
                    i.focus = Action::Control(target);
                }
            }
        }
        self.list.paint(f, i, left, width, busy, labels);
        if !busy {
            // In German "Previous" and "Back" both read "Zurück".
            // Keep the destination clear when both buttons are visible.
            let back = match self.entry {
                SAVED => "Back to Wi-Fi",
                INTERFACES => "Back to Network Details",
                ADAPTERS => "Back to saved network",
                DETAILS | VPN | APPLE_WIFI => "Back to Network",
                _ => "Back to saved networks",
            };
            let w = width - SP_6;
            let interfaces = self.entry == DETAILS && self.list.footer_available();
            let part = if interfaces { (w - SP_2) / 2. } else { w };
            i.button(
                f,
                Area(left + SP_3, 400., part, 36.),
                BACK,
                labels.text(back),
                false,
            );
            if interfaces {
                i.button(
                    f,
                    Area(left + SP_3 + part + SP_2, 400., part, 36.),
                    INTERFACES,
                    labels.text("Wi-Fi interfaces"),
                    false,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_space_returns_to_the_opener_without_using_a_live_connection() {
        use crate::{Settings, NETWORK, WIFI};
        use finn_native::window::{Client, Key};
        for entry in [DETAILS, VPN, SAVED] {
            let mut s = Settings::new();
            s.page = if entry == SAVED { WIFI } else { NETWORK };
            s.network = Some(Panel {
                entry,
                title: "Test",
                list: List::new(super::super::SOURCE),
                previous: None,
                editor: None,
                restore_options: None,
                pending_connection: None,
                refresh_back: None,
            });
            let mut i = Input::default();
            i.focus = Action::Control(BACK);
            i.register(Area(12., 400., 200., 36.), i.focus);
            let key = Key::Named(NamedKey::Space);
            i.shortcut = true;
            s.key(&key, &mut i);
            i.shortcut = false;
            i.shift = true;
            s.key(&key, &mut i);
            assert!(s.network.is_some());
            i.shift = false;
            i.pressed = Action::Control(BACK);
            s.key(&key, &mut i);
            assert!(s.network.is_none());
            assert_eq!(i.focus, Action::Control(entry));
            assert_eq!(i.pressed, Action::None);
            assert!(s.pending.is_none() && s.form.is_none());
        }
    }

    #[test]
    fn network_space_does_not_open_stale_or_unpainted_links() {
        use crate::{Settings, ABOUT, NETWORK, WIFI};
        for id in [DETAILS, VPN, proxy::OPEN, SAVED] {
            let mut s = Settings::new();
            let mut i = Input::default();
            i.focus = Action::Control(id);
            s.page = if id == SAVED { WIFI } else { NETWORK };
            assert!(s.page_space(id, &mut i));
            assert!(s.network.is_none() && s.form.is_none());
            i.register(Area(12., 400., 200., 36.), i.focus);
            i.pressed = Action::Control(BACK);
            s.page = ABOUT;
            assert!(s.page_space(id, &mut i));
            assert_eq!(i.pressed, Action::Control(BACK));
            assert!(s.network.is_none() && s.form.is_none() && s.pending.is_none());
        }
    }

    #[test]
    fn compact_and_full_network_controls_are_distinct() {
        use finn_native::{window::Action, Renderer, Theme};
        let mut renderer = Renderer::new().unwrap();
        for (width, left) in [(360., 0.), (800., 250.)] {
            let w = width - left;
            let mut frame = renderer
                .frame(width as u32, 480, 1., Theme::default())
                .unwrap();
            let mut input = Input::default();
            input.chrome(&mut frame, width);
            links(&mut frame, &mut input, left, w, Language::Turkish);
            for (n, id) in [DETAILS, proxy::OPEN, VPN].into_iter().enumerate() {
                let x = left + (0.5 + n as f32) * w / 3.;
                assert_eq!(input.hit(x, 418.), Action::Control(id));
                assert_eq!(input.hit(x, 396.), Action::None);
            }
        }
    }

    #[test]
    fn report_only_uses_the_loaded_card_and_keeps_the_disabled_button_area() {
        use crate::details::{Row, MORE};
        use finn_native::{Renderer, Theme};
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };

        let present = Arc::new(AtomicBool::new(true));
        let read = present.clone();
        let mut panel = Panel {
            entry: APPLE_WIFI,
            title: "Apple Wi-Fi",
            list: List::new(Source {
                read: Reader::Item(Arc::new(move || {
                    if !read.load(Ordering::Relaxed) {
                        return Ok(vec![]);
                    }
                    Ok(vec![Row {
                        title: "Chip".into(),
                        detail: Cell::AppleWifi {
                            chip: "BCM4360",
                            report: "snapshot".into(),
                        },
                        state: "".into(),
                    }])
                })),
                loading: "Reading Wi-Fi status…",
                empty: "No Apple Broadcom Wi-Fi card was found.",
                more: super::super::SOURCE.more,
            }),
            previous: None,
            editor: None,
            restore_options: None,
            pending_connection: None,
            refresh_back: None,
        };
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut disabled = |panel: &mut Panel| {
            // The default input has no clipboard provider.
            let mut i = Input::default();
            let action = Action::Control(apple::COPY_REPORT);
            i.pressed = action;
            i.focus = action;
            assert!(panel.list.stale_action(apple::COPY_REPORT));
            panel.paint(&mut frame, &mut i, 0., 360., false, Language::German);
            assert_eq!((i.pressed, i.focus), (Action::None, Action::None));
            assert_eq!(i.hit(100., 375.), Action::Control(MORE));
            assert_eq!(i.hit(288., 375.), Action::None);
        };
        for expected in [Some("snapshot"), None] {
            panel.list.refresh();
            assert_eq!(panel.report(), None);
            disabled(&mut panel);
            let start = std::time::Instant::now();
            while !panel.poll() {
                assert!(start.elapsed().as_secs() < 5);
                std::thread::yield_now();
            }
            present.store(false, Ordering::Relaxed);
            assert_eq!(panel.report(), expected);
            disabled(&mut panel);
            assert!(!panel.list.stale_action(apple::COPY_REPORT));
            panel.entry = DETAILS;
            assert_eq!(panel.report(), None);
            panel.entry = APPLE_WIFI;
        }
    }

    #[test]
    fn vpn_import_waits_for_a_successful_list_and_restores_focus_after_refresh() {
        use finn_native::{Renderer, Theme};
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let import = Action::Control(IMPORT);
        let more = Action::Control(crate::details::MORE);
        for (ready, moved) in [(true, false), (false, false), (true, true)] {
            let mut panel = Panel {
                entry: VPN,
                title: "VPN",
                list: List::new(Source {
                    read: Reader::Item(std::sync::Arc::new(move || {
                        if ready {
                            Ok(vec![])
                        } else {
                            Err("Cannot read VPN profiles.")
                        }
                    })),
                    loading: "Reading VPN profiles…",
                    empty: "No VPN profiles",
                    more: super::super::SOURCE.more,
                }),
                previous: None,
                editor: None,
                restore_options: None,
                pending_connection: None,
                refresh_back: None,
            };
            let mut paint = |panel: &mut Panel, input: &mut Input| {
                input.chrome(&mut frame, 360.);
                panel.paint(&mut frame, input, 0., 360., false, Language::German);
                input.hit(288., 375.)
            };
            let mut i = Input::default();
            i.focus = import;
            panel.list.refresh();
            assert_ne!(paint(&mut panel, &mut i), import);
            i.focus = if moved { more } else { Action::None };
            assert_ne!(paint(&mut panel, &mut i), import);
            let start = std::time::Instant::now();
            while !panel.list.poll() {
                assert!(start.elapsed().as_secs() < 5);
                std::thread::yield_now();
            }
            let available = ready && !rustix::process::geteuid().is_root();
            assert_eq!(paint(&mut panel, &mut i) == import, available);
            assert_eq!(
                i.focus,
                if moved {
                    more
                } else if available {
                    import
                } else {
                    Action::None
                }
            );
            i.focus = Action::None;
            paint(&mut panel, &mut i);
            assert_eq!(i.focus, Action::None);
        }
    }

    #[test]
    fn preserve_profile_names_and_report_activity_without_inferring_connectivity() {
        let vpn = |text: &str| vpn::inventory(text, None);
        let rows =
            vpn("Display\tvpn\tyes\n東京: Nord\\R\twireguard\tno\nDisplay\tvpn-sample\tno\n")
                .unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].visible(Language::German).title, "Display");
        assert_eq!(rows[0].english().state, "Active");
        assert_eq!(rows[1].english().title, "東京: Nord\\R");
        assert_eq!(rows[1].english().detail, "WireGuard");
        assert_eq!(rows[1].english().state, "Inactive");
        assert!(vpn("").unwrap().is_empty());
        for bad in [
            "missing",
            "foo\tvpn\tperhaps",
            "a\twireguard",
            "a\tvpn\tyes\textra",
            "\tvpn\tno",
            "A\tethernet\tyes",
            "a\0b\tvpn\tyes",
        ] {
            assert!(vpn(bad).is_err());
        }
    }
}
