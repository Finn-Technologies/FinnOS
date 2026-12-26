//! Network details, saved Wi-Fi options and VPN status.
mod active;
mod options;
mod profile;
mod saved;
use crate::{
    details::{Cell, List, Reader, Row, Snapshot, Source},
    i18n::Language,
    probe, proxy,
};
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};
pub use options::Profile;
use std::sync::mpsc::Receiver;

pub const DETAILS: usize = 260;
pub const VPN: usize = DETAILS + 1;
pub const BACK: usize = VPN + 1;
pub const SAVED: usize = BACK + 1;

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

pub struct Panel {
    pub entry: usize,
    pub title: &'static str,
    pub list: List,
    previous: Option<Box<Panel>>,
    editor: Option<options::Editor>,
    restore_options: bool,
}

impl Panel {
    pub fn open(entry: usize) -> Option<Self> {
        let (title, source) = match entry {
            SAVED => (
                "Saved networks",
                Source {
                    read: Reader::Links(saved::list),
                    loading: "Reading saved networks…",
                    empty: "No saved networks",
                    more: crate::wifi::SOURCE.more,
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
                    read: Reader::Rows(profiles),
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
            restore_options: false,
        })
    }

    pub fn open_item(&mut self, id: usize) -> bool {
        let Some(query) = self.list.item(id) else {
            return false;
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
                title: "Saved network",
                list,
                previous: None,
                editor: None,
                restore_options: false,
            },
        );
        self.previous = Some(Box::new(old));
        true
    }

    pub fn back(&mut self) -> Option<Self> {
        self.previous.take().map(|panel| *panel)
    }

    pub fn handles(&self, id: usize) -> bool {
        id == options::OPEN || self.editor.is_some()
    }

    pub fn key(&mut self, key: NamedKey, i: &mut Input) -> Option<usize> {
        self.editor.as_ref()?;
        match key {
            NamedKey::Space => options::Editor::space(i),
            NamedKey::F5 => Some(crate::details::REFRESH),
            _ => None,
        }
    }

    pub fn editing(&self) -> bool {
        self.editor.is_some()
    }

    pub fn navigate(&self, key: NamedKey, i: &mut Input) -> bool {
        self.editing() && options::Editor::key(key, i)
    }

    pub fn edit(&mut self, id: usize, i: &mut Input) -> Option<Receiver<Result<(), String>>> {
        if let Some(editor) = &mut self.editor {
            if options::Editor::cancel(id) || id == crate::details::REFRESH {
                self.editor = None;
                if id == crate::details::REFRESH {
                    self.list.refresh();
                    self.restore_options = true;
                }
                i.focus = Action::Control(options::OPEN);
                return None;
            }
            return editor.activate(id);
        }
        if id == options::OPEN {
            if let Some(Cell::Saved(profile)) = self.list.first_detail() {
                self.editor = Some(options::Editor::new(profile));
                i.focus = Action::None;
            }
        }
        None
    }

    pub fn finished(&mut self, confirmed: bool) {
        if let (Some(editor), Some(parent)) = (self.editor.take(), &mut self.previous) {
            if confirmed {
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
            self.restore_options = true;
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
        if let Some(editor) = &self.editor {
            editor.paint(f, i, left, width, busy, labels);
            return;
        }
        let editable = matches!(self.list.first_detail(), Some(Cell::Saved(_)));
        self.list
            .set_extra(editable.then_some((options::OPEN, "Options")));
        if !self.list.pending()
            && std::mem::take(&mut self.restore_options)
            && editable
            && !busy
            && i.focus == Action::None
        {
            i.focus = Action::Control(options::OPEN);
        }
        self.list.paint(f, i, left, width, busy, labels);
        if !busy {
            // In German "Previous" and "Back" both read "Zurück".
            // Keep the destination clear when both buttons are visible.
            let back = match self.entry {
                SAVED => "Back to Wi-Fi",
                DETAILS | VPN => "Back to Network",
                _ => "Back to saved networks",
            };
            i.button(
                f,
                Area(left + SP_3, 400., width - SP_6, 36.),
                BACK,
                labels.text(back),
                false,
            );
        }
    }
}

fn profiles() -> Snapshot {
    vpn(&probe::run(
        "finn-vpn",
        &["list"],
        "Cannot read VPN profiles.",
    )?)
}

fn vpn(text: &str) -> Snapshot {
    const BAD: &str = "Invalid VPN response";
    let mut rows = Vec::new();
    for line in text.lines().filter(|s| !s.is_empty()) {
        let mut fields = line.split('\t');
        let name = fields.next().ok_or(BAD)?;
        let kind = fields.next().ok_or(BAD)?;
        let active = fields.next().ok_or(BAD)?;
        if fields.next().is_some() || name.trim().is_empty() || name.chars().any(char::is_control) {
            return Err(BAD);
        }
        let detail = match kind.split('-').next() {
            Some("vpn") => "VPN",
            Some("wireguard") => "WireGuard",
            _ => return Err(BAD),
        };
        let state = match active {
            "yes" => "Active",
            "no" => "Inactive",
            _ => return Err(BAD),
        };
        rows.push(Row {
            title: name.to_owned().into(),
            state: state.into(),
            detail: detail.into(),
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn preserve_profile_names_and_report_activity_without_inferring_connectivity() {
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
