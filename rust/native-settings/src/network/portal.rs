//! NetworkManager's cached portal status is advisory. A Refresh never
//! forces a connectivity check or opens a browser.
use crate::{
    details::{Cell, Row},
    probe,
};
use finn_session_client::{self as session, App};
use std::sync::mpsc::{self, Receiver};

pub const SIGN_IN: usize = 266;
// Same HTTP fallback as the installed Settings controller. Show the exact
// destination before activation. Never pass a network-supplied URL to IPC.
const PAGE: &str = "http://neverssl.com/";
const BROWSER: &str = "elaris";
const UNAVAILABLE: &str = "Browser unavailable";
const CHANGED: &str = "Sign-in status changed. Refresh to check.";
const REFUSED: &str = "Could not open the sign-in page.";

fn cached() -> bool {
    probe::run("nmcli", &["-t", "networking", "connectivity"], CHANGED)
        .is_ok_and(|text| matches!(text.as_str(), "portal\n" | "portal"))
}

fn installed(apps: &[App]) -> bool {
    let mut matching = apps.iter().filter(|app| app.id == BROWSER);
    matching.next().is_some_and(|app| app.installed) && matching.next().is_none()
}

fn browser_available() -> bool {
    session::list().is_ok_and(|apps| installed(&apps))
}

fn notice(available: bool) -> Row {
    let title = "Sign in to the network";
    Row {
        title: if available {
            Cell::Button(title, SIGN_IN, "Open")
        } else {
            title.into()
        },
        state: "".into(),
        detail: if available {
            PAGE.to_owned().into()
        } else {
            UNAVAILABLE.into()
        },
    }
}

pub(super) fn prepend(mut rows: Vec<Row>) -> Vec<Row> {
    if cached() {
        rows.insert(0, notice(browser_available()));
    }
    rows
}

pub fn open_sign_in() -> Receiver<Result<(), String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = if !browser_available() {
            Err(UNAVAILABLE.into())
        } else if !cached() {
            Err(CHANGED.into())
        } else {
            session::launch(BROWSER, Some(PAGE)).map_err(|_| REFUSED.into())
        };
        let _ = tx.send(result);
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;
    use finn_native::{tokens::*, Renderer, Theme};

    fn browser(id: &str, installed: bool) -> App {
        App {
            id: id.into(),
            installed,
            name: "Elaris".into(),
            icon: String::new(),
            source: String::new(),
            category: String::new(),
            note: String::new(),
        }
    }

    #[test]
    fn only_the_installed_browser_id_can_expose_a_launch_target() {
        let item = browser(BROWSER, true);
        assert!(installed(std::slice::from_ref(&item)));
        assert!(!installed(&[]));
        assert!(!installed(&[
            browser("other", true),
            browser(BROWSER, false)
        ]));
        assert!(!installed(&[item, browser(BROWSER, true)]));
        assert_eq!(notice(false).english().detail, UNAVAILABLE);
        assert_eq!(notice(true).english().detail, PAGE);
    }

    #[test]
    fn compact_sign_in_row_keeps_the_exact_address_visible() {
        let mut renderer = Renderer::new().unwrap();
        let frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        for labels in [Language::English, Language::German, Language::Turkish] {
            let row = notice(true);
            let visible = row.visible(labels);
            assert!(frame.measure(&visible.title, BODY) <= 206.);
            assert!(frame.measure(&visible.detail, LABEL) <= 216.);
            assert!(frame.measure(labels.text("Open"), LABEL) <= 70.);
            for message in [UNAVAILABLE, CHANGED, REFUSED] {
                let localized = labels.failure(message);
                assert_eq!(localized, labels.text(message));
                let (top, bottom) = crate::i18n::lines(&frame, &localized, LABEL, 336.);
                assert!(frame.measure(top, LABEL) <= 336.);
                assert!(frame.measure(bottom.unwrap_or(""), LABEL) <= 336.);
            }
        }
        assert!(matches!(
            notice(true).title,
            Cell::Button(_, SIGN_IN, "Open")
        ));
        assert!(matches!(notice(false).title, Cell::Label(_)));
    }
}
