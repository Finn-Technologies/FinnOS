//! CUPS printer discovery, status inspection, and safe job submission helpers.
//!
//! Uses argv-only `lpstat` / `lpoptions` / `lp` / `cancel` calls (zero shell injection).
//! Never fabricates printers when CUPS is unavailable or unconfigured.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::process::Command;

const MAX_COPIES: u32 = 999;
const MAX_TITLE_BYTES: usize = 255;
const MAX_PAGE_RANGE_LEN: usize = 1024;
const MAX_EXPANDED_PAGES: usize = 100_000;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorMode {
    Color,
    Monochrome,
    Auto,
}

impl ColorMode {
    pub fn as_ipp_str(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Monochrome => "monochrome",
            Self::Auto => "auto",
        }
    }

    pub fn from_ipp_str(value: &str) -> Option<Self> {
        match value {
            "color" => Some(Self::Color),
            "monochrome" => Some(Self::Monochrome),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DuplexMode {
    OneSided,
    TwoSidedLongEdge,
    TwoSidedShortEdge,
}

impl DuplexMode {
    pub fn as_ipp_str(self) -> &'static str {
        match self {
            Self::OneSided => "one-sided",
            Self::TwoSidedLongEdge => "two-sided-long-edge",
            Self::TwoSidedShortEdge => "two-sided-short-edge",
        }
    }

    pub fn from_ipp_str(value: &str) -> Option<Self> {
        match value {
            "one-sided" => Some(Self::OneSided),
            "two-sided-long-edge" => Some(Self::TwoSidedLongEdge),
            "two-sided-short-edge" => Some(Self::TwoSidedShortEdge),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Orientation {
    Portrait,
    Landscape,
}

impl Orientation {
    /// IPP `orientation-requested` enum value (RFC 8011 section 4.2.10).
    pub fn ipp_code(self) -> u8 {
        match self {
            Self::Portrait => 3,
            Self::Landscape => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrintScaling {
    Fit,
    None,
}

impl PrintScaling {
    pub fn as_ipp_str(self) -> &'static str {
        match self {
            Self::Fit => "fit",
            Self::None => "none",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRange {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintJobOptions {
    pub copies: u32,
    pub title: Option<String>,
    pub media: Option<String>,
    pub color_mode: Option<ColorMode>,
    pub sides: Option<DuplexMode>,
    pub orientation: Option<Orientation>,
    pub scaling: Option<PrintScaling>,
    pub page_ranges: Option<String>,
}

impl Default for PrintJobOptions {
    fn default() -> Self {
        Self {
            copies: 1,
            title: None,
            media: None,
            color_mode: None,
            sides: None,
            orientation: None,
            scaling: None,
            page_ranges: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrinterOption {
    pub key: String,
    pub label: String,
    pub default: Option<String>,
    pub choices: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrinterCapabilities {
    pub media: Vec<String>,
    pub default_media: Option<String>,
    pub color_modes: Vec<ColorMode>,
    pub default_color_mode: Option<ColorMode>,
    pub sides: Vec<DuplexMode>,
    pub default_sides: Option<DuplexMode>,
    pub options: Vec<PrinterOption>,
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

pub fn validate_media_name(media: &str) -> Result<(), String> {
    if media.is_empty() || media.len() > 127 {
        return Err("media name must be 1..=127 characters".into());
    }
    if media.starts_with('-') || media.starts_with('.') {
        return Err("media name must not start with '-' or '.'".into());
    }
    if !media
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err("media name contains disallowed characters".into());
    }
    Ok(())
}

pub fn validate_job_title(title: &str) -> Result<(), String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err("job title must not be empty".into());
    }
    if trimmed.len() > MAX_TITLE_BYTES {
        return Err("job title must be at most 255 bytes".into());
    }
    if title.chars().any(char::is_control) {
        return Err("job title must not contain control characters".into());
    }
    Ok(())
}

fn parse_positive_u32(token: &str) -> Result<u32, String> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
        return Err("page number must be positive digits".into());
    }
    let value = token
        .parse::<u32>()
        .map_err(|_| "page number is out of range".to_owned())?;
    if value == 0 {
        return Err("page number must be at least 1".into());
    }
    Ok(value)
}

/// Parse strictly ascending, non-overlapping 1-based page ranges (e.g. `"1, 3–5, 7-8"`).
/// Matches the validation semantics of the C++ print controller (`pageNumbers`).
pub fn parse_page_ranges(range: &str, page_count: Option<u32>) -> Result<Vec<PageRange>, String> {
    if range.is_empty() || range.len() > MAX_PAGE_RANGE_LEN {
        return Err("page range must be 1..=1024 bytes".into());
    }
    if matches!(page_count, Some(0)) {
        return Err("page count must be at least 1".into());
    }

    let mut ranges: Vec<PageRange> = Vec::new();
    for part in range.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            return Err("page range contains an empty segment".into());
        }
        let dash = trimmed
            .char_indices()
            .find(|&(_, ch)| ch == '-' || ch == '\u{2013}');
        let (start, end) = match dash {
            None => {
                let page = parse_positive_u32(trimmed)?;
                (page, page)
            }
            Some((idx, ch)) => {
                let left = trimmed[..idx].trim();
                let right = trimmed[idx + ch.len_utf8()..].trim();
                let start = parse_positive_u32(left)?;
                let end = parse_positive_u32(right)?;
                (start, end)
            }
        };
        if end < start {
            return Err("page range end must be >= start".into());
        }
        if let Some(max) = page_count {
            if end > max {
                return Err(format!("page {end} exceeds document page count {max}"));
            }
        }
        if let Some(prev) = ranges.last() {
            if start <= prev.end {
                return Err("page ranges must be strictly ascending and non-overlapping".into());
            }
        }
        ranges.push(PageRange { start, end });
    }
    Ok(ranges)
}

/// Expand validated page ranges into an ordered list of 1-based page numbers.
pub fn expand_page_ranges(range: &str, page_count: u32) -> Result<Vec<u32>, String> {
    let ranges = parse_page_ranges(range, Some(page_count))?;
    let mut total = 0usize;
    for r in &ranges {
        let span = usize::try_from(r.end - r.start)
            .unwrap_or(usize::MAX)
            .saturating_add(1);
        total = total.saturating_add(span);
        if total > MAX_EXPANDED_PAGES {
            return Err("expanded page selection exceeds limit".into());
        }
    }
    let mut pages = Vec::with_capacity(total);
    for r in ranges {
        pages.extend(r.start..=r.end);
    }
    Ok(pages)
}

/// Format validated page ranges into canonical CUPS `lp -P` syntax (e.g. `"1,3-5,7-8"`).
pub fn format_page_ranges(ranges: &[PageRange]) -> String {
    let mut out = String::new();
    for (idx, r) in ranges.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        if r.start == r.end {
            out.push_str(&r.start.to_string());
        } else {
            out.push_str(&format!("{}-{}", r.start, r.end));
        }
    }
    out
}

/// Parse the CUPS job ID from `lp` stdout (e.g. `"request id is Office_Laser-42 (1 file(s))"`).
pub fn parse_lp_job_id(output: &str) -> Option<String> {
    const PREFIX: &str = "request id is ";
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed
            .get(..PREFIX.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(PREFIX))
        {
            if let Some(candidate) = trimmed[PREFIX.len()..].split_whitespace().next() {
                if validate_job_id(candidate).is_ok() {
                    return Some(candidate.to_owned());
                }
            }
        }
    }
    None
}

fn map_color_choice(value: &str) -> Option<ColorMode> {
    if let Some(mode) = ColorMode::from_ipp_str(value) {
        return Some(mode);
    }
    match value.to_ascii_lowercase().as_str() {
        "rgb" | "cmyk" | "srgb" | "adobergb" | "color" => Some(ColorMode::Color),
        "gray" | "grayscale" | "kgray" | "sgray" | "black" | "monochrome" => {
            Some(ColorMode::Monochrome)
        }
        "auto" | "auto-monochrome" => Some(ColorMode::Auto),
        _ => None,
    }
}

fn map_duplex_choice(value: &str) -> Option<DuplexMode> {
    if let Some(mode) = DuplexMode::from_ipp_str(value) {
        return Some(mode);
    }
    match value.to_ascii_lowercase().as_str() {
        "none" | "one-sided" => Some(DuplexMode::OneSided),
        "duplexnotumble" | "two-sided-long-edge" => Some(DuplexMode::TwoSidedLongEdge),
        "duplextumble" | "two-sided-short-edge" => Some(DuplexMode::TwoSidedShortEdge),
        _ => None,
    }
}

fn push_unique_with_default<T: PartialEq>(list: &mut Vec<T>, item: T, is_default: bool) {
    if let Some(pos) = list.iter().position(|existing| existing == &item) {
        if is_default && pos != 0 {
            let found = list.remove(pos);
            list.insert(0, found);
        }
        return;
    }
    if is_default {
        list.insert(0, item);
    } else {
        list.push(item);
    }
}

/// Parse `lpoptions -p <printer> -l` output into structured printer capabilities.
/// Never fabricates choices when options are absent.
pub fn parse_lpoptions_list(output: &str) -> PrinterCapabilities {
    let mut caps = PrinterCapabilities::default();
    let mut has_ipp_media = false;
    let mut has_ipp_color = false;
    let mut has_ipp_sides = false;

    for raw in output.lines() {
        let line = raw.trim();
        let Some((left, right)) = line.split_once(':') else {
            continue;
        };
        let (key, label) = match left.split_once('/') {
            Some((k, l)) => (k.trim(), l.trim()),
            None => (left.trim(), left.trim()),
        };
        if key.is_empty() || key.chars().any(char::is_whitespace) {
            continue;
        }

        let mut default = None;
        let mut choices = Vec::new();
        for token in right.split_whitespace() {
            let (is_default, value) = match token.strip_prefix('*') {
                Some(stripped) => (true, stripped),
                None => (false, token),
            };
            if value.is_empty() {
                continue;
            }
            if is_default && default.is_none() {
                default = Some(value.to_owned());
            }
            if !choices.iter().any(|existing| existing == value) {
                choices.push(value.to_owned());
            }
        }
        if choices.is_empty() {
            continue;
        }

        let is_ipp_media = key == "media";
        if is_ipp_media || (key == "PageSize" && !has_ipp_media) {
            if is_ipp_media {
                has_ipp_media = true;
                caps.media.clear();
                caps.default_media = None;
            }
            for value in &choices {
                if value.eq_ignore_ascii_case("Custom.WIDTHxHEIGHT")
                    || validate_media_name(value).is_err()
                {
                    continue;
                }
                let is_def = default.as_deref() == Some(value.as_str());
                if is_def {
                    caps.default_media = Some(value.clone());
                }
                push_unique_with_default(&mut caps.media, value.clone(), is_def);
            }
        }

        let is_ipp_color = key == "print-color-mode";
        if is_ipp_color || (key == "ColorModel" && !has_ipp_color) {
            if is_ipp_color {
                has_ipp_color = true;
                caps.color_modes.clear();
                caps.default_color_mode = None;
            }
            for value in &choices {
                let Some(mode) = map_color_choice(value) else {
                    continue;
                };
                let is_def = default.as_deref() == Some(value.as_str());
                if is_def {
                    caps.default_color_mode = Some(mode);
                }
                push_unique_with_default(&mut caps.color_modes, mode, is_def);
            }
        }

        let is_ipp_sides = key == "sides";
        if is_ipp_sides || (key == "Duplex" && !has_ipp_sides) {
            if is_ipp_sides {
                has_ipp_sides = true;
                caps.sides.clear();
                caps.default_sides = None;
            }
            for value in &choices {
                let Some(mode) = map_duplex_choice(value) else {
                    continue;
                };
                let is_def = default.as_deref() == Some(value.as_str());
                if is_def {
                    caps.default_sides = Some(mode);
                }
                push_unique_with_default(&mut caps.sides, mode, is_def);
            }
        }

        caps.options.push(PrinterOption {
            key: key.to_owned(),
            label: if label.is_empty() {
                key.to_owned()
            } else {
                label.to_owned()
            },
            default,
            choices,
        });
    }

    caps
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
    let options = PrintJobOptions {
        copies,
        ..Default::default()
    };
    build_lp_args_with_options(printer, file, &options)
}

/// Build safe argv-only `lp` arguments for a file with structured job options.
/// Every option value is validated or mapped from a closed enum to prevent
/// CUPS option parsing (`-o`) or flag injection.
pub fn build_lp_args_with_options(
    printer: &str,
    file: &Path,
    options: &PrintJobOptions,
) -> Result<Vec<String>, String> {
    validate_printer_name(printer)?;
    if options.copies == 0 || options.copies > MAX_COPIES {
        return Err("copies must be 1..=999".into());
    }
    if !file.exists() || !file.is_file() {
        return Err(format!(
            "print target does not exist or is not a file: {}",
            file.display()
        ));
    }
    let path_str = file
        .to_str()
        .ok_or_else(|| "file path is not valid UTF-8".to_owned())?;

    let mut args = vec![
        "-d".into(),
        printer.to_owned(),
        "-n".into(),
        options.copies.to_string(),
    ];

    if let Some(ref title) = options.title {
        validate_job_title(title)?;
        args.push("-t".into());
        args.push(title.trim().to_owned());
    }
    if let Some(ref page_ranges) = options.page_ranges {
        let parsed = parse_page_ranges(page_ranges, None)?;
        args.push("-P".into());
        args.push(format_page_ranges(&parsed));
    }
    if let Some(ref media) = options.media {
        validate_media_name(media)?;
        args.push("-o".into());
        args.push(format!("media={media}"));
    }
    if let Some(color) = options.color_mode {
        args.push("-o".into());
        args.push(format!("print-color-mode={}", color.as_ipp_str()));
    }
    if let Some(sides) = options.sides {
        args.push("-o".into());
        args.push(format!("sides={}", sides.as_ipp_str()));
    }
    if let Some(orientation) = options.orientation {
        args.push("-o".into());
        args.push(format!("orientation-requested={}", orientation.ipp_code()));
    }
    if let Some(scaling) = options.scaling {
        args.push("-o".into());
        args.push(format!("print-scaling={}", scaling.as_ipp_str()));
    }

    args.push("--".into());
    args.push(path_str.to_owned());
    Ok(args)
}

pub fn build_lpoptions_list_args(printer: &str) -> Result<Vec<String>, String> {
    validate_printer_name(printer)?;
    Ok(vec!["-p".into(), printer.to_owned(), "-l".into()])
}

pub fn build_set_default_printer_args(printer: &str) -> Result<Vec<String>, String> {
    validate_printer_name(printer)?;
    Ok(vec!["-d".into(), printer.to_owned()])
}

pub fn discover_printers() -> Result<Vec<PrinterInfo>, String> {
    let out = Command::new("lpstat")
        .env("LC_ALL", "C")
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

pub fn inspect_printer_options(printer: &str) -> Result<PrinterCapabilities, String> {
    let args = build_lpoptions_list_args(printer)?;
    let out = Command::new("lpoptions")
        .env("LC_ALL", "C")
        .args(&args)
        .output()
        .map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                "CUPS client (lpoptions) is not installed".to_owned()
            } else {
                format!("failed to run lpoptions: {e}")
            }
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("lpoptions exited with {}", out.status)
        } else {
            stderr
        });
    }
    Ok(parse_lpoptions_list(&String::from_utf8_lossy(&out.stdout)))
}

pub fn set_default_printer(printer: &str) -> Result<(), String> {
    let args = build_set_default_printer_args(printer)?;
    let out = Command::new("lpoptions")
        .env("LC_ALL", "C")
        .args(&args)
        .output()
        .map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                "CUPS client (lpoptions) is not installed".to_owned()
            } else {
                format!("failed to run lpoptions: {e}")
            }
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("lpoptions exited with {}", out.status)
        } else {
            stderr
        });
    }
    Ok(())
}

