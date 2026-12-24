#[path = "cache.rs"]
mod cache;
use cache::{BackdropKey, BlurCache};
use std::hint::black_box;
use std::time::Instant;
fn main() {
    let mut cache = BlurCache::new(64);
    let mut frame = vec![0xffa3e991; 1920 * 1080];
    let scene: Vec<_> = (0..frame.len() as u32)
        .map(|x| 0xff000000 | x.wrapping_mul(23456789))
        .collect();
    let mut out =
        std::io::BufWriter::new(std::fs::File::create(std::env::args().nth(1).unwrap()).unwrap());
    use std::io::Write;
    for &(w, h) in &[(640, 72), (800, 520), (1920, 1080)] {
        let mut miss = Vec::new();
        let mut blend = Vec::new();
        for v in 1..=64 {
            let k = BackdropKey {
                version: v,
                exclude_id: 0,
                x: 0,
                y: 0,
                w,
                h,
                dark: false,
                dim_alpha: 0,
            };
            let now = Instant::now();
            let data = black_box(cache.sample_region(k, &scene, 1920, 1080, false));
            miss.push(now.elapsed().as_nanos());
            let now = Instant::now();
            BlurCache::composite_glass_rect(
                &mut frame, 1920, 1080, 0, 0, w, h, 12., 0xb3ffffff, 1., data,
            );
            black_box(&frame);
            blend.push(now.elapsed().as_nanos());
        }
        for pixel in &frame {
            out.write_all(&pixel.to_le_bytes()).unwrap();
        }
        miss.sort();
        blend.sort();
        println!(
            "{w}x{h} miss {} us blend {} us checksum {:x}",
            miss[32] / 1000,
            blend[32] / 1000,
            frame.iter().fold(0u32, |a, b| a.wrapping_add(*b))
        );
    }
}
