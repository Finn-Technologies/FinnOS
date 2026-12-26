use crate::harness::Snapshot;
use serde_json::{json, Value};
use std::process::Stdio;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdout, Command},
    time::{timeout, Duration},
};

struct Session {
    child: Child,
    output: BufReader<ChildStdout>,
    id: u32,
}
impl Session {
    async fn start(program: &str) -> Result<Self, String> {
        let mut child = Command::new(program)
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "FinnOS desktop unavailable.")?;
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut session = Self {
            child,
            output,
            id: 0,
        };
        let init=session.request("initialize",json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"DeepSystem","version":env!("CARGO_PKG_VERSION")}})).await?;
        if !init["protocolVersion"].is_string() {
            return Err("MCP initialization failed.".into());
        }
        session
            .send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await?;
        Ok(session)
    }
    async fn send(&mut self, req: Value) -> Result<(), String> {
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(format!("{req}\n").as_bytes())
            .await
            .map_err(|_| "Desktop disconnected.".into())
    }
    async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}))
            .await?;
        let mut line = String::new();
        (&mut self.output)
            .take(2_097_153)
            .read_line(&mut line)
            .await
            .map_err(|_| "Desktop read failed.")?;
        if !line.ends_with('\n') || line.len() > 2_097_152 {
            return Err("Missing or oversized desktop reply.".into());
        }
        let v: Value = serde_json::from_str(&line).map_err(|_| "Invalid MCP reply.")?;
        if v["id"] != self.id
            || v["jsonrpc"] != "2.0"
            || v.get("error").is_some()
            || v["result"]["isError"] == true
        {
            return Err("Desktop unavailable. Check your unlocked session.".into());
        }
        Ok(v["result"].clone())
    }
    async fn call(&mut self, name: &str, args: Value) -> Result<String, String> {
        let v = self
            .request("tools/call", json!({"name":name,"arguments":args}))
            .await?;
        v["content"][0]["text"]
            .as_str()
            .map(String::from)
            .ok_or("Missing MCP text.".into())
    }
    async fn events(&mut self, args: Value) -> Result<Value, String> {
        serde_json::from_str(&self.call("desktop_events", args).await?)
            .map_err(|_| "Invalid desktop event.".into())
    }
}

#[derive(Default)]
pub struct Desktop(Option<Session>);

impl Desktop {
    pub fn connected(&self) -> bool {
        self.0.is_some()
    }

    // Taking ownership ensures cancellation drops the child together with any
    // partially consumed response. Never replay a mutation on a new connection.
    async fn acquire(&mut self, program: &str) -> Result<Session, String> {
        if let Some(mut session) = self.0.take() {
            if matches!(session.child.try_wait(), Ok(None)) {
                return Ok(session);
            }
        }
        Session::start(program).await
    }

    pub async fn snapshot(&mut self, program: &str) -> Result<Snapshot, String> {
        timeout(Duration::from_secs(5), async {
            let mut session = self.acquire(program).await?;
            let result = Snapshot::parse(&session.call("system_snapshot", json!({})).await?)?;
            self.0 = Some(session);
            Ok(result)
        })
        .await
        .map_err(|_| "Desktop timed out.".to_owned())?
    }

    pub async fn focus(&mut self, program: &str, id: u64, label: &str) -> Result<String, String> {
        timeout(Duration::from_secs(5), async {
            let mut session = self.acquire(program).await?;
            let result = focus_checked(&mut session, id, label).await?;
            self.0 = Some(session);
            Ok(result)
        })
        .await
        .map_err(|_| "Focus timed out.".to_owned())?
    }
}

async fn focus_checked(session: &mut Session, id: u64, label: &str) -> Result<String, String> {
    let state = session.events(json!({})).await?;
    let mut desktop = state["events"][0]["state"].clone();
    desktop["apps"] = json!([]);
    if !Snapshot::parse(&desktop.to_string())?
        .windows
        .contains(&(id, label.into()))
    {
        return Err("Window changed. Refresh the workspace.".into());
    }
    if desktop["windows"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w["id"] == id && w["focused"] == true)
    {
        return Ok("Already focused".into());
    }
    session
        .call(
            "desktop_actions",
            json!({"steps":[{"action":"focus","id":id}]}),
        )
        .await?;
    let after = session
        .events(json!({"since":state["cursor"],"timeoutMs":1000}))
        .await?;
    if after["events"].as_array().is_some_and(|events| {
        events
            .iter()
            .any(|e| e["window"]["id"] == id && e["window"]["focused"] == true)
    }) {
        Ok("Window focused".into())
    } else {
        Err("Focus requested but not confirmed.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn workspace_and_confirmation_over_stdio() {
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/deepsystem/mock-mcp.py"
        );
        let mut desktop = Desktop::default();
        let s = desktop.snapshot(fixture).await.unwrap();
        let pid = desktop.0.as_ref().unwrap().child.id();
        assert_eq!(s.windows.len(), 1);
        let (id, label) = &s.windows[0];
        assert_eq!(
            desktop.focus(fixture, *id, label).await.unwrap(),
            "Window focused"
        );
        assert_eq!(pid, desktop.0.as_ref().unwrap().child.id());
        assert!(desktop.focus(fixture, *id, "stale title").await.is_err());
    }
}
