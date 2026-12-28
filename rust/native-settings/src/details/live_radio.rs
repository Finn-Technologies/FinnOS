//! Keep the visible radio list current without requesting discovery.
use super::{List, Reader, BLUETOOTH_SCAN, SLOTS};
use crate::radio::Scan;
use std::time::Instant;

impl List {
    #[cfg(feature = "sdk-preferences")]
    pub fn work_pending(&self) -> bool {
        self.pending() || self.radio_samples.pending()
    }

    pub fn poll_radio(&mut self, visible: bool, now: Instant) -> bool {
        let Reader::Radio(kind) = self.source.read else {
            return false;
        };
        let ready = visible && self.pending.is_none() && self.data.is_some();
        let Some(sample) = self.radio_samples.poll(ready.then(|| kind.snapshot()), now) else {
            return false;
        };
        self.replace_radio(sample.unwrap_or(Err("Could not finish reading this list")))
    }

    fn replace_radio(&mut self, scan: Scan) -> bool {
        if self.pending.is_some() || self.data.is_none() {
            return false;
        }
        let (rows, power) = match scan {
            Ok((rows, power)) => (Ok(rows), power),
            Err(message) => (Err(message), None),
        };
        if self.power == power && self.data.as_ref() == Some(&rows) {
            return false;
        }

        let scanning_available = self.scan_controller().is_some();
        // The Network link belongs to the Ethernet reading on screen.
        // The next sample can replace it without changing radio power.
        if self.edit_row(crate::wifi::OPEN_NETWORK).is_some() {
            self.changed_controls.push(crate::wifi::OPEN_NETWORK);
        }
        if self.power != power {
            // A switch, device or discovery request still refers to the
            // previous controller, even if the visible labels are identical.
            self.painted_position = None;
        } else {
            // Signal strength and unrelated cached names may change often.
            // Leave focus and ongoing presses on unaffected controls alone.
            for slot in 0..SLOTS {
                let Some(old) = self.button_row(slot) else {
                    continue;
                };
                let Some((_, base, _)) = self.device_action(old) else {
                    continue;
                };
                let replacement = rows.as_ref().ok().and_then(|r| r.get(self.offset + slot));
                if replacement != Some(old) {
                    self.changed_controls.push(base + slot);
                }
            }
        }

        self.power = power;
        self.replace_rows(None, rows);
        if scanning_available && self.scan_controller().is_none() {
            self.changed_controls.push(BLUETOOTH_SCAN);
        }
        // A passive read cannot acknowledge a previous request or dismiss
        // its warning. Only an explicit action starts a new result.
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bluetooth,
        details::{Cell, Row, REFRESH, SCAN, TURN_OFF},
        i18n::Language,
        radio::Power,
        wifi,
    };
    use finn_native::{
        window::{Action, Input},
        Renderer, Theme,
    };
    use std::{sync::mpsc, time::Duration};

    fn radio(name: &str) -> Option<Power> {
        Some(Power {
            adapters: vec![name.to_owned()],
            on: true,
        })
    }

    fn readings(name: &str, count: usize) -> Scan {
        let mut rows = vec![
            Row {
                title: "Wi-Fi".into(),
                state: "On".into(),
                detail: "NetworkManager".into(),
            },
            Row {
                title: name.to_owned().into(),
                state: "connected".into(),
                detail: "Wi-Fi adapter".into(),
            },
        ];
        rows.extend((0..count).map(|n| Row {
            title: format!("Cache {n}").into(),
            state: "Cached".into(),
            detail: "Open network".into(),
        }));
        Ok((rows, radio(name)))
    }

    fn loaded() -> List {
        let mut list = List::new(wifi::SOURCE);
        list.data = Some(Err("NetworkManager unavailable"));
        assert!(list.replace_radio(readings("wlan0", 7)));
        list
    }

    #[test]
    fn cached_changes_preserve_the_view_and_never_dismiss_a_warning() {
        let mut list = loaded();
        list.offset = 4;
        list.shift = 19.;
        list.warning = Some("Wi-Fi scan request failed.");
        list.painted_position = Some((4, 19.));
        assert!(!list.replace_radio(readings("wlan0", 7)));
        assert!(list.replace_radio(readings("wlan0", 8)));
        assert_eq!(list.painted_position, Some((4, 19.)));
        assert_eq!((list.offset, list.shift), (4, 19.));
        assert!(list.replace_radio(readings("wlan0", 0)));
        assert_eq!((list.offset, list.shift), (0, 0.));
        assert!(list.stale_action(SCAN + 1));
        assert!(list.replace_radio(Err("NetworkManager unavailable")));
        assert!(list.power.is_none());
        assert!(!list.replace_radio(Err("NetworkManager unavailable")));
        assert!(list.replace_radio(readings("wlan0", 1)));
        assert_eq!(list.warning, Some("Wi-Fi scan request failed."));
        assert!(!list.stale_action(REFRESH));
    }

