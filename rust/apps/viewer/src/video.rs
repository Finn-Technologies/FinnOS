//! Minimal video playback for the Rust viewer: ffprobe metadata plus an
//! ffmpeg rawvideo frame stream drawn on the Cairo stage and optional ffplay audio.

use finn_ui::gtk::gdk_pixbuf::Pixbuf;
use std::cell::{Cell, RefCell};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct VideoInfo {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
}

#[derive(Debug, Clone)]
pub struct MediaTrack {
    pub ordinal: usize,
    pub label: String,
}

#[derive(Debug, Clone)]
pub enum SubtitleSource {
    Embedded(usize),
    Sidecar(PathBuf),
}

#[derive(Debug, Clone)]
pub struct SubtitleTrack {
    pub label: String,
    pub source: SubtitleSource,
}

#[derive(Debug, Clone)]
pub struct SubtitleCue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

pub fn probe_streams(path: &Path) -> (Vec<MediaTrack>, Vec<SubtitleTrack>) {
    let output = Command::new("ffprobe")
        .args([
            "-v", "error",
            "-show_entries", "stream=index,codec_type,codec_name:stream_tags=title,language",
            "-of", "json",
            path.to_str().unwrap_or(""),
        ])
        .output();
    let mut audio = Vec::new();
    let mut subtitles = Vec::new();
    if let Ok(output) = output {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(streams) = value.get("streams").and_then(|s| s.as_array()) {
                    let mut audio_ordinal = 0usize;
                    let mut sub_ordinal = 0usize;
                    for stream in streams {
                        let kind = stream.get("codec_type").and_then(|v| v.as_str()).unwrap_or("");
                        if kind != "audio" && kind != "subtitle" {
                            continue;
                        }
                        let codec = stream.get("codec_name").and_then(|v| v.as_str()).unwrap_or("");
                        let tags = stream.get("tags");
                        let title = tags.and_then(|t| t.get("title")).and_then(|v| v.as_str()).unwrap_or("");
                        let language = tags.and_then(|t| t.get("language")).and_then(|v| v.as_str()).unwrap_or("");
                        let detail = if !title.is_empty() {
                            title.to_string()
                        } else if !language.is_empty() && language != "und" {
                            language.to_string()
                        } else {
                            String::new()
                        };
                        if kind == "audio" {
                            let label = if detail.is_empty() {
                                format!("Audio {}", audio_ordinal + 1)
                            } else {
                                format!("Audio {}: {}", audio_ordinal + 1, detail)
                            };
                            audio.push(MediaTrack { ordinal: audio_ordinal, label });
                            audio_ordinal += 1;
                        } else {
                            let label = if detail.is_empty() {
                                format!("Subtitle {} ({})", sub_ordinal + 1, codec.to_ascii_uppercase())
                            } else {
                                format!("Subtitle {}: {}", sub_ordinal + 1, detail)
                            };
                            subtitles.push(SubtitleTrack {
                                label,
                                source: SubtitleSource::Embedded(sub_ordinal),
                            });
                            sub_ordinal += 1;
                        }
                    }
                }
            }
        }
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path.file_stem().and_then(|v| v.to_str()).unwrap_or("");
    for extension in ["srt", "vtt"] {
        let candidate = parent.join(format!("{stem}.{extension}"));
        if candidate.is_file() {
            subtitles.insert(
                0,
                SubtitleTrack {
                    label: format!("Sidecar ({})", extension.to_ascii_uppercase()),
                    source: SubtitleSource::Sidecar(candidate),
                },
            );
            break;
        }
    }
    (audio, subtitles)
}

pub fn load_subtitle_cues(path: &Path, source: &SubtitleSource) -> Vec<SubtitleCue> {
    let text = match source {
        SubtitleSource::Sidecar(file) => fs::read_to_string(file).ok(),
        SubtitleSource::Embedded(ordinal) => {
            let output = Command::new("ffmpeg")
                .args([
                    "-v", "error",
                    "-i", path.to_str().unwrap_or(""),
                    "-map", &format!("0:s:{ordinal}"),
                    "-f", "srt",
                    "-",
                ])
                .output();
            match output {
                Ok(output) if output.status.success() => {
                    Some(String::from_utf8_lossy(&output.stdout).into_owned())
                }
                _ => None,
            }
        }
    };
    let Some(text) = text else { return Vec::new() };
    parse_subtitles(&text)
}

