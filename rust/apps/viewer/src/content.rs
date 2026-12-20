//! Rust-native readers for text, Markdown, HTML, CSV/TSV, and EPUB.
//! Limits mirror the Qt viewer: no editing and bounded input sizes.

use quick_xml::events::Event;
use quick_xml::Reader;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

pub const MAX_TEXT_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_CSV_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_CSV_ROWS: usize = 200_000;
pub const MAX_CSV_COLS: usize = 1_024;

#[derive(Debug, Clone)]
pub struct CsvTable {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub truncated: bool,
}

#[derive(Debug, Clone)]
pub struct Chapter {
    pub title: String,
    pub text: String,
}

pub fn read_text_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > MAX_TEXT_BYTES {
        return Err("This file is larger than 64 MiB.".into());
    }
    Ok(decode_text(&bytes))
}

pub fn decode_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        if let Ok(text) = String::from_utf16(&units) {
            return text;
        }
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        if let Ok(text) = String::from_utf16(&units) {
            return text;
        }
    }
    match String::from_utf8(bytes.to_vec()) {
        Ok(text) => text,
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

pub fn markdown_to_text(source: &str) -> String {
    let mut out = String::new();
    let mut in_code = false;
    for line in source.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let mut text = line.to_string();
        if let Some(rest) = text.strip_prefix("###### ") {
            text = rest.to_string();
        } else if let Some(rest) = text.strip_prefix("##### ") {
            text = rest.to_string();
        } else if let Some(rest) = text.strip_prefix("#### ") {
            text = rest.to_string();
        } else if let Some(rest) = text.strip_prefix("### ") {
            text = rest.to_string();
        } else if let Some(rest) = text.strip_prefix("## ") {
            text = rest.to_string();
        } else if let Some(rest) = text.strip_prefix("# ") {
            text = rest.to_string();
            text = text.to_uppercase();
        } else if let Some(rest) = text.strip_prefix("> ") {
            text = format!("    {rest}");
        }
        text = text.replace("**", "").replace("__", "").replace('`', "");
        out.push_str(&text);
        out.push('\n');
    }
    out.trim_end().to_string()
}

pub fn html_to_text(source: &str) -> String {
    let mut reader = Reader::from_str(source);
    let mut out = String::new();
    let mut skip = 0usize;
    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                let name = String::from_utf8_lossy(event.name().as_ref()).to_ascii_lowercase();
                if matches!(name.as_str(), "script" | "style") {
                    skip += 1;
                }
                if matches!(name.as_str(), "p" | "div" | "br" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                    out.push('\n');
                }
            }
            Ok(Event::End(event)) => {
                let name = String::from_utf8_lossy(event.name().as_ref()).to_ascii_lowercase();
                if matches!(name.as_str(), "script" | "style") {
                    skip = skip.saturating_sub(1);
                }
                if matches!(name.as_str(), "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                    out.push('\n');
                }
            }
            Ok(Event::Text(event)) if skip == 0 => {
                if let Ok(text) = event.decode() {
                    if let Ok(unescaped) = quick_xml::escape::unescape(&text) {
                        out.push_str(&unescaped);
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let mut cleaned = String::new();
    let mut blank = 0;
    for line in out.lines() {
        let trimmed = line.trim_end();
        if trimmed.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
            cleaned.push('\n');
        } else {
            blank = 0;
            cleaned.push_str(trimmed);
            cleaned.push('\n');
        }
    }
    cleaned.trim().to_string()
}

pub fn parse_csv(source: &str, delimiter: char) -> CsvTable {
    let mut records: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = source.chars().peekable();
    let mut truncated = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else if ch == '"' && field.is_empty() {
            in_quotes = true;
        } else if ch == delimiter {
            if row.len() < MAX_CSV_COLS {
                row.push(std::mem::take(&mut field));
            } else {
                truncated = true;
                field.clear();
            }
        } else if ch == '\n' || ch == '\r' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if row.len() < MAX_CSV_COLS {
                row.push(std::mem::take(&mut field));
            } else {
                truncated = true;
                field.clear();
            }
            if !(row.len() == 1 && row[0].is_empty()) {
                records.push(std::mem::take(&mut row));
                if records.len() >= MAX_CSV_ROWS {
                    truncated = true;
                    break;
                }
            }
        } else {
            field.push(ch);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        records.push(row);
    }
    let mut headers = if records.is_empty() {
        Vec::new()
    } else {
        records.remove(0)
    };
    if headers.is_empty() {
        headers.push("A".into());
    }
    let width = headers.len().min(MAX_CSV_COLS);
    let rows = records
        .into_iter()
        .map(|mut row| {
            if row.len() > width {
                truncated = true;
                row.truncate(width);
            }
            while row.len() < width {
                row.push(String::new());
            }
            row
        })
        .collect();
    CsvTable {
        headers,
        rows,
        truncated,
    }
}

pub fn load_csv(path: &Path) -> Result<CsvTable, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() as usize > MAX_CSV_BYTES {
        return Err("This table is larger than 128 MiB.".into());
    }
    let text = read_text_file(path)?;
    let delimiter = if path
        .extension()
        .and_then(|v| v.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("tsv"))
        .unwrap_or(false)
    {
        '\t'
    } else {
        ','
    };
    Ok(parse_csv(&text, delimiter))
}

