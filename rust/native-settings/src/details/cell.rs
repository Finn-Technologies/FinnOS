//! Retain the source of each field until paint. A live language switch
//! never has to run the device helpers again or interpret a name as UI copy.
use crate::i18n::Language;
use std::borrow::Cow;

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Literal(String),
    #[cfg(feature = "sdk-preferences")]
    Icon {
        label: Box<Cell>,
        name: &'static str,
        alert: bool,
    },
    Label(&'static str),
    CurrentUser,
    Account(crate::users::Identity),
    Button(&'static str, usize, &'static str),
    #[cfg(feature = "sdk-preferences")]
    AppleWifi {
        chip: &'static str,
        report: String,
    },
    Format(&'static str, String),
    Percent(u32),
    Measures(&'static str, Vec<f64>),
    Charge {
        now_uah: u32,
        full_uah: u32,
    },
    Joined(&'static str, Vec<Cell>),
    BluetoothDiscovery {
        active: bool,
    },
    Bluetooth(crate::bluetooth::Device),
    #[cfg(feature = "sdk-preferences")]
    Saved(Box<crate::network::Profile>),
    #[cfg(feature = "sdk-preferences")]
    SavedStatus(String, bool),
    #[cfg(feature = "sdk-preferences")]
    Binding(Box<crate::network::Binding>),
    #[cfg(feature = "sdk-preferences")]
    Interface(Box<crate::network::Interface>),
    #[cfg(feature = "sdk-preferences")]
    InterfaceState(&'static str),
    #[cfg(feature = "sdk-preferences")]
    RuntimeState {
        label: &'static str,
        confirmed: bool,
    },
    #[cfg(feature = "sdk-preferences")]
    Link(Box<crate::network::Link>),
    #[cfg(feature = "sdk-preferences")]
    Tunnel(Box<crate::network::Tunnel>),
}

impl From<String> for Cell {
    fn from(value: String) -> Self {
        Self::Literal(value)
    }
}

impl From<&'static str> for Cell {
    fn from(key: &'static str) -> Self {
        Self::Label(key)
    }
}

impl Cell {
    #[cfg(feature = "sdk-preferences")]
    pub fn with_icon(self, name: &'static str, alert: bool) -> Self {
        Self::Icon {
            label: Box::new(self),
            name,
            alert,
        }
    }

    pub(super) fn connection(&self, power: Option<&crate::radio::Power>) -> Option<(&str, bool)> {
        match self {
            Self::Bluetooth(peer) if peer.paired && power.is_some_and(|p| p.on) => {
                Some((&peer.address, peer.connected))
            }
            #[cfg(feature = "sdk-preferences")]
            Self::Tunnel(tunnel) => Some((&tunnel.uuid, tunnel.active)),
            #[cfg(feature = "sdk-preferences")]
            Self::Binding(binding) => Some((binding.key(), binding.connected())),
            _ => None,
        }
    }

    /// Some(true) marks a positive reading. Other badges stay neutral.
    #[cfg(feature = "sdk-preferences")]
    pub(super) fn badge(&self) -> Option<bool> {
        match self {
            Self::InterfaceState(key) => Some(*key == "connected"),
            Self::RuntimeState { confirmed, .. } => Some(*confirmed),
            _ => None,
        }
    }

    pub fn render(&self, lang: Language) -> Cow<'_, str> {
        match self {
            Self::Literal(value) => Cow::Borrowed(value),
            #[cfg(feature = "sdk-preferences")]
            Self::Icon { label, .. } => label.render(lang),
            Self::Label(key) => Cow::Borrowed(lang.text(key)),
            #[cfg(feature = "sdk-preferences")]
            Self::InterfaceState(key) | Self::RuntimeState { label: key, .. } => {
                Cow::Borrowed(lang.text(key))
            }
            Self::CurrentUser => Cow::Borrowed(lang.text("You")),
            Self::Account(account) => Cow::Owned(account.summary(lang)),
            Self::Button(key, _, _) => Cow::Borrowed(lang.text(key)),
            #[cfg(feature = "sdk-preferences")]
            Self::AppleWifi { chip, .. } => Cow::Borrowed(chip),
            Self::Format(key, value) => Cow::Owned(lang.text(key).replace("%1", value)),
            Self::Percent(level) => Cow::Owned(lang.percent(level)),
            Self::BluetoothDiscovery { active } => Cow::Borrowed(lang.text(if *active {
                "Bluetooth scan active"
            } else {
                "Bluetooth"
            })),
            Self::Bluetooth(device) if device.connected && device.paired => {
                Cow::Owned(format!("{}  ·  {}", lang.text("Paired"), device.address))
            }
            Self::Bluetooth(device) => Cow::Borrowed(&device.address),
            #[cfg(feature = "sdk-preferences")]
            Self::Saved(profile) => Cow::Borrowed(profile.name()),
            #[cfg(feature = "sdk-preferences")]
            Self::SavedStatus(_, active) => {
                Cow::Borrowed(lang.text(if *active { "Active" } else { "Inactive" }))
            }
            #[cfg(feature = "sdk-preferences")]
            Self::Binding(binding) => Cow::Borrowed(lang.text(if binding.connected() {
                "Connected"
            } else {
                "Available"
            })),
            #[cfg(feature = "sdk-preferences")]
            Self::Interface(device) => Cow::Borrowed(&device.mac),
            #[cfg(feature = "sdk-preferences")]
            Self::Link(link) => Cow::Borrowed(link.device()),
            #[cfg(feature = "sdk-preferences")]
            Self::Tunnel(tunnel) => Cow::Borrowed(lang.text(tunnel.label)),
            Self::Charge { now_uah, full_uah } => {
                // Convert microamp-hours exactly, even for a small accessory.
                let mah = |value: u32| {
                    let whole = value / 1000;
                    let part = value % 1000;
                    if part == 0 {
                        return whole.to_string();
                    }
                    let point = if lang == Language::English { '.' } else { ',' };
                    format!("{whole}{point}{part:03}")
                        .trim_end_matches('0')
                        .to_owned()
                };
                Cow::Owned(
                    lang.text("%1 of %2 mAh")
                        .replace("%1", &mah(*now_uah))
                        .replace("%2", &mah(*full_uah)),
                )
            }
            Self::Measures(key, values) => {
                let mut result = lang.text(key).to_owned();
                for (n, value) in values.iter().enumerate() {
                    let mut number = format!("{value:.1}");
                    if lang != Language::English {
                        number = number.replace('.', ",");
                    }
                    result = result.replace(&format!("%{}", n + 1), &number);
                }
                Cow::Owned(result)
            }
            Self::Joined(sep, parts) => {
                let mut result = String::new();
                for (n, part) in parts.iter().enumerate() {
                    if n > 0 {
                        result.push_str(sep);
                    }
                    result.push_str(&part.render(lang));
                }
                Cow::Owned(result)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translate_only_the_message_around_the_data() {
        let name = String::from("Display");
        let detail = Cell::Joined(
            " · ",
            vec![
                name.clone().into(),
                Cell::Label("Display"),
                Cell::Format("Available on %1", "Display %1".to_owned()),
                Cell::Percent(37),
            ],
        );
        assert_eq!(
            detail.render(Language::English),
            "Display · Display · Available on Display %1 · 37%"
        );
        assert_eq!(
            detail.render(Language::German),
            "Display · Anzeige · Verfügbar auf Display %1 · 37\u{a0}%"
        );
        assert_eq!(
            detail.render(Language::Turkish),
            "Display · Ekran · Display %1 üzerinde kullanılabilir · %37"
        );
    }
}
