//! A narrow Windows bitmap reader for wallpaper thumbnails.
use super::{Pixmap, Thumbnail};
use std::io::Read;

const HEADER: usize = 14 + 40;
const MAX_FILE: usize = 32 * 1024 * 1024;

struct Bitmap {
    width: usize,
    height: usize,
    bottom_up: bool,
    pixel_bytes: usize,
    stride: usize,
}

impl Bitmap {
    fn read(input: &mut impl Read) -> Option<Self> {
        let mut header = [0; HEADER];
        input.read_exact(&mut header).ok()?;
        let word = |at| u16::from_le_bytes([header[at], header[at + 1]]);
        let dword = |at| u32::from(word(at)) | u32::from(word(at + 2)) << 16;
        // Only BITMAPINFOHEADER, BI_RGB and an immediate, unpaletted
        // pixel array. Other headers can change the alpha interpretation.
        if &header[..2] != b"BM"
            || dword(6) != 0
            || dword(10) != HEADER as u32
            || dword(14) != 40
            || word(26) != 1
            || dword(30) != 0
            || dword(46) != 0
            || dword(50) != 0
        {
            return None;
        }
        let pixel_bytes = match word(28) {
            24 => 3,
            32 => 4,
            _ => return None,
        };
        let width = dword(18) as usize;
        let signed_height = dword(22) as i32;
        let height = signed_height.unsigned_abs() as usize;
        if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) {
            return None;
        }
        // These bounds also keep all offset calculations within 32 bits.
        let stride = (width * pixel_bytes).next_multiple_of(4);
        let bytes = height * stride;
        if bytes + HEADER > MAX_FILE
            || dword(2) as usize != bytes + HEADER
            || (dword(34) != 0 && dword(34) as usize != bytes)
        {
            return None;
        }
        Some(Self {
            width,
            height,
            bottom_up: signed_height > 0,
            pixel_bytes,
            stride,
        })
    }

    fn dimensions(&self) -> (usize, usize) {
        let (w, h) = (self.width, self.height);
        if w <= 384 && h <= 512 {
            (w, h)
        } else if h * 3 > w * 4 {
            (((w * 512 + h / 2) / h).max(1), 512)
        } else {
            (384, ((h * 384 + w / 2) / w).max(1))
        }
    }
}

