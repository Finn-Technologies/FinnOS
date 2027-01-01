//! A push-to-talk session has no persistent audio or transcript file.
use crate::{engine::Signal, settings::Settings};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::oneshot,
    time::timeout,
};

const RATE: u32 = 16_000;
const LIMIT: usize = RATE as usize * 2 * 90;

fn wav(pcm: &[u8]) -> Vec<u8> {
    let n = pcm.len() as u32 & !1;
    let mut out = Vec::with_capacity(n as usize + 44);
    out.extend(b"RIFF");
    out.extend((36 + n).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16_u32.to_le_bytes());
    out.extend([1, 0, 1, 0]);
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend(n.to_le_bytes());
    out.extend(&pcm[..n as usize]);
    out
}
fn level(data: &[u8]) -> f32 {
    let power = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| {
            let v = f32::from(i16::from_le_bytes([p[0], p[1]])) / 32768.;
            v * v
        })
        .sum::<f32>();
    (power / (data.len() / 2).max(1) as f32).sqrt()
}
fn clean(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if matches!(
            line,
            "[BLANK_AUDIO]" | "[Silence]" | "(silence)" | "[Music]"
        ) {
            continue;
        }
        if !out.is_empty() {
            out.push(' ')
        }
        out.push_str(line)
    }
    out
}
// A personal dictionary is opt-in. Match whole words, never rewrite
// substrings of unrelated words, and never interpret dictation as commands.
fn vocabulary(text: &str, entries: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let rules: Vec<_> = entries
        .split(',')
        .filter_map(|s| s.split_once('='))
        .map(|(src, dst)| (src.trim(), dst.trim()))
        .filter(|(src, dst)| !src.is_empty() && !dst.is_empty())
        .take(128)
        .collect();
    if rules.is_empty() {
        return text.to_owned();
    }
    let mut output = String::new();
    let mut pos = 0;
    for (offset, word) in text.split_word_bound_indices() {
        if offset < pos {
            continue;
        }
        let replacement = rules
            .iter()
            .filter(|(src, _)| {
                text[offset..]
                    .get(..src.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(src))
                    && !text[offset + src.len()..].starts_with(char::is_alphanumeric)
            })
            .max_by_key(|(src, _)| src.len());
        let (source, rendered) = replacement.copied().unwrap_or((word, word));
        output.push_str(rendered);
        pos = offset + source.len();
        if output.len() > 32000 {
            break;
        }
    }
    output
}

pub async fn dictate(
    s: &Settings,
    mut stop: oneshot::Receiver<()>,
    emit: impl Fn(Signal),
) -> Result<String, String> {
    if !Path::new(&s.speech).is_file() {
        return Err("Choose a local Whisper model in Voice first.".into());
    }
    if !std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|p| p.join("whisper-cli").is_file()))
    {
        return Err("Install whisper-cli to enable dictation.".into());
    }
    let mut recorder = Command::new("pw-record")
        .args([
            "--raw",
            "--rate=16000",
            "--channels=1",
            "--format=s16",
            "--latency=40ms",
            "-",
        ])
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Install pw-record for microphone input.")?;
    let mut input = recorder.stdout.take().unwrap();
    let mut pcm = Vec::new();
    let mut buf = [0; 3200];
    let mut peak = 0f32;
    while pcm.len() < LIMIT {
        tokio::select! {
            _=&mut stop=>break,
            read=timeout(Duration::from_secs(4),input.read(&mut buf))=>{
                let n=read.map_err(|_|"No microphone data. Check your input device.")?.map_err(|_|"Microphone read failed.")?;
                if n==0{return Err("Microphone unavailable. Check PipeWire and permissions.".into())}
                let amplitude=level(&buf[..n]);peak=peak.max(amplitude);
                emit(Signal::Level((amplitude*9.).min(1.)));
                pcm.extend_from_slice(&buf[..n]);
            }
        }
    }
    let _ = recorder.kill().await;
    if pcm.len() < 6400 || peak < 0.002 {
        return Err("No speech detected. Try again closer to the microphone.".into());
    }
    emit(Signal::Stage("Transcribing locally…"));
    let mut cmd = Command::new("whisper-cli");
    cmd.args([
        "--model",
        &s.speech,
        "--language",
        "auto",
        "--no-timestamps",
        "--no-prints",
        "--file",
        "-",
    ]);
    let names = s
        .vocabulary
        .split(',')
        .map(str::trim)
        .filter(|v| !v.is_empty() && !v.contains('='))
        .collect::<Vec<_>>()
        .join(", ");
    if !names.is_empty() {
        cmd.args(["--prompt", &names]);
    }
    let mut child = cmd
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Cannot start whisper-cli.")?;
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(&wav(&pcm))
        .await
        .map_err(|_| "Speech model could not read audio.")?;
    drop(pipe);
    let output = child
        .wait_with_output()
        .await
        .map_err(|_| "Transcription failed.")?;
    if !output.status.success() {
        return Err("Transcription failed. Check the Whisper model.".into());
    }
    let text = clean(&String::from_utf8_lossy(&output.stdout));
    if text.is_empty() {
        return Err("No speech recognized.".into());
    }
    let text = vocabulary(&text, &s.vocabulary);
    if text.chars().count() > 8000 {
        return Err("Dictation exceeds the 8,000 character limit.".into());
    }
    Ok(text)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dictionary() {
        assert_eq!(
            vocabulary(
                "Finn OS, deep system and deep systems.",
                "finn os=FinnOS, deep system=DeepSystem, Neovim"
            ),
            "FinnOS, DeepSystem and deep systems."
        );
        assert_eq!(vocabulary("Finland + fin", "fin=Finn"), "Finland + Finn");
    }
    #[test]
    fn audio_format() {
        let bytes = wav(&[0, 0, 0, 64, 3]);
        assert_eq!(bytes.len(), 48);
        assert_eq!(&bytes[40..44], &4u32.to_le_bytes());
        assert_eq!(level(&[0, 64]), 0.5);
        assert_eq!(level(&[0; 32]), 0.);
        assert_eq!(clean("  hello \n there \n[BLANK_AUDIO]"), "hello there");
    }
}
