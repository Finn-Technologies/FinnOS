use finn_comp_core::{Rect, SceneLayer};
use std::{path::PathBuf, sync::Arc};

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

struct WinSpec {
    layer: SceneLayer,
    rect: Rect,
    img_w: usize,
    img_h: usize,
    pixels: Arc<Vec<u32>>,
    blur: Vec<(bool, Rect)>,
    opacity: f64,
    fullscreen: bool,
    mapped: bool,
    desktop: Option<u32>,
}

impl WinSpec {
    fn toplevel(
        rect: Rect,
        img_w: usize,
        img_h: usize,
        pixels: Arc<Vec<u32>>,
        blur: Vec<(bool, Rect)>,
        opacity: f64,
    ) -> Self {
        Self {
            layer: SceneLayer::Toplevels,
            rect,
            img_w,
            img_h,
            pixels,
            blur,
            opacity,
            fullscreen: false,
            mapped: true,
            desktop: Some(0),
        }
    }
}

struct OverlaySpec {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    r: f64,
    opacity: f64,
}

struct SceneSpec {
    out_w: u32,
    out_h: u32,
    scale: u32,
    dark: bool,
    cache_cap: usize,
    windows: Vec<WinSpec>,
    overlays: Vec<OverlaySpec>,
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
            .add_window(w.layer, String::new(), String::new(), w.rect, 1)
            .get();
        let win = st.find_window_mut(id).unwrap();
        win.mapped = w.mapped;
        win.fullscreen = w.fullscreen;
        win.desktop = w.desktop;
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
    for ov in &spec.overlays {
        st.overlay_blur_rects.push(bench_baseline::state::OverlayBlurRect {
            x: ov.x,
            y: ov.y,
            w: ov.w,
            h: ov.h,
            r: ov.r,
            opacity: ov.opacity,
        });
    }
    let mut cache = bench_baseline::blur_cache::BlurCache::new(spec.cache_cap);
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
            .add_window(w.layer, String::new(), String::new(), w.rect, 1)
            .get();
        let win = st.find_window_mut(id).unwrap();
        win.mapped = w.mapped;
        win.fullscreen = w.fullscreen;
        win.desktop = w.desktop;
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
    for ov in &spec.overlays {
        st.overlay_blur_rects.push(bench_candidate::state::OverlayBlurRect {
            x: ov.x,
            y: ov.y,
            w: ov.w,
            h: ov.h,
            r: ov.r,
            opacity: ov.opacity,
        });
    }
    let mut cache = bench_candidate::blur_cache::BlurCache::new(spec.cache_cap);
    cache.ensure_default_wallpaper(spec.out_w, spec.out_h, spec.dark);
    (st, cache)
}

fn assert_scene_exact(label: &str, spec: &SceneSpec, steps: usize, bump_each_step: bool) {
    let (mut bs, mut bc) = build_baseline(spec);
    let (mut cs, mut cc) = build_candidate(spec);
    for step in 0..steps {
        if bump_each_step && step > 0 {
            bs.bump_backdrop();
            cs.bump_backdrop();
        }
        let bf = bs.render_frame(&mut bc);
        let cf = cs.render_frame(&mut cc);
        assert_eq!(bf.len(), cf.len(), "{label} step {step}: length mismatch");
        if bf != cf {
            let idx = bf.iter().zip(cf.iter()).position(|(a, b)| a != b).unwrap();
            let w = spec.out_w as usize;
            let x = idx % w;
            let y = idx / w;
            panic!(
                "{label} step {step}: pixel mismatch at ({x}, {y}) base={:#010x} cand={:#010x}",
                bf[idx], cf[idx]
            );
        }
        assert_eq!(
            (bc.cache_hits, bc.cache_misses),
            (cc.cache_hits, cc.cache_misses),
            "{label} step {step}: cache accounting mismatch"
        );
    }
}

