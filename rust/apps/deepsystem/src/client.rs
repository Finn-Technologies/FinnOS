//! Strictly loopback-only (`127.0.0.1`) HTTP/1.1 client for opt-in local inference servers.
//! Uses `std::net::TcpStream` directly with `Ipv4Addr::LOCALHOST` so requests can never leave
//! loopback or traverse HTTP proxy environment variables.

use crate::store::Message;
use serde_json::{json, Value};
use std::{
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

pub const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub const DEFAULT_PORT: u16 = 8080;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Unchecked,
    Checking,
    Online { models: Vec<String> },
    Offline(String),
}

/// Validates that the user supplied strictly a numeric TCP port in `1..=65535`.
/// Rejects hostnames, URLs, IP addresses, paths, and port `0`.
pub fn validate_loopback_port(raw: &str) -> Result<u16, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a local port between 1 and 65535.".to_owned());
    }
    if !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Only a numeric port (1–65535) is allowed; host is fixed to 127.0.0.1.".to_owned());
    }
    let port = trimmed
        .parse::<u16>()
        .map_err(|_| "Port must be between 1 and 65535.".to_owned())?;
    if port == 0 {
        return Err("Port 0 is not a valid local server port.".to_owned());
    }
    Ok(port)
}

pub fn endpoint_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

fn loopback_addr(port: u16) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, port))
}

#[derive(Debug, PartialEq, Eq)]
struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}

fn decode_chunked(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    loop {
        let Some(rel_end) = data[pos..].windows(2).position(|w| w == b"\r\n") else {
            return Err("Incomplete chunked HTTP response".to_owned());
        };
        let size_line = std::str::from_utf8(&data[pos..pos + rel_end])
            .map_err(|_| "Invalid chunk size encoding".to_owned())?;
        let hex = size_line.split(';').next().unwrap_or("").trim();
        let len = usize::from_str_radix(hex, 16)
            .map_err(|_| "Malformed chunk size in HTTP response".to_owned())?;
        pos += rel_end + 2;
        if len == 0 {
            break;
        }
        if out.len().saturating_add(len) > MAX_RESPONSE_BYTES {
            return Err("Local server response exceeded 4 MiB limit".to_owned());
        }
        let end = pos.checked_add(len).ok_or("Chunk length overflow")?;
        if end + 2 > data.len() {
            return Err("Truncated chunk body in HTTP response".to_owned());
        }
        out.extend_from_slice(&data[pos..end]);
        pos = end + 2;
    }
    Ok(out)
}

fn parse_http_response(raw: &[u8]) -> Result<HttpResponse, String> {
    let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err("Invalid HTTP response from local server (missing header terminator)".to_owned());
    };
    let headers_str = std::str::from_utf8(&raw[..hdr_end])
        .map_err(|_| "Non-UTF-8 HTTP headers from local server".to_owned())?;
    let mut lines = headers_str.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| "Malformed HTTP status line".to_owned())?;

    let mut is_chunked = false;
    let mut content_len: Option<usize> = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            } else if key == "content-length" {
                content_len = val.parse::<usize>().ok();
            }
        }
    }

    let body_slice = &raw[hdr_end + 4..];
    let body = if is_chunked {
        decode_chunked(body_slice)?
    } else if let Some(len) = content_len {
        if len > MAX_RESPONSE_BYTES {
            return Err("Local server response exceeded 4 MiB limit".to_owned());
        }
        if body_slice.len() < len {
            return Err("Truncated HTTP response body".to_owned());
        }
        body_slice[..len].to_vec()
    } else {
        body_slice.to_vec()
    };

    Ok(HttpResponse { status, body })
}

fn http_request(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<HttpResponse, String> {
    if port == 0 {
        return Err("Port 0 is invalid".to_owned());
    }
    let addr = loopback_addr(port);
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .map_err(|e| format!("Cannot connect to 127.0.0.1:{port} ({e})"))?;
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;

    let payload = body.unwrap_or(&[]);
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\n"
    );
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    }
    req.push_str("\r\n");

    stream
        .write_all(req.as_bytes())
        .and_then(|_| {
            if payload.is_empty() {
                Ok(())
            } else {
                stream.write_all(payload)
            }
        })
        .map_err(|e| format!("Failed sending request to 127.0.0.1:{port}: {e}"))?;

    let start = Instant::now();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err("Request cancelled.".to_owned());
        }
        if start.elapsed() > timeout {
            return Err("Local server timed out.".to_owned());
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if buf.len().saturating_add(n) > MAX_RESPONSE_BYTES + 16_384 {
                    return Err("Local server response exceeded 4 MiB limit".to_owned());
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {
                continue;
            }
            Err(e) => return Err(format!("Failed reading from 127.0.0.1:{port}: {e}")),
        }
    }

    parse_http_response(&buf)
}

