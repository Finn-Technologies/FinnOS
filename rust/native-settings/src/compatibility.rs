//! Prefer the session's runtime checks. An executable on PATH alone is
//! insufficient evidence of a working engine, setup or application.
use super::details::{Cell, Row, Source};
use finn_native::compatibility::{status, Status};
use rustix::fs::{access, Access};
use std::{env, ffi::OsStr};

pub const SOURCE: Source = Source {
    read: crate::details::Reader::Rows(|| {
        let report = status().unwrap_or_default();
        let paths = env::var_os("PATH");
        Ok(rows(report, paths.as_deref()))
    }),
    loading: "Checking compatibility runtimes…",
    empty: "No runtime information available",
    more: "Open full compatibility settings",
};

fn present(paths: Option<&OsStr>, names: &[&str]) -> Option<bool> {
    let mut checked = false;
    for directory in env::split_paths(paths?).filter(|d| d.is_absolute()) {
        checked = true;
        if names.iter().any(|name| {
            let file = directory.join(name);
            file.is_file() && access(&file, Access::EXEC_OK).is_ok()
        }) {
            return Some(true);
        }
    }
    checked.then_some(false)
}

fn rows(report: Status, paths: Option<&OsStr>) -> Vec<Row> {
    let discovery = |names: &[&str]| match present(paths, names) {
        Some(true) => "On PATH",
        Some(false) => "Not on PATH",
        None => "Unknown",
    };
    // PATH discovery alone cannot confirm a working runtime.
    let row = |title: &'static str, label: &'static str, confirmed: bool, detail: Cell| Row {
        title: title.into(),
        state: Cell::RuntimeState { label, confirmed },
        detail,
    };
    let flatpak = match report.flatpak {
        Some(true) => "Installed",
        Some(false) => "Not found",
        None => discovery(&["flatpak"]),
    };
    let mut windows = Vec::new();
    let wine = match report.wine {
        Some(true) => {
            windows.push("Wine or Proton");
            "Engine found"
        }
        Some(false) => {
            windows.push("Wine or Proton");
            "Engine missing"
        }
        None => {
            windows.push("Wine executable check only");
            discovery(&["wine", "wine64"])
        }
    };
    if let Some(runner) = report.runner {
        windows.push(if runner {
            "Runner found"
        } else {
            "Runner missing"
        });
    }
    if let Some(prefix) = report.prefix_ready {
        windows.push(if prefix {
            "Prefix initialized"
        } else {
            "Prefix not ready"
        });
    }
    let android = match report.android {
        Some(true) => "Configured",
        Some(false) => "Not ready",
        None => discovery(&["apklayer"]),
    };
    let mut entries = vec![
        row(
            "Linux Flatpak",
            flatpak,
            report.flatpak == Some(true),
            "Sandboxed Linux desktop apps".into(),
        ),
        row(
            "Windows",
            wine,
            report.wine == Some(true)
                && report.runner == Some(true)
                && report.prefix_ready == Some(true),
            Cell::Joined(" · ", windows.into_iter().map(Cell::Label).collect()),
        ),
        row(
            "Android",
            android,
            report.android == Some(true),
            "apklayer · Android apps in Wayland windows".into(),
        ),
        row(
            "macOS",
            discovery(&["finn-darwin"]),
            false,
            "Darwin runtime · Mach-O, SwiftUI and AppKit".into(),
        ),
        row(
            "OpenHarmony",
            discovery(&["finn-ohos"]),
            false,
            "OpenHarmony runtime · HAP and ArkUI".into(),
        ),
    ];
    if let Some(fuse) = report.appimage_fuse {
        entries.push(row(
            "AppImage",
            if fuse {
                "FUSE available"
            } else {
                "FUSE unavailable"
            },
            fuse,
            "Support for mounting AppImage files".into(),
        ));
    }
    if let Some(ready) = report.xwayland {
        entries.push(row(
            "Xwayland",
            if ready { "Ready" } else { "Not ready" },
            ready,
            "X11 apps on the current Wayland session".into(),
        ));
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        os::unix::fs::{symlink, PermissionsExt},
    };

    #[test]
    fn discovery_ignores_relative_paths_directories_and_non_executables() {
        let dir = env::temp_dir().join(format!("finn-runtimes-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("flatpak")).unwrap();
        let file = dir.join("wine64");
        fs::write(&file, b"test").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        let paths = Some(dir.as_os_str());
        assert_eq!(present(paths, &["wine64", "flatpak"]), Some(false));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        symlink(&file, dir.join("finn-ohos")).unwrap();
        let entries = rows(Status::default(), paths);
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[1].english().state, "On PATH");
        assert_eq!(entries[2].english().state, "Not on PATH");
        assert_eq!(entries[4].english().state, "On PATH");
        assert!(entries.iter().all(|row| matches!(
            row.state,
            Cell::RuntimeState {
                confirmed: false,
                ..
            }
        )));
        assert_eq!(present(Some(OsStr::new(".::test")), &["wine64"]), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_confirmed_session_readings_use_positive_badges() {
        let ready = Status {
            wine: Some(true),
            runner: Some(true),
            prefix_ready: Some(true),
            flatpak: Some(true),
            android: Some(true),
            appimage_fuse: Some(true),
            xwayland: Some(true),
        };
        let confirmed = |report| {
            rows(report, None)
                .into_iter()
                .map(|row| match row.state {
                    Cell::RuntimeState { confirmed, .. } => confirmed,
                    other => panic!("missing runtime state {other:?}"),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(confirmed(Status::default()), [false; 5]);
        for value in [Some(false), None] {
            assert!(
                !confirmed(Status {
                    wine: value,
                    ..ready
                })[1]
            );
            assert!(
                !confirmed(Status {
                    runner: value,
                    ..ready
                })[1]
            );
            assert!(
                !confirmed(Status {
                    prefix_ready: value,
                    ..ready
                })[1]
            );
        }
        assert_eq!(
            confirmed(ready),
            [true, true, true, false, false, true, true]
        );
    }

    #[test]
    fn no_session_does_not_imply_missing_runtimes() {
        let entries = rows(Status::default(), None);
        assert!(entries.iter().all(|r| r.english().state == "Unknown"));
        let data = Status {
            wine: Some(true),
            runner: Some(false),
            prefix_ready: Some(false),
            flatpak: Some(false),
            android: Some(false),
            xwayland: Some(true),
            appimage_fuse: Some(false),
        };
        let entries = rows(data, None);
        assert_eq!(entries.len(), 7);
        assert_eq!(entries[0].english().state, "Not found");
        assert_eq!(entries[1].english().state, "Engine found");
        assert_eq!(
            entries[1].english().detail,
            "Wine or Proton · Runner missing · Prefix not ready"
        );
        assert_eq!(entries[2].english().state, "Not ready");
        assert_eq!(entries[3].english().state, "Unknown");
        assert_eq!(entries[5].english().state, "FUSE unavailable");
        assert_eq!(entries[6].english().state, "Ready");
    }
}