/// Exhaustively verifies shm::blend across all 256^3 (sa, s, d) triples at opacity=255
/// with simultaneous worst-case multi-lane carry/saturation, plus all (op, sa) pairs for
/// opacity in 0..=255 and dst with arbitrary alpha bits.
fn check_shm_blend_exhaustive() {
    for sa in 0u32..=255 {
        for sr in 0u32..=255 {
            let sg = if sr & 1 == 0 { 255 } else { sr };
            let sb = 255 - sr;
            let src = (sa << 24) | (sr << 16) | (sg << 8) | sb;
            for dr in 0u32..=255 {
                let dg = 255;
                let db = if dr & 1 == 0 { 255 } else { 255 - dr };
                let da = (sa ^ dr) & 0xff;
                let dst = (da << 24) | (dr << 16) | (dg << 8) | db;
                let b = bench_baseline::shm::blend(src, dst, 255);
                let c = bench_candidate::shm::blend(src, dst, 255);
                assert_eq!(
                    b, c,
                    "blend_opaque mismatch src={src:#010x} dst={dst:#010x}"
                );
            }
        }
    }

    let edge_c = [0u32, 1, 2, 63, 64, 127, 128, 129, 191, 253, 254, 255];
    for op in 0u32..=255 {
        for sa in 0u32..=255 {
            for &sr in &edge_c {
                for &dr in &edge_c {
                    let sg = 255 - sr;
                    let sb = 255;
                    let dg = 255 - dr;
                    let db = 255;
                    let da = if (op + sa) & 1 == 0 { 0x00 } else { 0x7f };
                    let src = (sa << 24) | (sr << 16) | (sg << 8) | sb;
                    let dst = (da << 24) | (dr << 16) | (dg << 8) | db;
                    let b = bench_baseline::shm::blend(src, dst, op);
                    let c = bench_candidate::shm::blend(src, dst, op);
                    assert_eq!(
                        b, c,
                        "blend mismatch op={op} src={src:#010x} dst={dst:#010x}"
                    );
                }
            }
        }
    }

    for &op in &[0u32, 1, 2, 127, 128, 253, 254] {
        for &sa in &[0u32, 1, 127, 128, 254, 255] {
            for sr in 0u32..=255 {
                let src = (sa << 24) | (sr << 16) | ((255 - sr) << 8) | sr;
                for dr in 0u32..=255 {
                    let dst = (0x80 << 24) | (dr << 16) | (dr << 8) | (255 - dr);
                    let b = bench_baseline::shm::blend(src, dst, op);
                    let c = bench_candidate::shm::blend(src, dst, op);
                    assert_eq!(
                        b, c,
                        "blend dense mismatch op={op} sa={sa} sr={sr} dr={dr}"
                    );
                }
            }
        }
    }
    println!("PASS check_shm_blend_exhaustive");
}

fn make_stress_pixels(w: usize, h: usize, rng: &mut Rng) -> Arc<Vec<u32>> {
    let mut px = vec![0u32; w * h];
    for y in 0..h {
        let mode = y % 7;
        for x in 0..w {
            let v = rng.next();
            px[y * w + x] = match mode {
                0 => 0xff00_0000 | (v & 0x00ff_ffff),
                1 => v & 0xfeff_ffff,
                2 => {
                    let mask = (x / 4) & 15;
                    let bit = (mask >> (x & 3)) & 1;
                    if bit == 1 {
                        0xff00_0000 | (v & 0x00ff_ffff)
                    } else {
                        ((v & 0x7f) << 24) | (v & 0x00ff_ffff)
                    }
                }
                3 => {
                    let a = match x % 5 {
                        0 => 0,
                        1 => 1,
                        2 => 128,
                        3 => 254,
                        _ => 255,
                    };
                    (a << 24) | 0x00ff_ffff
                }
                4 => {
                    let pos = (x / 8) % 8;
                    if (x % 8) == pos {
                        0x80ff_00ff
                    } else {
                        0xff00_0000 | (v & 0x00ff_ffff)
                    }
                }
                5 => 0x0000_0000,
                _ => v,
            };
            // Force translucent alpha combinations whose bitwise OR reaches 0xff (0xf0 | 0x0f)
            // inside 4-pixel blocks to exercise the conservative else branch in composite_span_1to1_4x.
            if y == 1 && x % 4 == 0 {
                px[y * w + x] = 0xf000_0000 | (v & 0x00ff_ffff);
            } else if y == 1 && x % 4 == 1 {
                px[y * w + x] = 0x0f00_0000 | (v & 0x00ff_ffff);
            }
        }
    }
    Arc::new(px)
}