pub fn parse_models_response(bytes: &[u8]) -> Vec<String> {
    let Ok(val) = serde_json::from_slice::<Value>(bytes) else {
        return Vec::new();
    };
    val["data"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item["id"].as_str())
                .filter(|id| !id.trim().is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_completion_response(bytes: &[u8]) -> Result<String, String> {
    let val: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("Invalid JSON from server: {e}"))?;
    if let Some(err_msg) = val["error"]["message"].as_str() {
        return Err(format!("Server error: {err_msg}"));
    }
    val["choices"][0]["message"]["content"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "The local server returned no message content.".to_owned())
}

pub fn check_connection(port: u16) -> ConnectionState {
    match http_request(port, "GET", "/v1/models", None, Duration::from_secs(4), None) {
        Ok(resp) if (200..300).contains(&resp.status) => ConnectionState::Online {
            models: parse_models_response(&resp.body),
        },
        Ok(resp) => ConnectionState::Offline(format!("HTTP {} from 127.0.0.1:{port}", resp.status)),
        Err(reason) => ConnectionState::Offline(reason),
    }
}

pub fn send_chat_completion(
    port: u16,
    model: &str,
    history: &[Message],
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    let api_messages: Vec<Value> = history
        .iter()
        .filter_map(|m| {
            let role = m.role.api_name()?;
            Some(json!({ "role": role, "content": m.content }))
        })
        .collect();
    if api_messages.is_empty() {
        return Err("No prompt to send.".to_owned());
    }
    let body = json!({
        "model": model.trim(),
        "messages": api_messages,
        "stream": false,
        "max_tokens": 1024
    })
    .to_string();

    let resp = http_request(
        port,
        "POST",
        "/v1/chat/completions",
        Some(body.as_bytes()),
        Duration::from_secs(120),
        Some(&cancel),
    )?;
    if !(200..300).contains(&resp.status) {
        if let Ok(err) = parse_completion_response(&resp.body) {
            return Err(err);
        }
        return Err(format!("Local server returned HTTP {}", resp.status));
    }
    parse_completion_response(&resp.body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Role;
    use std::net::TcpListener;

    #[test]
    fn validates_strictly_loopback_ports() {
        assert_eq!(validate_loopback_port("8080").unwrap(), 8080);
        assert_eq!(validate_loopback_port(" 11434 ").unwrap(), 11434);
        assert!(validate_loopback_port("").is_err());
        assert!(validate_loopback_port("0").is_err());
        assert!(validate_loopback_port("65536").is_err());
        assert!(validate_loopback_port("http://example.com:8080").is_err());
        assert!(validate_loopback_port("127.0.0.1:8080").is_err());
        assert!(validate_loopback_port("8080/v1").is_err());
    }

    #[test]
    fn parses_content_length_and_chunked_http_responses() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello";
        let resp = parse_http_response(plain).unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.body, b"hello");

        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let resp = parse_http_response(chunked).unwrap();
        assert_eq!(resp.body, b"hello world");

        assert!(parse_http_response(b"BROKEN").is_err());
    }

    #[test]
    fn parses_completion_and_models_json() {
        let models = br#"{"data":[{"id":"local-a"},{"id":"local-b"}]}"#;
        assert_eq!(parse_models_response(models), vec!["local-a", "local-b"]);

        let ok = br#"{"choices":[{"message":{"content":"Hi from loopback"}}]}"#;
        assert_eq!(parse_completion_response(ok).unwrap(), "Hi from loopback");

        let err = br#"{"error":{"message":"model not loaded"}}"#;
        assert!(parse_completion_response(err).unwrap_err().contains("model not loaded"));

        assert!(parse_completion_response(b"{}").is_err());
    }

    #[test]
    fn roundtrips_real_loopback_server() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            for i in 0..2 {
                let (mut sock, _) = listener.accept().unwrap();
                let mut req = Vec::new();
                let mut chunk = [0u8; 2048];
                loop {
                    let n = sock.read(&mut chunk).unwrap();
                    if n == 0 {
                        break;
                    }
                    req.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                        let hdr = String::from_utf8_lossy(&req[..pos]);
                        let cl = hdr
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.trim().eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        if req.len() >= pos + 4 + cl {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&req);
                let body = if i == 0 {
                    assert!(text.starts_with("GET /v1/models "));
                    r#"{"data":[{"id":"test-model"}]}"#
                } else {
                    assert!(text.starts_with("POST /v1/chat/completions "));
                    r#"{"choices":[{"message":{"content":"loopback ok"}}]}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
            }
        });

        match check_connection(port) {
            ConnectionState::Online { models } => assert_eq!(models, vec!["test-model"]),
            other => panic!("unexpected state: {other:?}"),
        }
        let history = vec![Message {
            role: Role::User,
            content: "ping".into(),
        }];
        let reply = send_chat_completion(port, "test-model", &history, Arc::new(AtomicBool::new(false))).unwrap();
        assert_eq!(reply, "loopback ok");
        server.join().unwrap();
    }
}