impl Thumbnail {
    /// Read a complete file of uncompressed 24-bit BGR or 32-bit BGRX.
    /// Stream the source once, retaining just one scanline and one row of
    /// colour sums alongside the preview. No full-size pixmap is allocated.
    pub fn bmp(mut input: impl Read) -> Option<Self> {
        let bmp = Bitmap::read(&mut input)?;
        let (w, h) = bmp.dimensions();
        let mut out = Pixmap::new(w as u32, h as u32)?;
        let mut row = vec![0; bmp.stride];
        let mut sums = vec![[0u32; 3]; w];
        let edges: Vec<_> = (0..=w).map(|x| x * bmp.width / w).collect();
        for index in 0..h {
            // Reverse the destination buckets too, so a row-order change
            // cannot shift a non-integrally scaled image by a pixel.
            let y = if bmp.bottom_up { h - 1 - index } else { index };
            let rows = (y + 1) * bmp.height / h - y * bmp.height / h;
            sums.fill([0; 3]);
            for _ in 0..rows {
                input.read_exact(&mut row).ok()?;
                for (sum, xs) in sums.iter_mut().zip(edges.windows(2)) {
                    let samples = &row[xs[0] * bmp.pixel_bytes..xs[1] * bmp.pixel_bytes];
                    for pixel in samples.chunks_exact(bmp.pixel_bytes) {
                        // BI_RGB reserves the fourth byte. Qt treats it as opaque.
                        sum[0] += u32::from(pixel[2]);
                        sum[1] += u32::from(pixel[1]);
                        sum[2] += u32::from(pixel[0]);
                    }
                }
            }
            for (x, sum) in sums.iter().enumerate() {
                let n = ((edges[x + 1] - edges[x]) * rows) as u32;
                let [r, g, b] = sum.map(|value| ((value + n / 2) / n) as u8);
                let offset = (y * w + x) * 4;
                out.data_mut()[offset..offset + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
        (input.read(&mut [0]).ok()? == 0).then_some(Self(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(width: usize, height: usize, top_down: bool, channels: usize) -> Vec<u8> {
        let stride = (width * channels).next_multiple_of(4);
        let mut file = vec![0; HEADER + stride * height];
        let size = file.len() as u32;
        let signed = height as i32 * if top_down { -1 } else { 1 };
        file[..2].copy_from_slice(b"BM");
        file[2..6].copy_from_slice(&size.to_le_bytes());
        file[10] = 54;
        file[14] = 40;
        file[18..22].copy_from_slice(&(width as u32).to_le_bytes());
        file[22..26].copy_from_slice(&signed.to_le_bytes());
        file[26] = 1;
        file[28] = 8 * channels as u8;
        if top_down {
            file[34..38].copy_from_slice(&((stride * height) as u32).to_le_bytes());
        }
        for (n, row) in file[HEADER..].chunks_exact_mut(stride).enumerate() {
            let y = if top_down { n } else { height - 1 - n };
            row.fill(199);
            for (x, pixel) in row[..width * channels]
                .chunks_exact_mut(channels)
                .enumerate()
            {
                let bgrx = [y as u8, x as u8, (y + x) as u8, (x * y) as u8];
                pixel.copy_from_slice(&bgrx[..channels]);
            }
        }
        file
    }

    #[test]
    fn padded_rows_and_unused_bytes_do_not_affect_color_or_orientation() {
        for width in 1..=5 {
            for top_down in [true, false] {
                for channels in [3, 4] {
                    let source = fixture(width, 7, top_down, channels);
                    let image = Thumbnail::bmp(source.as_slice()).unwrap().0;
                    for (i, pixel) in image.data().as_chunks::<4>().0.iter().enumerate() {
                        let (y, x) = ((i / width) as u8, (i % width) as u8);
                        assert_eq!(*pixel, [y + x, x, y, 255]);
                    }
                }
            }
        }
    }

    #[test]
    fn preview_fits_both_limits_and_averages_all_source_pixels() {
        for (w, h, size) in [
            (1, 16384, (1, 512)),
            (16384, 1, (384, 1)),
            (250, 725, (177, 512)),
            (768, 32, (384, 16)),
            (439, 223, (384, 195)),
        ] {
            let source = fixture(w, h, false, 3);
            let image = Thumbnail::bmp(source.as_slice()).unwrap().0;
            assert_eq!((image.width(), image.height()), size);
            let other = fixture(w, h, true, 4);
            let flipped = Thumbnail::bmp(other.as_slice()).unwrap().0;
            assert_eq!(image.data(), flipped.data());
            if w == 768 {
                assert_eq!(&image.data()[..8], &[1, 1, 1, 255, 3, 3, 1, 255]);
            }
        }
    }

    #[test]
    fn malformed_compressed_paletted_or_oversized_bitmaps_are_unavailable() {
        let source = fixture(3, 3, true, 3);
        for n in 0..source.len() {
            assert!(Thumbnail::bmp(&source[..n]).is_none());
        }
        for (index, byte) in [
            (0, 0),
            (2, 1),
            (6, 1),
            (10, 52),
            (14, 108),
            (18, 0),
            (21, 255),
            (26, 2),
            (28, 8),
            (28, 16),
            (30, 1),
            (30, 3),
            (34, 8),
            (46, 1),
            (50, 1),
        ] {
            let mut data = source.clone();
            data[index] = byte;
            assert!(Thumbnail::bmp(data.as_slice()).is_none(), "offset {index}");
        }
        for height in [0i32, i32::MIN, -16385, 16385] {
            let mut data = source.clone();
            data[22..26].copy_from_slice(&height.to_le_bytes());
            assert!(Thumbnail::bmp(data.as_slice()).is_none());
        }
        let mut data = source;
        data.push(0);
        assert!(Thumbnail::bmp(data.as_slice()).is_none());
        let mut header = fixture(1, 1, false, 4);
        header[18..22].copy_from_slice(&4096u32.to_le_bytes());
        header[22..26].copy_from_slice(&2048u32.to_le_bytes());
        header[2..6].copy_from_slice(&((MAX_FILE + HEADER) as u32).to_le_bytes());
        assert!(Bitmap::read(&mut header.as_slice()).is_none());
    }
}
