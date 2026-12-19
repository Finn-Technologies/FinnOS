//! Catalogue loading, classification, filtering, and per-user Flatpak helpers.

use std::{collections::HashSet, fs, process::Command};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Discover,
    Installed,
    System,
    Productivity,
    Developer,
    Media,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Discover => "Discover",
            Category::Installed => "Installed",
            Category::System => "System",
            Category::Productivity => "Productivity",
            Category::Developer => "Developer",
            Category::Media => "Media",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Category::Discover => "FinnOS applications and Flatpak search",
            Category::Installed => "Applications available to launch on this machine",
            Category::System => "Settings, monitoring, archives, and utilities",
            Category::Productivity => "Notes, calculator, files, and browsing",
            Category::Developer => "Terminal and development tools",
            Category::Media => "Capture, image viewing, and media apps",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemAction {
    Launch(String),
    InstallFlatpak {
        remote: String,
        id: String,
        branch: String,
    },
    UninstallFlatpak {
        id: String,
        branch: String,
    },
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreItem {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub source: String,
    pub category: Category,
    pub note: String,
    pub installed: bool,
    pub action: ItemAction,
    pub flatpak_branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatpakStatus {
    pub available: bool,
    pub remotes: Vec<String>,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct CatalogueSnapshot {
    pub source_label: String,
    pub items: Vec<StoreItem>,
    pub flatpak: FlatpakStatus,
    pub warning: Option<String>,
}

/// Validates Flatpak IDs, branches, and remote names to block option injection and path traversal.
pub fn is_valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.starts_with(|c: char| c.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// Classifies an application into a sidebar category from explicit metadata or known IDs/notes.
pub fn classify(id: &str, category_hint: &str, note: &str) -> Category {
    let hint = category_hint.trim().to_ascii_lowercase();
    if hint.contains("dev") || hint.contains("code") || hint.contains("term") {
        return Category::Developer;
    }
    if hint.contains("media") || hint.contains("audio") || hint.contains("video") || hint.contains("photo") || hint.contains("graphics") {
        return Category::Media;
    }
    if hint.contains("product") || hint.contains("office") || hint.contains("util") || hint.contains("note") || hint.contains("web") {
        return Category::Productivity;
    }
    if hint.contains("system") || hint.contains("setting") || hint.contains("admin") {
        return Category::System;
    }

    let id_l = id.trim().to_ascii_lowercase();
    let note_l = note.trim().to_ascii_lowercase();
    match id_l.as_str() {
        "terminal" | "sdk" | "code" => Category::Developer,
        "viewer" | "capture" | "photos" | "camera" | "music" => Category::Media,
        "notes" | "calculator" | "files" | "flourish" | "deepsystem" => Category::Productivity,
        "settings" | "monitor" | "archive" | "store" => Category::System,
        _ if note_l.contains("terminal") || note_l.contains("developer") || note_l.contains("compiler") => {
            Category::Developer
        }
        _ if note_l.contains("image") || note_l.contains("pdf") || note_l.contains("screenshot") || note_l.contains("capture") || note_l.contains("media") || note_l.contains("video") || note_l.contains("audio") => {
            Category::Media
        }
        _ if note_l.contains("note") || note_l.contains("browser") || note_l.contains("calculator") || note_l.contains("file manager") || note_l.contains("assistant") => {
            Category::Productivity
        }
        _ => Category::System,
    }
}

pub fn filter_items(items: &[StoreItem], category: Category, query: &str) -> Vec<StoreItem> {
    let q = query.trim().to_ascii_lowercase();
    items
        .iter()
        .filter(|item| match category {
            Category::Discover => true,
            Category::Installed => item.installed,
            other => item.category == other,
        })
        .filter(|item| {
            if q.is_empty() {
                return true;
            }
            item.name.to_ascii_lowercase().contains(&q)
                || item.id.to_ascii_lowercase().contains(&q)
                || item.note.to_ascii_lowercase().contains(&q)
                || item.source.to_ascii_lowercase().contains(&q)
        })
        .cloned()
        .collect()
}

pub fn installed_native_count(items: &[StoreItem]) -> usize {
    items
        .iter()
        .filter(|i| i.installed && !i.source.eq_ignore_ascii_case("flatpak-remote"))
        .count()
}

fn run_flatpak(args: &[&str]) -> Result<String, String> {
    let out = Command::new("flatpak")
        .args(args)
        .output()
        .map_err(|e| format!("Flatpak unavailable ({e})"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        let detail = if stderr.is_empty() {
            format!("exit status {}", out.status)
        } else {
            stderr
        };
        return Err(format!("Flatpak command failed: {detail}"));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("Invalid Flatpak output: {e}"))
}

pub fn probe_flatpak() -> FlatpakStatus {
    match run_flatpak(&["remotes", "--user", "--columns=name"]) {
        Ok(out) => {
            let remotes: Vec<String> = out
                .lines()
                .map(str::trim)
                .filter(|r| is_valid_identifier(r))
                .map(str::to_owned)
                .collect();
            let detail = if remotes.is_empty() {
                "Flatpak installed · no user remotes configured".to_owned()
            } else {
                format!("Flatpak ready · {}", remotes.join(", "))
            };
            FlatpakStatus {
                available: true,
                remotes,
                detail,
            }
        }
        Err(reason) => FlatpakStatus {
            available: false,
            remotes: Vec::new(),
            detail: reason,
        },
    }
}

/// Parses `flatpak search --columns=application,branch,remotes,name` TSV output safely.
pub fn parse_flatpak_search(text: &str) -> Vec<StoreItem> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let [id, branch, remotes, name] = fields.as_slice() else {
            continue;
        };
        let id = id.trim();
        let branch = branch.trim();
        let name = name.trim();
        if !is_valid_identifier(id) || id.split('.').count() < 3 || !is_valid_identifier(branch) || name.is_empty() {
            continue;
        }
        for remote in remotes
            .split(',')
            .map(str::trim)
            .filter(|r| is_valid_identifier(r))
        {
            rows.push(StoreItem {
                id: id.to_owned(),
                name: name.to_owned(),
                icon: None,
                source: "flatpak".to_owned(),
                category: Category::Discover,
                note: format!("{id} · branch {branch} · remote {remote}"),
                installed: false,
                flatpak_branch: Some(branch.to_owned()),
                action: ItemAction::InstallFlatpak {
                    remote: remote.to_owned(),
                    id: id.to_owned(),
                    branch: branch.to_owned(),
                },
            });
        }
    }
    rows
}

/// Parses `flatpak list --user --app --columns=application,branch,name` TSV output safely.
pub fn parse_flatpak_installed(text: &str) -> Vec<StoreItem> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let [id, branch, name] = fields.as_slice() else {
            continue;
        };
        let id = id.trim();
        let branch = branch.trim();
        let name = name.trim();
        if !is_valid_identifier(id) || id.split('.').count() < 3 || !is_valid_identifier(branch) || name.is_empty() {
            continue;
        }
        rows.push(StoreItem {
            id: id.to_owned(),
            name: name.to_owned(),
            icon: None,
            source: "flatpak".to_owned(),
            category: Category::Installed,
            note: format!("Installed Flatpak · {id} ({branch})"),
            installed: true,
            flatpak_branch: Some(branch.to_owned()),
            action: ItemAction::UninstallFlatpak {
                id: id.to_owned(),
                branch: branch.to_owned(),
            },
        });
    }
    rows
}

pub fn load_catalogue() -> CatalogueSnapshot {
    let flatpak = probe_flatpak();
    let mut items = Vec::new();
    let mut warning = None;

    let source_label = match finn_session_client::list() {
        Ok(apps) => {
            items = apps
                .into_iter()
                .map(|app| {
                    let src = if app.source.trim().is_empty() {
                        "native".to_owned()
                    } else {
                        app.source
                    };
                    let cat = classify(&app.id, &app.category, &app.note);
                    let action = if app.installed {
                        ItemAction::Launch(app.id.clone())
                    } else {
                        ItemAction::Unavailable
                    };
                    StoreItem {
                        id: app.id,
                        name: app.name,
                        icon: (!app.icon.trim().is_empty()).then_some(app.icon),
                        source: src,
                        category: cat,
                        note: app.note,
                        installed: app.installed,
                        action,
                        flatpak_branch: None,
                    }
                })
                .collect();
            "Session broker".to_owned()
        }
        Err(broker_err) => {
            let installed_set: HashSet<String> = fs::read_to_string(finn_session_client::INSTALLED)
                .ok()
                .map(|txt| {
                    txt.lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty() && !l.starts_with('#'))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();

            match fs::read_to_string(finn_session_client::CATALOGUE) {
                Ok(text) => match finn_session_client::catalog(&text) {
                    Ok(entries) => {
                        items = entries
                            .into_iter()
                            .map(|entry| {
                                let installed = installed_set.contains(entry.id);
                                let src = entry.source.unwrap_or("native").to_owned();
                                let cat = classify(entry.id, "", entry.note);
                                StoreItem {
                                    id: entry.id.to_owned(),
                                    name: entry.name.to_owned(),
                                    icon: (!entry.icon.trim().is_empty())
                                        .then(|| entry.icon.to_owned()),
                                    source: src,
                                    category: cat,
                                    note: entry.note.to_owned(),
                                    installed,
                                    action: ItemAction::Unavailable,
                                    flatpak_branch: None,
                                }
                            })
                            .collect();
                        warning = Some(format!(
                            "Session broker offline ({broker_err}). Showing catalogue from {} without launch access.",
                            finn_session_client::CATALOGUE
                        ));
                        "System catalogue (read-only)".to_owned()
                    }
                    Err(parse_err) => {
                        warning = Some(format!(
                            "Session broker offline ({broker_err}) and {} could not be parsed ({parse_err}).",
                            finn_session_client::CATALOGUE
                        ));
                        "Catalogue unavailable".to_owned()
                    }
                },
                Err(file_err) => {
                    warning = Some(format!(
                        "Session broker offline ({broker_err}) and {} could not be read ({file_err}).",
                        finn_session_client::CATALOGUE
                    ));
                    "Catalogue unavailable".to_owned()
                }
            }
        }
    };

    if flatpak.available {
        if let Ok(list_out) =
            run_flatpak(&["list", "--user", "--app", "--columns=application,branch,name"])
        {
            let existing: HashSet<String> = items.iter().map(|i| i.id.clone()).collect();
            for fp in parse_flatpak_installed(&list_out) {
                if !existing.contains(&fp.id) {
                    items.push(fp);
                }
            }
        }
    }

    CatalogueSnapshot {
        source_label,
        items,
        flatpak,
        warning,
    }
}

pub fn search_flatpak(query: &str) -> Result<Vec<StoreItem>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("Enter a search term to query Flatpak remotes.".to_owned());
    }
    let status = probe_flatpak();
    if !status.available {
        return Err(format!(
            "Flatpak is not available on this system ({}).",
            status.detail
        ));
    }
    if status.remotes.is_empty() {
        return Err(
            "No per-user Flatpak remotes are configured. Add a remote with `flatpak remote-add --user` to search software.".to_owned(),
        );
    }
    let output = run_flatpak(&[
        "search",
        "--user",
        "--columns=application,branch,remotes,name",
        "--",
        q,
    ])?;
    Ok(parse_flatpak_search(&output))
}