    #[test]
    fn a_passive_reply_cannot_finish_a_refresh_or_reach_a_hidden_page() {
        let mut list = loaded();
        let now = Instant::now();
        let later = now + Duration::from_secs(4);
        for visible in [false, true] {
            assert!(!list.poll_radio(true, now));
            // Inject a passive result without ever calling a radio service.
            list.radio_samples.poll(Some(|| Err("Late result")), later);
            assert!(list.radio_samples.pending());
            let (_tx, rx) = mpsc::channel();
            list.pending = visible.then_some(rx);
            assert!(!list.poll_radio(visible, later));
            assert!(!list.radio_samples.pending());
            assert_eq!(list.power, radio("wlan0"));
            if visible {
                assert!(!list.replace_radio(Err("Late result")));
            }
        }
    }

    #[test]
    fn old_device_input_is_cleared_before_and_after_paint() {
        let mut list = loaded();
        let mut renderer = Renderer::new().unwrap();
        let mut input = Input::default();
        let mut paint = |list: &mut List, i: &mut Input| {
            let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            i.chrome(&mut f, 360.);
            list.paint(&mut f, i, 0., 360., false, Language::English);
        };
        let scan = Action::Control(SCAN + 1);
        paint(&mut list, &mut input);
        assert_eq!(input.hit(285., 151.), scan);
        input.pressed = scan;
        input.focus = scan;
        assert!(list.replace_radio(readings("wlan0", 6)));
        assert!(!list.stale_action(SCAN + 1));
        paint(&mut list, &mut input);
        assert_eq!((input.pressed, input.focus), (scan, scan));
        assert!(list.replace_radio(readings("wlan9", 6)));
        assert!(list.stale_action(SCAN + 1));
        assert!(list.stale_action(TURN_OFF));
        paint(&mut list, &mut input);
        assert_eq!((input.pressed, input.focus), (Action::None, Action::None));
        assert_eq!(input.hit(285., 151.), scan);
        assert!(!list.stale_action(SCAN + 1));

        // A device can lose its action and get it back before redraw.
        input.pressed = scan;
        input.focus = Action::Control(TURN_OFF);
        let (mut rows, power) = readings("wlan9", 6).unwrap();
        rows[1].state = "unmanaged".into();
        assert!(list.replace_radio(Ok((rows, power))));
        assert!(list.replace_radio(readings("wlan9", 6)));
        assert!(list.stale_action(SCAN + 1));
        assert!(!list.stale_action(TURN_OFF));
        paint(&mut list, &mut input);
        assert_eq!(input.pressed, Action::None);
        assert_eq!(input.focus, Action::Control(TURN_OFF));
    }

    #[test]
    fn a_held_network_link_cannot_follow_a_different_ethernet_reading() {
        use wifi::OPEN_NETWORK;
        let wired = |device: &str| {
            Ok((
                vec![Row {
                    title: Cell::Button("Ethernet", OPEN_NETWORK, "Network"),
                    state: "connected".into(),
                    detail: device.to_owned().into(),
                }],
                None,
            ))
        };
        let mut list = loaded();
        let mut renderer = Renderer::new().unwrap();
        let mut input = Input::default();
        let mut paint = |list: &mut List, i: &mut Input| {
            let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            i.chrome(&mut f, 360.);
            list.paint(&mut f, i, 0., 360., false, Language::German);
        };
        assert!(list.replace_radio(wired("en1")));
        assert!(list.stale_action(OPEN_NETWORK));
        paint(&mut list, &mut input);
        let action = Action::Control(OPEN_NETWORK);
        assert_eq!(input.hit(285., 91.), action);
        assert!(!list.stale_action(OPEN_NETWORK));
        input.pressed = action;
        input.focus = action;
        assert!(!list.replace_radio(wired("en1")));
        assert!(!list.stale_action(OPEN_NETWORK));
        assert!(list.replace_radio(wired("en2")));
        assert!(list.replace_radio(wired("en1")));
        assert!(list.stale_action(OPEN_NETWORK));
        paint(&mut list, &mut input);
        assert_eq!((input.pressed, input.focus), (Action::None, Action::None));
        assert_eq!(input.hit(285., 91.), action);
        assert!(!list.stale_action(OPEN_NETWORK));
        assert!(list.replace_radio(readings("wlan0", 0)));
        assert!(list.stale_action(OPEN_NETWORK));
        assert!(!list.editable(OPEN_NETWORK));
    }

    #[test]
    fn external_discovery_retires_only_the_scan_button() {
        let mut list = List::new(bluetooth::SOURCE);
        list.data = Some(Err("Bluetooth service unavailable"));
        let status = |active| {
            Ok((
                vec![Row {
                    title: Cell::BluetoothDiscovery { active },
                    state: "On".into(),
                    detail: "Controller".into(),
                }],
                radio("02:00:00:00:00:01"),
            ))
        };
        assert!(list.replace_radio(status(false)));
        list.painted_position = Some((0, 0.));
        assert!(!list.stale_action(BLUETOOTH_SCAN));
        assert!(list.scan_controller().is_some());
        assert!(list.replace_radio(status(true)));
        assert!(list.scan_controller().is_none());
        assert!(list.stale_action(BLUETOOTH_SCAN));
        assert!(!list.stale_action(TURN_OFF));
        assert!(list.replace_radio(status(false)));
        assert!(list.stale_action(BLUETOOTH_SCAN));
    }
}