/// Tests all 5 phases of composite_span_1to1_4x (left clamp, unaligned prefix, 4-px blocks
/// for all 4 (opacity==255, ty==0) combinations and all 16 opaque masks, unaligned suffix,
/// and right clamp) across minimal and boundary widths including bw=2..=16 and bw=1447..=1450.
fn check_4x_span_phases_and_f32_boundary(rng: &mut Rng) {
    for &vw in &[8usize, 12, 20] {
        let vh = 16usize;
        let px = make_stress_pixels(vw, vh, rng);
        for &opacity in &[1.0, 0.5, 0.02, 0.996] {
            for s0 in 0..vw {
                for s1 in (s0 + 1)..=vw {
                    let blur = vec![(
                        true,
                        Rect {
                            x: s0 as i32,
                            y: 0,
                            width: (s1 - s0) as u32,
                            height: vh as u32,
                        },
                    )];
                    let spec = SceneSpec {
                        out_w: vw as u32,
                        out_h: vh as u32,
                        scale: 1,
                        dark: opacity < 1.0,
                        cache_cap: 16,
                        windows: vec![WinSpec::toplevel(
                            Rect {
                                x: 0,
                                y: 0,
                                width: vw as u32,
                                height: vh as u32,
                            },
                            vw,
                            vh,
                            Arc::clone(&px),
                            blur,
                            opacity,
                        )],
                        overlays: Vec::new(),
                    };
                    assert_scene_exact(
                        &format!("4x_span vw={vw} op={opacity} s={s0}..{s1}"),
                        &spec,
                        1,
                        false,
                    );
                }
            }
        }
    }

    for &bw in &[2usize, 3, 64, 512, 1024, 1447, 1448, 1449, 1450] {
        let vw = bw * 4;
        let vh = 12usize;
        let px = make_stress_pixels(vw, vh, rng);
        let blur = vec![
            (
                true,
                Rect {
                    x: 0,
                    y: 0,
                    width: vw as u32,
                    height: 6,
                },
            ),
            (
                true,
                Rect {
                    x: 1,
                    y: 6,
                    width: (vw - 2) as u32,
                    height: 3,
                },
            ),
            (
                true,
                Rect {
                    x: 3,
                    y: 9,
                    width: (vw - 5) as u32,
                    height: 3,
                },
            ),
        ];
        for &opacity in &[1.0, 0.7] {
            let spec = SceneSpec {
                out_w: vw as u32,
                out_h: vh as u32,
                scale: 1,
                dark: bw % 2 == 0,
                cache_cap: 8,
                windows: vec![WinSpec::toplevel(
                    Rect {
                        x: 0,
                        y: 0,
                        width: vw as u32,
                        height: vh as u32,
                    },
                    vw,
                    vh,
                    Arc::clone(&px),
                    blur.clone(),
                    opacity,
                )],
                overlays: Vec::new(),
            };
            assert_scene_exact(
                &format!("4x_boundary bw={bw} vw={vw} op={opacity}"),
                &spec,
                1,
                false,
            );
        }
    }

    // Independently verify the exact f32 coordinate assumption of is_4x_exact for EVERY
    // quarter-res width bw in 2..=1448, and confirm that bw = 1449 actually diverges in f32.
    const TX_4X: [u32; 4] = [32, 96, 160, 224];
    for bw in 2usize..=1448 {
        let vw = bw * 4;
        let src_f = bw as f32;
        let dst_f = vw as f32;
        let max_x = (bw - 1) as f32;
        for x in 0..vw {
            let p = ((x as f32 + 0.5) * src_f / dst_f - 0.5).clamp(0.0, max_x);
            let lo = p as usize;
            let hi = (lo + 1).min(bw - 1);
            let tx = ((p - lo as f32) * 256.0) as u32;
            let (exp_lo, exp_hi, exp_tx) = if x < 2 {
                (0, 1, 0)
            } else if x >= vw - 2 {
                (bw - 1, bw - 1, 0)
            } else {
                let k = (x - 2) >> 2;
                (k, k + 1, TX_4X[(x - 2) & 3])
            };
            assert_eq!(
                (lo, hi, tx),
                (exp_lo, exp_hi, exp_tx),
                "f32 4x coordinate mismatch at bw={bw} x={x}"
            );
        }
    }
    // Confirm bw = 1449 exhibits f32 rounding drift (justifying the <= 1448 guard).
    let bw_over = 1449usize;
    let vw_over = bw_over * 4;
    let x_drift = vw_over - 4;
    let p_over = ((x_drift as f32 + 0.5) * bw_over as f32 / vw_over as f32 - 0.5)
        .clamp(0.0, (bw_over - 1) as f32);
    let tx_over = ((p_over - (p_over as usize) as f32) * 256.0) as u32;
    assert_ne!(
        tx_over, 160,
        "expected f32 drift at bw=1449 x={x_drift} to justify <= 1448 guard"
    );
    println!("PASS check_4x_span_phases_and_f32_boundary");
}

