//! Explicit radio power, discovery and paired Bluetooth connection requests.
//! Only a fresh, matching adapter and state can authorize the command.
use crate::{bluetooth, details::Row, probe, wifi};

#[derive(Clone, Copy)]
pub enum Kind {
    Wifi,
    Bluetooth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Power {
    pub adapters: Vec<String>,
    pub on: bool,
}

pub type Scan = Result<(Vec<Row>, Option<Power>), &'static str>;

pub enum Request {
    Power(Power),
    Device(Power, bluetooth::Device),
    WifiScan(Power, String),
    BluetoothScan(Power),
}

pub struct Reading {
    pub scan: Scan,
    pub warning: Option<&'static str>,
}

impl Kind {
    pub fn snapshot(self) -> fn() -> Scan {
        match self {
            Self::Wifi => wifi::snapshot,
            Self::Bluetooth => bluetooth::snapshot,
        }
    }

    pub fn read(self, request: Option<Request>) -> Reading {
        let scan = self.snapshot();
        let expected = match request {
            Some(Request::WifiScan(power, name)) if matches!(self, Self::Wifi) => {
                return wifi::request_scan(power, &name);
            }
            Some(Request::BluetoothScan(power)) if matches!(self, Self::Bluetooth) => {
                return bluetooth::request_scan(power);
            }
            Some(Request::Device(power, device)) if matches!(self, Self::Bluetooth) => {
                return device.change(power);
            }
            Some(Request::Power(p)) => p,
            _ => {
                return Reading {
                    scan: scan(),
                    warning: None,
                }
            }
        };
        let current = match self {
            Self::Wifi => wifi::current(),
            Self::Bluetooth => bluetooth::current(),
        };
        change(
            expected,
            current,
            |on| {
                let value = if on { "on" } else { "off" };
                let (program, args): (_, &[&str]) = match self {
                    Self::Wifi => ("nmcli", &["radio", "wifi", value]),
                    Self::Bluetooth => ("bluetoothctl", &["power", value]),
                };
                probe::run(program, args, "Could not change radio power")?;
                // Give BlueZ or NetworkManager time to publish the new state.
                std::thread::sleep(std::time::Duration::from_millis(300));
                Ok(())
            },
            scan,
        )
    }
}

fn change(
    mut expected: Power,
    current: Option<Power>,
    send: impl FnOnce(bool) -> Result<(), &'static str>,
    read: impl FnOnce() -> Scan,
) -> Reading {
    let result = if current.as_ref() == Some(&expected) {
        expected.on = !expected.on;
        send(expected.on)
    } else {
        Err("Radio changed. Review the latest status.")
    };
    // The process can return success before the device applies a request.
    // Display only what the service reports, including on failure or timeout.
    let scan = read();
    let observed = scan.as_ref().ok().and_then(|(_, power)| power.as_ref());
    let warning = result.err().or_else(|| {
        (observed != Some(&expected)).then_some("Change unconfirmed. Refresh to check.")
    });
    Reading { scan, warning }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn radio(name: &str, on: bool) -> Power {
        Power {
            adapters: vec![name.into()],
            on,
        }
    }

    #[test]
    fn do_not_mutate_a_replacement_or_invert_an_external_change() {
        for current in [None, Some(radio("new", true)), Some(radio("same", false))] {
            let result = change(
                radio("same", true),
                current.clone(),
                |_| panic!("stale write"),
                || Ok((vec![], current.clone())),
            );
            assert!(result.warning.is_some());
            assert_eq!(result.scan.unwrap().1, current);
        }
    }

    #[test]
    fn verify_the_device_and_observed_state_even_after_command_success() {
        for on in [false, true] {
            for observed in [
                Some(radio("wlan0", !on)),
                Some(radio("wlan0", on)),
                Some(radio("other", !on)),
                None,
            ] {
                let expected = radio("wlan0", on);
                let result = change(
                    expected.clone(),
                    Some(expected),
                    |value| {
                        assert_eq!(value, !on);
                        Ok(())
                    },
                    || Ok((vec![], observed.clone())),
                );
                assert_eq!(
                    result.warning.is_none(),
                    observed == Some(radio("wlan0", !on))
                );
                assert_eq!(result.scan.unwrap().1, observed);
            }
        }
        let failed = change(
            radio("wlan0", false),
            Some(radio("wlan0", false)),
            |_| Err("Denied"),
            || Err("Disconnected"),
        );
        assert_eq!(failed.warning, Some("Denied"));
        assert_eq!(failed.scan.unwrap_err(), "Disconnected");
    }
}
