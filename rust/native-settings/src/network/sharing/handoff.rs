//! Dispatch the four fixed actions understood by the installed Share window.
//! Settings never receives a pairing code, path to send or transfer payload.
use rustix::fs::{access, Access};
use std::{
    env,
    ffi::OsStr,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

pub const SHARE: usize = super::OPEN + 1;
pub const SWITCH: usize = SHARE + 1;
pub const FIRST: usize = SWITCH + 1;
pub const ACTIONS: [(&str, &str); 3] = [
    ("Show pairing code", "--pair-show"),
    ("Enter pairing code", "--pair-enter"),
    ("Open AirPlay", "--airplay"),
];

pub const MISSING: &str = "Share app unavailable";
pub const FAILED: &str = "Could not open Handshake";

pub fn installed(paths: &OsStr) -> Option<PathBuf> {
    executable(paths, "finn-share-ui")
}

pub(super) fn executable(paths: &OsStr, program: &str) -> Option<PathBuf> {
    env::split_paths(paths)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(program))
        .find(|path| path.is_file() && access(path, Access::EXEC_OK).is_ok())
}

#[derive(Default)]
pub struct App {
    pub binary: Option<PathBuf>,
    pub actions: bool,
    pub failed: bool,
}

impl App {
    pub fn activate(&mut self, id: usize) -> Option<Receiver<Result<(), String>>> {
        let binary = self.binary.as_ref()?.clone();
        let arg = match id {
            SHARE => "--share",
            SWITCH => {
                self.actions = !self.actions;
                self.failed = false;
                return None;
            }
            _ if self.actions => ACTIONS.get(id.checked_sub(FIRST)?)?.1,
            _ => return None,
        };
        self.failed = false;
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let Ok(mut child) = Command::new(binary)
                .arg(arg)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            else {
                let _ = tx.send(Err(FAILED.into()));
                return;
            };
            // A second invocation can forward to an existing window and
            // exit. Report early failures and reap long-lived windows later.
            thread::sleep(Duration::from_millis(250));
            let result = match child.try_wait() {
                Ok(None) => Ok(()),
                Ok(Some(status)) if status.success() => Ok(()),
                _ => Err(FAILED.into()),
            };
            let _ = tx.send(result);
            let _ = child.wait();
        });
        Some(rx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn share_handoff_uses_an_executable_in_an_absolute_directory() {
        let dir = env::temp_dir().join(format!("share app {}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let ui = dir.join("finn-share-ui");
        fs::write(&ui, b"").unwrap();
        let paths = env::join_paths([OsStr::new("."), dir.as_os_str()]).unwrap();
        assert!(installed(&paths).is_none());
        fs::set_permissions(&ui, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(installed(&paths).as_deref(), Some(ui.as_path()));
        fs::remove_file(&ui).unwrap();
        fs::create_dir(&ui).unwrap();
        assert!(installed(&paths).is_none());
        fs::remove_dir(&ui).unwrap();
        fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn share_handoff_ignores_unavailable_and_hidden_actions() {
        let mut app = App::default();
        for id in [SHARE, SWITCH, FIRST, FIRST + 1, FIRST + 2] {
            assert!(app.activate(id).is_none());
        }
        assert!(!app.actions);
        // Use an absolute path guaranteed to have no executable child.
        app.binary = Some("/dev/null/finn-share-ui".into());
        for id in [super::super::OPEN, FIRST, FIRST + 1, FIRST + 2, usize::MAX] {
            assert!(app.activate(id).is_none());
        }
        app.activate(SWITCH);
        assert!(app.actions);
        assert!(app.activate(FIRST + ACTIONS.len()).is_none());
        let result = app
            .activate(SHARE)
            .unwrap()
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!(result, Err(FAILED.into()));
    }
}