/// Tests non-4x-aligned x0 and odd/small widths/heights (composite_span_1to1_lut,
/// composite_span_scaled_lut, unblurred remainder paths, and one-axis scaling).
fn check_lut_and_scaled_paths(rng: &mut Rng) {
    let widths = [1usize, 2, 3, 4, 5, 6, 7, 8, 9, 15, 16, 17, 33];
    let heights = [1usize, 2, 3, 4, 5, 7, 8, 9, 15];
    for &vw in &widths {
        for &vh in &heights {
            let px = make_stress_pixels(vw, vh, rng);
            let blur = vec![(
                true,
                Rect {
                    x: 0,
                    y: 0,
                    width: vw as u32,
                    height: vh as u32,
                },
            )];
            let x0 = (vw + vh) as i32 % 4;
            let y0 = (vw * 3 + vh) as i32 % 4;
            let opacity = if (vw + vh) % 2 == 0 { 1.0 } else { 0.42 };
            let spec = SceneSpec {
                out_w: (vw as i32 + x0 + 3) as u32,
                out_h: (vh as i32 + y0 + 3) as u32,
                scale: 1,
                dark: vw % 2 == 1,
                cache_cap: 16,
                windows: vec![WinSpec::toplevel(
                    Rect {
                        x: x0,
                        y: y0,
                        width: vw as u32,
                        height: vh as u32,
                    },
                    vw,
                    vh,
                    Arc::clone(&px),
                    blur,
                    opacity,
                )],
                overlays: Vec::new(),
            };
            assert_scene_exact(
                &format!("lut_1to1 vw={vw} vh={vh} x0={x0} y0={y0} op={opacity}"),
                &spec,
                1,
                false,
            );
        }
    }

    let scaled_cases = [
        (32, 24, 32, 48),
        (32, 24, 64, 24),
        (1, 1, 64, 48),
        (64, 48, 1, 1),
        (64, 48, 3, 5),
        (17, 13, 64, 48),
    ];
    for &(iw, ih, rw, rh) in &scaled_cases {
        let px = make_stress_pixels(iw, ih, rng);
        for &use_blur in &[false, true] {
            for &opacity in &[1.0, 0.35] {
                let blur = if use_blur {
                    vec![
                        (true, Rect { x: 0, y: 0, width: rw as u32, height: rh as u32 }),
                        (false, Rect { x: 4, y: 4, width: 12, height: 10 }),
                    ]
                } else {
                    Vec::new()
                };
                let spec = SceneSpec {
                    out_w: 80,
                    out_h: 64,
                    scale: 1,
                    dark: use_blur,
                    cache_cap: 16,
                    windows: vec![WinSpec::toplevel(
                        Rect {
                            x: 8,
                            y: 8,
                            width: rw as u32,
                            height: rh as u32,
                        },
                        iw,
                        ih,
                        Arc::clone(&px),
                        blur,
                        opacity,
                    )],
                    overlays: Vec::new(),
                };
                assert_scene_exact(
                    &format!("scaled {iw}x{ih}->{rw}x{rh} blur={use_blur} op={opacity}"),
                    &spec,
                    1,
                    false,
                );
            }
        }
    }
    println!("PASS check_lut_and_scaled_paths");
}

