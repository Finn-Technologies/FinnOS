use finn_comp_core::{Rect, SceneLayer};
use std::{hint::black_box, path::PathBuf, sync::Arc, time::Instant};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 16) as u32
    }
}

/// Matches rust/native/src/wayland.rs rounded blur region generation for r_lg = 12.
fn rounded_blur_region(w: i32, h: i32, radius: i32) -> Vec<(bool, Rect)> {
    let r = radius.min(w / 2).min(h / 2);
    let mut ops = Vec::new();
    if h > r * 2 {
        ops.push((
            true,
            Rect {
                x: 0,
                y: r,
                width: w as u32,
                height: (h - 2 * r) as u32,
            },
        ));
    }
    for y in 0..r {
        let dy = (r - y) as f32 - 0.5;
        let inset = r - ((r * r) as f32 - dy * dy).sqrt().round() as i32;
        if w > 2 * inset {
            ops.push((
                true,
                Rect {
                    x: inset,
                    y,
                    width: (w - 2 * inset) as u32,
                    height: 1,
                },
            ));
            ops.push((
                true,
                Rect {
                    x: inset,
                    y: h - 1 - y,
                    width: (w - 2 * inset) as u32,
                    height: 1,
                },
            ));
        }
    }
    ops
}

/// Synthetic native-Settings-like premultiplied ARGB buffer:
/// alpha 0 in corners, 179 sidebar, 232 translucent body, 255 cards.
fn native_settings_pixels(w: usize, h: usize, scale: usize, rng: &mut Rng) -> Arc<Vec<u32>> {
    let mut px = vec![0u32; w * h];
    let sidebar_w = (250 * scale).min(w);
    let r = (12 * scale) as f32;
    let card_x0 = (270 * scale).min(w);
    let card_x1 = (w.saturating_sub(20 * scale)).max(card_x0);
    let card_y0 = (70 * scale).min(h);
    let card_y1 = (240 * scale).min(h);
    for y in 0..h {
        for x in 0..w {
            let dx = if (x as f32) < r {
                r - (x as f32 + 0.5)
            } else if (x as f32) >= w as f32 - r {
                (x as f32 + 0.5) - (w as f32 - r)
            } else {
                0.0
            };
            let dy = if (y as f32) < r {
                r - (y as f32 + 0.5)
            } else if (y as f32) >= h as f32 - r {
                (y as f32 + 0.5) - (h as f32 - r)
            } else {
                0.0
            };
            let alpha: u32 = if dx * dx + dy * dy > r * r {
                0
            } else if x < sidebar_w {
                179
            } else if x >= card_x0 && x < card_x1 && y >= card_y0 && y < card_y1 {
                255
            } else {
                232
            };
            if alpha == 0 {
                px[y * w + x] = 0;
            } else {
                let v = rng.next();
                let cr = (((v >> 16) & 0xff) * alpha) / 255;
                let cg = (((v >> 8) & 0xff) * alpha) / 255;
                let cb = ((v & 0xff) * alpha) / 255;
                px[y * w + x] = (alpha << 24) | (cr << 16) | (cg << 8) | cb;
            }
        }
    }
    Arc::new(px)
}

fn opaque_pixels(w: usize, h: usize, rng: &mut Rng) -> Arc<Vec<u32>> {
    let mut px = vec![0u32; w * h];
    for p in &mut px {
        *p = 0xff00_0000 | (rng.next() & 0x00ff_ffff);
    }
    Arc::new(px)
}

struct WinSpec {
    rect: Rect,
    img_w: usize,
    img_h: usize,
    pixels: Arc<Vec<u32>>,
    blur: Vec<(bool, Rect)>,
    opacity: f64,
}

struct SceneSpec {
    name: &'static str,
    out_w: u32,
    out_h: u32,
    scale: u32,
    dark: bool,
    bump_version: bool,
    iters: usize,
    windows: Vec<WinSpec>,
}

