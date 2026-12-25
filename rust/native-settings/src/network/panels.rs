//! Read-only subpages. The installed Settings app still owns changes
//! to system connections, including VPN activation and import.
mod active;
use crate::{
    details::{List, Reader, Row, Snapshot, Source},
    i18n::Language,
    probe, proxy,
};
use finn_native::{tokens::*, window::Input, Area, Frame};

pub const DETAILS: usize = 260;
pub const VPN: usize = DETAILS + 1;
pub const BACK: usize = VPN + 1;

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
}

impl Panel {
    pub fn open(entry: usize) -> Option<Self> {
        let (title, source) = match entry {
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
        Some(Self { entry, title, list })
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
        self.list.paint(f, i, left, width, busy, labels);
        if !busy {
            i.button(
                f,
                Area(left + SP_3, 400., width - SP_6, 36.),
                BACK,
                labels.text("Back"),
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
