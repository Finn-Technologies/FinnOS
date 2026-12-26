#![recursion_limit = "512"]
//! Pure-Rust JSON-RPC 2.0 stdio MCP server exposing:
//! - `system_snapshot`
//! - `desktop_state`
//! - `desktop_events`
//! - `screenshot`
//! - `list_apps`
//! - `launch_app`
//! - `desktop_actions`
//!
//! Speaks `finn_desktop_v1` directly over the Wayland UNIX socket via
//! `finn_tools_rs::wayland_desktop` (zero C headers) and `finn-session-client`.

#[path = "finn_mcp/keyboard.rs"]
mod keyboard;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use finn_tools_rs::wayland_desktop::{
    DesktopClient, DEFAULT_WAYLAND_PATH, OP_CAPTURE, OP_CHECK, OP_FOCUS, OP_KEY, OP_POINTER,
    OP_STATE, OP_WATCH,
};
use image::codecs::jpeg::JpegEncoder;
use image::{ColorType, ImageEncoder};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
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
            "name": "desktop_events",
            "description": "First call returns window state. Pass its cursor as since to wait for compact window and workspace changes on this connection. No pixels.",
            "inputSchema": { "type": "object", "properties": {
                "since": {"type":"integer","minimum":1,"maximum":2147483647},
                "timeoutMs": {"type":"integer","minimum":0,"maximum":5000}
            }, "additionalProperties": false },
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
        },
        {
            "name": "terminal_config_read",
            "description": "Read the user's FinnOS Terminal config (~/.config/finn/finn-terminal.conf): path, typed config values and raw commented text.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "terminal_config_update",
            "description": "Update keys in ~/.config/finn/finn-terminal.conf in place, preserving comments. The running FinnOS Terminal reloads automatically.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "changes": {
                        "type": "object",
                        "minProperties": 1,
                        "additionalProperties": false,
                        "properties": {
                            "colorScheme": { "type": "integer", "minimum": 0, "maximum": 255 },
                            "fontFamily": { "type": "string", "minLength": 1, "maxLength": 80 },
                            "fontSize": { "type": "integer", "minimum": 10, "maximum": 28 },
                            "cursorBlink": { "type": "boolean" },
                            "copyOnSelect": { "type": "boolean" },
                            "scrollbackLimit": { "type": "integer", "minimum": 500, "maximum": 50000 },
                            "pasteGuard": { "type": "boolean" },
                            "smartPredictions": { "type": "boolean" },
                            "background": { "enum": ["blurred", "black"] },
                            "blurBackground": { "type": "boolean" },
                            "transparency": { "type": "number", "minimum": 0, "maximum": 100 },
                            "tabPosition": { "enum": ["horizontal", "vertical"] },
                            "tabShowIcons": { "type": "boolean" },
                            "tabIcon": { "enum": ["terminal", "code", "rocket", "server", "database", "globe", "folder", "git-branch", "package", "settings", "star", "sparkles", "shield", "cloud", "cpu", "activity", "wrench", "play", "layers", "zap", "bookmark", "search", "key-round", "file-text", "none"] },
                            "showStatusBar": { "type": "boolean" },
                            "statusCpu": { "type": "boolean" },
                            "statusRam": { "type": "boolean" },
                            "statusDisk": { "type": "boolean" },
                            "statusGpu": { "type": "boolean" },
                            "statusClock": { "type": "boolean" },
                            "statusLoad": { "type": "boolean" },
                            "statusCmd": { "type": "boolean" },
                            "closeConfirm": { "type": "boolean" },
                            "fetchBanner": { "type": "boolean" },
                            "fetchExtended": { "type": "boolean" },
                            "fetchRain": { "type": "integer", "minimum": 0, "maximum": 2 },
                            "hackerRain": { "type": "boolean" },
                            "hackerScanlines": { "type": "boolean" },
                            "hackerVignette": { "type": "boolean" },
                            "hackerWanderband": { "type": "boolean" },
                            "hackerGlitch": { "type": "boolean" },
                            "hackerCursorGlow": { "type": "boolean" },
                            "searchCaseSensitive": { "type": "boolean" },
                            "broadcast": { "type": "boolean" },
                            "paddingX": { "type": "number", "minimum": 0, "maximum": 80 },
                            "lineHeight": { "type": "number", "minimum": 1, "maximum": 2.4 },
                            "dimOpacity": { "type": "number", "minimum": 0.2, "maximum": 1 },
                            "cursorStyle": { "enum": ["block", "underline", "bar"] },
                            "cursorColor": { "type": "string", "maxLength": 32 },
                            "cursorOpacity": { "type": "number", "minimum": 0.1, "maximum": 1 },
                            "selectionColor": { "type": "string", "maxLength": 32 },
                            "selectionOpacity": { "type": "number", "minimum": 0.05, "maximum": 1 },
                            "showScrollbar": { "type": "boolean" },
                            "scrollSpeed": { "type": "number", "minimum": 0.2, "maximum": 4 },
                            "splitRatio": { "type": "number", "minimum": 0.15, "maximum": 0.85 },
                            "fetchSysinfoAlways": { "type": "boolean" },
                            "contrastGuard": { "type": "boolean" },
                            "rainAllThemes": { "type": "boolean" },
                            "rainFont": { "type": "string", "maxLength": 80 },
                            "rainFontSize": { "type": "number", "minimum": 6, "maximum": 32 },
                            "rainSpeed": { "type": "number", "minimum": 0.1, "maximum": 6 },
                            "rainDensity": { "type": "integer", "minimum": 1, "maximum": 12 },
                            "rainOpacity": { "type": "number", "minimum": 0.05, "maximum": 1 },
                            "rainGlyphs": { "type": "string", "maxLength": 256 },
                            "rainColor": { "type": "string", "maxLength": 32 },
                            "rainHeadColor": { "type": "string", "maxLength": 32 },
                            "effectsAllThemes": { "type": "boolean" },
                            "scanlineSpacing": { "type": "number", "minimum": 2, "maximum": 24 },
                            "scanlineOpacity": { "type": "number", "minimum": 0, "maximum": 0.4 },
                            "vignetteStrength": { "type": "number", "minimum": 0, "maximum": 1 },
                            "wanderbandSpeed": { "type": "number", "minimum": 0.1, "maximum": 4 },
                            "wanderbandOpacity": { "type": "number", "minimum": 0, "maximum": 0.35 },
                            "glitchInterval": { "type": "integer", "minimum": 5, "maximum": 200 },
                            "cursorGlowRadius": { "type": "number", "minimum": 4, "maximum": 60 },
                            "cursorGlowOpacity": { "type": "number", "minimum": 0, "maximum": 1 },
                            "customTheme": { "type": "boolean" },
                            "customBg": { "type": "string", "maxLength": 32 },
                            "customPanel": { "type": "string", "maxLength": 32 },
                            "customLine": { "type": "string", "maxLength": 32 },
                            "customInk": { "type": "string", "maxLength": 32 },
                            "customDim": { "type": "string", "maxLength": 32 },
                            "customAccent": { "type": "string", "maxLength": 32 },
                            "customNormal": { "type": "string", "maxLength": 160 },
                            "customBright": { "type": "string", "maxLength": 160 },
                            "customPalette": { "type": "string", "maxLength": 160 },
                            "customSwatch": { "type": "string", "maxLength": 100 }
                        }
                    }
                },
                "required": ["changes"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false }
        }
    ])
}