fn build_baseline(
    spec: &SceneSpec,
) -> (
    bench_baseline::state::CompositorState,
    bench_baseline::blur_cache::BlurCache,
) {
    let mut st = bench_baseline::state::CompositorState::new(
        spec.out_w,
        spec.out_h,
        spec.scale,
        PathBuf::from("/nonexistent"),
        PathBuf::from("/nonexistent"),
        spec.dark,
        true,
    );
    for w in &spec.windows {
        let id = st
            .add_window(SceneLayer::Toplevels, String::new(), String::new(), w.rect, 1)
            .get();
        let win = st.find_window_mut(id).unwrap();
        win.mapped = true;
        win.target_rect = w.rect;
        win.motion.begin_open(
            w.rect.x as f64,
            w.rect.y as f64,
            w.rect.width as f64,
            w.rect.height as f64,
            true,
        );
        win.motion.opacity.snap(w.opacity);
        win.frame = Some(bench_baseline::shm::Frame {
            width: w.img_w,
            height: w.img_h,
            pixels: Arc::clone(&w.pixels),
        });
        win.blur = w.blur.clone();
    }
    let mut cache = bench_baseline::blur_cache::BlurCache::new(64);
    cache.ensure_default_wallpaper(spec.out_w, spec.out_h, spec.dark);
    (st, cache)
}

fn build_candidate(
    spec: &SceneSpec,
) -> (
    bench_candidate::state::CompositorState,
    bench_candidate::blur_cache::BlurCache,
) {
    let mut st = bench_candidate::state::CompositorState::new(
        spec.out_w,
        spec.out_h,
        spec.scale,
        PathBuf::from("/nonexistent"),
        PathBuf::from("/nonexistent"),
        spec.dark,
        true,
    );
    for w in &spec.windows {
        let id = st
            .add_window(SceneLayer::Toplevels, String::new(), String::new(), w.rect, 1)
            .get();
        let win = st.find_window_mut(id).unwrap();
        win.mapped = true;
        win.target_rect = w.rect;
        win.motion.begin_open(
            w.rect.x as f64,
            w.rect.y as f64,
            w.rect.width as f64,
            w.rect.height as f64,
            true,
        );
        win.motion.opacity.snap(w.opacity);
        win.frame = Some(bench_candidate::shm::Frame {
            width: w.img_w,
            height: w.img_h,
            pixels: Arc::clone(&w.pixels),
        });
        win.blur = w.blur.clone();
    }
    let mut cache = bench_candidate::blur_cache::BlurCache::new(64);
    cache.ensure_default_wallpaper(spec.out_w, spec.out_h, spec.dark);
    (st, cache)
}

fn verify_blend_exactness() {
    let vals = [0u32, 1, 2, 17, 63, 64, 127, 128, 129, 179, 232, 254, 255];
    for &op in &vals {
        for &sa in &[0u32, 1, 64, 127, 128, 179, 232, 254, 255] {
            for &sr in &vals {
                for &dr in &vals {
                    let sg = sr.wrapping_mul(3) & 0xff;
                    let sb = 255 - sr;
                    let dg = dr.wrapping_mul(5) & 0xff;
                    let db = 255 - dr;
                    let src = (sa << 24) | (sr << 16) | (sg << 8) | sb;
                    let dst = (0xff << 24) | (dr << 16) | (dg << 8) | db;
                    let b = bench_baseline::shm::blend(src, dst, op);
                    let c = bench_candidate::shm::blend(src, dst, op);
                    assert_eq!(
                        b, c,
                        "shm::blend mismatch src={src:#010x} dst={dst:#010x} op={op}"
                    );
                }
            }
        }
    }
}

