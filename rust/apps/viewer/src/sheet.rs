//! Native read-only spreadsheet grid data for xlsx, ods and csv/tsv.
//!
//! The document engine renders spreadsheets as printed pages; this module
//! parses the workbook cells directly for a spreadsheet-style grid view.

use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct SheetData {
    pub name: String,
    pub cells: BTreeMap<(usize, usize), String>,
    pub max_row: usize,
    pub max_col: usize,
}

impl SheetData {
    fn put(&mut self, row: usize, col: usize, value: String) {
        if value.is_empty() || row > 10000 || col > 500 {
            return;
        }
        self.max_row = self.max_row.max(row);
        self.max_col = self.max_col.max(col);
        self.cells.insert((row, col), value);
    }

    pub fn get(&self, row: usize, col: usize) -> Option<&str> {
        self.cells.get(&(row, col)).map(String::as_str)
    }
}

fn local_name(name: &[u8]) -> String {
    let text = String::from_utf8_lossy(name);
    text.rsplit(':').next().unwrap_or("").to_string()
}

fn attr_value(event: &quick_xml::events::BytesStart, wanted: &str) -> Option<String> {
    for attr in event.attributes().flatten() {
        let key = local_name(attr.key.as_ref());
        if key == wanted {
            return String::from_utf8(attr.value.to_vec()).ok();
        }
    }
    None
}