const TERMINAL_BOOL_KEYS: &[&str] = &[
    "cursorBlink", "copyOnSelect", "pasteGuard", "smartPredictions", "blurBackground",
    "tabShowIcons", "showStatusBar", "statusCpu", "statusRam", "statusDisk", "statusGpu",
    "statusClock", "statusLoad", "statusCmd", "closeConfirm", "fetchBanner", "fetchExtended",
    "hackerRain", "hackerScanlines", "hackerVignette", "hackerWanderband", "hackerGlitch",
    "hackerCursorGlow", "searchCaseSensitive", "broadcast", "showScrollbar",
    "fetchSysinfoAlways", "contrastGuard", "rainAllThemes", "effectsAllThemes", "customTheme",
];
const TERMINAL_ICONS: &[&str] = &[
    "terminal", "code", "rocket", "server", "database", "globe", "folder", "git-branch",
    "package", "settings", "star", "sparkles", "shield", "cloud", "cpu", "activity",
    "wrench", "play", "layers", "zap", "bookmark", "search", "key-round", "file-text", "none",
];

fn user_config_home() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_CONFIG_HOME") {
        if !x.trim().is_empty() {
            return PathBuf::from(x);
        }
    }
    if let Ok(h) = std::env::var("HOME") {
        if !h.trim().is_empty() {
            return PathBuf::from(h).join(".config");
        }
    }
    PathBuf::from("/tmp/.config")
}

fn terminal_conf_path() -> PathBuf {
    user_config_home().join("finn/finn-terminal.conf")
}

