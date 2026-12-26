//! The simple forms handle a single static IPv4 address and either
//! automatic or manually supplied DNS. Keep more complex profiles intact.
use super::{options, Link};
use crate::{
    details::{Cell, Row},
    i18n::{self, Language},
    search::{Search, LIMIT},
};
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};
use std::{net::Ipv4Addr, sync::mpsc::Receiver};

pub const IPV4: usize = 340;
pub const DNS: usize = IPV4 + 1;
const AUTOMATIC: usize = DNS + 1;
const MANUAL: usize = AUTOMATIC + 1;
const DISABLED: usize = MANUAL + 1;
const FIRST: usize = DISABLED + 1;
const CLEAR: usize = FIRST + 3;
const ADDRESS: &str = "ipv4.addresses";
const GATEWAY: &str = "ipv4.gateway";
const METHOD: &str = "ipv4.method";
const SERVERS: &str = "ipv4.dns";
const SEARCH: &str = "ipv4.dns-search";
const IGNORE: &str = "ipv4.ignore-auto-dns";

pub(super) const KEYS: [&str; 6] = [METHOD, ADDRESS, GATEWAY, SERVERS, SEARCH, IGNORE];

const BAD_IP: &str = "Enter a valid IPv4 address.";
const BAD_MASK: &str = "Enter a subnet mask or a prefix from 1 to 32.";
const BAD_GATEWAY: &str = "Enter a valid gateway.";
const BAD_DNS: &str = "Enter valid DNS servers.";
const BAD_SEARCH: &str = "Enter valid search domains.";
const RESET_DNS: &str = "Set DNS to Automatic before disabling IPv4.";

fn ip(value: &str, dns: bool) -> bool {
    value.parse::<Ipv4Addr>().is_ok_and(|ip| {
        let first = ip.octets()[0];
        (1..224).contains(&first) && (dns || !ip.is_loopback())
    })
}

fn prefix(value: &str) -> Result<u8, &'static str> {
    let text = value.trim();
    if text.bytes().all(|c| c.is_ascii_digit()) && text.len() <= 2 {
        return text
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=32).contains(n))
            .ok_or(BAD_MASK);
    }
    let mask = u32::from(text.parse::<Ipv4Addr>().map_err(|_| BAD_MASK)?);
    let bits = mask.leading_ones();
    if bits == 0 || bits != mask.count_ones() {
        return Err(BAD_MASK);
    }
    Ok(bits as u8)
}

fn domain(text: &str) -> bool {
    text.len() <= 253
        && text.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

fn list(text: &str, servers: bool) -> Result<String, &'static str> {
    if text.trim().is_empty() {
        return if servers {
            Err(BAD_DNS)
        } else {
            Ok(String::new())
        };
    }
    let error = if servers { BAD_DNS } else { BAD_SEARCH };
    let mut entries: Vec<&str> = vec![];
    for group in text.split(',') {
        if group.trim().is_empty() {
            return Err(error);
        }
        for item in group.split_ascii_whitespace() {
            if !(if servers {
                ip(item, true)
            } else {
                domain(item)
            }) || entries.iter().any(|prev| item.eq_ignore_ascii_case(prev))
            {
                return Err(error);
            }
            entries.push(item);
        }
    }
    Ok(entries.join(","))
}

pub struct Editor {
    link: Link,
    pub id: usize,
    mode: usize,
    fields: [Search; 3],
}

impl Editor {
    pub fn new(link: &Link, id: usize) -> Option<Self> {
        let get = |key: &str| link.stored.get(key).map(String::as_str);
        let method = get(METHOD)?;
        let subnet;
        let (mode, values) = match id {
            IPV4 => match (method, get(ADDRESS)?, get(GATEWAY)?) {
                ("auto", "", "") => (AUTOMATIC, ["", "", ""]),
                ("disabled", "", "") => (DISABLED, ["", "", ""]),
                ("manual", pair, gateway) => {
                    let (address, length) = pair.split_once('/')?;
                    let bits = prefix(length).ok()?;
                    subnet = Ipv4Addr::from(!0u32 << (32 - bits)).to_string();
                    (MANUAL, [address, subnet.as_str(), gateway])
                }
                _ => return None,
            },
            DNS if matches!(method, "manual" | "auto") => {
                match (get(IGNORE)?, get(SERVERS)?, get(SEARCH)?) {
                    ("no", "", "") => (AUTOMATIC, ["", "", ""]),
                    ("yes", servers, domains) => (MANUAL, [servers, domains, ""]),
                    _ => return None,
                }
            }
            _ => return None,
        };
        if values.iter().any(|s| s.len() > LIMIT) {
            return None;
        }
        let mut fields: [Search; 3] = Default::default();
        for (field, value) in fields.iter_mut().zip(values) {
            field.paste(value);
        }
        let editor = Self {
            link: link.clone(),
            id,
            mode,
            fields,
        };
        // Reject unsupported formats rather than silently dropping entries.
        (editor.draft().ok()? == *link).then_some(editor)
    }