fn decode_numeric_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&' && i + 2 < chars.len() && chars[i + 1] == '#' {
            let mut j = i + 2;
            let hex = chars.get(j) == Some(&'x') || chars.get(j) == Some(&'X');
            if hex {
                j += 1;
            }
            let start = j;
            while j < chars.len() && (if hex { chars[j].is_ascii_hexdigit() } else { chars[j].is_ascii_digit() }) {
                j += 1;
            }
            if j > start && chars.get(j) == Some(&';') {
                let raw: String = chars[start..j].iter().collect();
                if let Ok(code) = u32::from_str_radix(&raw, if hex { 16 } else { 10 }) {
                    if let Some(ch) = char::from_u32(code) {
                        out.push(ch);
                        i = j + 1;
                        continue;
                    }
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn text_content(raw: &str) -> String {
    let decoded = decode_numeric_entities(raw);
    if let Ok(unescaped) = quick_xml::escape::unescape(&decoded) {
        unescaped.into_owned()
    } else {
        decoded
    }
}

fn column_index(reference: &str) -> Option<usize> {
    let mut col = 0usize;
    let mut any = false;
    for ch in reference.chars() {
        if ch.is_ascii_alphabetic() {
            any = true;
            col = col * 26 + (ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
        } else {
            break;
        }
    }
    if any { Some(col.saturating_sub(1)) } else { None }
}

fn row_index(reference: &str) -> Option<usize> {
    let digits: String = reference.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<usize>().ok().map(|r| r.saturating_sub(1))
}

fn read_zip_entry(archive: &mut zip::ZipArchive<fs::File>, name: &str) -> Option<String> {
    let mut file = archive.by_name(name).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    Some(text)
}

fn parse_shared_strings(xml: &str) -> Vec<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut items = Vec::new();
    let mut current = String::new();
    let mut in_si = false;
    let mut in_t = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                let name = local_name(event.name().as_ref());
                if name == "si" {
                    in_si = true;
                    current.clear();
                } else if in_si && name == "t" {
                    in_t = true;
                }
            }
            Ok(Event::Empty(event)) => {
                let name = local_name(event.name().as_ref());
                if in_si && name == "t" {
                    in_t = false;
                }
            }
            Ok(Event::Text(event)) => {
                if in_t {
                    current.push_str(&text_content(&String::from_utf8_lossy(&event)));
                }
            }
            Ok(Event::End(event)) => {
                let name = local_name(event.name().as_ref());
                if name == "t" {
                    in_t = false;
                } else if name == "si" {
                    items.push(std::mem::take(&mut current));
                    in_si = false;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    items
}

struct CellState {
    row: usize,
    col: usize,
    kind: String,
    value: String,
    inline_text: bool,
}

fn parse_xlsx_sheet(xml: &str, shared: &[String]) -> SheetData {
    let mut sheet = SheetData::default();
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut cell: Option<CellState> = None;
    let mut in_value = false;
    let mut in_inline = false;
    let mut in_text = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                let name = local_name(event.name().as_ref());
                match name.as_str() {
                    "c" => {
                        let reference = attr_value(&event, "r").unwrap_or_default();
                        let row = row_index(&reference).unwrap_or(0);
                        let col = column_index(&reference).unwrap_or(0);
                        let kind = attr_value(&event, "t").unwrap_or_default();
                        cell = Some(CellState {
                            row,
                            col,
                            kind,
                            value: String::new(),
                            inline_text: false,
                        });
                        in_value = false;
                        in_inline = false;
                        in_text = false;
                    }
                    "v" if cell.is_some() => in_value = true,
                    "is" if cell.is_some() => in_inline = true,
                    "t" if in_inline => in_text = true,
                    _ => {}
                }
            }
            Ok(Event::Empty(event)) => {
                let name = local_name(event.name().as_ref());
                if name == "c" {
                    let reference = attr_value(&event, "r").unwrap_or_default();
                    if let (Some(row), Some(col)) = (row_index(&reference), column_index(&reference)) {
                        sheet.put(row, col, String::new());
                    }
                }
            }
            Ok(Event::GeneralRef(event)) => {
                if let Some(state) = cell.as_mut() {
                    if in_value || (in_inline && in_text) {
                        if let Ok(Some(ch)) = event.resolve_char_ref() {
                            state.value.push(ch);
                        } else if let Ok(name) = event.decode() {
                            match name.as_ref() {
                                "amp" => state.value.push('&'),
                                "lt" => state.value.push('<'),
                                "gt" => state.value.push('>'),
                                "quot" => state.value.push('"'),
                                "apos" => state.value.push('\''),
                                _ => {}
                            }
                        }
                    }
                }
            }
            Ok(Event::Text(event)) => {
                if let Some(state) = cell.as_mut() {
                    if in_value || (in_inline && in_text) {
                        state.value.push_str(&text_content(&String::from_utf8_lossy(&event)));
                    }
                    if in_inline && in_text && !state.inline_text {
                        state.inline_text = true;
                    }
                }
            }
            Ok(Event::End(event)) => {
                let name = local_name(event.name().as_ref());
                match name.as_str() {
                    "v" => in_value = false,
                    "t" => in_text = false,
                    "is" => {
                        in_inline = false;
                        in_text = false;
                    }
                    "c" => {
                        if let Some(state) = cell.take() {
                            let value = match state.kind.as_str() {
                                "s" => state
                                    .value
                                    .trim()
                                    .parse::<usize>()
                                    .ok()
                                    .and_then(|idx| shared.get(idx).cloned())
                                    .unwrap_or_default(),
                                "b" => {
                                    if state.value.trim() == "1" { "TRUE".into() } else { "FALSE".into() }
                                }
                                _ => state.value.trim_end().to_string(),
                            };
                            sheet.put(state.row, state.col, value);
                        }
                        in_value = false;
                        in_inline = false;
                        in_text = false;
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    sheet
}

fn parse_xlsx(path: &Path) -> Result<Vec<SheetData>, String> {
    let file = fs::File::open(path).map_err(|e| format!("This spreadsheet cannot be read: {e}"))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("This spreadsheet cannot be read: {e}"))?;
    let workbook = read_zip_entry(&mut archive, "xl/workbook.xml")
        .ok_or_else(|| "This workbook has no workbook.xml.".to_string())?;
    let rels = read_zip_entry(&mut archive, "xl/_rels/workbook.xml.rels").unwrap_or_default();
    let shared = read_zip_entry(&mut archive, "xl/sharedStrings.xml")
        .map(|xml| parse_shared_strings(&xml))
        .unwrap_or_default();

    let mut targets: BTreeMap<String, String> = BTreeMap::new();
    {
        let mut reader = Reader::from_str(&rels);
        loop {
            match reader.read_event() {
                Ok(Event::Start(event)) | Ok(Event::Empty(event)) => {
                    if local_name(event.name().as_ref()) == "Relationship" {
                        if let (Some(id), Some(target)) =
                            (attr_value(&event, "Id"), attr_value(&event, "Target"))
                        {
                            let target = target.trim_start_matches('/');
                            let target = if target.starts_with("xl/") {
                                target.to_string()
                            } else {
                                format!("xl/{target}")
                            };
                            targets.insert(id, target);
                        }
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
    }
    let mut sheet_refs: Vec<(String, String)> = Vec::new();
    {
        let mut reader = Reader::from_str(&workbook);
        loop {
            match reader.read_event() {
                Ok(Event::Start(event)) | Ok(Event::Empty(event)) => {
                    if local_name(event.name().as_ref()) == "sheet" {
                        let name = attr_value(&event, "name").unwrap_or_else(|| "Sheet".into());
                        let id = attr_value(&event, "id").unwrap_or_default();
                        sheet_refs.push((name, id));
                    }
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
    }
    let mut sheets = Vec::new();
    for (index, (name, id)) in sheet_refs.into_iter().enumerate() {
        let target = targets.get(&id).cloned().unwrap_or_else(|| {
            format!("xl/worksheets/sheet{}.xml", index + 1)
        });
        if let Some(xml) = read_zip_entry(&mut archive, &target) {
            let mut sheet = parse_xlsx_sheet(&xml, &shared);
            sheet.name = name;
            sheets.push(sheet);
        }
    }
    if sheets.is_empty() {
        return Err("The workbook has no visible sheets.".into());
    }
    Ok(sheets)
}

fn parse_ods(path: &Path) -> Result<Vec<SheetData>, String> {
    let file = fs::File::open(path).map_err(|e| format!("This spreadsheet cannot be read: {e}"))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| format!("This spreadsheet cannot be read: {e}"))?;
    let xml = read_zip_entry(&mut archive, "content.xml")
        .ok_or_else(|| "This spreadsheet has no content.xml.".to_string())?;
    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(false);
    let mut sheets: Vec<SheetData> = Vec::new();
    let mut sheet: Option<SheetData> = None;
    let mut row = 0usize;
    let mut col = 0usize;
    let mut cell: Option<(String, String)> = None;
    let mut in_p = false;
    let mut in_cell = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(event)) => {
                let name = local_name(event.name().as_ref());
                match name.as_str() {
                    "table" => {
                        let n = attr_value(&event, "name").unwrap_or_else(|| {
                            format!("Sheet {}", sheets.len() + 1)
                        });
                        sheet = Some(SheetData { name: n, ..Default::default() });
                        row = 0;
                    }
                    "table-row" => {
                        col = 0;
                    }
                    "table-cell" | "covered-table-cell" => {
                        let value = attr_value(&event, "value")
                            .or_else(|| attr_value(&event, "string-value"))
                            .unwrap_or_default();
                        cell = Some((value, String::new()));
                        in_cell = true;
                        in_p = false;
                    }
                    "p" if in_cell => in_p = true,
                    _ => {}
                }
            }
            Ok(Event::Empty(event)) => {
                let name = local_name(event.name().as_ref());
                if name == "table-cell" && in_cell == false {
                    // Empty cell without content is simply skipped.
                }
            }
            Ok(Event::Text(event)) => {
                if in_p {
                    if let Some((_, text)) = cell.as_mut() {
                        text.push_str(&text_content(&String::from_utf8_lossy(&event)));
                    }
                }
            }
            Ok(Event::End(event)) => {
                let name = local_name(event.name().as_ref());
                match name.as_str() {
                    "p" => in_p = false,
                    "table-cell" | "covered-table-cell" => {
                        if let Some((value, text)) = cell.take() {
                            let value = if !value.is_empty() {
                                value
                            } else {
                                text.trim().to_string()
                            };
                            if let Some(s) = sheet.as_mut() {
                                s.put(row, col, value);
                            }
                        }
                        in_cell = false;
                        in_p = false;
                        col += 1;
                    }
                    "table-row" => {
                        row += 1;
                        col = 0;
                    }
                    "table" => {
                        if let Some(s) = sheet.take() {
                            sheets.push(s);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    if sheets.is_empty() {
        return Err("The workbook has no visible sheets.".into());
    }
    Ok(sheets)
}

fn parse_csv(path: &Path) -> Result<Vec<SheetData>, String> {
    let table = crate::content::load_csv(path)?;
    let mut sheet = SheetData { name: "Sheet 1".into(), ..Default::default() };
    let mut row = 0usize;
    if !table.headers.is_empty() {
        for (col, header) in table.headers.iter().enumerate() {
            sheet.put(row, col, header.clone());
        }
        row += 1;
    }
    for values in &table.rows {
        for (col, value) in values.iter().enumerate() {
            sheet.put(row, col, value.clone());
        }
        row += 1;
    }
    Ok(vec![sheet])
}

pub fn load(path: &Path, kind: crate::document::DocumentKind) -> Result<Vec<SheetData>, String> {
    if kind == crate::document::DocumentKind::Csv {
        return parse_csv(path);
    }
    let extension = path
        .extension()
        .and_then(|v| v.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match extension.as_str() {
        "xlsx" | "xlsm" => parse_xlsx(path),
        "ods" => parse_ods(path),
        _ => Err("This spreadsheet format is not supported.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_inline_umlaut_entities() {
        let xml = r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>M&#228;rz</t></is></c></row></sheetData></worksheet>"#;
        let sheet = parse_xlsx_sheet(xml, &[]);
        assert_eq!(sheet.get(0, 0), Some("März"), "got {:?}", sheet.get(0, 0));
        assert_eq!(text_content("M&#228;rz"), "März");
    }
}