pub fn list_jobs() -> Result<Vec<PrintJob>, String> {
    let out = Command::new("lpstat")
        .env("LC_ALL", "C")
        .arg("-o")
        .output()
        .map_err(|e| format!("failed to run lpstat -o: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(parse_lpstat_jobs(&String::from_utf8_lossy(&out.stdout)))
}

pub fn submit_job(printer: &str, file: &Path, copies: u32) -> Result<String, String> {
    let options = PrintJobOptions {
        copies,
        ..Default::default()
    };
    submit_job_with_options(printer, file, &options)
}

pub fn submit_job_with_options(
    printer: &str,
    file: &Path,
    options: &PrintJobOptions,
) -> Result<String, String> {
    let args = build_lp_args_with_options(printer, file, options)?;
    let out = Command::new("lp")
        .env("LC_ALL", "C")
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
        std::fs::create_dir(&dir).unwrap();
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

    #[test]
    fn parses_and_expands_page_ranges_with_cpp_parity() {
        let parsed = parse_page_ranges(" 1, 3 – 5,7-8 ", Some(8)).unwrap();
        assert_eq!(
            parsed,
            vec![
                PageRange { start: 1, end: 1 },
                PageRange { start: 3, end: 5 },
                PageRange { start: 7, end: 8 },
            ]
        );
        assert_eq!(format_page_ranges(&parsed), "1,3-5,7-8");
        assert_eq!(
            expand_page_ranges(" 1, 3 – 5,7-8 ", 8).unwrap(),
            vec![1, 3, 4, 5, 7, 8]
        );
        assert_eq!(expand_page_ranges("1", 1).unwrap(), vec![1]);

        for invalid in [
            "",
            "   ",
            "0",
            "-1",
            "+1",
            "2-",
            "3-1",
            "1-2-3",
            "1-2,2-4",
            "4,3",
            "1,",
            "1,1",
            "2, 7",
            "2:3",
            "5.0",
            "1000000000000000000",
            "1;rm -rf /",
        ] {
            assert!(
                parse_page_ranges(invalid, Some(6)).is_err(),
                "expected invalid page range: {invalid:?}"
            );
        }
        assert!(parse_page_ranges("1", Some(0)).is_err());
        assert!(parse_page_ranges(&"1,".repeat(600), None).is_err());
        assert!(expand_page_ranges("1-100001", 200_000).is_err());
    }

    #[test]
    fn build_lp_args_with_options_emits_safe_argv_and_rejects_injection() {
        let dir = std::env::temp_dir().join(format!("finn-print-opts-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("-leading-dash.pdf");
        std::fs::write(&file, b"%PDF-1.4\n").unwrap();

        let opts = PrintJobOptions {
            copies: 3,
            title: Some("  School Issue #1  ".into()),
            media: Some("iso_a4_210x297mm".into()),
            color_mode: Some(ColorMode::Monochrome),
            sides: Some(DuplexMode::TwoSidedLongEdge),
            orientation: Some(Orientation::Landscape),
            scaling: Some(PrintScaling::None),
            page_ranges: Some("1, 3 – 5".into()),
        };
        let args = build_lp_args_with_options("Office_Laser", &file, &opts).unwrap();
        assert_eq!(
            args,
            vec![
                "-d",
                "Office_Laser",
                "-n",
                "3",
                "-t",
                "School Issue #1",
                "-P",
                "1,3-5",
                "-o",
                "media=iso_a4_210x297mm",
                "-o",
                "print-color-mode=monochrome",
                "-o",
                "sides=two-sided-long-edge",
                "-o",
                "orientation-requested=4",
                "-o",
                "print-scaling=none",
                "--",
                file.to_str().unwrap(),
            ]
        );

        // Reject CUPS option injection in media name.
        for bad_media in [
            "",
            "-A4",
            ".A4",
            "A4 fit-to-page",
            "A4=1",
            "A4,Letter",
            "A4;id",
            "A4\nfoo",
        ] {
            let bad = PrintJobOptions {
                media: Some(bad_media.into()),
                ..Default::default()
            };
            assert!(
                build_lp_args_with_options("Office_Laser", &file, &bad).is_err(),
                "expected rejected media: {bad_media:?}"
            );
        }

        // Reject empty, oversized, or control-character titles.
        for bad_title in ["", "   ", "bad\ntitle", "bad\rtitle", "bad\0title", "bad\ttitle"] {
            let bad = PrintJobOptions {
                title: Some(bad_title.into()),
                ..Default::default()
            };
            assert!(
                build_lp_args_with_options("Office_Laser", &file, &bad).is_err(),
                "expected rejected title: {bad_title:?}"
            );
        }
        let long_title = PrintJobOptions {
            title: Some("a".repeat(256)),
            ..Default::default()
        };
        assert!(build_lp_args_with_options("Office_Laser", &file, &long_title).is_err());

        let bad_ranges = PrintJobOptions {
            page_ranges: Some("5-2".into()),
            ..Default::default()
        };
        assert!(build_lp_args_with_options("Office_Laser", &file, &bad_ranges).is_err());

        let too_many_copies = PrintJobOptions {
            copies: 1000,
            ..Default::default()
        };
        assert!(build_lp_args_with_options("Office_Laser", &file, &too_many_copies).is_err());
        assert!(build_lp_args_with_options("Office_Laser", &dir, &PrintJobOptions::default()).is_err());

        let portrait_fit = PrintJobOptions {
            copies: 1,
            color_mode: Some(ColorMode::Auto),
            sides: Some(DuplexMode::TwoSidedShortEdge),
            orientation: Some(Orientation::Portrait),
            scaling: Some(PrintScaling::Fit),
            ..Default::default()
        };
        let portrait_args = build_lp_args_with_options("Office_Laser", &file, &portrait_fit).unwrap();
        assert!(portrait_args.contains(&"print-color-mode=auto".to_owned()));
        assert!(portrait_args.contains(&"sides=two-sided-short-edge".to_owned()));
        assert!(portrait_args.contains(&"orientation-requested=3".to_owned()));
        assert!(portrait_args.contains(&"print-scaling=fit".to_owned()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_lpoptions_capabilities_for_ppd_and_ipp_queues() {
        let ppd_sample = "\
PageSize/Media Size: Letter *A4 Legal Custom.WIDTHxHEIGHT
Duplex/2-Sided Printing: None *DuplexNoTumble DuplexTumble
ColorModel/Color Mode: RGB *Gray
InputSlot/Media Source: *Auto Tray1
";
        let caps = parse_lpoptions_list(ppd_sample);
        assert_eq!(caps.default_media.as_deref(), Some("A4"));
        assert_eq!(caps.media, vec!["A4", "Letter", "Legal"]);
        assert_eq!(caps.default_sides, Some(DuplexMode::TwoSidedLongEdge));
        assert_eq!(
            caps.sides,
            vec![
                DuplexMode::TwoSidedLongEdge,
                DuplexMode::OneSided,
                DuplexMode::TwoSidedShortEdge,
            ]
        );
        assert_eq!(caps.default_color_mode, Some(ColorMode::Monochrome));
        assert_eq!(caps.color_modes, vec![ColorMode::Monochrome, ColorMode::Color]);
        assert_eq!(caps.options.len(), 4);

        let ipp_sample = "\
PageSize/Media Size: *iso_a4_210x297mm na_letter_8.5x11in
sides/2-Sided Printing: *one-sided two-sided-long-edge two-sided-short-edge
print-color-mode/Color Mode: color monochrome *auto
";
        let ipp_caps = parse_lpoptions_list(ipp_sample);
        assert_eq!(
            ipp_caps.media,
            vec!["iso_a4_210x297mm", "na_letter_8.5x11in"]
        );
        assert_eq!(ipp_caps.default_sides, Some(DuplexMode::OneSided));
        assert_eq!(ipp_caps.default_color_mode, Some(ColorMode::Auto));
        assert_eq!(
            ipp_caps.color_modes,
            vec![ColorMode::Auto, ColorMode::Color, ColorMode::Monochrome]
        );

        // Never fabricates capabilities on empty or unrecognized output.
        let empty = parse_lpoptions_list("malformed line\n: missing key\n");
        assert!(empty.media.is_empty());
        assert!(empty.color_modes.is_empty());
        assert!(empty.sides.is_empty());
        assert!(empty.options.is_empty());

        // IPP keys take precedence when both PPD and IPP keys appear.
        let mixed = "\
ColorModel/Color Mode: *RGB Gray
print-color-mode/Color Mode: color *monochrome auto
Duplex/2-Sided: *None DuplexTumble
sides/2-Sided: one-sided *two-sided-long-edge
";
        let mixed_caps = parse_lpoptions_list(mixed);
        assert_eq!(mixed_caps.default_color_mode, Some(ColorMode::Monochrome));
        assert_eq!(
            mixed_caps.color_modes,
            vec![ColorMode::Monochrome, ColorMode::Color, ColorMode::Auto]
        );
        assert_eq!(mixed_caps.default_sides, Some(DuplexMode::TwoSidedLongEdge));
        assert_eq!(
            mixed_caps.sides,
            vec![DuplexMode::TwoSidedLongEdge, DuplexMode::OneSided]
        );
    }

    #[test]
    fn parses_lp_job_id_and_validates_lpoptions_argv() {
        assert_eq!(
            parse_lp_job_id("request id is Office_Laser-42 (1 file(s))\n").as_deref(),
            Some("Office_Laser-42")
        );
        assert_eq!(parse_lp_job_id("request id is -evil-1 (1 file(s))"), None);
        assert_eq!(parse_lp_job_id("unexpected output"), None);
        assert_eq!(parse_lp_job_id("日本語テスト"), None);

        assert_eq!(
            build_lpoptions_list_args("Office_Laser").unwrap(),
            vec!["-p", "Office_Laser", "-l"]
        );
        assert!(build_lpoptions_list_args("-evil").is_err());

        assert_eq!(
            build_set_default_printer_args("Office_Laser").unwrap(),
            vec!["-d", "Office_Laser"]
        );
        assert!(build_set_default_printer_args("bad;name").is_err());
    }
}
