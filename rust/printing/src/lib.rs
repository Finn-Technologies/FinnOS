//! CUPS printer discovery, status inspection, and safe job submission helpers.
//!
//! Uses argv-only `lpstat` / `lp` / `cancel` calls (zero shell injection).
//! Never fabricates printers when CUPS is unavailable or unconfigured.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PrinterState {
    #[default]
    Unknown,
    Idle,
    Printing,
    Disabled,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrinterInfo {
    pub name: String,
    pub state: PrinterState,
    pub is_default: bool,
    pub device_uri: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintJob {
    pub id: String,
    pub printer: String,
    pub owner: String,
    pub size_bytes: u64,
}

pub fn validate_printer_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 127 {
        return Err("printer name must be 1..=127 characters".into());
    }
    if name.starts_with('-') {
        return Err("printer name must not start with '-'".into());
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err("printer name contains disallowed characters".into());
    }
    Ok(())
}

pub fn validate_job_id(job_id: &str) -> Result<(), String> {
    let Some((printer, num)) = job_id.rsplit_once('-') else {
        return Err("job id must have form <printer>-<number>".into());
    };
    validate_printer_name(printer)?;
    if num.is_empty() || !num.bytes().all(|b| b.is_ascii_digit()) {
        return Err("job number must be digits".into());
    }
    Ok(())
}

/// Parse `lpstat -p -d -v` output into structured printer records.
pub fn parse_lpstat_output(output: &str) -> Vec<PrinterInfo> {
    let mut printers: BTreeMap<String, PrinterInfo> = BTreeMap::new();
    let mut default_name: Option<String> = None;

    for raw in output.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("printer ") {
            let mut parts = rest.split_whitespace();
            let Some(name) = parts.next() else {
                continue;
            };
            if validate_printer_name(name).is_err() {
                continue;
            }
            let lower = rest.to_ascii_lowercase();
            let state = if lower.contains("disabled") {
                PrinterState::Disabled
            } else if lower.contains("now printing") {
                PrinterState::Printing
            } else if lower.contains("is idle") {
                PrinterState::Idle
            } else {
                PrinterState::Unknown
            };
            let entry = printers.entry(name.to_owned()).or_insert_with(|| PrinterInfo {
                name: name.to_owned(),
                ..Default::default()
            });
            entry.state = state;
            entry.detail = line.to_owned();
        } else if let Some(rest) = line.strip_prefix("system default destination:") {
            let name = rest.trim();
            if validate_printer_name(name).is_ok() {
                default_name = Some(name.to_owned());
            }
        } else if let Some(rest) = line.strip_prefix("device for ") {
            if let Some((name, uri)) = rest.split_once(':') {
                let name = name.trim();
                let uri = uri.trim();
                if validate_printer_name(name).is_ok() {
                    let entry = printers.entry(name.to_owned()).or_insert_with(|| PrinterInfo {
                        name: name.to_owned(),
                        ..Default::default()
                    });
                    if !uri.is_empty() {
                        entry.device_uri = Some(uri.to_owned());
                    }
                }
            }
        }
    }

    if let Some(def) = default_name {
        if let Some(p) = printers.get_mut(&def) {
            p.is_default = true;
        }
    }
    printers.into_values().collect()
}

/// Parse `lpstat -o` output into queued print jobs.
pub fn parse_lpstat_jobs(output: &str) -> Vec<PrintJob> {
    let mut jobs = Vec::new();
    for line in output.lines() {
        let mut cols = line.split_whitespace();
        let (Some(id), Some(owner), Some(size)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        if validate_job_id(id).is_err() {
            continue;
        }
        let printer = id
            .rsplit_once('-')
            .map(|(p, _)| p.to_owned())
            .unwrap_or_default();
        jobs.push(PrintJob {
            id: id.to_owned(),
            printer,
            owner: owner.to_owned(),
            size_bytes: size.parse::<u64>().unwrap_or(0),
        });
    }
    jobs
}

pub fn build_lp_args(printer: &str, file: &Path, copies: u32) -> Result<Vec<String>, String> {
    validate_printer_name(printer)?;
    if copies == 0 || copies > 999 {
        return Err("copies must be 1..=999".into());
    }
    if !file.exists() || !file.is_file() {
        return Err(format!("print target does not exist or is not a file: {}", file.display()));
    }
    let path_str = file
        .to_str()
        .ok_or_else(|| "file path is not valid UTF-8".to_owned())?;
    Ok(vec![
        "-d".into(),
        printer.to_owned(),
        "-n".into(),
        copies.to_string(),
        "--".into(),
        path_str.to_owned(),
    ])
}

pub fn discover_printers() -> Result<Vec<PrinterInfo>, String> {
    let out = Command::new("lpstat")
        .args(["-p", "-d", "-v"])
        .output()
        .map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                "CUPS client (lpstat) is not installed".to_owned()
            } else {
                format!("failed to run lpstat: {e}")
            }
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        if stderr.to_ascii_lowercase().contains("no destinations added") {
            return Ok(Vec::new());
        }
        return Err(if stderr.is_empty() {
            format!("lpstat exited with {}", out.status)
        } else {
            stderr
        });
    }
    Ok(parse_lpstat_output(&String::from_utf8_lossy(&out.stdout)))
}

