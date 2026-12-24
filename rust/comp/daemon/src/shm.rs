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

pub fn blend(src: u32, dst: u32, opacity: u32) -> u32 {
    if opacity == 255 && src >> 24 == 255 {
        return src;
    }
    let inv = 255 - ((src >> 24) * opacity + 127) / 255;
    let channel = |shift: u32| {
        let s = (src >> shift) & 255;
        let d = (dst >> shift) & 255;
        ((s * opacity + d * inv + 127) / 255).min(255) << shift
    };
    0xff000000 | channel(16) | channel(8) | channel(0)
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