fn verify_edge_scenes(rng: &mut Rng) {
    let mut wild = vec![0u32; 333 * 211];
    for p in &mut wild {
        *p = rng.next();
    }
    let wild = Arc::new(wild);
    let complex_region = vec![
        (true, Rect { x: -10, y: -5, width: 350, height: 220 }),
        (false, Rect { x: 40, y: 20, width: 80, height: 100 }),
        (true, Rect { x: 60, y: 50, width: 30, height: 40 }),
        (false, Rect { x: 200, y: 0, width: 50, height: 220 }),
    ];
    let opacities = [0.02, 0.25, 0.5, 0.65, 0.996, 1.0];
    let rects = [
        Rect { x: -37, y: -19, width: 333, height: 211 },
        Rect { x: 220, y: 140, width: 333, height: 211 },
        Rect { x: 13, y: 17, width: 251, height: 173 },
        Rect { x: 5, y: 9, width: 412, height: 260 },
        Rect { x: 0, y: 0, width: 1, height: 1 },
        Rect { x: 0, y: 0, width: 5, height: 7 },
    ];
    for &scale in &[1u32, 2] {
        for &opacity in &opacities {
            for &rect in &rects {
                for &use_blur in &[false, true] {
                    let spec = SceneSpec {
                        name: "edge",
                        out_w: 384,
                        out_h: 240,
                        scale,
                        dark: scale == 1,
                        bump_version: false,
                        iters: 1,
                        windows: vec![WinSpec {
                            rect,
                            img_w: 333,
                            img_h: 211,
                            pixels: Arc::clone(&wild),
                            blur: if use_blur {
                                complex_region.clone()
                            } else {
                                Vec::new()
                            },
                            opacity,
                        }],
                    };
                    let (bs, mut bc) = build_baseline(&spec);
                    let (cs, mut cc) = build_candidate(&spec);
                    let bf = bs.render_frame(&mut bc);
                    let cf = cs.render_frame(&mut cc);
                    assert_eq!(
                        bf, cf,
                        "edge mismatch scale={scale} opacity={opacity} rect={rect:?} blur={use_blur}"
                    );
                }
            }
        }
    }
}

fn run_bench(spec: &SceneSpec) {
    let (mut bs, mut bc) = build_baseline(spec);
    let (mut cs, mut cc) = build_candidate(spec);

    for step in 0..2 {
        if spec.bump_version {
            bs.bump_backdrop();
            cs.bump_backdrop();
        }
        let bf = bs.render_frame(&mut bc);
        let cf = cs.render_frame(&mut cc);
        assert_eq!(
            bf, cf,
            "bit-exact mismatch in scenario {} step {step}",
            spec.name
        );
    }

    let warmup = 3usize;
    let rounds = 21usize;
    let mut base_ms = Vec::with_capacity(rounds);
    let mut cand_ms = Vec::with_capacity(rounds);

    for r in 0..(warmup + rounds) {
        let order = if r % 2 == 0 { [0, 1] } else { [1, 0] };
        for which in order {
            let t0 = Instant::now();
            for _ in 0..spec.iters {
                if which == 0 {
                    if spec.bump_version {
                        bs.bump_backdrop();
                    }
                    black_box(bs.render_frame(&mut bc));
                } else {
                    if spec.bump_version {
                        cs.bump_backdrop();
                    }
                    black_box(cs.render_frame(&mut cc));
                }
            }
            let per_frame_ms = t0.elapsed().as_secs_f64() * 1000.0 / spec.iters as f64;
            if r >= warmup {
                if which == 0 {
                    base_ms.push(per_frame_ms);
                } else {
                    cand_ms.push(per_frame_ms);
                }
            }
        }
    }
    base_ms.sort_by(f64::total_cmp);
    cand_ms.sort_by(f64::total_cmp);
    let med = rounds / 2;
    let p95 = (rounds * 95) / 100;
    let speedup = base_ms[med] / cand_ms[med];
    println!(
        "{:<22} base={:7.3} ms (min {:6.3}, p95 {:6.3}) | cand={:7.3} ms (min {:6.3}, p95 {:6.3}) | {:5.2}x",
        spec.name,
        base_ms[med],
        base_ms[0],
        base_ms[p95],
        cand_ms[med],
        cand_ms[0],
        cand_ms[p95],
        speedup
    );
}

