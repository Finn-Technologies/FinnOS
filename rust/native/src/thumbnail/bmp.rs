//! A narrow Windows bitmap reader for wallpaper thumbnails.
use super::{Pixmap, Thumbnail};
use std::io::Read;

const HEADER: usize = 14 + 40;
const MAX_FILE: usize = 32 * 1024 * 1024;

struct Bitmap {
    width: usize,
    height: usize,
    bottom_up: bool,
    bits: usize,
    palette: Vec<[u8; 4]>,
    stride: usize,
}

impl Bitmap {
    fn read(input: &mut impl Read) -> Option<Self> {
        let mut header = [0; HEADER];
        input.read_exact(&mut header).ok()?;
        let word = |at| u16::from_le_bytes([header[at], header[at + 1]]);
        let dword = |at| u32::from(word(at)) | u32::from(word(at + 2)) << 16;
        // Other headers and compression modes can change the row layout
        // and alpha interpretation. BI_RGB reserves the fourth colour byte.
        if &header[..2] != b"BM"
            || dword(6) != 0
            || dword(14) != 40
            || word(26) != 1
            || dword(30) != 0
        {
            return None;
        }
        let bits = usize::from(word(28));
        let used = dword(46) as usize;
        let colors = match bits {
            16 | 24 | 32 if used == 0 => 0,
            1 | 4 | 8 if used == 0 => 1 << bits,
            1 | 4 | 8 if used <= 1 << bits => used,
            _ => return None,
        };
        let offset = HEADER + 4 * colors;
        if dword(10) as usize != offset || dword(50) as usize > colors {
            return None;
        }
        let width = dword(18) as usize;
        let signed_height = dword(22) as i32;
        let height = signed_height.unsigned_abs() as usize;
        if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) {
            return None;
        }
        // These bounds also keep all offset calculations within 32 bits.
        let stride = (width * bits).div_ceil(32) * 4;
        let bytes = height * stride;
        // A single byte can describe eight pixels. Keep the work bounded
        // by the same pixel budget as an uncompressed 24-bit photo.
        if width * height > MAX_FILE / 3
            || bytes + offset > MAX_FILE
            || dword(2) as usize != bytes + offset
            || (dword(34) != 0 && dword(34) as usize != bytes)
        {
            return None;
        }
        let mut palette = vec![[0; 4]; colors];
        input.read_exact(palette.as_flattened_mut()).ok()?;
        Some(Self {
            width,
            height,
            bottom_up: signed_height > 0,
            bits,
            palette,
            stride,
        })
    }

    fn accumulate(&self, row: &[u8], start: usize, end: usize, sum: &mut [u32; 3]) -> Option<()> {
        let mut add = |bgr: &[u8]| {
            sum[0] += u32::from(bgr[2]);
            sum[1] += u32::from(bgr[1]);
            sum[2] += u32::from(bgr[0]);
        };
        if self.bits == 16 {
            // BI_RGB stores X1R5G5B5. RGB565 needs explicit masks.
            // Replicate the high bits before averaging, as in QImage.
            let expand = |value: u16| {
                let five = (value & 31) as u8;
                (five << 3) | (five >> 2)
            };
            for &bytes in row[start * 2..end * 2].as_chunks::<2>().0 {
                let word = u16::from_le_bytes(bytes);
                add(&[expand(word), expand(word >> 5), expand(word >> 10)]);
            }
        } else if self.palette.is_empty() {
            let step = self.bits / 8;
            for pixel in row[start * step..end * step].chunks_exact(step) {
                add(pixel);
            }
        } else {
            // Packed indices start at the high bit. Unused bits at the
            // right edge and row padding need not name a valid colour.
            let mask = (1 << self.bits) - 1;
            for x in start..end {
                let bit = x * self.bits;
                let shift = 8 - self.bits - bit % 8;
                let index = (usize::from(row[bit / 8]) >> shift) & mask;
                add(self.palette.get(index)?);
            }
        }
        Some(())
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
    /// Read uncompressed indexed (1/4/8-bit), RGB555, BGR or BGRX bitmaps.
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
                    bmp.accumulate(&row, xs[0], xs[1], sum)?;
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
    fn rgb555_uses_five_bits_per_channel_in_both_row_orders() {
        // Every possible word, with two padding bytes on each row.
        const LEVELS: [u8; 32] = [
            0, 8, 16, 24, 33, 41, 49, 57, 66, 74, 82, 90, 99, 107, 115, 123, 132, 140, 148, 156,
            165, 173, 181, 189, 198, 206, 214, 222, 231, 239, 247, 255,
        ];
        for top_down in [true, false] {
            let mut source = fixture(257, 256, top_down, 2);
            for (i, row) in source[HEADER..]
                .as_chunks_mut::<516>()
                .0
                .iter_mut()
                .enumerate()
            {
                let y = if top_down { i } else { 255 - i };
                for (x, pixel) in row[..514].as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    *pixel = ((256 * y + x) as u16).to_le_bytes();
                }
            }
            let image = Thumbnail::bmp(source.as_slice()).unwrap().0;
            assert_eq!((image.width(), image.height()), (257, 256));
            for (i, rgba) in image.data().as_chunks::<4>().0.iter().enumerate() {
                let word = 256 * (i / 257) + i % 257;
                let channel = |shift: usize| LEVELS[(word >> shift) & 31];
                assert_eq!(*rgba, [channel(10), channel(5), channel(0), 255]);
            }
        }
    }

    #[test]
    fn rgb555_expands_before_averaging_and_rejects_ambiguous_layouts() {
        let mut source = fixture(768, 1, false, 2);
        source[HEADER..]
            .as_chunks_mut::<4>()
            .0
            .fill([0x00, 0xfc, 0x9f, 0x00]);
        let image = Thumbnail::bmp(source.as_slice()).unwrap().0;
        assert_eq!(image.data().as_chunks::<4>().0, &[[128, 17, 128, 255]; 384]);
        assert!(Thumbnail::bmp(&source[..source.len() - 1]).is_none());
        for (offset, value) in [(10, 66), (28, 15), (30, 3), (46, 1), (50, 1)] {
            let mut other = source.clone();
            other[offset] = value;
            assert!(Thumbnail::bmp(other.as_slice()).is_none());
        }
    }

    #[test]
    fn packed_indices_are_most_significant_first_and_ignore_row_padding() {
        let red = [231, 25, 4, 255];
        let blue = [7, 60, 200, 255];
        for top_down in [true, false] {
            for (bits, pattern) in [
                (1, [0x5f, 255, 255, 255]),
                (4, [0x01, 0x0f, 255, 255]),
                (8, [0, 1, 0, 255]),
            ] {
                let mut source = fixture(1, 2, top_down, 3);
                source[18] = 3;
                source[28] = bits;
                source[10] += 8;
                source[2] += 8;
                if bits != 1 {
                    source[46] = 2;
                }
                source[50] = 1;
                source.splice(HEADER..HEADER, [4, 25, 231, 0, 200, 60, 7, 85]);
                let rows = &mut source[HEADER + 8..];
                let (a, b) = rows.split_at_mut(4);
                let (top, bottom) = if top_down { (a, b) } else { (b, a) };
                top.copy_from_slice(&pattern);
                bottom.fill(0);
                let image = Thumbnail::bmp(source.as_slice()).unwrap().0;
                assert_eq!(
                    image.data().as_chunks::<4>().0,
                    &[red, blue, red, red, red, red]
                );
            }
        }
    }

    #[test]
    fn palette_colors_are_averaged_after_lookup() {
        let mut source = fixture(256, 1, false, 3);
        source[18..22].copy_from_slice(&768u32.to_le_bytes());
        source[28] = 8;
        let offset = HEADER + 4 * 256;
        source[10..14].copy_from_slice(&(offset as u32).to_le_bytes());
        source[2..6].copy_from_slice(&((offset + 768) as u32).to_le_bytes());
        source.splice(HEADER..HEADER, [0; 4 * 256]);
        source[HEADER..HEADER + 4].copy_from_slice(&[8, 38, 250, 0]);
        source[offset - 4..offset].copy_from_slice(&[253, 16, 61, 0]);
        source[offset..].as_chunks_mut::<2>().0.fill([255, 0]);
        let result = Thumbnail::bmp(source.as_slice()).unwrap().0;
        assert_eq!((result.width(), result.height()), (384, 1));
        assert_eq!(
            result.data().as_chunks::<4>().0,
            &[[156, 27, 131, 255]; 384]
        );
    }

    #[test]
    fn indexed_photos_require_complete_tables_valid_indices_and_bounded_work() {
        let mut source = fixture(1, 1, false, 3);
        source[2] += 8;
        source[10] += 8;
        source[28] = 4;
        source[46] = 2;
        source.splice(HEADER..HEADER, [0; 8]);
        assert!(Thumbnail::bmp(source.as_slice()).is_some());
        for n in 0..source.len() {
            assert!(Thumbnail::bmp(&source[..n]).is_none());
        }
        for (index, byte) in [
            (10, 61),
            (10, 63),
            (28, 2),
            (30, 2),
            (46, 0),
            (46, 3),
            (46, 17),
            (49, 1),
            (50, 3),
            (HEADER + 8, 0x21),
        ] {
            let mut data = source.clone();
            data[index] = byte;
            assert!(Thumbnail::bmp(data.as_slice()).is_none(), "offset {index}");
        }
        source[28] = 1;
        source[18..22].copy_from_slice(&4096u32.to_le_bytes());
        source[22..26].copy_from_slice(&4096u32.to_le_bytes());
        source[2..6].copy_from_slice(&((HEADER + 8 + 512 * 4096) as u32).to_le_bytes());
        assert!(Bitmap::read(&mut source.as_slice()).is_none());
    }

    #[test]
    fn malformed_compressed_or_oversized_bitmaps_are_unavailable() {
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
