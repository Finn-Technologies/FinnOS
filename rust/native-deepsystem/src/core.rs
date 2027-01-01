use std::{
    io::{Read, Write},
    net::TcpListener,
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, Command},
    sync::mpsc,
    time::timeout,
};

pub struct Worker {
    child: Child,
    model: String,
    pub base: String,
    pub key: String,
}

async fn monitor(mut stream: impl AsyncRead + Unpin, port: u16, signal: mpsc::Sender<()>) {
    let markers =
        ["127.0.0.1", "localhost"].map(|host| format!("listening on http://{host}:{port}"));
    let mut buffer = Vec::new();
    let mut bytes = [0; 1024];
    let mut found = false;
    while let Ok(n) = stream.read(&mut bytes).await {
        if n == 0 {
            break;
        }
        if found {
            continue;
        }
        buffer.extend_from_slice(&bytes[..n]);
        if String::from_utf8_lossy(&buffer).lines().any(|line| {
            markers.iter().any(|marker| {
                line.split_once(marker)
                    .is_some_and(|(_, tail)| !tail.starts_with(|c: char| c.is_ascii_digit()))
            })
        }) {
            let _ = signal.try_send(());
            found = true;
        }
        if buffer.len() > 8192 {
            buffer.drain(..4096);
        }
    }
}
impl Worker {
    pub fn running(&mut self, path: &str) -> bool {
        self.model == path && matches!(self.child.try_wait(), Ok(None))
    }
    pub async fn start(model: &str) -> Result<Self, String> {
        let mut magic = [0; 4];
        let error = "Choose a readable GGUF model.";
        let mut file = std::fs::File::open(model).map_err(|_| error)?;
        file.read_exact(&mut magic).map_err(|_| error)?;
        if &magic != b"GGUF" {
            return Err(error.into());
        }
        let mut key_file =
            tempfile::NamedTempFile::new().map_err(|_| "Cannot create a private key file.")?;
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).map_err(|_| "Randomness unavailable.")?;
        let key = secret
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        writeln!(key_file, "{key}").map_err(|_| "Cannot initialize CoreAI.")?;
        let port = TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.local_addr())
            .map_err(|_| "No local port available.")?
            .port();
        let base = format!("http://127.0.0.1:{port}");
        let mut command = Command::new("llama-server");
        for (k, _) in std::env::vars_os() {
            if k.to_string_lossy().starts_with("LLAMA_ARG_") {
                command.env_remove(k);
            }
        }
        let mut child = command
            .args([
                "--model",
                model,
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--api-key-file",
            ])
            .arg(key_file.path())
            .args([
                "--parallel",
                "1",
                "--ctx-size",
                "4096",
                "--poll",
                "0",
                "--no-webui",
                "--no-warmup",
            ])
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "Install llama-server to run a GGUF.")?;
        let (tx, mut rx) = mpsc::channel(1);
        tokio::spawn(monitor(child.stdout.take().unwrap(), port, tx.clone()));
        tokio::spawn(monitor(child.stderr.take().unwrap(), port, tx));
        if timeout(Duration::from_secs(90), rx.recv())
            .await
            .map_err(|_| "CoreAI startup timed out.")?
            .is_none()
            || child.try_wait().ok().flatten().is_some()
        {
            return Err("CoreAI stopped. Check model compatibility and memory.".into());
        }
        Ok(Self {
            child,
            model: model.into(),
            base: format!("{base}/v1"),
            key,
        })
    }
}
