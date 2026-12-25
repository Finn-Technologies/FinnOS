//! Read-only kernel interface snapshot. Link state alone cannot establish
//! Internet access or whether a connection is managed by NetworkManager.
use finn_native::{tokens::*, window::Input, Area, Frame};
use std::{
    net::IpAddr,
    process::Command,
    sync::mpsc::{self, Receiver, TryRecvError},
};

const PREVIOUS: usize = 30;
const NEXT: usize = 31;
const REFRESH: usize = 32;
pub const MORE: usize = 33;
const PAGE: usize = 4;
type Snapshot = Result<Vec<Row>, &'static str>;

#[derive(Debug, PartialEq)]
struct Row {
    interface: String,
    state: String,
    address: Option<String>,
}

fn parse(text: &str) -> Snapshot {
    let bad = "Cannot read interface details";
    let mut rows = Vec::new();
    for line in text.lines().filter(|s| !s.trim().is_empty()) {
        let mut fields = line.split_whitespace();
        let name = fields.next().ok_or(bad)?;
        let state = fields.next().ok_or(bad)?;
        if name == "lo" {
            continue;
        }
        let row = |address| Row {
            interface: name.to_owned(),
            state: state.to_owned(),
            address,
        };
        let before = rows.len();
        // ip may print route metrics between addresses.
        while let Some(field) = fields.next() {
            if field == "metric" {
                fields.next().ok_or(bad)?.parse::<u32>().map_err(|_| bad)?;
                continue;
            }
            let (ip, bits) = field.split_once('/').ok_or(bad)?;
            let ip = ip.parse::<IpAddr>().map_err(|_| bad)?;
            let bits = bits.parse::<u8>().map_err(|_| bad)?;
            if bits > if ip.is_ipv4() { 32 } else { 128 } {
                return Err(bad);
            }
            rows.push(row(Some(format!("{ip}/{bits}"))));
        }
        if rows.len() == before {
            rows.push(row(None));
        }
    }
    Ok(rows)
}

fn snapshot() -> Snapshot {
    let output = Command::new("ip")
        .args(["-brief", "address", "show"])
        .env("LC_ALL", "C")
        .output()
        .map_err(|_| "Cannot run ip")?;
    if !output.status.success() {
        return Err("Cannot list network interfaces");
    }
    parse(std::str::from_utf8(&output.stdout).map_err(|_| "Invalid interface response")?)
}

#[derive(Default)]
pub struct Network {
    data: Option<Snapshot>,
    pending: Option<Receiver<Snapshot>>,
    offset: usize,
}

impl Network {
    pub fn refresh(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.data = None;
        self.offset = 0;
        std::thread::spawn(move || {
            let _ = tx.send(snapshot());
        });
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        self.data = Some(match rx.try_recv() {
            Ok(data) => data,
            Err(TryRecvError::Empty) => return false,
            Err(_) => Err("Network query interrupted"),
        });
        self.pending = None;
        true
    }

    fn has_next(&self) -> bool {
        matches!(&self.data, Some(Ok(rows)) if self.offset + PAGE < rows.len())
    }

    pub fn activate(&mut self, id: usize) {
        match id {
            REFRESH => self.refresh(),
            PREVIOUS => self.offset = self.offset.saturating_sub(PAGE),
            NEXT if self.has_next() => self.offset += PAGE,
            _ => {}
        }
    }

    pub fn paint(&self, f: &mut Frame, i: &mut Input, left: f32, width: f32, busy: bool) {
        let x = left + SP_3;
        let w = width - 2. * SP_3;
        let message = match &self.data {
            None => "Reading network interfaces…",
            Some(Err(message)) => message,
            Some(Ok(rows)) if rows.is_empty() => "No non-loopback interfaces",
            Some(Ok(rows)) => {
                for (n, row) in rows.iter().skip(self.offset).take(PAGE).enumerate() {
                    let y = 64. + 60. * n as f32;
                    f.card(Area(x, y, w, 54.), false);
                    let status = f.measure(&row.state, LABEL);
                    f.label(
                        &row.interface,
                        x + 10.,
                        y + 15.,
                        BODY,
                        w - status - 30.,
                        WINDOW_INK,
                    );
                    f.label(
                        &row.state,
                        x + w - status - 10.,
                        y + 15.,
                        LABEL,
                        status.ceil(),
                        WINDOW_CAPTION,
                    );
                    f.label(
                        row.address.as_deref().unwrap_or("No address assigned"),
                        x + 10.,
                        y + 38.,
                        LABEL,
                        w - 20.,
                        WINDOW_HINT,
                    );
                }
                ""
            }
        };
        if !message.is_empty() {
            f.card(Area(x, 64., w, 54.), false);
            f.label(message, x + 10., 91., BODY, w - 20., WINDOW_HINT);
        }
        let cell = (w - 12.) / 3.;
        for (index, (id, label, enabled)) in [
            (PREVIOUS, "Previous", self.offset > 0),
            (NEXT, "Next", self.has_next()),
            (REFRESH, "Refresh", self.pending.is_none()),
        ]
        .into_iter()
        .enumerate()
        {
            if enabled {
                i.button(
                    f,
                    Area(x + index as f32 * (cell + 6.), 310., cell, 34.),
                    id,
                    label,
                    false,
                );
            }
        }
        if !busy {
            i.button(
                f,
                Area(x, 355., w, 36.),
                MORE,
                "Open full network settings",
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{window::Action, Renderer, Theme};

    #[test]
    fn addresses_and_link_state_are_independent() {
        let rows=parse("lo UNKNOWN 127.0.0.1/8 ::1/128\neth0 UP 192.0.2.1/24 metric 200 2001:db8::1/64\nwlan0 DOWN\n").unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].address.as_deref(), Some("2001:db8::1/64"));
        assert_eq!(rows[2].address, None);
        assert_eq!(rows[2].state, "DOWN");
        assert!(parse("lo UNKNOWN ::1/128").unwrap().is_empty());
        for text in [
            "eth0",
            "eth0 UP malformed",
            "eth0 UP ::1/129",
            "eth0 UP 192.0.2.1/33",
            "eth0 UP metric",
        ] {
            assert!(parse(text).is_err());
        }
    }

    #[test]
    fn paging_and_refresh_never_expose_inactive_targets() {
        let mut net = Network {
            data: Some(parse(&"eth0 UP 192.0.2.1/24\n".repeat(5))),
            ..Default::default()
        };
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        net.paint(&mut f, &mut i, 0., 360., false);
        assert_eq!(i.hit(40., 325.), Action::None);
        assert_eq!(i.hit(180., 325.), Action::Control(NEXT));
        net.activate(NEXT);
        net.activate(NEXT);
        assert_eq!(net.offset, 4);
        net.activate(PREVIOUS);
        assert_eq!(net.offset, 0);
        let (tx, rx) = mpsc::channel();
        net.pending = Some(rx);
        net.data = None;
        let mut i = Input::default();
        net.paint(&mut f, &mut i, 0., 360., true);
        assert_eq!(i.hit(300., 325.), Action::None);
        assert_eq!(i.hit(180., 370.), Action::None);
        drop(tx);
        assert!(net.poll());
        assert!(matches!(net.data, Some(Err(_))));
    }
}
