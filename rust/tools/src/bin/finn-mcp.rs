//! Pure-Rust JSON-RPC 2.0 stdio MCP server exposing:
//! - `system_snapshot`
//! - `desktop_state`
//! - `screenshot`
//! - `list_apps`
//! - `launch_app`
//! - `desktop_actions`
//!
//! Speaks `finn_desktop_v1` directly over the Wayland UNIX socket via
//! `finn_tools_rs::wayland_desktop` (zero C headers) and `finn-session-client`.

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use finn_tools_rs::wayland_desktop::{
    DesktopClient, DEFAULT_WAYLAND_PATH, OP_CAPTURE, OP_CHECK, OP_FOCUS, OP_KEY, OP_POINTER,
    OP_STATE,
};
use image::codecs::jpeg::JpegEncoder;
use image::{ColorType, ImageEncoder};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::thread;
use std::time::Duration;

fn text_content(s: impl Into<String>) -> Value {
    json!({ "type": "text", "text": s.into() })
}

fn tool_catalogue() -> Value {
    let width_schema = json!({ "type": "integer", "minimum": 320, "maximum": 8192 });
    let coord = json!({ "type": "integer", "minimum": 0, "maximum": 32767 });
    let str_schema = json!({ "type": "string", "minLength": 1, "maxLength": 512 });

    let choices = json!([
        {
            "type": "object",
            "properties": {
                "action": { "const": "pointer" },
                "x": coord,
                "y": coord,
                "button": { "enum": ["left", "right", "middle"] },
                "scroll": { "type": "integer", "minimum": -50, "maximum": 50 }
            },
            "required": ["action", "x", "y"],
            "additionalProperties": false
        },
        {
            "type": "object",
            "properties": {
                "action": { "const": "focus" },
                "id": { "type": "integer", "minimum": 1 }
            },
            "required": ["action", "id"],
            "additionalProperties": false
        },
        {
            "type": "object",
            "properties": {
                "action": { "const": "key" },
                "chord": str_schema
            },
            "required": ["action", "chord"],
            "additionalProperties": false
        },
        {
            "type": "object",
            "properties": {
                "action": { "const": "type" },
                "text": str_schema
            },
            "required": ["action", "text"],
            "additionalProperties": false
        },
        {
            "type": "object",
            "properties": {
                "action": { "const": "wait" },
                "ms": { "type": "integer", "minimum": 1, "maximum": 2000 }
            },
            "required": ["action", "ms"],
            "additionalProperties": false
        }
    ]);

    json!([
        {
            "name": "system_snapshot",
            "description": "Text-only workspace, window state, installed applications and available actions.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "desktop_state",
            "description": "Output dimensions and non-fullscreen windows with focus and bounds.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "screenshot",
            "description": "JPEG, maxWidth defaults to 1280. Scale image coordinates to output width and height before acting.",
            "inputSchema": {
                "type": "object",
                "properties": { "maxWidth": width_schema },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "list_apps",
            "description": "List installed app IDs and names.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "launch_app",
            "description": "Launch an installed app by ID. Startup is asynchronous.",
            "inputSchema": {
                "type": "object",
                "properties": { "id": str_schema },
                "required": ["id"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false }
        },
        {
            "name": "desktop_actions",
            "description": "Run ordered actions using output coordinates. Set screenshot true to see the result.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "steps": { "type": "array", "minItems": 1, "maxItems": 64, "items": { "oneOf": choices } },
                    "screenshot": { "type": "boolean" },
                    "maxWidth": width_schema
                },
                "required": ["steps"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false }
        }
    ])
}

fn encode_bgra_jpeg(bgra: &[u8], w: u32, h: u32, max_width: u32) -> Result<(Vec<u8>, u32, u32), String> {
    let target_w = w.min(max_width.max(1));
    let target_h = if target_w < w {
        ((h as u64 * target_w as u64) / w as u64).max(1) as u32
    } else {
        h
    };
    let mut rgb = Vec::with_capacity((target_w * target_h * 3) as usize);
    for ty in 0..target_h {
        let sy = ((ty as u64 * h as u64) / target_h as u64) as usize;
        for tx in 0..target_w {
            let sx = ((tx as u64 * w as u64) / target_w as u64) as usize;
            let idx = (sy * w as usize + sx) * 4;
            rgb.push(bgra[idx + 2]); // R
            rgb.push(bgra[idx + 1]); // G
            rgb.push(bgra[idx]); // B
        }
    }
    let mut jpeg = Vec::new();
    let enc = JpegEncoder::new_with_quality(&mut jpeg, 82);
    enc.write_image(&rgb, target_w, target_h, ColorType::Rgb8.into())
        .map_err(|e| format!("JPEG encode failed: {e}"))?;
    Ok((jpeg, target_w, target_h))
}

fn named_key_code(name: &str) -> Option<i32> {
    Some(match name {
        "escape" | "esc" => 1,
        "backspace" => 14,
        "tab" => 15,
        "enter" => 28,
        "space" => 57,
        "home" => 102,
        "up" => 103,
        "pageup" => 104,
        "left" => 105,
        "right" => 106,
        "end" => 107,
        "down" => 108,
        "pagedown" => 109,
        "insert" => 110,
        "delete" => 111,
        "f1" => 59,
        "f2" => 60,
        "f3" => 61,
        "f4" => 62,
        "f5" => 63,
        "f6" => 64,
        "f7" => 65,
        "f8" => 66,
        "f9" => 67,
        "f10" => 68,
        "f11" => 87,
        "f12" => 88,
        _ => return None,
    })
}

fn ascii_us_evdev(c: char) -> Option<(i32, i32)> {
    let (code, shift) = match c {
        'a' => (30, 0), 'b' => (48, 0), 'c' => (46, 0), 'd' => (32, 0), 'e' => (18, 0),
        'f' => (33, 0), 'g' => (34, 0), 'h' => (35, 0), 'i' => (23, 0), 'j' => (36, 0),
        'k' => (37, 0), 'l' => (38, 0), 'm' => (50, 0), 'n' => (49, 0), 'o' => (24, 0),
        'p' => (25, 0), 'q' => (16, 0), 'r' => (19, 0), 's' => (31, 0), 't' => (20, 0),
        'u' => (22, 0), 'v' => (47, 0), 'w' => (17, 0), 'x' => (45, 0), 'y' => (21, 0),
        'z' => (44, 0),
        'A'..='Z' => {
            let (base, _) = ascii_us_evdev(c.to_ascii_lowercase())?;
            (base, 1)
        }
        '1' => (2, 0), '2' => (3, 0), '3' => (4, 0), '4' => (5, 0), '5' => (6, 0),
        '6' => (7, 0), '7' => (8, 0), '8' => (9, 0), '9' => (10, 0), '0' => (11, 0),
        '-' => (12, 0), '=' => (13, 0), ' ' => (57, 0), '\t' => (15, 0), '\n' => (28, 0),
        '.' => (52, 0), ',' => (51, 0), '/' => (53, 0), ';' => (39, 0), '\'' => (40, 0),
        _ => return None,
    };
    Some((code, shift))
}

fn parse_chord(chord: &str) -> Result<(i32, i32), String> {
    let lower = chord.to_ascii_lowercase();
    let mut parts: Vec<&str> = lower.split('+').collect();
    let key = parts.pop().unwrap_or("");
    let mut mods = 0i32;
    for m in parts {
        match m {
            "shift" => mods |= 1,
            "ctrl" => mods |= 2,
            "alt" => mods |= 4,
            "meta" => mods |= 8,
            _ => return Err(format!("Unknown modifier '{m}'")),
        }
    }
    if let Some(code) = named_key_code(key) {
        return Ok((code, mods));
    }
    if key.len() == 1 {
        let ch = key.chars().next().unwrap();
        if let Some((code, s)) = ascii_us_evdev(ch) {
            return Ok((code, mods | s));
        }
    }
    Err(format!("Unknown key '{key}'"))
}

struct Server {
    desktop: Option<DesktopClient>,
    initialized: bool,
    catalogue: Value,
}

impl Server {
    fn new() -> Self {
        Self {
            desktop: None,
            initialized: false,
            catalogue: tool_catalogue(),
        }
    }

    fn ensure_desktop(&mut self) -> Result<&mut DesktopClient, String> {
        if self.desktop.is_none() {
            let sock = std::env::var("FINN_WAYLAND_SOCK")
                .unwrap_or_else(|_| DEFAULT_WAYLAND_PATH.to_owned());
            self.desktop = Some(DesktopClient::connect(Path::new(&sock))?);
        }
        Ok(self.desktop.as_mut().unwrap())
    }

    fn take_screenshot(&mut self, max_width: u32) -> Result<Value, String> {
        let reply = self.ensure_desktop()?.perform(OP_CAPTURE, 0, 0, 0, 0)?;
        let Some((bgra, w, h)) = reply.frame_bgra else {
            return Err("Missing frame".into());
        };
        let (jpeg, iw, ih) = encode_bgra_jpeg(&bgra, w as u32, h as u32, max_width)?;
        let info = json!({
            "width": reply.width,
            "height": reply.height,
            "imageWidth": iw,
            "imageHeight": ih,
        });
        Ok(json!([
            text_content(info.to_string()),
            {
                "type": "image",
                "mimeType": "image/jpeg",
                "data": BASE64.encode(jpeg),
            }
        ]))
    }

    fn call_tool(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let max_width = args
            .get("maxWidth")
            .and_then(|v| v.as_u64())
            .unwrap_or(1280)
            .clamp(320, 8192) as u32;

        match name {
            "screenshot" => self.take_screenshot(max_width),
            "desktop_state" => {
                let r = self.ensure_desktop()?.perform(OP_STATE, 0, 0, 0, 0)?;
                let wins: Vec<Value> = r
                    .windows
                    .iter()
                    .map(|w| {
                        json!({
                            "id": w.id, "app": w.app, "title": w.title,
                            "x": w.x, "y": w.y, "width": w.width, "height": w.height,
                            "desktop": w.desktop, "focused": w.focused,
                            "minimized": w.minimized, "maximized": w.maximized
                        })
                    })
                    .collect();
                Ok(json!([text_content(
                    json!({
                        "width": r.width,
                        "height": r.height,
                        "desktop": r.desktop,
                        "windows": wins
                    })
                    .to_string()
                )]))
            }
            "list_apps" | "system_snapshot" => {
                let _ = self.ensure_desktop()?.perform(OP_CHECK, 0, 0, 0, 0)?;
                let apps = finn_session_client::list()
                    .map_err(|e| format!("session list failed: {e}"))?;
                let list: Vec<Value> = apps
                    .into_iter()
                    .filter(|a| a.installed)
                    .map(|a| json!({ "id": a.id, "name": a.name }))
                    .collect();
                if name == "system_snapshot" {
                    let r = self.ensure_desktop()?.perform(OP_STATE, 0, 0, 0, 0)?;
                    let wins: Vec<Value> = r
                        .windows
                        .iter()
                        .map(|w| json!({ "id": w.id, "app": w.app, "title": w.title, "focused": w.focused }))
                        .collect();
                    Ok(json!([text_content(
                        json!({
                            "desktop": r.desktop, "width": r.width, "height": r.height,
                            "windows": wins, "apps": list, "actions": ["focus", "launch_app"]
                        })
                        .to_string()
                    )]))
                } else {
                    Ok(json!([text_content(Value::Array(list).to_string())]))
                }
            }
            "launch_app" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
                    .ok_or("Invalid app ID")?;
                let _ = self.ensure_desktop()?.perform(OP_CHECK, 0, 0, 0, 0)?;
                finn_session_client::launch(id, None)
                    .map_err(|e| format!("launch failed: {e}"))?;
                Ok(json!([text_content("Launch accepted")]))
            }
            "desktop_actions" => {
                let steps = args
                    .get("steps")
                    .and_then(|v| v.as_array())
                    .filter(|s| !s.is_empty() && s.len() <= 64)
                    .ok_or("Invalid steps batch")?;
                let check = self.ensure_desktop()?.perform(OP_CHECK, 0, 0, 0, 0)?;
                let mut total_wait = 0u64;
                for step in steps {
                    let act = step.get("action").and_then(|v| v.as_str()).unwrap_or("");
                    match act {
                        "pointer" => {
                            let x = step["x"].as_i64().ok_or("missing x")? as i32;
                            let y = step["y"].as_i64().ok_or("missing y")? as i32;
                            if x < 0 || y < 0 || (check.width > 0 && x >= check.width) || (check.height > 0 && y >= check.height) {
                                return Err("Pointer outside output".into());
                            }
                            let btn = match step.get("button").and_then(|v| v.as_str()) {
                                None => 0,
                                Some("left") => 1,
                                Some("right") => 2,
                                Some("middle") => 4,
                                _ => return Err("Invalid button".into()),
                            };
                            let scroll = step.get("scroll").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                            self.ensure_desktop()?.perform(OP_POINTER, x, y, btn, scroll)?;
                        }
                        "focus" => {
                            let id = step["id"].as_i64().ok_or("missing id")? as i32;
                            self.ensure_desktop()?.perform(OP_FOCUS, id, 0, 0, 0)?;
                        }
                        "key" => {
                            let chord = step["chord"].as_str().ok_or("missing chord")?;
                            let (code, mods) = parse_chord(chord)?;
                            self.ensure_desktop()?.perform(OP_KEY, code, mods, 0, 0)?;
                        }
                        "type" => {
                            let text = step["text"].as_str().ok_or("missing text")?;
                            for ch in text.chars() {
                                let (code, mods) = ascii_us_evdev(ch)
                                    .ok_or_else(|| format!("Unsupported character '{ch}'"))?;
                                self.ensure_desktop()?.perform(OP_KEY, code, mods, 0, 0)?;
                            }
                        }
                        "wait" => {
                            let ms = step["ms"].as_u64().ok_or("missing ms")?.clamp(1, 2000);
                            total_wait += ms;
                            if total_wait > 5000 {
                                return Err("Batch exceeds 5000ms total wait".into());
                            }
                            thread::sleep(Duration::from_millis(ms));
                        }
                        other => return Err(format!("Unknown action '{other}'")),
                    }
                }
                if args.get("screenshot").and_then(|v| v.as_bool()).unwrap_or(false) {
                    thread::sleep(Duration::from_millis(50));
                    return self.take_screenshot(max_width);
                }
                Ok(json!([text_content("Actions delivered")]))
            }
            other => Err(format!("Unknown tool '{other}'")),
        }
    }

    fn respond(&mut self, req: &Value) -> Option<Value> {
        let fail = |id: Value, code: i32, msg: &str| {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } })
        };
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let id = req.get("id").cloned();
        if req.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0") || method.is_empty() {
            return Some(fail(id.unwrap_or(Value::Null), -32600, "Invalid request"));
        }
        let id = id?; // Notifications receive no reply.
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        let result = match method {
            "initialize" => {
                let Some(ver) = params.get("protocolVersion").and_then(|v| v.as_str()) else {
                    return Some(fail(id, -32602, "Missing protocolVersion"));
                };
                const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
                let chosen = if VERSIONS.contains(&ver) { ver } else { VERSIONS[0] };
                self.initialized = true;
                json!({
                    "protocolVersion": chosen,
                    "serverInfo": { "name": "finn-mcp", "version": "1.0.0-rs" },
                    "capabilities": { "tools": {} }
                })
            }
            "ping" => json!({}),
            _ if !self.initialized => return Some(fail(id, -32002, "Initialize first")),
            "tools/list" => json!({ "tools": self.catalogue }),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                match self.call_tool(name, &args) {
                    Ok(content) => json!({ "content": content }),
                    Err(e) => json!({ "isError": true, "content": [text_content(e)] }),
                }
            }
            _ => return Some(fail(id, -32601, "Method not found")),
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut server = Server::new();

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(v) => server.respond(&v),
            Err(_) => Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": "Parse error" }
            })),
        };
        if let Some(r) = reply {
            if writeln!(out, "{r}").is_err() || out.flush().is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_and_tools_list() {
        let mut s = Server::new();
        // Before init, tools/list must fail.
        let r0 = s
            .respond(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
            .unwrap();
        assert_eq!(r0["error"]["code"], -32002);

        let r1 = s
            .respond(&json!({"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}))
            .unwrap();
        assert_eq!(r1["result"]["protocolVersion"], "2025-11-25");

        let r2 = s
            .respond(&json!({"jsonrpc":"2.0","id":3,"method":"tools/list"}))
            .unwrap();
        let names: Vec<&str> = r2["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        for expected in ["desktop_state", "screenshot", "list_apps", "launch_app", "desktop_actions"] {
            assert!(names.contains(&expected), "missing tool {expected}");
        }
    }

    #[test]
    fn parse_chord_handles_mods_and_named_keys() {
        assert_eq!(parse_chord("Ctrl+A").unwrap(), (30, 2));
        assert_eq!(parse_chord("Enter").unwrap(), (28, 0));
        assert_eq!(parse_chord("Shift+F5").unwrap(), (63, 1));
        assert!(parse_chord("Bogus+A").is_err());
    }
}
