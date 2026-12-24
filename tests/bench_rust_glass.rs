#![allow(dead_code)]

mod baseline;

mod candidate;

use std::hint::black_box;
use std::time::Instant;

struct Rng(u64);
impl Rng {
    fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 16) as u32
    }
    fn fill(&mut self, buf: &mut [u32]) {
        for px in buf.iter_mut() {
            *px = self.next_u32();
        }
    }
}

fn stats_us(samples: &mut [f64]) -> (f64, f64) {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (samples[samples.len() / 2], samples[0])
}

fn bench_pair<FB, FC>(name: &str, rounds: usize, iters: usize, mut f_base: FB, mut f_cand: FC)
where
    FB: FnMut(),
    FC: FnMut(),
{
    for _ in 0..3 {
        f_base();
        f_cand();
    }
    let mut bt = Vec::with_capacity(rounds);
    let mut ct = Vec::with_capacity(rounds);
    for r in 0..rounds {
        if r % 2 == 0 {
            let t0 = Instant::now();
            for _ in 0..iters {
                f_base();
            }
            bt.push(t0.elapsed().as_secs_f64() * 1e6 / iters as f64);
            let t1 = Instant::now();
            for _ in 0..iters {
                f_cand();
            }
            ct.push(t1.elapsed().as_secs_f64() * 1e6 / iters as f64);
        } else {
            let t1 = Instant::now();
            for _ in 0..iters {
                f_cand();
            }
            ct.push(t1.elapsed().as_secs_f64() * 1e6 / iters as f64);
            let t0 = Instant::now();
            for _ in 0..iters {
                f_base();
            }
            bt.push(t0.elapsed().as_secs_f64() * 1e6 / iters as f64);
        }
    }
    let (bm, bmin) = stats_us(&mut bt);
    let (cm, cmin) = stats_us(&mut ct);
    println!(
        "{:<42} base={:8.2} us (min {:7.2}) | opt={:8.2} us (min {:7.2}) | {:5.2}x",
        name,
        bm,
        bmin,
        cm,
        cmin,
        bm / cm
    );
}

