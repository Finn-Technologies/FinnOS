//! Animated GIF frame decoding with the in-process image crate.

use image::codecs::gif::GifDecoder;
use image::{AnimationDecoder, RgbaImage};
use std::fs::File;
use std::io::BufReader;

#[derive(Debug, Clone)]
pub struct AnimationFrame {
    pub image: RgbaImage,
    pub delay_ms: u32,
}

#[derive(Debug, Clone)]
pub struct GifAnimation {
    pub frames: Vec<AnimationFrame>,
}

pub fn load_gif(path: &std::path::Path) -> Option<GifAnimation> {
    let is_gif = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("gif"))
        .unwrap_or(false);
    if !is_gif {
        return None;
    }
    let file = File::open(path).ok()?;
    let decoder = GifDecoder::new(BufReader::new(file)).ok()?;
    let frames: Vec<AnimationFrame> = decoder
        .into_frames()
        .filter_map(|frame| frame.ok())
        .map(|frame| {
            let (numer, denom) = frame.delay().numer_denom_ms();
            let delay_ms = if denom > 0 {
                (numer / denom).max(20)
            } else {
                100
            };
            AnimationFrame {
                image: frame.into_buffer(),
                delay_ms,
            }
        })
        .collect();
    if frames.len() > 1 {
        Some(GifAnimation { frames })
    } else {
        None
    }
}
