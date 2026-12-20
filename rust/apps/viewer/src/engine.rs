//! Client for the Rust document engine daemon (`finn-doc-engine`).
//!
//! One process serves one document over a JSON-lines Unix socket. The viewer
//! spawns the existing engine (PdfCraft, WordCraft, DeckCraft, craft-xlsx,
//! craft-ods) and never links engine code directly.

use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

static SOCKET_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct PageSize {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct OpenResult {
    pub ok: bool,
    pub kind: String,
    pub pages: Vec<PageSize>,
    pub doc: Value,
    pub warnings: Vec<String>,
    pub error: String,
    pub code: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct RenderResult {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct TextBox {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone)]
pub struct TextResult {
    pub text: String,
    pub boxes: Vec<TextBox>,
}

pub struct EngineClient {
    child: Option<Child>,
    writer: Option<UnixStream>,
    reader: Option<BufReader<UnixStream>>,
    socket_path: PathBuf,
    cache_dir: PathBuf,
    binary: PathBuf,
    pub open_path: String,
    pub kind: String,
    pub pages: Vec<PageSize>,
    pub doc: Value,
    pub warnings: Vec<String>,
}

impl EngineClient {
    pub fn binary_path() -> PathBuf {
        if let Ok(path) = std::env::var("FINN_DOC_ENGINE") {
            if !path.trim().is_empty() {
                return PathBuf::from(path);
            }
        }
        PathBuf::from("/usr/local/bin/finn-doc-engine")
    }

    pub fn new() -> Self {
        Self {
            child: None,
            writer: None,
            reader: None,
            socket_path: PathBuf::new(),
            cache_dir: PathBuf::new(),
            binary: Self::binary_path(),
            open_path: String::new(),
            kind: String::new(),
            pages: Vec::new(),
            doc: Value::Null,
            warnings: Vec::new(),
        }
    }

    pub fn running(&self) -> bool {
        self.writer.is_some() && self.reader.is_some()
    }

    pub fn start(&mut self) -> Result<(), String> {
        if self.running() {
            return Ok(());
        }
        if !self.binary.is_file() {
            return Err(format!(
                "The document engine is not installed ({}).",
                self.binary.display()
            ));
        }
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = runtime.join("finn");
        let _ = fs::create_dir_all(&dir);
        let counter = SOCKET_COUNTER.fetch_add(1, Ordering::Relaxed);
        self.socket_path = dir.join(format!(
            "rust-viewer-{}-{}.sock",
            std::process::id(),
            counter
        ));
        let _ = fs::remove_file(&self.socket_path);
        self.cache_dir = dir.join(format!(
            "rust-viewer-cache-{}-{}",
            std::process::id(),
            counter
        ));
        let _ = fs::create_dir_all(&self.cache_dir);

        let mut command = Command::new(&self.binary);
        command
            .arg("--socket")
            .arg(&self.socket_path)
            .arg("--cache-dir")
            .arg(&self.cache_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let child = command
            .spawn()
            .map_err(|e| format!("The document engine could not start: {e}"))?;
        self.child = Some(child);

        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match UnixStream::connect(&self.socket_path) {
                Ok(stream) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
                    let reader_stream = stream
                        .try_clone()
                        .map_err(|e| format!("Socket setup failed: {e}"))?;
                    self.writer = Some(stream);
                    self.reader = Some(BufReader::new(reader_stream));
                    return Ok(());
                }
                Err(_) if Instant::now() < deadline => thread::sleep(Duration::from_millis(25)),
                Err(e) => {
                    self.stop();
                    return Err(format!("The document engine did not answer: {e}"));
                }
            }
        }
    }

    fn call(&mut self, request: Value) -> Value {
        if !self.running() {
            if let Err(error) = self.start() {
                return json!({"ok": false, "code": "engine_unavailable", "error": error});
            }
        }
        let Some(writer) = self.writer.as_mut() else {
            return json!({"ok": false, "code": "engine_unavailable", "error": "The document engine is not connected."});
        };
        let mut line = request.to_string();
        line.push('\n');
        if let Err(error) = writer.write_all(line.as_bytes()).and_then(|_| writer.flush()) {
            return json!({"ok": false, "code": "engine_closed", "error": format!("The document engine connection failed: {error}")});
        }
        let Some(reader) = self.reader.as_mut() else {
            return json!({"ok": false, "code": "engine_closed", "error": "The document engine connection failed."});
        };
        let mut answer = String::new();
        match reader.read_line(&mut answer) {
            Ok(0) => json!({"ok": false, "code": "engine_closed", "error": "The document engine closed the connection."}),
            Ok(_) => match serde_json::from_str::<Value>(&answer) {
                Ok(value) => value,
                Err(error) => json!({"ok": false, "code": "bad_response", "error": format!("The document engine sent an invalid answer: {error}")}),
            },
            Err(error) => json!({"ok": false, "code": "timeout", "error": format!("The document engine did not answer: {error}")}),
        }
    }

    pub fn open(&mut self, path: &str, kind: &str, password: Option<&str>) -> OpenResult {
        let mut request = json!({"cmd": "open", "path": path, "kind": kind});
        if let Some(password) = password {
            if !password.is_empty() {
                request["password"] = Value::String(password.to_string());
            }
        }
        let response = self.call(request);
        if !response["ok"].as_bool().unwrap_or(false) {
            return OpenResult {
                ok: false,
                kind: String::new(),
                pages: Vec::new(),
                doc: Value::Null,
                warnings: Vec::new(),
                error: error_text(&response),
                code: response["code"].as_str().unwrap_or("").to_string(),
            };
        }
        let pages: Vec<PageSize> = response["pages"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| PageSize {
                        width: item["width"].as_f64().unwrap_or(612.0),
                        height: item["height"].as_f64().unwrap_or(792.0),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let warnings = string_list(&response["warnings"]);
        self.open_path = path.to_string();
        self.kind = response["kind"].as_str().unwrap_or(kind).to_string();
        self.pages = pages.clone();
        self.doc = response["doc"].clone();
        self.warnings = warnings.clone();
        OpenResult {
            ok: true,
            kind: self.kind.clone(),
            pages,
            doc: self.doc.clone(),
            warnings,
            error: String::new(),
            code: String::new(),
        }
    }

    pub fn render(&mut self, page: usize, scale: f64) -> Result<RenderResult, String> {
        let response = self.call(json!({"cmd": "render", "page": page, "scale": scale}));
        if !response["ok"].as_bool().unwrap_or(false) {
            return Err(error_text(&response));
        }
        let path = response["path"].as_str().unwrap_or("");
        if path.is_empty() {
            return Err("The document engine returned no page image.".into());
        }
        Ok(RenderResult {
            path: PathBuf::from(path),
            width: response["width"].as_u64().unwrap_or(0) as u32,
            height: response["height"].as_u64().unwrap_or(0) as u32,
            warnings: string_list(&response["warnings"]),
        })
    }

    pub fn text(&mut self, page: usize) -> Result<TextResult, String> {
        let response = self.call(json!({"cmd": "text", "page": page}));
        if !response["ok"].as_bool().unwrap_or(false) {
            return Err(error_text(&response));
        }
        let boxes = response["boxes"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| TextBox {
                        text: item["text"].as_str().unwrap_or("").to_string(),
                        x: item["x"].as_f64().unwrap_or(0.0),
                        y: item["y"].as_f64().unwrap_or(0.0),
                        w: item["w"].as_f64().unwrap_or(0.0),
                        h: item["h"].as_f64().unwrap_or(0.0),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(TextResult {
            text: response["text"].as_str().unwrap_or("").to_string(),
            boxes,
        })
    }

    pub fn tool(&mut self, name: &str, args: Value) -> Result<Value, String> {
        let response = self.call(json!({"cmd": "tool", "name": name, "args": args}));
        if !response["ok"].as_bool().unwrap_or(false) {
            return Err(error_text(&response));
        }
        Ok(response["result"].clone())
    }

    pub fn info(&mut self) -> Result<Value, String> {
        let result = self.tool("doc.info", json!({}))?;
        if let Some(pages) = result["pages"].as_array() {
            if !pages.is_empty() {
                self.pages = pages
                    .iter()
                    .map(|item| PageSize {
                        width: item["width"].as_f64().unwrap_or(612.0),
                        height: item["height"].as_f64().unwrap_or(792.0),
                    })
                    .collect();
            }
        }
        if let Some(doc) = result["document"].as_object() {
            for (key, value) in doc {
                self.doc[key] = value.clone();
            }
        }
        Ok(result)
    }

    pub fn save(&mut self, path: &str, same_file: bool) -> Result<Value, String> {
        let mut request = json!({"cmd": "save"});
        if !path.is_empty() {
            request["path"] = Value::String(path.to_string());
        }
        if same_file {
            request["same_file"] = Value::Bool(true);
        }
        let response = self.call(request);
        if !response["ok"].as_bool().unwrap_or(false) {
            return Err(error_text(&response));
        }
        self.open_path = path.to_string();
        Ok(response["result"].clone())
    }

    pub fn undo(&mut self) -> Result<Value, String> {
        let response = self.call(json!({"cmd": "undo"}));
        if !response["ok"].as_bool().unwrap_or(false) {
            return Err(error_text(&response));
        }
        Ok(response["result"].clone())
    }

    pub fn redo(&mut self) -> Result<Value, String> {
        let response = self.call(json!({"cmd": "redo"}));
        if !response["ok"].as_bool().unwrap_or(false) {
            return Err(error_text(&response));
        }
        Ok(response["result"].clone())
    }

    pub fn close_document(&mut self) {
        if self.running() {
            let _ = self.call(json!({"cmd": "close"}));
        }
        self.stop();
    }

    pub fn stop(&mut self) {
        self.writer = None;
        self.reader = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if !self.socket_path.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.socket_path);
        }
        if !self.cache_dir.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.cache_dir);
        }
        self.open_path.clear();
        self.kind.clear();
        self.pages.clear();
        self.doc = Value::Null;
        self.warnings.clear();
    }
}

impl Drop for EngineClient {
    fn drop(&mut self) {
        self.close_document();
    }
}

pub fn error_text(response: &Value) -> String {
    let text = response["error"].as_str().unwrap_or("").trim();
    if !text.is_empty() {
        return text.trim_end_matches('.').to_string() + ".";
    }
    match response["code"].as_str().unwrap_or("") {
        "password_required" => "This PDF requires a password.".into(),
        "not_found" => "This file cannot be opened.".into(),
        "unsupported" | "unsupported_format" => "This file type is not supported by the document engine.".into(),
        "read_only" => "This document is read-only.".into(),
        "timeout" => "The document engine did not answer in time.".into(),
        _ => "The document engine refused the request.".into(),
    }
}

pub fn string_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub fn as_bool_dirty(result: &Value) -> bool {
    if let Some(value) = result["dirty"].as_bool() {
        return value;
    }
    if let Some(value) = result["document"]["dirty"].as_bool() {
        return value;
    }
    false
}

pub fn undo_label(result: &Value) -> Option<String> {
    result["undo"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            result["document"]["undo"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
}

pub fn redo_label(result: &Value) -> Option<String> {
    result["redo"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            result["document"]["redo"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn engine_roundtrip_when_configured() {
        let Ok(sample) = std::env::var("FINN_TEST_PDF") else {
            return;
        };
        let binary = EngineClient::binary_path();
        if !binary.is_file() {
            return;
        }
        let mut client = EngineClient::new();
        let opened = client.open(&sample, "pdf", None);
        assert!(opened.ok, "open failed: {}", opened.error);
        assert!(opened.pages.len() >= 1);
        let rendered = client.render(0, 0.5).expect("render");
        assert!(rendered.path.is_file());
        assert!(rendered.width > 0);
        let text = client.text(0).expect("text");
        let info = client.info().expect("info");
        assert!(info["pages"].as_array().map(|p| !p.is_empty()).unwrap_or(false));
        let before = stream::hash_file(&sample);
        client
            .tool(
                "annot.add",
                json!({
                    "page": 1,
                    "author": "Finn Viewer",
                    "type": "highlight",
                    "quads": [[72.0, 84.0, 220.0, 84.0, 220.0, 100.0, 72.0, 100.0]],
                    "color": "#FFD100"
                }),
            )
            .expect("highlight");
        client
            .tool("page.rotate", json!({"pages": [1], "degrees": 90}))
            .expect("rotate");
        let undone = client.undo().expect("undo");
        assert!(undone.is_object());
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let target = std::env::temp_dir().join(format!("finn-rust-engine-{nanos}.pdf"));
        client.save(&target.to_string_lossy(), false).expect("save");
        assert!(target.is_file());
        assert_eq!(before, stream::hash_file(&sample), "source PDF must not change");
        client.close_document();
        let _ = fs::remove_file(&target);
        let _ = text;
    }

    mod stream {
        pub fn hash_file(path: &str) -> u64 {
            let bytes = std::fs::read(path).unwrap_or_default();
            let mut hash = 1469598103934665603u64;
            for byte in bytes {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(1099511628211);
            }
            hash
        }
    }
}