fn main() {
    let rounds = 15;
    let mut rng = Rng(0x1234_5678_9abc_def0);

    // 1. downsample_quarter 1920x1080 -> 480x270
    {
        let (sw, sh, dw, dh) = (1920, 1080, 480, 270);
        let mut src = vec![0u32; sw * sh];
        rng.fill(&mut src);
        let mut db = vec![0u32; dw * dh];
        let mut dc = vec![0u32; dw * dh];
        baseline::downsample_quarter(&src, sw, sh, &mut db, dw, dh);
        candidate::downsample_quarter(&src, sw, sh, &mut dc, dw, dh);
        assert_eq!(db, dc);
        bench_pair(
            "downsample_quarter 1920x1080->480x270",
            rounds,
            20,
            || baseline::downsample_quarter(black_box(&src), sw, sh, black_box(&mut db), dw, dh),
            || candidate::downsample_quarter(black_box(&src), sw, sh, black_box(&mut dc), dw, dh),
        );
    }

    // 2. downsample_quarter non-mult4 1366x768 -> 342x192
    {
        let (sw, sh, dw, dh) = (1366, 768, 342, 192);
        let mut src = vec![0u32; sw * sh];
        rng.fill(&mut src);
        let mut db = vec![0u32; dw * dh];
        let mut dc = vec![0u32; dw * dh];
        baseline::downsample_quarter(&src, sw, sh, &mut db, dw, dh);
        candidate::downsample_quarter(&src, sw, sh, &mut dc, dw, dh);
        assert_eq!(db, dc);
        bench_pair(
            "downsample_quarter 1366x768->342x192",
            rounds,
            30,
            || baseline::downsample_quarter(black_box(&src), sw, sh, black_box(&mut db), dw, dh),
            || candidate::downsample_quarter(black_box(&src), sw, sh, black_box(&mut dc), dw, dh),
        );
    }

    // 3. blur_frosted_quarter 480x270 (3x rad=4)
    {
        let (w, h) = (480, 270);
        let mut orig = vec![0u32; w * h];
        rng.fill(&mut orig);
        let mut ib = orig.clone();
        let mut ic = orig.clone();
        let mut sb = vec![0u32; w * h];
        let mut sc = vec![0u32; w * h];
        let (mut cab, mut crb, mut cgb, mut cbb) =
            (vec![0i32; w], vec![0i32; w], vec![0i32; w], vec![0i32; w]);
        let (mut cac, mut crc, mut cgc, mut cbc) =
            (vec![0i32; w], vec![0i32; w], vec![0i32; w], vec![0i32; w]);
        baseline::blur_frosted_quarter(
            &mut ib, &mut sb, &mut cab, &mut crb, &mut cgb, &mut cbb, w, h,
        );
        candidate::blur_frosted_quarter(
            &mut ic, &mut sc, &mut cac, &mut crc, &mut cgc, &mut cbc, w, h,
        );
        assert_eq!(ib, ic);
        bench_pair(
            "blur_frosted_quarter 480x270 (3x r=4)",
            rounds,
            15,
            || {
                baseline::blur_frosted_quarter(
                    black_box(&mut ib),
                    &mut sb,
                    &mut cab,
                    &mut crb,
                    &mut cgb,
                    &mut cbb,
                    w,
                    h,
                )
            },
            || {
                candidate::blur_frosted_quarter(
                    black_box(&mut ic),
                    &mut sc,
                    &mut cac,
                    &mut crc,
                    &mut cgc,
                    &mut cbc,
                    w,
                    h,
                )
            },
        );
    }

    // 4. box_blur_pass 480x270 rad=7
    {
        let (w, h, rad) = (480, 270, 7);
        let mut orig = vec![0u32; w * h];
        rng.fill(&mut orig);
        let mut ib = orig.clone();
        let mut ic = orig.clone();
        let mut sb = vec![0u32; w * h];
        let mut sc = vec![0u32; w * h];
        let (mut cab, mut crb, mut cgb, mut cbb) =
            (vec![0i32; w], vec![0i32; w], vec![0i32; w], vec![0i32; w]);
        let (mut cac, mut crc, mut cgc, mut cbc) =
            (vec![0i32; w], vec![0i32; w], vec![0i32; w], vec![0i32; w]);
        baseline::box_blur_pass(
            &mut ib, &mut sb, &mut cab, &mut crb, &mut cgb, &mut cbb, w, h, rad,
        );
        candidate::box_blur_pass(
            &mut ic, &mut sc, &mut cac, &mut crc, &mut cgc, &mut cbc, w, h, rad,
        );
        assert_eq!(ib, ic);
        bench_pair(
            "box_blur_pass 480x270 rad=7",
            rounds,
            25,
            || {
                baseline::box_blur_pass(
                    black_box(&mut ib),
                    &mut sb,
                    &mut cab,
                    &mut crb,
                    &mut cgb,
                    &mut cbb,
                    w,
                    h,
                    rad,
                )
            },
            || {
                candidate::box_blur_pass(
                    black_box(&mut ic),
                    &mut sc,
                    &mut cac,
                    &mut crc,
                    &mut cgc,
                    &mut cbc,
                    w,
                    h,
                    rad,
                )
            },
        );
    }

    // 5-8. composite_rounded_glass
    let tint = baseline::pack_argb(64, 40, 48, 60);
    for &(name, dw, dh, bw, bh, rad, op, iters) in &[
        (
            "composite_rounded_glass 800x600 4x op=1",
            800,
            600,
            200,
            150,
            16.0f32,
            1.0f32,
            12usize,
        ),
        (
            "composite_rounded_glass 800x600 4x .85",
            800,
            600,
            200,
            150,
            16.0,
            0.85,
            12,
        ),
        (
            "composite_rounded_glass 800x600 non4x",
            800,
            600,
            201,
            151,
            16.0,
            1.0,
            12,
        ),
        (
            "composite_rounded_glass 640x72 pill",
            640,
            72,
            160,
            18,
            24.0,
            1.0,
            40,
        ),
    ] {
        let mut bg = vec![0u32; dw * dh];
        let mut blur = vec![0u32; bw * bh];
        rng.fill(&mut bg);
        rng.fill(&mut blur);
        let mut db = bg.clone();
        let mut dc = bg.clone();
        baseline::composite_rounded_glass(&mut db, dw, dh, &blur, bw, bh, rad, tint, op);
        candidate::composite_rounded_glass(&mut dc, dw, dh, &blur, bw, bh, rad, tint, op);
        assert_eq!(db, dc, "{name} mismatch");
        bench_pair(
            name,
            rounds,
            iters,
            || {
                baseline::composite_rounded_glass(
                    black_box(&mut db),
                    dw,
                    dh,
                    black_box(&blur),
                    bw,
                    bh,
                    rad,
                    tint,
                    op,
                )
            },
            || {
                candidate::composite_rounded_glass(
                    black_box(&mut dc),
                    dw,
                    dh,
                    black_box(&blur),
                    bw,
                    bh,
                    rad,
                    tint,
                    op,
                )
            },
        );
    }

    // 9. End-to-end panel pipeline
    {
        let (sw, sh, qw, qh) = (1920, 1080, 480, 270);
        let (dw, dh, bw, bh) = (800, 600, 200, 150);
        let (cw, ch) = (bw + 24, bh + 24);
        let mut scene = vec![0u32; sw * sh];
        rng.fill(&mut scene);
        let mut bg = vec![0u32; dw * dh];
        rng.fill(&mut bg);

        let mut down_b = vec![0u32; qw * qh];
        let mut crop_b = vec![0u32; cw * ch];
        let mut scr_b = vec![0u32; cw * ch];
        let mut blur_b = vec![0u32; bw * bh];
        let mut dst_b = bg.clone();
        let (mut cab, mut crb, mut cgb, mut cbb) = (
            vec![0i32; cw],
            vec![0i32; cw],
            vec![0i32; cw],
            vec![0i32; cw],
        );

        let mut down_c = vec![0u32; qw * qh];
        let mut crop_c = vec![0u32; cw * ch];
        let mut scr_c = vec![0u32; cw * ch];
        let mut blur_c = vec![0u32; bw * bh];
        let mut dst_c = bg.clone();
        let (mut cac, mut crc, mut cgc, mut cbc) = (
            vec![0i32; cw],
            vec![0i32; cw],
            vec![0i32; cw],
            vec![0i32; cw],
        );

        baseline::downsample_quarter(&scene, sw, sh, &mut down_b, qw, qh);
        for y in 0..ch {
            crop_b[y * cw..(y + 1) * cw]
                .copy_from_slice(&down_b[(y + 20) * qw + 40..(y + 20) * qw + 40 + cw]);
        }
        baseline::blur_frosted_quarter(
            &mut crop_b,
            &mut scr_b,
            &mut cab,
            &mut crb,
            &mut cgb,
            &mut cbb,
            cw,
            ch,
        );
        for y in 0..bh {
            blur_b[y * bw..(y + 1) * bw]
                .copy_from_slice(&crop_b[(y + 12) * cw + 12..(y + 12) * cw + 12 + bw]);
        }
        baseline::boost_saturation_premul(&mut blur_b, baseline::GLASS_SATURATION_FP);
        baseline::composite_rounded_glass(&mut dst_b, dw, dh, &blur_b, bw, bh, 16.0, tint, 0.9);

        candidate::downsample_quarter(&scene, sw, sh, &mut down_c, qw, qh);
        for y in 0..ch {
            crop_c[y * cw..(y + 1) * cw]
                .copy_from_slice(&down_c[(y + 20) * qw + 40..(y + 20) * qw + 40 + cw]);
        }
        candidate::blur_frosted_quarter(
            &mut crop_c,
            &mut scr_c,
            &mut cac,
            &mut crc,
            &mut cgc,
            &mut cbc,
            cw,
            ch,
        );
        for y in 0..bh {
            blur_c[y * bw..(y + 1) * bw]
                .copy_from_slice(&crop_c[(y + 12) * cw + 12..(y + 12) * cw + 12 + bw]);
        }
        candidate::boost_saturation_premul(&mut blur_c, candidate::GLASS_SATURATION_FP);
        candidate::composite_rounded_glass(&mut dst_c, dw, dh, &blur_c, bw, bh, 16.0, tint, 0.9);
        assert_eq!(dst_b, dst_c);

        bench_pair(
            "e2e 1080p->panel 800x600 op=0.9",
            rounds,
            8,
            || {
                baseline::downsample_quarter(black_box(&scene), sw, sh, &mut down_b, qw, qh);
                for y in 0..ch {
                    crop_b[y * cw..(y + 1) * cw]
                        .copy_from_slice(&down_b[(y + 20) * qw + 40..(y + 20) * qw + 40 + cw]);
                }
                baseline::blur_frosted_quarter(
                    &mut crop_b,
                    &mut scr_b,
                    &mut cab,
                    &mut crb,
                    &mut cgb,
                    &mut cbb,
                    cw,
                    ch,
                );
                for y in 0..bh {
                    blur_b[y * bw..(y + 1) * bw]
                        .copy_from_slice(&crop_b[(y + 12) * cw + 12..(y + 12) * cw + 12 + bw]);
                }
                baseline::boost_saturation_premul(&mut blur_b, baseline::GLASS_SATURATION_FP);
                baseline::composite_rounded_glass(
                    black_box(&mut dst_b),
                    dw,
                    dh,
                    &blur_b,
                    bw,
                    bh,
                    16.0,
                    tint,
                    0.9,
                );
            },
            || {
                candidate::downsample_quarter(black_box(&scene), sw, sh, &mut down_c, qw, qh);
                for y in 0..ch {
                    crop_c[y * cw..(y + 1) * cw]
                        .copy_from_slice(&down_c[(y + 20) * qw + 40..(y + 20) * qw + 40 + cw]);
                }
                candidate::blur_frosted_quarter(
                    &mut crop_c,
                    &mut scr_c,
                    &mut cac,
                    &mut crc,
                    &mut cgc,
                    &mut cbc,
                    cw,
                    ch,
                );
                for y in 0..bh {
                    blur_c[y * bw..(y + 1) * bw]
                        .copy_from_slice(&crop_c[(y + 12) * cw + 12..(y + 12) * cw + 12 + bw]);
                }
                candidate::boost_saturation_premul(&mut blur_c, candidate::GLASS_SATURATION_FP);
                candidate::composite_rounded_glass(
                    black_box(&mut dst_c),
                    dw,
                    dh,
                    &blur_c,
                    bw,
                    bh,
                    16.0,
                    tint,
                    0.9,
                );
            },
        );
    }
}