/// Tests region_row_spans single-rect fast path, multi-rect fallback, subtract-only,
/// out-of-bounds / extreme coordinates, disjoint spans, and logical_y caching across scales 1..=4.
fn check_region_spans_and_scales(rng: &mut Rng) {
    let regions: Vec<(&str, Vec<(bool, Rect)>)> = vec![
        ("subtract_only", vec![(false, Rect { x: 0, y: 0, width: 100, height: 100 })]),
        ("outside_left", vec![(true, Rect { x: -50, y: 0, width: 40, height: 100 })]),
        ("outside_right", vec![(true, Rect { x: 500, y: 0, width: 40, height: 100 })]),
        ("zero_width", vec![(true, Rect { x: 10, y: 0, width: 0, height: 100 })]),
        ("zero_height", vec![(true, Rect { x: 10, y: 5, width: 50, height: 0 })]),
        (
            "sub_then_add",
            vec![
                (false, Rect { x: 0, y: 0, width: 80, height: 40 }),
                (true, Rect { x: 10, y: 5, width: 40, height: 20 }),
            ],
        ),
        (
            "add_then_cancel",
            vec![
                (true, Rect { x: 5, y: 5, width: 40, height: 20 }),
                (false, Rect { x: 0, y: 0, width: 100, height: 40 }),
            ],
        ),
        (
            "three_disjoint_spans",
            vec![
                (true, Rect { x: 2, y: 1, width: 7, height: 30 }),
                (true, Rect { x: 15, y: 1, width: 9, height: 30 }),
                (true, Rect { x: 30, y: 1, width: 11, height: 30 }),
            ],
        ),
        (
            "overlapping_add_and_holes",
            vec![
                (true, Rect { x: 0, y: 0, width: 40, height: 40 }),
                (true, Rect { x: 20, y: 0, width: 40, height: 40 }),
                (false, Rect { x: 10, y: 5, width: 15, height: 15 }),
                (false, Rect { x: 35, y: 10, width: 10, height: 20 }),
                (true, Rect { x: 14, y: 8, width: 5, height: 6 }),
            ],
        ),
        (
            "extreme_coords",
            vec![
                (true, Rect { x: i32::MIN, y: -5, width: u32::MAX, height: 20 }),
                (false, Rect { x: 12, y: 2, width: 8, height: 6 }),
            ],
        ),
    ];

    let px = make_stress_pixels(120, 84, rng);
    let win_rects = [
        Rect { x: 0, y: 0, width: 120, height: 84 },
        Rect { x: -13, y: -11, width: 120, height: 84 },
        Rect { x: 45, y: 31, width: 120, height: 84 },
        Rect { x: -10, y: -7, width: 120, height: 84 },
    ];
    for &scale in &[1u32, 2, 3, 4] {
        for (rname, blur) in &regions {
            for &rect in &win_rects {
                let spec = SceneSpec {
                    out_w: 96,
                    out_h: 64,
                    scale,
                    dark: scale % 2 == 0,
                    cache_cap: 16,
                    windows: vec![WinSpec::toplevel(
                        rect,
                        120,
                        84,
                        Arc::clone(&px),
                        blur.clone(),
                        if scale % 2 == 0 { 1.0 } else { 0.6 },
                    )],
                    overlays: Vec::new(),
                };
                assert_scene_exact(
                    &format!("region {rname} scale={scale} rect={rect:?}"),
                    &spec,
                    1,
                    false,
                );
            }
        }
    }
    println!("PASS check_region_spans_and_scales");
}