pub fn install_flatpak(remote: &str, id: &str, branch: &str) -> Result<(), String> {
    if !is_valid_identifier(remote) || !is_valid_identifier(id) || !is_valid_identifier(branch) {
        return Err("Refused invalid Flatpak identifier.".to_owned());
    }
    run_flatpak(&[
        "install",
        "--user",
        "--app",
        "--noninteractive",
        "--assumeyes",
        remote,
        &format!("{id}//{branch}"),
    ])
    .map(|_| ())
}

pub fn uninstall_flatpak(id: &str, branch: &str) -> Result<(), String> {
    if !is_valid_identifier(id) || !is_valid_identifier(branch) {
        return Err("Refused invalid Flatpak identifier.".to_owned());
    }
    run_flatpak(&[
        "uninstall",
        "--user",
        "--noninteractive",
        "--assumeyes",
        &format!("{id}//{branch}"),
    ])
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_flatpak_identifiers_strictly() {
        assert!(is_valid_identifier("org.gnome.TextEditor"));
        assert!(is_valid_identifier("stable"));
        assert!(is_valid_identifier("flathub"));
        assert!(!is_valid_identifier(""));
        assert!(!is_valid_identifier("--help"));
        assert!(!is_valid_identifier("../escape"));
        assert!(!is_valid_identifier("bad id"));
    }

    #[test]
    fn parses_flatpak_search_and_rejects_malicious_rows() {
        let raw = "\
org.example.App\tstable\tflathub, beta\tExample App\n\
--inject\tstable\tflathub\tBad\n\
org.example.Bad\t../evil\tflathub\tBad Branch\n\
org.example.Bad2\tstable\t--remote\tBad Remote\n\
short\tstable\tflathub\tNot Reverse DNS\n\
org.example.Empty\tstable\tflathub\t\n";
        let items = parse_flatpak_search(raw);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "org.example.App");
        assert_eq!(
            items[0].action,
            ItemAction::InstallFlatpak {
                remote: "flathub".into(),
                id: "org.example.App".into(),
                branch: "stable".into(),
            }
        );
        assert_eq!(
            items[1].action,
            ItemAction::InstallFlatpak {
                remote: "beta".into(),
                id: "org.example.App".into(),
                branch: "stable".into(),
            }
        );
    }

    #[test]
    fn parses_flatpak_installed_entries() {
        let raw = "org.mozilla.firefox\tstable\tFirefox\nbad\tstable\tSkip\n";
        let items = parse_flatpak_installed(raw);
        assert_eq!(items.len(), 1);
        assert!(items[0].installed);
        assert_eq!(
            items[0].action,
            ItemAction::UninstallFlatpak {
                id: "org.mozilla.firefox".into(),
                branch: "stable".into(),
            }
        );
    }

    #[test]
    fn classifies_and_filters_catalogue_items() {
        assert_eq!(classify("terminal", "", "Terminal emulator"), Category::Developer);
        assert_eq!(classify("viewer", "", "PDF and image viewer"), Category::Media);
        assert_eq!(classify("notes", "", "Notes editor"), Category::Productivity);
        assert_eq!(classify("settings", "", "System settings"), Category::System);

        let items = vec![
            StoreItem {
                id: "notes".into(),
                name: "Notes".into(),
                icon: Some("notes.svg".into()),
                source: "native".into(),
                category: Category::Productivity,
                note: "Text editor".into(),
                installed: true,
                action: ItemAction::Launch("notes".into()),
                flatpak_branch: None,
            },
            StoreItem {
                id: "terminal".into(),
                name: "Terminal".into(),
                icon: Some("terminal.svg".into()),
                source: "native".into(),
                category: Category::Developer,
                note: "Shell".into(),
                installed: false,
                action: ItemAction::Unavailable,
                flatpak_branch: None,
            },
        ];

        assert_eq!(filter_items(&items, Category::Discover, "").len(), 2);
        assert_eq!(filter_items(&items, Category::Installed, "").len(), 1);
        assert_eq!(filter_items(&items, Category::Developer, "").len(), 1);
        assert_eq!(filter_items(&items, Category::Discover, "editor").len(), 1);
        assert_eq!(installed_native_count(&items), 1);
    }
}
