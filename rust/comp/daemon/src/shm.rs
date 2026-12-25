//! Copy shared buffers at commit so clients can reuse them after release.
//! Positional reads also turn concurrent truncation into an I/O error instead of SIGBUS.
use std::{fs::File, io, os::unix::fs::FileExt, sync::Arc};

#[derive(Clone, Debug)]
pub struct Buffer {
    file: Arc<File>,
    offset: u64,
    width: usize,
    height: usize,
    stride: usize,
    opaque: bool,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub pixels: Arc<Vec<u32>>,
}

impl Buffer {
    pub fn new(file: Arc<File>, size: u64, fields: [i32; 5]) -> Option<Self> {
        let [offset, width, height, stride, format] = fields;
        if offset < 0
            || width <= 0
            || height <= 0
            || stride < width.checked_mul(4)?
            || !matches!(format, 0 | 1)
            || width as u64 * height as u64 > 16_777_216
            || offset as u64 + (height as u64 - 1) * stride as u64 + width as u64 * 4 > size
        {
            return None;
        }
        Some(Self {
            file,
            offset: offset as u64,
            width: width as usize,
            height: height as usize,
            stride: stride as usize,
            opaque: format == 1,
        })
    }

    pub fn snapshot(&self) -> io::Result<Frame> {
        let mut pixels = vec![0u32; self.width * self.height];
        // wl_shm ARGB and XRGB are native-endian words. Read directly into
        // owned storage so releasing the client buffer never aliases a frame.
        let bytes = bytemuck::cast_slice_mut(&mut pixels);
        let row_bytes = self.width * 4;
        if self.stride == row_bytes {
            self.file.read_exact_at(bytes, self.offset)?;
        } else {
            for (y, row) in bytes.chunks_exact_mut(row_bytes).enumerate() {
                self.file
                    .read_exact_at(row, self.offset + (y * self.stride) as u64)?;
            }
        }
        if self.opaque {
            for pixel in &mut pixels {
                *pixel |= 0xff000000;
            }
        }
        Ok(Frame {
            width: self.width,
            height: self.height,
            pixels: pixels.into(),
        })
    }
}

impl Frame {
    pub fn blend(&self, x: usize, y: usize, dst: u32, opacity: u32) -> u32 {
        blend(self.pixels[y * self.width + x], dst, opacity)
    }
}

/// Exact x / 255 for 0 <= x <= 65_534.
#[inline(always)]
const fn div255_u32(x: u32) -> u32 {
    (x + 1 + (x >> 8)) >> 8
}

/// Exact (x / 255).min(255) for all 0 <= x <= 130_177 (covering 255*255*2 + 127).
#[inline(always)]
const fn div255_clamped(x: u32) -> u32 {
    let q = (x + 1 + (x >> 8)) >> 8;
    if q > 255 { 255 } else { q }
}

#[inline(always)]
pub(crate) fn blend_opaque(src: u32, dst: u32) -> u32 {
    if src >= 0xff00_0000 {
        return src;
    }
    const M8: u64 = 0x0000_00ff_00ff_00ff;
    const R127: u64 = 0x0000_007f_007f_007f;
    const R1: u64 = 0x0000_0001_0001_0001;
    let unpack = |px: u32| -> u64 {
        let x = px as u64;
        ((x & 0x00ff_0000) << 16) | ((x & 0x0000_ff00) << 8) | (x & 0x0000_00ff)
    };
    let inv = (255 - (src >> 24)) as u64;
    let t = unpack(dst) * inv + R127;
    let d = ((t + R1 + ((t >> 8) & M8)) >> 8) & M8;
    let sum = unpack(src) + d;
    let ov = (sum >> 8) & R1;
    let sat = (sum | ((ov << 8) - ov)) & M8;
    0xff00_0000
        | (((sat >> 16) as u32) & 0x00ff_0000)
        | (((sat >> 8) as u32) & 0x0000_ff00)
        | ((sat as u32) & 0xff)
}

#[inline(always)]
pub fn blend(src: u32, dst: u32, opacity: u32) -> u32 {
    if opacity == 255 {
        return blend_opaque(src, dst);
    }
    if opacity == 0 {
        return 0xff00_0000 | (dst & 0x00ff_ffff);
    }
    let inv = 255 - div255_u32((src >> 24) * opacity + 127);
    let r = div255_clamped(((src >> 16) & 255) * opacity + ((dst >> 16) & 255) * inv + 127);
    let g = div255_clamped(((src >> 8) & 255) * opacity + ((dst >> 8) & 255) * inv + 127);
    let b = div255_clamped((src & 255) * opacity + (dst & 255) * inv + 127);
    0xff00_0000 | (r << 16) | (g << 8) | b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_buffers_and_truncation() {
        let file = Arc::new(File::from(
            crate::wayland::create_memfd_rgb32(&[0]).unwrap(),
        ));
        for fields in [
            [-1, 1, 1, 4, 0],
            [0, 2, 1, 4, 0],
            [0, 1, 1, 4, 2],
            [0, 1, 2, 4, 1],
            [0, i32::MAX, 1, 4, 0],
        ] {
            assert!(Buffer::new(file.clone(), 4, fields).is_none());
        }
        let buf = Buffer::new(file.clone(), 4, [0, 1, 1, 4, 0]).unwrap();
        file.set_len(0).unwrap();
        assert!(buf.snapshot().is_err());
    }

    #[test]
    fn snapshots_ignore_padding_and_survive_buffer_reuse() {
        let words = [
            0, 0x40102030, 0x80607080, 0x01000000, 0x00ffffff, 0x12345678,
        ];
        let file = Arc::new(File::from(
            crate::wayland::create_memfd_rgb32(&words).unwrap(),
        ));
        file.write_all_at(bytemuck::cast_slice(&words), 0).unwrap();
        let packed = Buffer::new(file.clone(), 24, [4, 2, 2, 8, 0])
            .unwrap()
            .snapshot()
            .unwrap();
        let padded = Buffer::new(file.clone(), 24, [4, 2, 2, 12, 1])
            .unwrap()
            .snapshot()
            .unwrap();
        file.set_len(0).unwrap();
        assert_eq!(packed.pixels.as_slice(), &words[1..5]);
        assert_eq!(
            padded.pixels.as_slice(),
            &[0xff102030, 0xff607080, 0xffffffff, 0xff345678]
        );
    }

    #[test]
    fn uses_premultiplied_alpha_once() {
        let frame = Frame {
            width: 1,
            height: 1,
            pixels: Arc::new(vec![0x80800000]),
        };
        assert_eq!(frame.blend(0, 0, 0xff0000ff, 255), 0xff80007f);
        assert_eq!(frame.blend(0, 0, 0xff0000ff, 0), 0xff0000ff);
    }
}