fn strip_conf_comment(value: &str) -> &str {
    let mut prev_ws = false;
    for (i, ch) in value.char_indices() {
        if (ch == '#' || ch == ';') && i > 0 && prev_ws {
            return value[..i].trim_end();
        }
        prev_ws = ch.is_whitespace();
    }
    value.trim_end()
}

fn scalar_json(v: &str) -> Value {
    let lower = v.to_ascii_lowercase();
    if lower == "true" { return json!(true); }
    if lower == "false" { return json!(false); }
    if let Ok(i) = v.parse::<i64>() { return json!(i); }
    if let Ok(f) = v.parse::<f64>() {
        if f.is_finite() { return json!(f); }
    }
    json!(v)
}

fn parse_conf_values(text: &str) -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let value = strip_conf_comment(v.trim()).trim().trim_matches('"').trim_matches('\'');
        map.insert(k.trim().to_owned(), scalar_json(value));
    }
    map
}

fn json_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::String(s) => match s.to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn json_int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn json_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn valid_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}
fn valid_hex_or_empty(s: &str) -> bool { s.is_empty() || valid_hex(s) }
fn float_range(value: &Value, key: &str, lo: f64, hi: f64, decimals: usize) -> Result<String, String> {
    let n = json_f64(value).ok_or_else(|| format!("'{key}' expects a number"))?;
    if !n.is_finite() || n < lo || n > hi {
        return Err(format!("'{key}' must be between {lo} and {hi}"));
    }
    Ok(format!("{n:.decimals$}"))
}
fn validate_terminal_change(key: &str, value: &Value) -> Result<String, String> {
    if TERMINAL_BOOL_KEYS.contains(&key) {
        return json_bool(value).map(|b| b.to_string()).ok_or_else(|| format!("'{key}' expects true or false"));
    }
    match key {
        "colorScheme" => {
            let n = json_int(value).ok_or("'colorScheme' expects an integer")?;
            if !(0..=255).contains(&n) { return Err("'colorScheme' must be between 0 and 255".into()); }
            Ok(n.to_string())
        }
        "fontFamily" => {
            let s = value.as_str().ok_or("'fontFamily' expects a string")?.trim();
            if s.is_empty() || s.chars().count() > 80 || s.chars().any(char::is_control) || s.contains('"') || s.contains('\'') {
                return Err("'fontFamily' must be a non-empty font name without quotes or control characters".into());
            }
            Ok(s.to_owned())
        }
        "fontSize" => {
            let n = json_int(value).ok_or("'fontSize' expects an integer")?;
            if !(10..=28).contains(&n) { return Err("'fontSize' must be between 10 and 28".into()); }
            Ok(n.to_string())
        }
        "scrollbackLimit" => {
            let n = json_int(value).ok_or("'scrollbackLimit' expects an integer")?;
            if !(500..=50_000).contains(&n) { return Err("'scrollbackLimit' must be between 500 and 50000".into()); }
            Ok(n.to_string())
        }
        "background" => {
            let s = value.as_str().ok_or("'background' expects 'blurred' or 'black'")?.to_ascii_lowercase();
            if s != "blurred" && s != "black" { return Err("'background' must be 'blurred' or 'black'".into()); }
            Ok(s)
        }
        "transparency" => {
            let n = json_f64(value).ok_or("'transparency' expects a number between 0 and 100")?;
            if !n.is_finite() || !(0.0..=100.0).contains(&n) { return Err("'transparency' must be between 0 and 100".into()); }
            let s = format!("{n:.1}");
            Ok(s.trim_end_matches('0').trim_end_matches('.').to_owned())
        }
        "tabPosition" => {
            let s = value.as_str().ok_or("'tabPosition' expects 'horizontal' or 'vertical'")?.to_ascii_lowercase();
            if s != "horizontal" && s != "vertical" { return Err("'tabPosition' must be 'horizontal' or 'vertical'".into()); }
            Ok(s)
        }
        "tabIcon" => {
            let s = value.as_str().ok_or("'tabIcon' expects an icon name")?.to_ascii_lowercase();
            if !TERMINAL_ICONS.contains(&s.as_str()) { return Err(format!("Unknown tab icon '{s}'")); }
            Ok(s)
        }
        "fetchRain" => {
            let n = json_int(value).ok_or("'fetchRain' expects 0, 1 or 2")?;
            if !(0..=2).contains(&n) { return Err("'fetchRain' must be 0, 1 or 2".into()); }
            Ok(n.to_string())
        }
        "rainDensity" => {
            let n = json_int(value).ok_or("'rainDensity' expects an integer 1-12")?;
            if !(1..=12).contains(&n) { return Err("'rainDensity' must be between 1 and 12".into()); }
            Ok(n.to_string())
        }
        "glitchInterval" => {
            let n = json_int(value).ok_or("'glitchInterval' expects an integer 5-200")?;
            if !(5..=200).contains(&n) { return Err("'glitchInterval' must be between 5 and 200".into()); }
            Ok(n.to_string())
        }
        "paddingX" => float_range(value, "paddingX", 0.0, 80.0, 0),
        "lineHeight" => float_range(value, "lineHeight", 1.0, 2.4, 2),
        "dimOpacity" => float_range(value, "dimOpacity", 0.2, 1.0, 2),
        "cursorOpacity" => float_range(value, "cursorOpacity", 0.1, 1.0, 2),
        "selectionOpacity" => float_range(value, "selectionOpacity", 0.05, 1.0, 2),
        "scrollSpeed" => float_range(value, "scrollSpeed", 0.2, 4.0, 2),
        "splitRatio" => float_range(value, "splitRatio", 0.15, 0.85, 2),
        "rainFontSize" => float_range(value, "rainFontSize", 6.0, 32.0, 1),
        "rainSpeed" => float_range(value, "rainSpeed", 0.1, 6.0, 2),
        "rainOpacity" => float_range(value, "rainOpacity", 0.05, 1.0, 2),
        "scanlineSpacing" => float_range(value, "scanlineSpacing", 2.0, 24.0, 1),
        "scanlineOpacity" => float_range(value, "scanlineOpacity", 0.0, 0.4, 3),
        "vignetteStrength" => float_range(value, "vignetteStrength", 0.0, 1.0, 2),
        "wanderbandSpeed" => float_range(value, "wanderbandSpeed", 0.1, 4.0, 2),
        "wanderbandOpacity" => float_range(value, "wanderbandOpacity", 0.0, 0.35, 3),
        "cursorGlowRadius" => float_range(value, "cursorGlowRadius", 4.0, 60.0, 1),
        "cursorGlowOpacity" => float_range(value, "cursorGlowOpacity", 0.0, 1.0, 2),
        "cursorStyle" => {
            let v = value.as_str().ok_or("'cursorStyle' expects block, underline or bar")?.to_ascii_lowercase();
            if !matches!(v.as_str(), "block" | "underline" | "bar") { return Err("'cursorStyle' must be block, underline or bar".into()); }
            Ok(v)
        }
        "rainFont" => {
            let v = value.as_str().ok_or("'rainFont' expects a string")?.trim();
            if v.chars().count() > 80 || v.chars().any(char::is_control) || v.contains('\n') { return Err("Invalid rainFont".into()); }
            Ok(v.to_owned())
        }
        "rainGlyphs" => {
            let v = value.as_str().ok_or("'rainGlyphs' expects a string")?;
            if v.chars().count() > 256 || v.chars().any(|c| c == '\n' || c == '\r' || c == '\0') { return Err("Invalid rainGlyphs".into()); }
            Ok(v.to_owned())
        }
        "cursorColor" | "selectionColor" | "rainColor" | "rainHeadColor" | "customBg" | "customPanel" | "customLine" | "customInk" | "customDim" | "customAccent" => {
            let v = value.as_str().ok_or_else(|| format!("'{key}' expects a hex colour or empty string"))?.trim();
            if !valid_hex_or_empty(v) { return Err(format!("'{key}' must be #rrggbb or empty")); }
            Ok(v.to_owned())
        }
        "customNormal" | "customBright" | "customPalette" | "customSwatch" => {
            let v = value.as_str().ok_or_else(|| format!("'{key}' expects comma-separated #rrggbb colours"))?.trim();
            if v.is_empty() { return Ok(String::new()); }
            let n = if key == "customSwatch" { 4 } else { 8 };
            let parts: Vec<&str> = v.split(',').collect();
            if parts.len() != n || !parts.iter().all(|p| valid_hex(p.trim())) {
                return Err(format!("'{key}' must contain {n} comma-separated #rrggbb colours"));
            }
            Ok(parts.iter().map(|p| p.trim()).collect::<Vec<_>>().join(","))
        }
        other => Err(format!("Unknown terminal config key '{other}'")),
    }
}