pub fn list_jobs() -> Result<Vec<PrintJob>, String> {
    let out = Command::new("lpstat")
        .arg("-o")
        .output()
        .map_err(|e| format!("failed to run lpstat -o: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(parse_lpstat_jobs(&String::from_utf8_lossy(&out.stdout)))
}

pub fn submit_job(printer: &str, file: &Path, copies: u32) -> Result<String, String> {
    let args = build_lp_args(printer, file, copies)?;
    let out = Command::new("lp")
        .args(&args)
        .output()
        .map_err(|e| format!("failed to run lp: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub fn cancel_job(job_id: &str) -> Result<(), String> {
    validate_job_id(job_id)?;
    let out = Command::new("cancel")
        .args(["--", job_id])
        .output()
        .map_err(|e| format!("failed to run cancel: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lpstat_printers_and_default() {
        let sample = "\
printer Office_Laser is idle.  enabled since Fri 18 Dec 2026
printer Color_Jet now printing Color_Jet-42.  enabled since Fri 18 Dec 2026
printer Old_Ink disabled since Tue 15 Dec 2026 - Paused
system default destination: Office_Laser
device for Office_Laser: ipp://192.168.1.50/ipp/print
device for Color_Jet: usb://HP/DeskJet
";
        let printers = parse_lpstat_output(sample);
        assert_eq!(printers.len(), 3);
        let office = printers.iter().find(|p| p.name == "Office_Laser").unwrap();
        assert_eq!(office.state, PrinterState::Idle);
        assert!(office.is_default);
        assert_eq!(office.device_uri.as_deref(), Some("ipp://192.168.1.50/ipp/print"));
        assert_eq!(
            printers.iter().find(|p| p.name == "Color_Jet").unwrap().state,
            PrinterState::Printing
        );
        assert_eq!(
            printers.iter().find(|p| p.name == "Old_Ink").unwrap().state,
            PrinterState::Disabled
        );
    }

    #[test]
    fn parses_jobs_and_rejects_injection() {
        assert!(validate_printer_name("Office_Laser-2").is_ok());
        assert!(validate_printer_name("-evil").is_err());
        assert!(validate_printer_name("a;rm -rf /").is_err());
        assert!(validate_job_id("Office_Laser-42").is_ok());
        assert!(validate_job_id("Office_Laser-abc").is_err());

        let jobs = parse_lpstat_jobs(
            "Office_Laser-42 alice 102400 Fri 18 Dec 2026\nbad-id bob 50\n",
        );
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].id, "Office_Laser-42");
        assert_eq!(jobs[0].printer, "Office_Laser");
        assert_eq!(jobs[0].size_bytes, 102400);
    }

    #[test]
    fn build_lp_args_validates_file_and_copies() {
        let dir = std::env::temp_dir().join(format!("finn-print-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("doc.pdf");
        std::fs::write(&file, b"%PDF-1.4\n").unwrap();

        let args = build_lp_args("Office_Laser", &file, 2).unwrap();
        assert_eq!(args[0], "-d");
        assert_eq!(args[1], "Office_Laser");
        assert_eq!(args[2], "-n");
        assert_eq!(args[3], "2");
        assert_eq!(args[4], "--");
        assert!(build_lp_args("Office_Laser", &file, 0).is_err());
        assert!(build_lp_args("Office_Laser", &dir.join("missing.pdf"), 1).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
