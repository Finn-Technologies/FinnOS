use gtk::{glib, prelude::*, Box, Button, Entry, Orientation::*, ScrolledWindow, TextView};
use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn reply(port: u16, model: &str, prompt: &str) -> Result<String, String> {
    let request = json!({"model":model,"messages":[{"role":"user","content":prompt}],"stream":false,"max_tokens":1024});
    // An explicit loopback service keeps the prompt off the command line and out of proxy logs.
    let mut child = Command::new("curl")
        .args([
            "-q",
            "--silent",
            "--show-error",
            "--fail",
            "--noproxy",
            "*",
            "--max-time",
            "120",
            "--max-filesize",
            "4194304",
            "--header",
            "Content-Type: application/json",
            "--data-binary",
            "@-",
        ])
        .arg(format!("http://127.0.0.1:{port}/v1/chat/completions"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let sent = child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes());
    let res = child.wait_with_output().map_err(|e| e.to_string())?;
    sent.map_err(|e| e.to_string())?;
    if !res.status.success() {
        return Err(String::from_utf8_lossy(&res.stderr).into_owned());
    }
    parse(&res.stdout)
}
fn parse(bytes: &[u8]) -> Result<String, String> {
    let response: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    response["choices"][0]["message"]["content"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .ok_or("The local server returned no answer".into())
}
pub fn page() -> Box {
    let root = Box::new(Vertical, 10);
    let description = finn_ui::label("Send a prompt to a running local model on 127.0.0.1");
    root.add(&description);
    let bar = Box::new(Horizontal, 8);
    let port = Entry::new();
    port.set_placeholder_text(Some("Server port"));
    let model = Entry::new();
    model.set_placeholder_text(Some("Model ID"));
    bar.add(&port);
    bar.pack_start(&model, true, true, 0);
    root.add(&bar);
    let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    let output = TextView::new();
    output.set_editable(false);
    output.set_left_margin(14);
    output.set_right_margin(14);
    output.set_top_margin(12);
    output.set_wrap_mode(gtk::WrapMode::WordChar);
    scroll.add(&output);
    root.pack_start(&scroll, true, true, 0);
    let prompt = Entry::new();
    prompt.set_placeholder_text(Some("Ask DeepSystem"));
    let send = Button::with_label("Send");
    finn_ui::style(&send, "suggested-action");
    let row = Box::new(Horizontal, 8);
    row.pack_start(&prompt, true, true, 0);
    row.add(&send);
    root.add(&row);
    let buffer = output.buffer().unwrap();
    send.connect_clicked(move |b| {
        let Some(p) = port.text().parse::<u16>().ok().filter(|p| *p > 0) else {
            buffer.set_text("Enter a port between 1 and 65535");
            return;
        };
        let m = model.text().trim().to_owned();
        let q = prompt.text().trim().to_owned();
        if m.is_empty() || q.is_empty() {
            buffer.set_text("Enter a model ID and a prompt");
            return;
        }
        buffer.set_text("Waiting for the local server…");
        b.set_sensitive(false);
        let b = b.clone();
        let buffer = buffer.clone();
        glib::MainContext::default().spawn_local(async move {
            let answer = gtk::gio::spawn_blocking(move || reply(p, &m, &q))
                .await
                .unwrap_or_else(|_| Err("Local request failed".into()));
            buffer.set_text(&answer.unwrap_or_else(|why| format!("Cannot get a response — {why}")));
            b.set_sensitive(true);
        });
    });
    root
}
#[test]
fn response_requires_content() {
    assert!(parse(b"{}").is_err());
    assert_eq!(
        parse(br#"{"choices":[{"message":{"content":"Hello"}}]}"#).unwrap(),
        "Hello"
    );
}
