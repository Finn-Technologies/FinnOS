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
    pub pixels: Arc<[u32]>,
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
        let mut row = vec![0; self.width * 4];
        let mut pixels = Vec::with_capacity(self.width * self.height);
        let mask = if self.opaque { 0xff000000 } else { 0 };
        for y in 0..self.height {
            self.file
                .read_exact_at(&mut row, self.offset + y as u64 * self.stride as u64)?;
            pixels.extend(
                row.chunks_exact(4)
                    .map(|p| u32::from_ne_bytes(p.try_into().unwrap()) | mask),
            );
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
    fn uses_premultiplied_alpha_once() {
        let frame = Frame {
            width: 1,
            height: 1,
            pixels: Arc::from([0x80800000]),
        };
        assert_eq!(frame.blend(0, 0, 0xff0000ff, 255), 0xff80007f);
        assert_eq!(frame.blend(0, 0, 0xff0000ff, 0), 0xff0000ff);
    }
}