fn update_conf_text(existing: &str, changes: &BTreeMap<String, String>) -> String {
    let mut lines: Vec<String> = if existing.trim().is_empty() {
        vec![
            "# FinnOS Terminal configuration".into(),
            "# Updated by finn-mcp. Comments and unknown keys are preserved.".into(),
            String::new(),
        ]
    } else {
        existing.lines().map(str::to_owned).collect()
    };
    for (key, value) in changes {
        let mut replaced = false;
        for line in lines.iter_mut() {
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') || trimmed.starts_with('[') {
                continue;
            }
            if let Some((k, _)) = trimmed.split_once('=') {
                if k.trim() == key {
                    let indent = &line[..line.len() - line.trim_start().len()];
                    *line = format!("{indent}{key}={value}");
                    replaced = true;
                    break;
                }
            }
        }
        if !replaced {
            if !lines.is_empty() && !lines.last().map(|l| l.trim().is_empty()).unwrap_or(true) {
                lines.push(String::new());
            }
            lines.push(format!("{key}={value}"));
        }
    }
    let mut out = lines.join("\n");
    if !out.ends_with('\n') { out.push('\n'); }
    out
}

fn read_terminal_config() -> Result<Value, String> {
    let path = terminal_conf_path();
    let exists = path.is_file();
    let text = fs::read_to_string(&path).unwrap_or_default();
    let config = parse_conf_values(&text);
    let payload = json!({
        "path": path.to_string_lossy(),
        "exists": exists,
        "config": config,
        "text": text,
    });
    Ok(json!([text_content(payload.to_string())]))
}

