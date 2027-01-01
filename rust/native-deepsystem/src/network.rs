use crate::{
    harness::Filter,
    settings::{endpoint, Settings},
};
use reqwest::{Client, Response};
use serde_json::Value;
use std::time::Duration;

const LIMIT: usize = 2_097_152;
const LARGE: &str = "Provider reply exceeds 2 MiB.";
const INVALID: &str = "Invalid completion response.";
pub fn client() -> Result<Client, String> {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(180))
        .pool_idle_timeout(Duration::from_secs(120))
        .tcp_nodelay(true)
        .build()
        .map_err(|_| "Could not initialize HTTPS.".into())
}
async fn send(
    client: &Client,
    base: &str,
    key: &str,
    payload: Option<Value>,
) -> Result<Response, String> {
    let (url, _) = endpoint(base)?;
    let path = url.as_str().trim_end_matches('/');
    let req = match payload {
        Some(data) => client.post(format!("{path}/chat/completions")).json(&data),
        None => client.get(format!("{path}/models")),
    };
    let req = if key.is_empty() {
        req
    } else {
        req.bearer_auth(key)
    };
    let reply = req.send().await.map_err(|e| {
        if e.is_timeout() {
            "Provider timed out."
        } else {
            "Cannot reach the provider. Check the URL and TLS."
        }
    })?;
    if reply.status().as_u16() != 200 {
        return Err(format!(
            "Provider returned HTTP {}.",
            reply.status().as_u16()
        ));
    }
    if reply.content_length().is_some_and(|n| n > LIMIT as u64) {
        return Err(LARGE.into());
    }
    Ok(reply)
}
async fn body(mut reply: Response) -> Result<Value, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = reply
        .chunk()
        .await
        .map_err(|_| "Incomplete provider reply.")?
    {
        if bytes.len() + chunk.len() > LIMIT {
            return Err(LARGE.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| INVALID.into())
}
pub async fn discover(client: &Client, s: &Settings) -> Result<Vec<String>, String> {
    let data = body(send(client, &s.base, &s.key, None).await?).await?;
    let ids: Vec<_> = data["data"]
        .as_array()
        .ok_or("Missing model list.")?
        .iter()
        .filter_map(|v| v["id"].as_str())
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 256
                && !id.contains(',')
                && !id.chars().any(char::is_control)
        })
        .filter(|id| {
            !["embed", "whisper", "rerank", "moderation", "tts", "dall-e"]
                .iter()
                .any(|tag| id.to_lowercase().contains(tag))
        })
        .take(64)
        .map(str::to_owned)
        .collect();
    if ids.is_empty() {
        return Err("No chat candidates found.".into());
    }
    Ok(ids)
}

#[derive(Default)]
struct Stream {
    line: Vec<u8>,
    bytes: usize,
    filter: Filter,
    answer: String,
    done: bool,
}
impl Stream {
    fn push(&mut self, chunk: &[u8]) -> Result<&str, String> {
        let offset = self.answer.len();
        self.bytes += chunk.len();
        if self.bytes > LIMIT {
            return Err(LARGE.into());
        }
        for part in chunk.split_inclusive(|b| *b == b'\n') {
            self.line.extend_from_slice(part);
            if !self.line.ends_with(b"\n") {
                continue;
            }
            let line = std::str::from_utf8(&self.line).map_err(|_| INVALID)?.trim();
            if let Some(data) = line.strip_prefix("data:").map(str::trim) {
                if data == "[DONE]" {
                    self.done = true;
                    break;
                }
                if !data.is_empty() {
                    let v: Value = serde_json::from_str(data).map_err(|_| INVALID)?;
                    if v.get("error").is_some() {
                        return Err("Provider ended the stream with an error.".into());
                    }
                    let choice = &v["choices"][0];
                    check_finish(choice)?;
                    if let Some(delta) = choice["delta"]["content"].as_str() {
                        self.answer += &self.filter.feed(delta);
                    }
                }
            }
            self.line.clear();
        }
        Ok(&self.answer[offset..])
    }
    fn finish(mut self) -> Result<String, String> {
        if !self.done {
            return Err("Reply interrupted before completion.".into());
        }
        self.answer += &self.filter.finish()?;
        Ok(self.answer)
    }
}
fn check_finish(choice: &Value) -> Result<(), String> {
    match choice["finish_reason"].as_str() {
        Some("length") => Err("Output limit reached. Try a shorter request.".into()),
        Some("content_filter" | "tool_calls") => {
            Err("Provider did not return a usable text answer.".into())
        }
        _ => Ok(()),
    }
}
pub async fn complete(
    client: &Client,
    base: &str,
    key: &str,
    payload: Value,
    mut emit: impl FnMut(&str),
) -> Result<String, String> {
    let mut reply = send(client, base, key, Some(payload)).await?;
    if reply
        .headers()
        .get("content-type")
        .and_then(|h| h.to_str().ok())
        .is_some_and(|s| s.to_ascii_lowercase().starts_with("text/event-stream"))
    {
        let mut stream = Stream::default();
        while let Some(chunk) = reply.chunk().await.map_err(|_| "Stream interrupted.")? {
            let part = stream.push(&chunk)?;
            if !part.is_empty() {
                emit(part)
            }
            if stream.done {
                break;
            }
        }
        stream.finish()
    } else {
        let v = body(reply).await?;
        let choice = &v["choices"][0];
        check_finish(choice)?;
        let mut f = Filter::default();
        let mut answer = f.feed(choice["message"]["content"].as_str().ok_or(INVALID)?);
        answer += &f.finish()?;
        emit(&answer);
        Ok(answer)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arbitrary_boundaries() {
        let mut s = Stream::default();
        let mut visible = String::new();
        for part in ["<th", "INK>hidden", "</thi", "nk>Grüße", "!"] {
            let line = format!(
                "data: {}\r\n\r\n",
                serde_json::json!({"choices":[{"delta":{"content":part}}]})
            );
            for b in line.bytes() {
                visible += s.push(&[b]).unwrap();
            }
        }
        assert_eq!(visible, "Grüße!");
        s.push(b"data: [DONE]\n").unwrap();
        assert_eq!(s.finish().unwrap(), visible);
        assert!(Stream::default().finish().is_err());
        assert!(Stream::default().push(b"data: nonsense\n").is_err());
        assert!(Stream::default().push(&vec![0; LIMIT + 1]).is_err());
    }
}