pub fn load_epub(path: &Path) -> Result<Vec<Chapter>, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("This EPUB cannot be read: {e}"))?;
    let mut order: Vec<(String, String)> = Vec::new();

    let opf_path = archive
        .by_name("META-INF/container.xml")
        .ok()
        .and_then(|mut file| {
            let mut xml = String::new();
            file.read_to_string(&mut xml).ok()?;
            rootfile_path(&xml)
        });

    if let Some(opf_path) = opf_path {
        if let Ok(mut opf_file) = archive.by_name(&opf_path) {
            let mut xml = String::new();
            if opf_file.read_to_string(&mut xml).is_ok() {
                let base = Path::new(&opf_path)
                    .parent()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();
                order = epub_spine(&xml, &base);
            }
        }
    }

    if order.is_empty() {
        let mut names: Vec<String> = (0..archive.len())
            .filter_map(|index| archive.by_index(index).ok().and_then(|file| file.name().ok().map(|name| name.to_string())))
            .filter(|name| {
                let lower = name.to_ascii_lowercase();
                (lower.ends_with(".xhtml") || lower.ends_with(".html") || lower.ends_with(".htm"))
                    && !lower.contains("nav.")
            })
            .collect();
        names.sort();
        for name in names {
            order.push((name.clone(), title_from_name(&name)));
        }
    }

    let mut chapters = Vec::new();
    for (name, title) in order {
        let Ok(mut file) = archive.by_name(&name) else {
            continue;
        };
        let mut xml = String::new();
        if file.read_to_string(&mut xml).is_err() {
            continue;
        }
        let text = html_to_text(&xml);
        if text.trim().is_empty() {
            continue;
        }
        let heading = first_heading(&xml).unwrap_or(title);
        chapters.push(Chapter {
            title: heading,
            text,
        });
    }
    if chapters.is_empty() {
        return Err("This EPUB contains no readable chapters.".into());
    }
    Ok(chapters)
}

fn rootfile_path(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Empty(event)) | Ok(Event::Start(event)) => {
                if String::from_utf8_lossy(event.name().as_ref()).eq_ignore_ascii_case("rootfile") {
                    for attr in event.attributes().flatten() {
                        if String::from_utf8_lossy(attr.key.as_ref())
                            .eq_ignore_ascii_case("full-path")
                        {
                            return Some(String::from_utf8_lossy(&attr.value).to_string());
                        }
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    None
}

fn epub_spine(opf: &str, base: &str) -> Vec<(String, String)> {
    let mut manifest: Vec<(String, String)> = Vec::new();
    let mut spine: Vec<String> = Vec::new();
    let mut reader = Reader::from_str(opf);
    loop {
        match reader.read_event() {
            Ok(Event::Empty(event)) | Ok(Event::Start(event)) => {
                let name = String::from_utf8_lossy(event.name().as_ref()).to_ascii_lowercase();
                if name == "item" {
                    let mut id = String::new();
                    let mut href = String::new();
                    for attr in event.attributes().flatten() {
                        let key = String::from_utf8_lossy(attr.key.as_ref()).to_ascii_lowercase();
                        let value = String::from_utf8_lossy(&attr.value).to_string();
                        if key == "id" {
                            id = value;
                        } else if key == "href" {
                            href = value;
                        }
                    }
                    if !id.is_empty() && !href.is_empty() {
                        manifest.push((id, href));
                    }
                } else if name == "itemref" {
                    for attr in event.attributes().flatten() {
                        if String::from_utf8_lossy(attr.key.as_ref()).eq_ignore_ascii_case("idref") {
                            spine.push(String::from_utf8_lossy(&attr.value).to_string());
                        }
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let mut result = Vec::new();
    for id in spine {
        if let Some((_, href)) = manifest.iter().find(|(item_id, _)| item_id == &id) {
            let path = if base.is_empty() {
                href.clone()
            } else {
                format!("{}/{}", base.trim_end_matches('/'), href)
            };
            result.push((path, title_from_name(href)));
        }
    }
    result
}

fn title_from_name(name: &str) -> String {
    Path::new(name)
        .file_stem()
        .map(|stem| stem.to_string_lossy().replace(['_', '-'], " "))
        .unwrap_or_else(|| "Chapter".into())
}

fn first_heading(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    let mut in_heading = false;
    let mut text = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                let name = String::from_utf8_lossy(event.name().as_ref()).to_ascii_lowercase();
                if matches!(name.as_str(), "h1" | "h2" | "h3") {
                    in_heading = true;
                }
            }
            Ok(Event::End(event)) => {
                let name = String::from_utf8_lossy(event.name().as_ref()).to_ascii_lowercase();
                if in_heading && matches!(name.as_str(), "h1" | "h2" | "h3") {
                    let cleaned = text.trim().to_string();
                    if !cleaned.is_empty() {
                        return Some(cleaned);
                    }
                    in_heading = false;
                }
            }
            Ok(Event::Text(event)) if in_heading => {
                if let Ok(value) = event.decode() {
                    if let Ok(unescaped) = quick_xml::escape::unescape(&value) {
                        text.push_str(&unescaped);
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_handles_quotes_and_delimiter() {
        let table = parse_csv("name,note\nAda,\"hello, world\"\nLinus,\"say \"\"hi\"\"\"\n", ',');
        assert_eq!(table.headers, vec!["name", "note"]);
        assert_eq!(table.rows[0], vec!["Ada", "hello, world"]);
        assert_eq!(table.rows[1], vec!["Linus", "say \"hi\""]);
    }

    #[test]
    fn html_and_markdown_are_readable() {
        let html = html_to_text("<h1>Title</h1><script>x()</script><p>Hello <b>world</b></p>");
        assert!(html.contains("Title"));
        assert!(html.contains("Hello world"));
        assert!(!html.contains("x()"));
        let md = markdown_to_text("# Heading\n\n**bold** `code`\n");
        assert!(md.contains("HEADING"));
        assert!(md.contains("bold code"));
    }
}