fn update_terminal_config(args: &Value) -> Result<Value, String> {
    let obj = args
        .get("changes")
        .and_then(|v| v.as_object())
        .filter(|o| !o.is_empty())
        .ok_or("Missing changes object")?;
    let mut normalized: BTreeMap<String, String> = BTreeMap::new();
    for (key, value) in obj {
        normalized.insert(key.clone(), validate_terminal_change(key, value)?);
    }
    let path = terminal_conf_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create config directory: {e}"))?;
    }
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let updated = update_conf_text(&existing, &normalized);
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, &updated).map_err(|e| format!("Cannot write config: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("Cannot replace config: {e}"))?;
    let payload = json!({
        "path": path.to_string_lossy(),
        "updated": normalized,
        "config": parse_conf_values(&updated),
        "note": "The running FinnOS Terminal reloads this file automatically.",
    });
    Ok(json!([text_content(payload.to_string())]))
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
        '[' => (26, 0), ']' => (27, 0), '`' => (41, 0), '\\' => (43, 0),
        '!' => (2, 1), '@' => (3, 1), '#' => (4, 1), '$' => (5, 1), '%' => (6, 1),
        '^' => (7, 1), '&' => (8, 1), '*' => (9, 1), '(' => (10, 1), ')' => (11, 1),
        '_' => (12, 1), '+' => (13, 1), '{' => (26, 1), '}' => (27, 1), ':' => (39, 1),
        '"' => (40, 1), '~' => (41, 1), '|' => (43, 1), '<' => (51, 1), '>' => (52, 1),
        '?' => (53, 1),
        _ => return None,
    };
    Some((code, shift))
}

fn parse_chord(chord: &str, codes: Option<&keyboard::Codes>) -> Result<(i32, i32), String> {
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
    if key.chars().count() == 1 {
        let ch = key.chars().next().unwrap();
        if !ch.is_control() {
            // Syntax validation precedes the authorized OP_CHECK request.
            let Some(keys) = codes else { return Ok((0, mods)) };
            if let Some(&(code, s)) = keys.get(&ch) {
                return Ok((code, mods | s));
            }
        }
    }
    Err(format!("Unknown key '{key}'"))
}

fn reject_extra_args(args: &Value, allowed: &[&str]) -> Result<(), String> {
    if let Some(obj) = args.as_object() {
        for key in obj.keys() {
            if !allowed.contains(&key.as_str()) {
                return Err(format!("Unexpected argument {key}"));
            }
        }
    }
    Ok(())
}