fn parse_timestamp(value: &str) -> Option<f64> {
    let cleaned = value.trim().replace(',', ".");
    let mut parts = cleaned.split(':');
    let first: f64 = parts.next()?.trim().parse().ok()?;
    let second: f64 = parts.next().unwrap_or("0").trim().parse().ok()?;
    let third: f64 = parts.next().unwrap_or("0").trim().parse().ok()?;
    Some(first * 3600.0 + second * 60.0 + third)
}

fn strip_subtitle_markup(text: &str) -> String {
    let mut result = String::new();
    let mut in_tag = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '<' {
            in_tag = true;
            continue;
        }
        if ch == '>' && in_tag {
            in_tag = false;
            continue;
        }
        if in_tag {
            continue;
        }
        if ch == '\\' && matches!(chars.peek(), Some('N' | 'n')) {
            chars.next();
            result.push('\n');
            continue;
        }
        result.push(ch);
    }
    result
}

pub fn parse_subtitles(text: &str) -> Vec<SubtitleCue> {
    let mut cues = Vec::new();
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        let Some(index) = lines.iter().position(|line| line.contains("-->")) else {
            continue;
        };
        let timing = lines[index];
        let Some((left, right)) = timing.split_once("-->") else {
            continue;
        };
        let Some(start) = parse_timestamp(left) else {
            continue;
        };
        let end_part = right.split_whitespace().next().unwrap_or("");
        let Some(end) = parse_timestamp(end_part) else {
            continue;
        };
        let body: Vec<String> = lines
            .iter()
            .skip(index + 1)
            .map(|line| strip_subtitle_markup(line))
            .collect();
        let joined = body.join("\n");
        if !joined.trim().is_empty() {
            cues.push(SubtitleCue {
                start,
                end,
                text: joined.trim().to_string(),
            });
        }
    }
    cues
}

pub fn probe(path: &Path) -> Result<VideoInfo, String> {
    let output = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,r_frame_rate,duration:format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=0",
            path.to_str().unwrap_or(""),
        ])
        .output();
    match output {
        Ok(output) if output.status.success() => {
            let text = String::from_utf8_lossy(&output.stdout);
            let mut width = 0u32;
            let mut height = 0u32;
            let mut fps = 24.0_f64;
            let mut duration = 0.0_f64;
            for line in text.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                match key.trim() {
                    "width" => width = value.trim().parse().unwrap_or(0),
                    "height" => height = value.trim().parse().unwrap_or(0),
                    "duration" => duration = value.trim().parse().unwrap_or(duration),
                    "r_frame_rate" => {
                        if let Some((num, den)) = value.split_once('/') {
                            let num: f64 = num.parse().unwrap_or(24.0);
                            let den: f64 = den.parse().unwrap_or(1.0);
                            if den > 0.0 && num > 0.0 {
                                fps = (num / den).clamp(1.0, 60.0);
                            }
                        }
                    }
                    _ => {}
                }
            }
            if width == 0 || height == 0 {
                Err("This video has no readable video stream.".into())
            } else {
                Ok(VideoInfo {
                    width,
                    height,
                    duration,
                    fps,
                })
            }
        }
        Ok(output) => {
            let err = String::from_utf8_lossy(&output.stderr);
            Err(format!("ffprobe could not read this video: {}", err.trim()))
        }
        Err(error) => Err(format!("ffprobe is not available: {error}")),
    }
}

struct Shared {
    frame: Mutex<Option<(Vec<u8>, u32, u32)>>,
    time: Mutex<f64>,
    playing: AtomicBool,
    stop: AtomicBool,
    decoder: Mutex<Option<Child>>,
    audio: Mutex<Option<Child>>,
}

pub struct VideoPlayer {
    pub path: PathBuf,
    pub info: VideoInfo,
    shared: Arc<Shared>,
    pub volume: Rc<Cell<f64>>,
    pub muted: Rc<Cell<bool>>,
    loop_video: Rc<Cell<bool>>,
    speed: Rc<Cell<f64>>,
    audio_track: Rc<Cell<usize>>,
    cues: RefCell<Vec<SubtitleCue>>,
    current_start: Cell<f64>,
}

