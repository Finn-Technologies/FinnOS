#![allow(dead_code)]
mod baseline;
mod candidate;
use std::{fs::File, hint::black_box, io::Write, sync::Arc, time::Instant};

fn main() {
    for (w, h, extra, opaque) in [(800, 500, 0, 0), (1280, 832, 0, 0), (800, 500, 16, 1)] {
        let stride = w * 4 + extra;
        let size = (stride * h) as usize;
        let mut out = File::create("source").unwrap();
        out.write_all(&vec![0x53; size]).unwrap();
        drop(out);
        let fd = Arc::new(File::open("source").unwrap());
        let fields = [0, w, h, stride, opaque];
        let a = baseline::Buffer::new(fd.clone(), size as u64, fields).unwrap();
        let b = candidate::Buffer::new(fd.clone(), size as u64, fields).unwrap();
        assert_eq!(
            &a.snapshot().unwrap().pixels[..],
            &b.snapshot().unwrap().pixels[..]
        );
        let mut times = [Vec::new(), Vec::new()];
        for i in 0..23 {
            for j in [i % 2, 1 - i % 2] {
                let t = Instant::now();
                for _ in 0..20 {
                    if j == 0 {
                        black_box(a.snapshot().unwrap());
                    } else {
                        black_box(b.snapshot().unwrap());
                    }
                }
                if i >= 2 {
                    times[j].push(t.elapsed().as_secs_f64() * 50.0);
                }
            }
        }
        for v in &mut times {
            v.sort_by(f64::total_cmp);
        }
        println!(
            "{w}x{h} extra={extra} opaque={opaque} median {:.4} -> {:.4} ms {:.2}x",
            times[0][10],
            times[1][10],
            times[0][10] / times[1][10]
        );
    }
}