    fn draft(&self) -> Result<Link, &'static str> {
        let mut next = self.link.clone();
        let mut set = |key: &str, value: &str| {
            next.stored.insert(key.to_owned(), value.to_owned());
        };
        let [one, two, three] = self.fields.each_ref().map(|f| f.text().trim());
        match (self.id, self.mode) {
            (DNS, MANUAL) => {
                set(SERVERS, &list(one, true)?);
                set(SEARCH, &list(two, false)?);
                set(IGNORE, "yes");
            }
            (DNS, _) => {
                set(SERVERS, "");
                set(SEARCH, "");
                set(IGNORE, "no");
            }
            (_, MANUAL) => {
                if !ip(one, false) {
                    return Err(BAD_IP);
                }
                let bits = prefix(two)?;
                if !three.is_empty() && !ip(three, false) {
                    return Err(BAD_GATEWAY);
                }
                set(METHOD, "manual");
                set(ADDRESS, &format!("{one}/{bits}"));
                set(GATEWAY, three);
            }
            _ => {
                let off = self.mode == DISABLED;
                if off
                    && [(IGNORE, "no"), (SERVERS, ""), (SEARCH, "")]
                        .iter()
                        .any(|(k, v)| self.link.stored.get(*k).map(String::as_str) != Some(*v))
                {
                    return Err(RESET_DNS);
                }
                set(METHOD, if off { "disabled" } else { "auto" });
                set(ADDRESS, "");
                set(GATEWAY, "");
            }
        }
        Ok(next)
    }

    fn count(&self) -> usize {
        if self.id == DNS {
            2
        } else {
            3
        }
    }

    pub fn field(&mut self, id: usize) -> Option<&mut Search> {
        if self.mode != MANUAL || id >= FIRST + self.count() {
            return None;
        }
        self.fields.get_mut(id.checked_sub(FIRST)?)
    }

    fn selected(&self, i: &Input) -> Option<usize> {
        let Action::Control(id) = i.focus else {
            return None;
        };
        (AUTOMATIC..AUTOMATIC + self.count())
            .contains(&id)
            .then_some(id)
    }

    pub fn space(&self, i: &Input) -> Option<usize> {
        self.selected(i)
    }

    pub fn navigate(&self, key: NamedKey, i: &mut Input) -> bool {
        let Some(id) = self.selected(i) else {
            return false;
        };
        let count = self.count();
        let step = match key {
            NamedKey::ArrowRight => 1,
            NamedKey::ArrowLeft => count - 1,
            _ => return false,
        };
        i.focus = Action::Control(AUTOMATIC + (id - AUTOMATIC + step) % count);
        true
    }

    pub fn activate(&mut self, id: usize, i: &mut Input) -> Option<Receiver<Result<(), String>>> {
        if (AUTOMATIC..AUTOMATIC + self.count()).contains(&id) {
            self.mode = id;
        } else if (CLEAR..CLEAR + self.count()).contains(&id) && self.mode == MANUAL {
            self.fields[id - CLEAR].clear();
            i.focus = Action::Control(FIRST + id - CLEAR);
        } else if id == options::SAVE {
            return self.link.submit(self.draft().ok()?);
        }
        None
    }

    pub fn paint(
        &self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    ) {
        let x = left + SP_3;
        let w = width - SP_6;
        let start = x + SP_3;
        let inner = w - SP_6;
        f.card(Area(x, 64., w, 54.), false);
        f.label(&self.link.profile.name, start, 79., BODY, inner, WINDOW_INK);
        let subtitle = format!(
            "{}  ·  {}",
            self.link.device(),
            labels.text(if self.id == DNS { "DNS" } else { "IPv4" })
        );
        f.label(&subtitle, start, 100., LABEL, inner, WINDOW_CAPTION);
        let cell = (w + 6.) / self.count() as f32;
        for (n, caption) in ["Automatic", "Manual", "Disabled"]
            .into_iter()
            .take(self.count())
            .enumerate()
        {
            let id = AUTOMATIC + n;
            i.button_enabled(
                f,
                Area(x + n as f32 * cell, 127., cell - 6., 34.),
                id,
                labels.text(caption),
                id == self.mode,
                !busy,
            );
        }
        let next = self.draft();
        if self.mode == MANUAL {
            let dns = self.id == DNS;
            let fields = if dns {
                [
                    ("DNS servers", "192.0.2.53, 192.0.2.54"),
                    ("Search domains", "office.example, lab.example"),
                    ("", ""),
                ]
            } else {
                [
                    ("IPv4 address", "192.0.2.10"),
                    ("Subnet mask", "255.255.255.0"),
                    ("IPv4 gateway", "192.0.2.1"),
                ]
            };
            f.card(Area(x, 171., w, 161.), false);
            for (n, (caption, hint)) in fields.into_iter().take(self.count()).enumerate() {
                let (y, name_width, top) = if dns {
                    let top = 189. + n as f32 * 77.;
                    (top + 28., 0., top)
                } else {
                    let top = 201. + n as f32 * 51.;
                    (top, (inner * 0.42).min(148.), top)
                };
                f.label(
                    labels.text(caption),
                    start,
                    top,
                    BODY,
                    if dns { inner } else { name_width - 4. },
                    WINDOW_INK,
                );
                if busy {
                    f.label(
                        self.fields[n].text(),
                        start + name_width,
                        y,
                        LABEL,
                        inner - name_width,
                        WINDOW_CAPTION,
                    );
                } else {
                    self.fields[n].field(
                        f,
                        i,
                        Area(start + name_width, y - 16., inner - name_width, 32.),
                        (FIRST + n, CLEAR + n),
                        hint,
                        false,
                    );
                }
            }
        } else {
            let message = match (self.id, self.mode) {
                (DNS, _) => "Use DNS supplied by the network.",
                (_, AUTOMATIC) => "Get the IPv4 address automatically.",
                _ => "This profile will not use IPv4.",
            };
            f.card(Area(x, 171., w, 63.), false);
            i18n::wrapped(
                f,
                labels.text(message),
                start,
                191.,
                BODY,
                inner,
                WINDOW_INK,
            );
        }
        let changed = next.as_ref().is_ok_and(|link| *link != self.link);
        let (message, color) = match next {
            Err(error) => (error, DANGER),
            Ok(_) if changed && self.mode != MANUAL && self.id == DNS => (
                "This clears saved DNS servers and search domains.",
                WINDOW_CAPTION,
            ),
            Ok(_) if changed && self.mode != MANUAL && self.link.stored[METHOD] == "manual" => {
                ("This clears the saved address and gateway.", WINDOW_CAPTION)
            }
            _ => ("Saved settings apply on reconnect.", WINDOW_CAPTION),
        };
        i18n::wrapped(f, labels.text(message), start, 352., LABEL, inner, color);
        options::footer(f, i, Area(x, 395., w, 36.), busy, changed, labels);
    }
}