fn validate_tool_call(name: &str, args: &Value) -> Result<(), String> {
    match name {
        "desktop_events" => {
            reject_extra_args(args, &["since","timeoutMs"])?;
            for (key, range) in [("since",1..=2147483647),("timeoutMs",0..=5000)] {
                if args.get(key).is_some_and(|v| !v.as_i64().is_some_and(|n| range.contains(&n))) {
                    return Err(format!("Invalid {key}"));
                }
            }
        }
        "system_snapshot" | "desktop_state" | "list_apps" | "terminal_config_read" => {
            reject_extra_args(args, &[])?;
        }
        "screenshot" | "desktop_actions" => {
            let allowed: &[&str] = if name == "screenshot" { &["maxWidth"] } else { &["steps", "screenshot", "maxWidth"] };
            reject_extra_args(args, allowed)?;
            if let Some(w) = args.get("maxWidth") {
                let Some(n) = w.as_i64() else { return Err("Invalid maxWidth".into()) };
                if !(320..=8192).contains(&n) { return Err("Invalid maxWidth".into()); }
            }
            if name == "desktop_actions" {
                let steps = args.get("steps").and_then(|v| v.as_array())
                    .filter(|s| !s.is_empty() && s.len() <= 64)
                    .ok_or("Invalid steps batch")?;
                let mut total_wait = 0i64;
                for step in steps {
                    let act = step.get("action").and_then(|v| v.as_str()).unwrap_or("");
                    match act {
                        "pointer" => {
                            let x = step.get("x").and_then(|v| v.as_i64()).ok_or("Invalid pointer x")?;
                            let y = step.get("y").and_then(|v| v.as_i64()).ok_or("Invalid pointer y")?;
                            if !(0..=32767).contains(&x) || !(0..=32767).contains(&y) { return Err("Invalid pointer position".into()); }
                            if let Some(b) = step.get("button") {
                                let ok = matches!(b.as_str(), Some("left" | "right" | "middle"));
                                if !ok { return Err("Invalid button".into()); }
                            }
                            if let Some(sc) = step.get("scroll") {
                                let Some(n) = sc.as_i64() else { return Err("Invalid scroll".into()) };
                                if !(-50..=50).contains(&n) { return Err("Invalid scroll".into()); }
                            }
                        }
                        "focus" => {
                            let id = step.get("id").and_then(|v| v.as_i64()).ok_or("Invalid focus id")?;
                            if id < 1 { return Err("Invalid focus id".into()); }
                        }
                        "key" => {
                            let chord = step.get("chord").and_then(|v| v.as_str()).filter(|s| !s.is_empty() && s.len() <= 512)
                                .ok_or("Invalid chord")?;
                            parse_chord(chord, None)?;
                        }
                        "type" => {
                            let text = step.get("text").and_then(|v| v.as_str()).filter(|s| !s.is_empty() && s.len() <= 512)
                                .ok_or("Invalid text")?;
                            for ch in text.chars() {
                                if ch.is_control() && !matches!(ch, '\n' | '\t') {
                                    return Err("Unsupported control character".into());
                                }
                            }
                        }
                        "wait" => {
                            let ms = step.get("ms").and_then(|v| v.as_i64()).ok_or("Invalid wait")?;
                            if !(1..=2000).contains(&ms) { return Err("Invalid wait".into()); }
                            total_wait += ms;
                            if total_wait > 5000 { return Err("Batch exceeds 5000ms total wait".into()); }
                        }
                        other => return Err(format!("Unknown action '{other}'")),
                    }
                }
            }
        }
        "launch_app" => {
            reject_extra_args(args, &["id"])?;
            let _ = args.get("id").and_then(|v| v.as_str())
                .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
                .ok_or("Invalid app ID")?;
        }
        "terminal_config_update" => {
            reject_extra_args(args, &["changes"])?;
            let _ = args.get("changes").and_then(|v| v.as_object()).filter(|o| !o.is_empty())
                .ok_or("Missing changes object")?;
        }
        other => return Err(format!("Unknown tool '{other}'")),
    }
    Ok(())
}

fn delta(previous: Option<&Value>, next: &Value) -> Vec<Value> {
    let Some(prev) = previous else { return vec![json!({"kind":"initial","state":next})] };
    let mut events = Vec::new();
    let mut old: BTreeMap<_,_> = prev["windows"].as_array().unwrap().iter()
        .map(|w| (w["id"].as_u64().unwrap(), w)).collect();
    for window in next["windows"].as_array().unwrap() {
        let before = old.remove(&window["id"].as_u64().unwrap());
        if before != Some(window) {
            let kind = if before.is_none() { "opened" } else { "updated" };
            events.push(json!({"kind":kind,"window":window}));
        }
    }
    for id in old.keys() { events.push(json!({"kind":"closed","id":id})); }
    if ["desktop","width","height"].iter().any(|k| prev[k] != next[k]) {
        events.push(json!({"kind":"workspace","desktop":next["desktop"],"width":next["width"],"height":next["height"]}));
    }
    events
}

struct Server {
    desktop: Option<DesktopClient>,
    initialized: bool,
    catalogue: Value,
    previous: Option<Value>,
    cursor: i32,
}

