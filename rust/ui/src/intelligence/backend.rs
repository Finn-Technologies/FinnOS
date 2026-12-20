//! Loopback-only writing request backend for the Writing Tools panel.
//! Talks to the local DeepSystem / OpenAI-compatible server on 127.0.0.1.

use super::Action;
use serde_json::{json, Value};
use std::{
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    sync::mpsc,
    time::{Duration, Instant},
};

const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

/// Local DeepSystem port: `FINN_DEEPSYSTEM_PORT` override, otherwise 8080.
pub fn default_port() -> u16 {
    std::env::var("FINN_DEEPSYSTEM_PORT")
        .ok()
        .and_then(|raw| raw.trim().parse::<u16>().ok())
        .filter(|port| *port > 0)
        .unwrap_or(8080)
}

fn parse_http(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err("Invalid HTTP response from the local model server.".to_owned());
    };
    let head = std::str::from_utf8(&raw[..end])
        .map_err(|_| "Non-UTF-8 HTTP headers from the local server.".to_owned())?;
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| "Malformed HTTP status line.".to_owned())?;
    let mut chunked = false;
    let mut length: Option<usize> = None;
    for line in lines {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        if key == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
            chunked = true;
        } else if key == "content-length" {
            length = value.parse::<usize>().ok();
        }
    }
    let body = &raw[end + 4..];
    if chunked {
        let mut out = Vec::new();
        let mut pos = 0usize;
        loop {
            let Some(rel) = body[pos..].windows(2).position(|w| w == b"\r\n") else {
                return Err("Incomplete chunked response.".to_owned());
            };
            let line = std::str::from_utf8(&body[pos..pos + rel])
                .map_err(|_| "Invalid chunk header.".to_owned())?;
            let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16)
                .map_err(|_| "Malformed chunk size.".to_owned())?;
            pos += rel + 2;
            if size == 0 {
                break;
            }
            if pos + size + 2 > body.len() || out.len() + size > MAX_RESPONSE_BYTES {
                return Err("Truncated or oversized chunked response.".to_owned());
            }
            out.extend_from_slice(&body[pos..pos + size]);
            pos += size + 2;
        }
        Ok((status, out))
    } else if let Some(len) = length {
        if len > MAX_RESPONSE_BYTES || body.len() < len {
            return Err("Truncated or oversized response body.".to_owned());
        }
        Ok((status, body[..len].to_vec()))
    } else {
        Ok((status, body.to_vec()))
    }
}

/// Sends one transformation request through the strict loopback HTTP endpoint.
pub fn complete_action(action: &Action, text: &str, port: u16) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("There is no text to write.".to_owned());
    }
    if port == 0 {
        return Err("Invalid local port.".to_owned());
    }
    let payload = json!({
        "model": "",
        "messages": [
            { "role": "system", "content": action.system_prompt() },
            { "role": "user", "content": action.user_prompt(text) }
        ],
        "stream": false,
        "max_tokens": 1024
    })
    .to_string();

    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| {
        format!("Cannot reach FinnIntelligence on 127.0.0.1:{port} ({e}). Start the local model in DeepSystem first.")
    })?;
    stream
        .set_read_timeout(Some(Duration::from_millis(200)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;

    let request = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nAccept: application/json\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
        payload.len(),
        payload
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("Failed sending request to 127.0.0.1:{port}: {e}"))?;

    let start = Instant::now();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        if start.elapsed() > Duration::from_secs(120) {
            return Err("The local model timed out.".to_owned());
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                if buf.len() + n > MAX_RESPONSE_BYTES + 16_384 {
                    return Err("Local server response exceeded the size limit.".to_owned());
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {
                continue;
            }
            Err(e) => return Err(format!("Failed reading from 127.0.0.1:{port}: {e}")),
        }
    }

    let (status, body) = parse_http(&buf)?;
    let value: Value = serde_json::from_slice(&body)
        .map_err(|_| "The local server returned invalid JSON.".to_owned())?;
    if status != 200 {
        if let Some(message) = value["error"]["message"].as_str() {
            return Err(format!("FinnIntelligence: {message}"));
        }
        return Err(format!("Local model server returned HTTP {status}."));
    }
    value["choices"][0]["message"]["content"]
        .as_str()
        .map(str::trim)
        .filter(|answer| !answer.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "The local model returned no text.".to_owned())
}

/// Runs [`complete_action`] on a background thread and delivers the result on
/// the GTK main loop without blocking the UI.
pub fn request_action<F>(action: Action, text: String, port: u16, done: F)
where
    F: FnOnce(Result<String, String>) + 'static,
{
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(complete_action(&action, &text, port));
    });
    let mut callback = Some(done);
    gtk::glib::timeout_add_local(Duration::from_millis(40), move || {
        match rx.try_recv() {
            Ok(result) => {
                if let Some(cb) = callback.take() {
                    cb(result);
                }
                gtk::glib::ControlFlow::Break
            }
            Err(mpsc::TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
            Err(mpsc::TryRecvError::Disconnected) => {
                if let Some(cb) = callback.take() {
                    cb(Err("The writing request stopped unexpectedly.".to_owned()));
                }
                gtk::glib::ControlFlow::Break
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn parses_plain_and_chunked_responses() {
        let plain = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello";
        assert_eq!(parse_http(plain).unwrap(), (200, b"hello".to_vec()));
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n";
        assert_eq!(parse_http(chunked).unwrap().1, b"hello");
        assert!(parse_http(b"BROKEN").is_err());
    }

    #[test]
    fn roundtrips_loopback_action_request() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = sock.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                req.extend_from_slice(&buf[..n]);
                if let Some(pos) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&req[..pos]);
                    let len = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.trim()
                                .eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())?
                        })
                        .unwrap_or(0);
                    if req.len() >= pos + 4 + len {
                        break;
                    }
                }
            }
            let text = String::from_utf8_lossy(&req);
            assert!(text.starts_with("POST /v1/chat/completions "));
            assert!(text.contains("Proofread the text"));
            assert!(text.contains("Whole note"));
            let body = r#"{"choices":[{"message":{"content":"Whole note, corrected."}}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).unwrap();
        });
        let answer = complete_action(&Action::Proofread, "Whole note", port).unwrap();
        assert_eq!(answer, "Whole note, corrected.");
        server.join().unwrap();
    }

    #[test]
    fn reports_empty_text_and_offline_server() {
        assert!(complete_action(&Action::Rewrite, "   ", 8080)
            .unwrap_err()
            .contains("no text"));
        let unused = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = unused.local_addr().unwrap().port();
        drop(unused);
        let err = complete_action(&Action::Summary, "text", port).unwrap_err();
        assert!(err.contains("Cannot reach FinnIntelligence"));
    }
}