pub fn controls(rows: &mut [Row]) {
    let Some(Row {
        detail: Cell::Link(link),
        ..
    }) = rows.first()
    else {
        return;
    };
    let fields = [IPV4, DNS].map(|id| Editor::new(link, id).is_some());
    for (id, enabled) in [IPV4, DNS].into_iter().zip(fields) {
        if !enabled {
            continue;
        }
        for row in rows.iter_mut() {
            if let Cell::Label(title) = row.title {
                if matches!(
                    (id, title),
                    (IPV4, "IPv4" | "Configured IPv4") | (DNS, "DNS" | "Configured DNS")
                ) {
                    row.title = Cell::Button(title, id, "Edit");
                    break;
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> Link {
        let mut link = super::super::tests::link(true);
        for (key, value) in KEYS.into_iter().zip([
            "manual",
            "192.0.2.12/24",
            "192.0.2.1",
            "192.0.2.53",
            "dept.test",
            "yes",
        ]) {
            link.stored.insert(key.into(), value.into());
        }
        link
    }

    #[test]
    fn manual_profiles_open_as_dotted_masks_and_keep_the_same_prefix() {
        for bits in 1..=32 {
            let mut profile = link();
            profile
                .stored
                .insert(ADDRESS.into(), format!("192.0.2.12/{bits}"));
            let mut editor = Editor::new(&profile, IPV4).unwrap();
            let dotted = editor.fields[1].text().parse::<Ipv4Addr>().unwrap();
            assert_eq!(u32::from(dotted).count_ones(), bits);
            assert_eq!(editor.draft().unwrap(), profile);
            editor.fields[1] = Search::default();
            editor.fields[1].paste(&bits.to_string());
            assert_eq!(editor.draft().unwrap(), profile);
        }
    }

    #[test]
    fn masks_and_typed_ips_are_unambiguous() {
        for bits in 1..=32 {
            let mask = Ipv4Addr::from(!0u32 << (32 - bits));
            assert_eq!(prefix(&mask.to_string()), Ok(bits));
            assert_eq!(prefix(&bits.to_string()), Ok(bits));
        }
        for bad in [
            "",
            "0",
            "33",
            "-1",
            "+2",
            "1.0.0.0",
            "255.0.255.0",
            "255.255.255.256",
            "0.0.0.0",
            "/24",
        ] {
            assert_eq!(prefix(bad), Err(BAD_MASK));
        }
        for bad in [
            "",
            "192.0.2",
            "192.0.2.256",
            "2001:db8::3",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "127.0.0.1",
            "012.0.0.1",
        ] {
            assert!(!ip(bad, false));
        }
        assert!(ip("127.0.0.53", true));
    }

    #[test]
    fn keep_advanced_profiles_out_of_single_address_editors() {
        for (key, value, id) in [
            (ADDRESS, "192.0.2.1/24,192.0.2.2/24", IPV4),
            (ADDRESS, "192.0.2.2/24 extra", IPV4),
            (ADDRESS, "192.0.2.2/0", IPV4),
            (ADDRESS, "192.0.2.2/33", IPV4),
            (ADDRESS, "192.0.2.2/255.255.255.0", IPV4),
            (METHOD, "auto", IPV4),
            (METHOD, "shared", IPV4),
            (METHOD, "disabled", DNS),
            (IGNORE, "no", DNS),
            (SERVERS, "dns+tls://192.0.2.53", DNS),
            (SEARCH, "~internal.example", DNS),
        ] {
            let mut profile = link();
            profile.stored.insert(key.into(), value.into());
            assert!(Editor::new(&profile, id).is_none());
        }
        let mut profile = link();
        profile.stored.insert(
            SEARCH.into(),
            ["a".repeat(60), "b".repeat(60), "c".repeat(30)].join("."),
        );
        assert!(Editor::new(&profile, DNS).is_none());
        profile.stored.remove(ADDRESS);
        assert!(Editor::new(&profile, IPV4).is_none());
    }

    #[test]
    fn preserve_order_and_validate_dns_before_any_request() {
        assert_eq!(
            list("192.0.2.3, 192.0.2.1 127.0.0.53", true).unwrap(),
            "192.0.2.3,192.0.2.1,127.0.0.53"
        );
        assert_eq!(
            list("staff.example  lab-a.test", false).unwrap(),
            "staff.example,lab-a.test"
        );
        assert_eq!(list("", false).unwrap(), "");
        for bad in [
            "",
            "192.0.2.53,,192.0.2.51",
            "1.1.1.1,1.1.1.1",
            "::1",
            "--help",
        ] {
            assert_eq!(list(bad, true), Err(BAD_DNS));
        }
        for bad in [
            "-domain",
            "x.-dept",
            "a_.test",
            "no..labels",
            "a.test,A.test",
            "one.test,",
            "test/0",
            &"z".repeat(64),
        ] {
            assert_eq!(list(bad, false), Err(BAD_SEARCH));
        }
    }

    #[test]
    fn change_only_validated_fields_and_keep_the_gateway_optional() {
        let start = link();
        let mut v4 = Editor::new(&start, IPV4).unwrap();
        v4.mode = DISABLED;
        assert_eq!(v4.draft(), Err(RESET_DNS));
        assert!(v4.field(FIRST).is_none());
        let mut dns = Editor::new(&start, DNS).unwrap();
        assert!(dns.field(FIRST + 2).is_none());
        dns.mode = AUTOMATIC;
        let automatic = dns.draft().unwrap();
        assert_eq!(
            &start.changes(&automatic)[6..],
            [SERVERS, "", SEARCH, "", IGNORE, "no"]
        );
        let mut off = Editor::new(&automatic, IPV4).unwrap();
        off.mode = DISABLED;
        let disabled = off.draft().unwrap();
        assert_eq!(
            &automatic.changes(&disabled)[6..],
            [METHOD, "disabled", ADDRESS, "", GATEWAY, ""]
        );
        assert!(Editor::new(&disabled, DNS).is_none());
        let mut back = Editor::new(&disabled, IPV4).unwrap();
        back.mode = MANUAL;
        assert_eq!(back.draft(), Err(BAD_IP));
        back.fields[0].paste("192.0.2.20");
        assert_eq!(back.draft(), Err(BAD_MASK));
        back.fields[1].paste("255.255.255.0");
        let manual = back.draft().unwrap();
        assert_eq!(
            &disabled.changes(&manual)[6..],
            [METHOD, "manual", ADDRESS, "192.0.2.20/24"]
        );
        back.fields[2].paste("test");
        assert_eq!(back.draft(), Err(BAD_GATEWAY));
        back.fields[2].clear();
        back.fields[2].paste("192.0.2.1");
        assert_eq!(back.draft().unwrap().stored[GATEWAY], "192.0.2.1");
    }
}