impl VideoPlayer {
    pub fn open(path: &Path) -> Result<Self, String> {
        let info = probe(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            info,
            shared: Arc::new(Shared {
                frame: Mutex::new(None),
                time: Mutex::new(0.0),
                playing: AtomicBool::new(false),
                stop: AtomicBool::new(false),
                decoder: Mutex::new(None),
                audio: Mutex::new(None),
            }),
            volume: Rc::new(Cell::new(1.0)),
            muted: Rc::new(Cell::new(false)),
            loop_video: Rc::new(Cell::new(false)),
            speed: Rc::new(Cell::new(1.0)),
            audio_track: Rc::new(Cell::new(0)),
            cues: RefCell::new(Vec::new()),
            current_start: Cell::new(0.0),
        })
    }

    pub fn loop_enabled(&self) -> Rc<Cell<bool>> {
        self.loop_video.clone()
    }

    pub fn speed(&self) -> f64 {
        self.speed.get()
    }

    pub fn set_speed(&self, value: f64) {
        let value = value.clamp(0.25, 4.0);
        if (self.speed.get() - value).abs() < 1e-6 {
            return;
        }
        self.speed.set(value);
        if self.is_playing() {
            let time = self.current_time();
            self.restart_at(time);
        }
    }

    pub fn audio_track(&self) -> usize {
        self.audio_track.get()
    }

    pub fn set_audio_track(&self, ordinal: usize) {
        if self.audio_track.get() == ordinal {
            return;
        }
        self.audio_track.set(ordinal);
        if self.is_playing() {
            let time = self.current_time();
            self.restart_at(time);
        }
    }

    pub fn set_subtitles(&self, cues: Vec<SubtitleCue>) {
        *self.cues.borrow_mut() = cues;
    }

    pub fn subtitle_at(&self, time: f64) -> Option<String> {
        self.cues
            .borrow()
            .iter()
            .find(|cue| time >= cue.start && time <= cue.end)
            .map(|cue| cue.text.clone())
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed)
    }

    pub fn current_time(&self) -> f64 {
        *self.shared.time.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn duration(&self) -> f64 {
        self.info.duration
    }

    pub fn take_frame(&self) -> Option<Pixbuf> {
        let (mut data, width, height) = self.shared.frame.lock().ok()?.take()?;
        if data.len() != (width * height * 4) as usize {
            return None;
        }
        let pixbuf = finn_ui::media::rgba_to_pixbuf(std::mem::take(&mut data), width, height);
        pixbuf
    }

    pub fn peek_frame(&self) -> Option<Pixbuf> {
        self.take_frame()
    }

    pub fn play(&self) {
        if self.is_playing() {
            return;
        }
        let start = self.current_time().clamp(0.0, self.info.duration.max(0.0));
        self.start_at(start);
    }

    pub fn pause(&self) {
        self.shared.playing.store(false, Ordering::Relaxed);
        self.stop_children();
    }

    pub fn toggle(&self) {
        if self.is_playing() {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn seek(&self, seconds: f64) {
        let time = seconds.clamp(0.0, self.info.duration.max(0.0));
        let was_playing = self.is_playing();
        self.pause();
        *self.shared.time.lock().unwrap_or_else(|e| e.into_inner()) = time;
        if was_playing {
            self.start_at(time);
        }
    }

    pub fn restart_at(&self, seconds: f64) {
        let was_playing = self.is_playing();
        self.pause();
        *self.shared.time.lock().unwrap_or_else(|e| e.into_inner()) = seconds;
        if was_playing {
            self.start_at(seconds);
        }
    }

    pub fn start_at(&self, start: f64) {
        self.stop_children();
        self.current_start.set(start);
        *self.shared.time.lock().unwrap_or_else(|e| e.into_inner()) = start;
        let decode_w = 960u32.max(320);
        let aspect = if self.info.width > 0 {
            f64::from(self.info.height) / f64::from(self.info.width)
        } else {
            9.0 / 16.0
        };
        let decode_h = ((f64::from(decode_w) * aspect).round() as u32).max(2) & !1;
        let fps = self.info.fps.clamp(1.0, 60.0);
        let frame_size = (decode_w * decode_h * 4) as usize;
        self.shared.playing.store(true, Ordering::Relaxed);
        self.shared.stop.store(false, Ordering::Relaxed);

        let mut command = Command::new("ffmpeg");
        command.args([
            "-loglevel",
            "error",
            "-ss",
            &format!("{start:.3}"),
            "-i",
            self.path.to_str().unwrap_or(""),
            "-an",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-vf",
            &format!("scale={decode_w}:{decode_h}"),
            "-r",
            &format!("{fps:.3}"),
            "pipe:1",
        ]);
        command.stdout(Stdio::piped()).stderr(Stdio::null());
        let Ok(mut child) = command.spawn() else {
            self.shared.playing.store(false, Ordering::Relaxed);
            return;
        };
        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            self.shared.playing.store(false, Ordering::Relaxed);
            return;
        };
        if let Ok(mut slot) = self.shared.decoder.lock() {
            *slot = Some(child);
        }
        // Optional audio track via ffplay; failures are silent.
        if !self.muted.get() {
            let volume = (self.volume.get() * 100.0).round().clamp(0.0, 100.0) as i32;
            let speed = self.speed.get().clamp(0.25, 4.0);
            let mut args: Vec<String> = vec![
                "-nodisp".into(),
                "-autoexit".into(),
                "-loglevel".into(),
                "quiet".into(),
                "-volume".into(),
                volume.to_string(),
                "-ss".into(),
                format!("{start:.3}"),
            ];
            if (speed - 1.0).abs() > 1e-3 {
                let tempo = speed.clamp(0.5, 2.0);
                args.push("-af".into());
                args.push(format!("atempo={tempo:.3}"));
            }
            let track = self.audio_track.get();
            if track > 0 {
                args.push("-ast".into());
                args.push(format!("a:{track}"));
            }
            args.push(self.path.to_str().unwrap_or("").into());
            let audio = Command::new("ffplay")
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            if let Ok(audio) = audio {
                if let Ok(mut slot) = self.shared.audio.lock() {
                    *slot = Some(audio);
                }
            }
        }
        let shared = self.shared.clone();
        let speed = self.speed.get().clamp(0.25, 4.0);
        let frame_delay = Duration::from_secs_f64(1.0 / (fps * speed));
        thread::spawn(move || {
            let mut buffer = vec![0u8; frame_size];
            let mut index = 0u64;
            loop {
                if shared.stop.load(Ordering::Relaxed) {
                    break;
                }
                if !shared.playing.load(Ordering::Relaxed) {
                    break;
                }
                if stdout.read_exact(&mut buffer).is_err() {
                    break;
                }
                if let Ok(mut frame) = shared.frame.lock() {
                    *frame = Some((buffer.clone(), decode_w, decode_h));
                }
                index += 1;
                let time = start + index as f64 / fps;
                if let Ok(mut slot) = shared.time.lock() {
                    *slot = time;
                }
                thread::sleep(frame_delay);
            }
            shared.playing.store(false, Ordering::Relaxed);
        });
    }

    fn stop_children(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Ok(mut slot) = self.shared.decoder.lock() {
            if let Some(mut child) = slot.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Ok(mut slot) = self.shared.audio.lock() {
            if let Some(mut child) = slot.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    pub fn format_name(&self) -> String {
        self.path
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_uppercase)
            .unwrap_or_else(|| "VIDEO".into())
    }

    pub fn resolution_text(&self) -> String {
        let h = self.info.height;
        if h >= 2160 {
            "4K".into()
        } else if h >= 1080 {
            "1080p".into()
        } else if h >= 720 {
            "720p".into()
        } else {
            format!("{}p", h)
        }
    }

    pub fn format_time(seconds: f64) -> String {
        let total = seconds.max(0.0).round() as u64;
        let minutes = total / 60;
        let secs = total % 60;
        format!("{minutes}:{secs:02}")
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.pause();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srt_and_vtt_cues() {
        let srt = "1\n00:00:01,000 --> 00:00:03,500\nHello <b>coast</b>\nsecond line\n\n2\n00:00:04,000 --> 00:00:05,000\nNext\n";
        let cues = parse_subtitles(srt);
        assert_eq!(cues.len(), 2);
        assert!((cues[0].start - 1.0).abs() < 1e-6);
        assert!((cues[0].end - 3.5).abs() < 1e-6);
        assert_eq!(cues[0].text, "Hello coast\nsecond line");
        let vtt = "WEBVTT\n\n00:00:02.000 --> 00:00:03.000\nCue\n";
        let cues = parse_subtitles(vtt);
        assert_eq!(cues.len(), 1);
        assert!((cues[0].start - 2.0).abs() < 1e-6);
    }
}
