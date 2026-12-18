fn main() {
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
