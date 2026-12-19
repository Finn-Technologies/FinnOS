fn main() {
    // The Apps frame has its own rotated image fill. Filter once at build
    // time instead of recomputing a full-screen blur on each animation frame.
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=apps-background.jpg");
    let source = gdk_pixbuf::Pixbuf::from_file("apps-background.jpg").unwrap();
    let crop = source
        .new_subpixbuf(821, 140, 3238, 2105)
        .rotate_simple(gdk_pixbuf::PixbufRotation::Upsidedown)
        .unwrap();
    let small = crop
        .scale_simple(320, 208, gdk_pixbuf::InterpType::Hyper)
        .unwrap();
    // Three separable box passes approximate the soft 14px backdrop at quarter resolution.
    assert_eq!((small.n_channels(), small.rowstride()), (3, 960));
    let mut pixels = small.read_pixel_bytes().to_vec();
    let mut scratch = pixels.clone();
    for _ in 0..3 {
        for (dx, dy) in [(1, 0), (0, 1)] {
            for y in 0i32..208 {
                for x in 0i32..320 {
                    let mut rgb = [0u16; 3];
                    for i in -3..=3 {
                        let j = ((y + i * dy).clamp(0, 207) * 320 + (x + i * dx).clamp(0, 319))
                            as usize
                            * 3;
                        for c in 0..3 {
                            rgb[c] += pixels[j + c] as u16;
                        }
                    }
                    for c in 0..3 {
                        scratch[(y * 320 + x) as usize * 3 + c] = ((rgb[c] + 3) / 7) as u8;
                    }
                }
            }
            std::mem::swap(&mut pixels, &mut scratch);
        }
    }
    let blur = gdk_pixbuf::Pixbuf::from_mut_slice(
        pixels,
        gdk_pixbuf::Colorspace::Rgb,
        false,
        8,
        320,
        208,
        960,
    );
    blur.savev(out.join("apps.png"), "png", &[]).unwrap();
    let path = "wallpaper.jpg";
    println!("cargo:rerun-if-changed={path}");
    // Figma 2:285 rotates the image clockwise before center cropping.
    let pix = gdk_pixbuf::Pixbuf::from_file_at_scale(path, -1, 1280, true)
        .unwrap()
        .rotate_simple(gdk_pixbuf::PixbufRotation::Clockwise)
        .unwrap();
    let h = pix.height();
    assert!(h >= 832);
    let slice = pix
        .new_subpixbuf(0, (h - 832) / 2, 1280, 832)
        .copy()
        .unwrap();
    slice.savev(out.join("desktop.png"), "png", &[]).unwrap();
    let bytes = slice.read_pixel_bytes();
    let data: Vec<u8> = bytes
        .chunks(slice.rowstride() as usize)
        .flat_map(|row| row[..3840].iter().copied())
        .collect();
    std::fs::write(
        std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("wallpaper"),
        data,
    )
    .unwrap();
}
