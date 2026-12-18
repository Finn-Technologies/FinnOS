//! Unified CLI opener routing targets through `finn-session-client`.

use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        println!("Usage: finn-open <app-id | file | url>");
        return ExitCode::from(2);
    }
    if matches!(args[0].as_str(), "--help" | "-h") {
        println!("Usage: finn-open <app-id | file | url>");
        return ExitCode::SUCCESS;
    }

    for target in &args {
        if let Err(err) = dispatch(target) {
            eprintln!("finn-open: {err}");
            return ExitCode::from(1);
        }
    }
    ExitCode::SUCCESS
}

fn dispatch(target: &str) -> Result<(), String> {
    if target.is_empty() || target.chars().any(char::is_control) {
        return Err("invalid target".into());
    }
    // Check if target matches an installed app ID directly.
    if let Ok(apps) = finn_session_client::list() {
        if apps.iter().any(|a| a.installed && a.id == target) {
            return finn_session_client::launch(target, None)
                .map_err(|e| format!("failed to launch {target}: {e}"));
        }
    }
    // Route URLs / paths to the matching registry handler via the session broker.
    let lower = target.to_ascii_lowercase();
    let app_id = if lower.starts_with("http://") || lower.starts_with("https://") {
        "browser"
    } else if lower.ends_with(".txt") || lower.ends_with(".md") {
        "notes"
    } else if lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".svg")
    {
        "viewer"
    } else if lower.ends_with(".zip")
        || lower.ends_with(".tar")
        || lower.ends_with(".gz")
        || lower.ends_with(".zst")
        || lower.ends_with(".xz")
    {
        "archive"
    } else {
        "files"
    };
    finn_session_client::launch(app_id, Some(target))
        .map_err(|e| format!("failed to open {target:?} via {app_id}: {e}"))
}
