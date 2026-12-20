//! Minimal single-page PDF writer for image-to-PDF export.
//! The image is embedded as a Flate-compressed RGB XObject on an A4 page.

use flate2::write::ZlibEncoder;
use flate2::Compression;
use image::RgbaImage;
use std::fs;
use std::io::Write;
use std::path::Path;

pub fn save_image_as_pdf(image: &RgbaImage, path: &Path) -> Result<(), String> {
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return Err("The image is empty.".into());
    }
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for pixel in image.pixels() {
        rgb.extend_from_slice(&pixel.0[0..3]);
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&rgb)
        .map_err(|error| format!("The PDF image could not be compressed: {error}"))?;
    let compressed = encoder
        .finish()
        .map_err(|error| format!("The PDF image could not be compressed: {error}"))?;

    let page_w = 595.28_f64;
    let page_h = 841.89_f64;
    let margin = 24.0_f64;
    let iw = f64::from(width);
    let ih = f64::from(height);
    let scale = ((page_w - margin * 2.0) / iw).min((page_h - margin * 2.0) / ih);
    let dw = iw * scale;
    let dh = ih * scale;
    let dx = (page_w - dw) * 0.5;
    let dy = (page_h - dh) * 0.5;

    let content = format!(
        "q\n{dw:.2} 0 0 {dh:.2} {dx:.2} {dy:.2} cm\n/Im0 Do\nQ\n"
    );
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets: Vec<usize> = vec![0];
    let mut add_object = |body: Vec<u8>| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offsets.len() - 1).as_bytes());
        out.extend_from_slice(&body);
        out.extend_from_slice(b"\nendobj\n");
    };
    // 1 catalog, 2 pages, 3 page, 4 content stream, 5 image
    add_object(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    add_object(b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec());
    add_object(
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_w:.2} {page_h:.2}] /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>"
        )
        .into_bytes(),
    );
    let mut content_obj = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    content_obj.extend_from_slice(content.as_bytes());
    content_obj.extend_from_slice(b"endstream");
    add_object(content_obj);
    let mut image_obj = format!(
        "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
        compressed.len()
    )
    .into_bytes();
    image_obj.extend_from_slice(&compressed);
    image_obj.extend_from_slice(b"\nendstream");
    add_object(image_obj);

    let xref_pos = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n", offsets.len()).as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets.iter().skip(1) {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    fs::write(path, out).map_err(|error| format!("The PDF could not be saved: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_minimal_pdf() {
        let image = RgbaImage::from_pixel(16, 12, image::Rgba([10, 20, 30, 255]));
        let path = std::env::temp_dir().join(format!("finn-pdf-test-{}.pdf", std::process::id()));
        save_image_as_pdf(&image, &path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.starts_with(b"%PDF-1.4"));
        assert!(String::from_utf8_lossy(&bytes).contains("/FlateDecode"));
        let _ = std::fs::remove_file(path);
    }
}
