//! Compositor IPC state parsers, blur-rect publishing, notifications watcher, and wallpaper config.

use finn_ui::glass::{BlurPublisher, BlurRect};
use std::{
    fs,
    io,
    path::{Path, PathBuf},
};

pub const STATE_DIR: &str = env!("kCompositorStateDir");
pub const WINDOW_LIST_FILE: &str = env!("kWindowListFile");
pub const SETTINGS_PATH: &str = env!("kSettingsPath");
pub const SESSION_LOCK_PATH: &str = env!("kSessionLockPath");
pub const UNLOCK_REQUEST_PATH: &str = env!("kUnlockRequestPath");
pub const NOTIFICATIONS_FILE: &str = "notifications.tsv";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowEntry {
    pub id: u64,
    pub app_id: String,
    pub title: String,
    pub focused: bool,
    pub minimized: bool,
    pub maximized: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationEntry {
    pub id: String,
    pub app_id: String,
    pub title: String,
    pub body: String,
    pub timestamp: String,
    pub icon_path: Option<String>,
}

/// Parses `/run/finn/state/windows.tsv` rows (`id\tapp_id\ttitle\tx\ty\tw\th\tfocused\tmin\tmax`).
pub fn parse_windows_tsv(text: &str) -> Vec<WindowEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let c: Vec<&str> = line.split('\t').collect();
        if c.len() != 10 {
            continue;
        }
        let Ok(id) = c[0].parse::<u64>() else {
            continue;
        };
        let app_id = c[1].trim().to_owned();
        let title = if c[2].trim().is_empty() {
            app_id.clone()
        } else {
            c[2].trim().to_owned()
        };
        out.push(WindowEntry {
            id,
            app_id,
            title,
            focused: c[7] == "1",
            minimized: c[8] == "1",
            maximized: c[9] == "1",
        });
    }
    out
}

pub fn read_windows() -> io::Result<Vec<WindowEntry>> {
    let path = state_dir().join(WINDOW_LIST_FILE);
    Ok(parse_windows_tsv(&fs::read_to_string(path)?))
}

/// Matches a compositor `app_id` (which may be a binary name or desktop id) against a dock app id.
pub fn app_matches_dock(app_id: &str, dock_id: &str) -> bool {
    let a = app_id.trim().to_ascii_lowercase();
    let d = dock_id.trim().to_ascii_lowercase();
    if a.is_empty() || d.is_empty() {
        return false;
    }
    if a == d {
        return true;
    }
    let stripped = a
        .strip_prefix("finn-")
        .or_else(|| a.strip_prefix("org.finnos."))
        .unwrap_or(&a);
    let stripped = stripped.strip_suffix("-rs").unwrap_or(stripped);
    stripped == d
}

/// Parses tab-separated notifications (`id\tapp_id\ttitle\tbody\ttimestamp[\ticon_path]`).
pub fn parse_notifications_tsv(text: &str) -> Vec<NotificationEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let c: Vec<&str> = trimmed.split('\t').collect();
        if c.len() < 5 {
            continue;
        }
        let id = c[0].trim();
        let title = c[2].trim();
        if id.is_empty() || title.is_empty() {
            continue;
        }
        let icon_path = c
            .get(5)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        out.push(NotificationEntry {
            id: id.to_owned(),
            app_id: c[1].trim().to_owned(),
            title: title.to_owned(),
            body: c[3].trim().to_owned(),
            timestamp: if c[4].trim().is_empty() {
                "now".to_owned()
            } else {
                c[4].trim().to_owned()
            },
            icon_path,
        });
    }
    out
}

/// Candidate IPC paths for incoming notifications (user runtime dir preferred, compositor state fallback).
pub fn notification_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(xdg) = std::env::var_os("XDG_RUNTIME_DIR") {
        let p = PathBuf::from(xdg);
        if p.is_absolute() {
            paths.push(p.join("finn").join(NOTIFICATIONS_FILE));
        }
    }
    paths.push(PathBuf::from(STATE_DIR).join(NOTIFICATIONS_FILE));
    paths
}

pub fn read_notifications() -> Vec<NotificationEntry> {
    for path in notification_paths() {
        if let Ok(text) = fs::read_to_string(&path) {
            return parse_notifications_tsv(&text);
        }
    }
    Vec::new()
}

pub fn publish_blur_rects(publisher: &BlurPublisher, rects: &[BlurRect]) {
    if let Err(err) = publisher.publish_rects(rects) {
        if err.kind() != io::ErrorKind::NotFound && err.kind() != io::ErrorKind::PermissionDenied {
            eprintln!("blur-rects publish failed: {err}");
        }
    }
}

pub fn send_window_cmd(cmd: &str) -> io::Result<()> {
    publisher().send_command(cmd)
}

fn state_dir() -> PathBuf {
    std::env::var_os("FINN_SHELL_STATE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(STATE_DIR))
}

pub fn publisher() -> BlurPublisher {
    BlurPublisher::new(state_dir())
}

pub fn request_lock_marker() -> io::Result<()> {
    if let Some(parent) = Path::new(SESSION_LOCK_PATH).parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(SESSION_LOCK_PATH, format!("{}\n", std::process::id()))
}

pub fn request_unlock_marker() -> io::Result<()> {
    if let Some(parent) = Path::new(UNLOCK_REQUEST_PATH).parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(UNLOCK_REQUEST_PATH, "unlock\n")
}

pub fn configured_wallpaper(lock: bool) -> Option<PathBuf> {
    let (mut desktop, mut locked) = (None, None);
    for path in [
        Some(PathBuf::from(SETTINGS_PATH)),
        finn_ui::preferences::user_path(),
    ]
    .into_iter()
    .flatten()
    {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let slot = match key.trim() {
                "wallpaper" => &mut desktop,
                "lock_wallpaper" => &mut locked,
                _ => continue,
            };
            let trimmed = value.trim();
            *slot = (!trimmed.is_empty()).then(|| PathBuf::from(trimmed));
        }
    }
    if lock {
        locked.or(desktop)
    } else {
        desktop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_and_matches_dock_ids() {
        let sample = "#OUT\t1280\t832\n\
            12\tfinn-settings\tSettings\t0\t0\t900\t600\t1\t0\t0\n\
            13\tterminal\t\t10\t20\t600\t400\t0\t1\t0\n\
            bad\trow\n";
        let wins = parse_windows_tsv(sample);
        assert_eq!(wins.len(), 2);
        assert_eq!(wins[0].id, 12);
        assert!(wins[0].focused && !wins[0].minimized);
        assert_eq!(wins[1].title, "terminal");
        assert!(wins[1].minimized);
        assert!(app_matches_dock("finn-settings", "settings"));
        assert!(app_matches_dock("org.finnos.files", "files"));
        assert!(app_matches_dock("finn-calculator-rs", "calculator"));
        assert!(!app_matches_dock("notes", "files"));
    }

    #[test]
    fn parses_notifications_tsv() {
        let sample = "# comment\n\
            n1\tnotes\tReminder\tBuy milk\t2m\t\n\
            n2\tfiles\tCopy done\t3 items moved\t\t/tmp/icon.png\n\
            bad\tline\n";
        let list = parse_notifications_tsv(sample);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "n1");
        assert_eq!(list[0].timestamp, "2m");
        assert_eq!(list[0].icon_path, None);
        assert_eq!(list[1].timestamp, "now");
        assert_eq!(list[1].icon_path.as_deref(), Some("/tmp/icon.png"));
    }
}