fn main() {
    let mut rng = Rng(0x243f_6a88_85a3_08d3);
    verify_blend_exactness();
    verify_edge_scenes(&mut rng);

    let settings_1x = native_settings_pixels(800, 500, 1, &mut rng);
    let settings_1x_max = native_settings_pixels(1280, 832, 1, &mut rng);
    let settings_2x_max = native_settings_pixels(2560, 1664, 2, &mut rng);
    let calc_1x = native_settings_pixels(380, 540, 1, &mut rng);
    let opaque_1x = opaque_pixels(1280, 832, &mut rng);

    let scenarios = [
        SceneSpec {
            name: "settings_1x_cache_hit",
            out_w: 1280,
            out_h: 832,
            scale: 1,
            dark: false,
            bump_version: false,
            iters: 10,
            windows: vec![WinSpec {
                rect: Rect { x: 240, y: 166, width: 800, height: 500 },
                img_w: 800,
                img_h: 500,
                pixels: Arc::clone(&settings_1x),
                blur: rounded_blur_region(800, 500, 12),
                opacity: 1.0,
            }],
        },
        SceneSpec {
            name: "settings_1x_max",
            out_w: 1280,
            out_h: 832,
            scale: 1,
            dark: true,
            bump_version: false,
            iters: 6,
            windows: vec![WinSpec {
                rect: Rect { x: 0, y: 0, width: 1280, height: 832 },
                img_w: 1280,
                img_h: 832,
                pixels: Arc::clone(&settings_1x_max),
                blur: rounded_blur_region(1280, 832, 12),
                opacity: 1.0,
            }],
        },
        SceneSpec {
            name: "settings_2x_max",
            out_w: 2560,
            out_h: 1664,
            scale: 2,
            dark: true,
            bump_version: false,
            iters: 2,
            windows: vec![WinSpec {
                rect: Rect { x: 0, y: 0, width: 2560, height: 1664 },
                img_w: 2560,
                img_h: 1664,
                pixels: Arc::clone(&settings_2x_max),
                blur: rounded_blur_region(1280, 832, 12),
                opacity: 1.0,
            }],
        },
        SceneSpec {
            name: "animating_scaled",
            out_w: 1280,
            out_h: 832,
            scale: 1,
            dark: false,
            bump_version: false,
            iters: 8,
            windows: vec![WinSpec {
                rect: Rect { x: 260, y: 178, width: 760, height: 475 },
                img_w: 800,
                img_h: 500,
                pixels: Arc::clone(&settings_1x),
                blur: rounded_blur_region(800, 500, 12),
                opacity: 0.65,
            }],
        },
        SceneSpec {
            name: "overlap_two_windows",
            out_w: 1280,
            out_h: 832,
            scale: 1,
            dark: false,
            bump_version: true,
            iters: 5,
            windows: vec![
                WinSpec {
                    rect: Rect { x: 450, y: 146, width: 380, height: 540 },
                    img_w: 380,
                    img_h: 540,
                    pixels: Arc::clone(&calc_1x),
                    blur: rounded_blur_region(380, 540, 12),
                    opacity: 1.0,
                },
                WinSpec {
                    rect: Rect { x: 240, y: 166, width: 800, height: 500 },
                    img_w: 800,
                    img_h: 500,
                    pixels: Arc::clone(&settings_1x),
                    blur: rounded_blur_region(800, 500, 12),
                    opacity: 1.0,
                },
            ],
        },
        SceneSpec {
            name: "opaque_unblurred",
            out_w: 1280,
            out_h: 832,
            scale: 1,
            dark: true,
            bump_version: false,
            iters: 10,
            windows: vec![WinSpec {
                rect: Rect { x: 0, y: 0, width: 1280, height: 832 },
                img_w: 1280,
                img_h: 832,
                pixels: Arc::clone(&opaque_1x),
                blur: Vec::new(),
                opacity: 1.0,
            }],
        },
    ];

    for spec in &scenarios {
        run_bench(spec);
    }
}