impl Server {
    fn new() -> Self {
        Self {
            desktop: None,
            initialized: false,
            catalogue: tool_catalogue(),
            previous: None,
            cursor: 0,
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

    fn state(&mut self, op: u32) -> Result<Value, String> {
        let r = self.ensure_desktop()?.perform(op, 0, 0, 0, 0)?;
        let windows: Vec<_> = r.windows.iter().map(|w| json!({
            "id": w.id, "app": w.app, "title": w.title, "x": w.x, "y": w.y,
            "width": w.width, "height": w.height, "desktop": w.desktop,
            "focused": w.focused, "minimized": w.minimized, "maximized": w.maximized
        })).collect();
        Ok(json!({"width":r.width,"height":r.height,"desktop":r.desktop,"windows":windows}))
    }

    fn events(&mut self, args: &Value) -> Result<Value, String> {
        let since = args["since"].as_i64();
        if since.is_some_and(|n| self.previous.is_none() || n != i64::from(self.cursor)) {
            return Err("Invalid cursor. Start without since".into());
        }
        let start = std::time::Instant::now();
        let wait = args["timeoutMs"].as_u64().unwrap_or(1000);
        loop {
            let next = self.state(OP_WATCH)?;
            let changes = delta(self.previous.as_ref().filter(|_| since.is_some()), &next);
            let left = wait.saturating_sub(start.elapsed().as_millis() as u64);
            if !changes.is_empty() || left == 0 {
                if !changes.is_empty() { self.cursor = self.cursor.checked_add(1).unwrap_or(1); }
                self.previous = Some(next);
                return Ok(json!({"cursor":self.cursor,"events":changes,"timedOut":changes.is_empty()}));
            }
            self.ensure_desktop()?.wait_for_change(left as i32)?;
        }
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
        validate_tool_call(name, args)?;
        let max_width = args
            .get("maxWidth")
            .and_then(|v| v.as_u64())
            .unwrap_or(1280)
            .clamp(320, 8192) as u32;

        match name {
            "screenshot" => self.take_screenshot(max_width),
            "desktop_state" => Ok(json!([text_content(self.state(OP_STATE)?.to_string())])),
            "desktop_events" => Ok(json!([text_content(self.events(args)?.to_string())])),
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
                let keys = if steps.iter().any(|step| matches!(step["action"].as_str(), Some("key" | "type"))) {
                    keyboard::codes(&check.layout, &check.variant)?
                } else {
                    BTreeMap::new()
                };
                for step in steps {
                    match step["action"].as_str() {
                        Some("key") => { parse_chord(step["chord"].as_str().ok_or("missing chord")?, Some(&keys))?; }
                        Some("type") => {
                            for ch in step["text"].as_str().ok_or("missing text")?.chars() {
                                if !keys.contains_key(&ch) {
                                    return Err(format!("Unsupported character '{ch}'"));
                                }
                            }
                        }
                        _ => {}
                    }
                }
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
                            let (code, mods) = parse_chord(chord, Some(&keys))?;
                            self.ensure_desktop()?.perform(OP_KEY, code, mods, 0, 0)?;
                        }
                        "type" => {
                            let text = step["text"].as_str().ok_or("missing text")?;
                            for ch in text.chars() {
                                let (code, mods) = keys[&ch];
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
            "terminal_config_read" => read_terminal_config(),
            "terminal_config_update" => update_terminal_config(args),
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
                const KNOWN_TOOLS: &[&str] = &[
                    "system_snapshot", "desktop_state", "desktop_events", "screenshot", "list_apps", "launch_app",
                    "desktop_actions", "terminal_config_read", "terminal_config_update",
                ];
                if !KNOWN_TOOLS.contains(&name) {
                    return Some(fail(id, -32602, "Unknown tool"));
                }
                match self.call_tool(name, &args) {
                    Ok(content) if name == "desktop_events" => {
                        let data: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
                        json!({"content":content,"structuredContent":data})
                    }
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
        for expected in ["desktop_state", "screenshot", "list_apps", "launch_app", "desktop_actions", "terminal_config_read", "terminal_config_update"] {
            assert!(names.contains(&expected), "missing tool {expected}");
        }
    }

    #[test]
    fn us_text_has_a_unique_mapping_for_every_printable_ascii_character() {
        let keys: std::collections::HashSet<_> = (' '..='~')
            .map(|c| ascii_us_evdev(c).expect("missing printable key"))
            .collect();
        assert_eq!(keys.len(), 95);
        assert_eq!(ascii_us_evdev('+'), Some((13, 1)));
        assert_eq!(ascii_us_evdev('*'), Some((9, 1)));
        assert!(ascii_us_evdev('é').is_none());
    }

    #[test]
    fn parse_chord_handles_mods_and_named_keys() {
        let keys = keyboard::codes("us", "").unwrap();
        assert_eq!(parse_chord("Ctrl+A", Some(&keys)).unwrap(), (30, 2));
        assert_eq!(parse_chord("Enter", Some(&keys)).unwrap(), (28, 0));
        assert_eq!(parse_chord("Shift+F5", Some(&keys)).unwrap(), (63, 1));
        assert!(parse_chord("Bogus+A", Some(&keys)).is_err());
    }

    #[test]
    fn terminal_config_update_preserves_comments() {
        let existing = "# keep me\n[General]\nfontSize=13 # inline note\n# trailing\ntabIcon=terminal\n";
        let mut changes = BTreeMap::new();
        changes.insert("fontSize".to_string(), "16".to_string());
        changes.insert("transparency".to_string(), "0".to_string());
        let out = update_conf_text(existing, &changes);
        assert!(out.contains("# keep me"));
        assert!(out.contains("# inline note") == false);
        assert!(out.contains("# trailing"));
        assert!(out.contains("fontSize=16"));
        assert!(out.contains("transparency=0"));
        let parsed = parse_conf_values(&out);
        assert_eq!(parsed.get("fontSize"), Some(&json!(16)));
        assert_eq!(parsed.get("transparency"), Some(&json!(0)));
        let hex = parse_conf_values("customBg=#101820 # note\nrainColor=#ff5500\n");
        assert_eq!(hex.get("customBg"), Some(&json!("#101820")));
        assert_eq!(hex.get("rainColor"), Some(&json!("#ff5500")));
    }

    #[test]
    fn terminal_config_update_keeps_indent_with_trailing_space() {
        let mut changes = BTreeMap::new();
        changes.insert("fontSize".to_string(), "16".to_string());
        changes.insert("background".to_string(), "blurred".to_string());
        let out = update_conf_text("  fontSize=13  \n\tbackground=black\t\n", &changes);
        assert_eq!(out, "  fontSize=16\n\tbackground=blurred\n");
    }

    #[test]
    fn terminal_config_validation_covers_types_and_ranges() {
        assert_eq!(validate_terminal_change("fontSize", &json!(18)).unwrap(), "18");
        assert!(validate_terminal_change("fontSize", &json!(99)).is_err());
        assert_eq!(validate_terminal_change("cursorBlink", &json!(false)).unwrap(), "false");
        assert!(validate_terminal_change("cursorBlink", &json!("maybe")).is_err());
        assert_eq!(validate_terminal_change("background", &json!("BLURRED")).unwrap(), "blurred");
        assert_eq!(validate_terminal_change("transparency", &json!(25)).unwrap(), "25");
        assert_eq!(validate_terminal_change("transparency", &json!(12.5)).unwrap(), "12.5");
        assert!(validate_terminal_change("transparency", &json!(101)).is_err());
        assert_eq!(validate_terminal_change("tabIcon", &json!("rocket")).unwrap(), "rocket");
        assert!(validate_terminal_change("tabIcon", &json!("bogus")).is_err());
        assert!(validate_terminal_change("unknownKey", &json!(1)).is_err());
    }

    #[test]
    fn terminal_config_custom_theme_and_rain_validation() {
        assert_eq!(validate_terminal_change("rainSpeed", &json!(2.5)).unwrap(), "2.50");
        assert_eq!(validate_terminal_change("rainDensity", &json!(9)).unwrap(), "9");
        assert!(validate_terminal_change("rainDensity", &json!(99)).is_err());
        assert_eq!(validate_terminal_change("rainAllThemes", &json!(true)).unwrap(), "true");
        assert_eq!(validate_terminal_change("rainGlyphs", &json!("01<>")).unwrap(), "01<>");
        assert_eq!(validate_terminal_change("customTheme", &json!(true)).unwrap(), "true");
        assert_eq!(validate_terminal_change("customBg", &json!("#112233")).unwrap(), "#112233");
        assert!(validate_terminal_change("customBg", &json!("blue")).is_err());
        assert_eq!(validate_terminal_change("customNormal", &json!("#111111,#222222,#333333,#444444,#555555,#666666,#777777,#888888")).unwrap(), "#111111,#222222,#333333,#444444,#555555,#666666,#777777,#888888");
        assert!(validate_terminal_change("customNormal", &json!("#111111")).is_err());
        assert_eq!(validate_terminal_change("cursorStyle", &json!("underline")).unwrap(), "underline");
        assert!(validate_terminal_change("cursorStyle", &json!("dot")).is_err());
    }
}