/// Tests multi-window stacking, fullscreen scaling, offscreen / unmapped / low-opacity
/// windows, overlay blur rects, cache hits/misses, version bumps, and LRU eviction.
fn check_complex_scenes_and_cache_eviction(rng: &mut Rng) {
    let w_bg = make_stress_pixels(160, 120, rng);
    let w_a = make_stress_pixels(80, 60, rng);
    let w_b = make_stress_pixels(96, 72, rng);
    let w_fs = make_stress_pixels(64, 48, rng);

    let blur_a = vec![
        (true, Rect { x: 2, y: 2, width: 76, height: 56 }),
        (false, Rect { x: 20, y: 15, width: 16, height: 16 }),
    ];
    let blur_b = vec![(true, Rect { x: 0, y: 0, width: 96, height: 72 })];

    let spec = SceneSpec {
        out_w: 160,
        out_h: 120,
        scale: 2,
        dark: false,
        cache_cap: 8,
        windows: vec![
            WinSpec {
                layer: SceneLayer::LayerBackground,
                rect: Rect { x: 0, y: 0, width: 160, height: 120 },
                img_w: 160,
                img_h: 120,
                pixels: Arc::clone(&w_bg),
                blur: Vec::new(),
                opacity: 1.0,
                fullscreen: false,
                mapped: true,
                desktop: None,
            },
            WinSpec::toplevel(
                Rect { x: -100, y: -100, width: 50, height: 50 },
                80,
                60,
                Arc::clone(&w_a),
                blur_a.clone(),
                1.0,
            ),
            WinSpec::toplevel(
                Rect { x: 10, y: 10, width: 80, height: 60 },
                80,
                60,
                Arc::clone(&w_a),
                blur_a.clone(),
                0.009,
            ),
            WinSpec::toplevel(
                Rect { x: 12, y: 16, width: 80, height: 60 },
                80,
                60,
                Arc::clone(&w_a),
                blur_a.clone(),
                1.0,
            ),
            WinSpec::toplevel(
                Rect { x: 40, y: 28, width: 96, height: 72 },
                96,
                72,
                Arc::clone(&w_b),
                blur_b.clone(),
                0.75,
            ),
            WinSpec {
                layer: SceneLayer::Fullscreen,
                rect: Rect { x: 10, y: 10, width: 64, height: 48 },
                img_w: 64,
                img_h: 48,
                pixels: Arc::clone(&w_fs),
                blur: vec![(true, Rect { x: 4, y: 4, width: 70, height: 50 })],
                opacity: 0.5,
                fullscreen: true,
                mapped: true,
                desktop: Some(0),
            },
        ],
        overlays: vec![
            OverlaySpec { x: 8.0, y: 8.0, w: 60.0, h: 40.0, r: 8.0, opacity: 0.85 },
            OverlaySpec { x: 40.0, y: 30.0, w: 72.0, h: 48.0, r: 10.0, opacity: 0.9 },
        ],
    };
    assert_scene_exact("complex_multi_layer_static_and_hit", &spec, 3, false);
    assert_scene_exact("complex_multi_layer_version_bump", &spec, 3, true);

    let mut many_wins = Vec::new();
    for i in 0..14usize {
        let w = 24 + (i % 5) * 4;
        let h = 20 + (i % 3) * 4;
        let px = make_stress_pixels(w, h, rng);
        many_wins.push(WinSpec::toplevel(
            Rect {
                x: (i as i32 * 7) % 100,
                y: (i as i32 * 5) % 80,
                width: w as u32,
                height: h as u32,
            },
            w,
            h,
            px,
            vec![(true, Rect { x: 0, y: 0, width: w as u32, height: h as u32 })],
            if i % 3 == 0 { 0.8 } else { 1.0 },
        ));
    }
    let eviction_spec = SceneSpec {
        out_w: 160,
        out_h: 120,
        scale: 1,
        dark: true,
        cache_cap: 8,
        windows: many_wins,
        overlays: Vec::new(),
    };
    assert_scene_exact("cache_eviction_stress", &eviction_spec, 3, true);
    println!("PASS check_complex_scenes_and_cache_eviction");
}

fn main() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    check_shm_blend_exhaustive();
    check_4x_span_phases_and_f32_boundary(&mut rng);
    check_lut_and_scaled_paths(&mut rng);
    check_region_spans_and_scales(&mut rng);
    check_complex_scenes_and_cache_eviction(&mut rng);
    println!("ALL DIFFERENTIAL RENDER CHECKS PASSED");
}
