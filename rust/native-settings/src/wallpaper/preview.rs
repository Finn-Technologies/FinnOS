//! Bound the dimensions before invoking the image tools. Only a small
//! preview is converted. The library always receives the original bytes.
use super::{open_picture, Location, Picture, Thumbnail};
use crate::probe;
use std::{
    fs::File,
    io::{self, Read, Seek},
    os::unix::fs::MetadataExt,
    process::Command,
    time::Duration,
};

type Size = [&'static str; 2];
const PREFIX_LIMIT: u64 = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(6);
pub(super) const INVALID: &str = "Some previews are unavailable.";
const DWEBP: &str = "Install dwebp to view wallpapers.";
const CWEBP: &str = "Install cwebp for PNG and JPEG previews.";

// Read just the RIFF image dimensions to pick the limiting side for
// dwebp. Leave the bitstream and color decoding to the installed helper.
fn webp_size(header: &[u8]) -> Option<Size> {
    if header.get(..4)? != b"RIFF" || header.get(8..12)? != b"WEBP" {
        return None;
    }
    let le = |offset| {
        Some(u32::from_le_bytes(
            header.get(offset..offset + 4)?.try_into().ok()?,
        ))
    };
    let (w, h) = match header.get(12..16)? {
        b"VP8 " if header.get(23..26)? == [0x9d, 1, 0x2a] => {
            let size = le(26)?;
            (size & 0x3fff, (size >> 16) & 0x3fff)
        }
        b"VP8L" if *header.get(20)? == 0x2f => {
            let size = le(21)?;
            ((size & 0x3fff) + 1, ((size >> 14) & 0x3fff) + 1)
        }
        b"VP8X" if header.get(20)? & 2 == 0 => ((le(24)? & 0xffffff) + 1, (le(26)? >> 8) + 1),
        _ => return None,
    };
    bounded(w, h)
}

fn bounded(w: u32, h: u32) -> Option<Size> {
    if w == 0 || h == 0 || w > 16384 || h > 16384 || w * h > 64 * 1024 * 1024 {
        return None;
    }
    Some(if h * 3 > w * 4 {
        ["0", "512"]
    } else {
        ["384", "0"]
    })
}

#[derive(Debug, PartialEq, Eq)]
enum Preview {
    Original,
    Resize(Size),
}

fn next_chunk(chunks: &[u8]) -> Option<&[u8]> {
    let len = u32::from_be_bytes(chunks.get(..4)?.try_into().ok()?) as usize;
    chunks.get(len.checked_add(12)?..)
}

// The SDK reads one frame. Require the complete file so a truncated
// image with enough pixel data cannot enable the Import button.
fn complete_image_data(mut chunks: &[u8]) -> bool {
    while chunks.get(4..8) == Some(b"IDAT") {
        let Some(rest) = next_chunk(chunks) else {
            return false;
        };
        chunks = rest;
    }
    chunks == b"\0\0\0\0IEND\xaeB\x60\x82"
}

fn png_preview(header: &[u8]) -> Option<Preview> {
    if header.get(..16)? != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {
        return None;
    }
    let width = u32::from_be_bytes(header.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(header.get(20..24)?.try_into().ok()?);
    let size = bounded(width, height)?;
    let mut original = width <= 384
        && height <= 512
        && *header.get(24)? <= 8
        && header.len() < PREFIX_LIMIT as usize;
    // Animation control must precede the first image data chunk. Never
    // silently import just the first frame of an animated wallpaper.
    let mut chunks = header.get(33..)?;
    loop {
        match chunks.get(4..8)? {
            b"IDAT" => {
                return Some(if original && complete_image_data(chunks) {
                    Preview::Original
                } else {
                    Preview::Resize(size)
                });
            }
            b"acTL" | b"IEND" | b"IHDR" => return None,
            // Keep profiles, compressed metadata and unusual chunk
            // layouts on the existing time-limited helper path.
            tag => {
                original &= matches!(
                    tag,
                    b"PLTE" | b"tRNS" | b"sRGB" | b"gAMA" | b"pHYs" | b"cHRM" | b"bKGD"
                );
                chunks = next_chunk(chunks)?;
            }
        }
    }
}

fn jpeg_size(header: &[u8]) -> Option<Size> {
    // Skip length-delimited metadata, including EXIF thumbnails, without
    // scanning inside it for markers. Accept 8-bit sequential/progressive
    // frames only. The real decoder still has to accept the entire image.
    let mut rest = header.strip_prefix(b"\xff\xd8")?;
    loop {
        rest = rest.strip_prefix(&[0xff])?;
        while let Some(next) = rest.strip_prefix(&[0xff]) {
            rest = next;
        }
        let (&marker, segment) = rest.split_first()?;
        let len = u16::from_be_bytes(segment.get(..2)?.try_into().ok()?) as usize;
        if len < 2 {
            return None;
        }
        let bytes = segment.get(..len)?;
        match marker {
            0xc0..=0xc2 => {
                let channels = *bytes.get(7)?;
                if bytes[2] != 8
                    || !matches!(channels, 1 | 3 | 4)
                    || len != 8 + 3 * usize::from(channels)
                {
                    return None;
                }
                let height = u16::from_be_bytes([bytes[3], bytes[4]]);
                let width = u16::from_be_bytes([bytes[5], bytes[6]]);
                return bounded(width.into(), height.into());
            }
            0xc4 | 0xdb | 0xdd | 0xe0..=0xef | 0xfe => rest = &segment[len..],
            _ => return None,
        }
    }
}

fn helper(error: io::Error, missing: &'static str) -> &'static str {
    if error.kind() == io::ErrorKind::NotFound {
        missing
    } else {
        INVALID
    }
}

pub(super) struct Tile {
    pub(super) image: Thumbnail,
    source: Option<(Picture, i64, i64)>,
}

pub(super) fn tile(
    picture: &Picture,
    location: Option<&Location>,
    previous: Option<Tile>,
) -> Result<Tile, &'static str> {
    // Reopen through the same checks on every visit. A file can also
    // be rewritten in place with its size and modification time restored.
    let file = open_picture(picture, location).map_err(|_| INVALID)?;
    let source = if location.is_none() {
        let m = file.metadata().map_err(|_| INVALID)?;
        Some((picture.clone(), m.ctime(), m.ctime_nsec()))
    } else {
        None
    };
    if let Some(old) = previous {
        if source.is_some() && old.source == source {
            return picture.unchanged().then_some(old).ok_or(INVALID);
        }
    }
    let image = decode_file(picture, file)?;
    Ok(Tile { image, source })
}

pub(super) fn decode(
    picture: &Picture,
    location: Option<&Location>,
) -> Result<Thumbnail, &'static str> {
    let file = open_picture(picture, location).map_err(|_| INVALID)?;
    decode_file(picture, file)
}

fn decode_file(picture: &Picture, mut file: File) -> Result<Thumbnail, &'static str> {
    let ext = picture.extension();
    let finish = |file: &File, image: Option<Thumbnail>| {
        let thumbnail = image.ok_or(INVALID)?;
        if !picture.matches_file(file) || !picture.unchanged() {
            return Err(INVALID);
        }
        Ok(thumbnail)
    };
    if ext == "bmp" {
        return finish(&file, Thumbnail::bmp(io::BufReader::new(&file)));
    }
    let limit = if ext == "webp" { 30 } else { PREFIX_LIMIT };
    let mut header = Vec::new();
    file.by_ref()
        .take(limit)
        .read_to_end(&mut header)
        .map_err(|_| INVALID)?;
    let plan = match ext {
        "webp" => webp_size(&header).map(Preview::Resize),
        "png" => png_preview(&header),
        "jpg" | "jpeg" => jpeg_size(&header).map(Preview::Resize),
        _ => None,
    }
    .ok_or(INVALID)?;
    let Preview::Resize([width, height]) = plan else {
        return finish(&file, Thumbnail::png(&header));
    };
    file.rewind().map_err(|_| INVALID)?;
    if !picture.matches_file(&file) {
        return Err(INVALID);
    }

    let mut decoder = Command::new("dwebp");
    decoder.arg("-quiet");
    let out = ["-o", "-", "--", "-"];
    let scale = ["-resize", width, height];
    let result = if ext == "webp" {
        probe::bytes_with_input(decoder.args(scale).args(out), file.into(), TIMEOUT)
    } else {
        // cwebp reads PNG/JPEG from the same checked descriptor. Restrict
        // both helpers to stdin and stdout, never pass them user paths.
        let data = probe::bytes_with_input(
            Command::new("cwebp")
                .args(["-quiet", "-lossless"])
                .args(scale)
                .args(out),
            file.into(),
            TIMEOUT,
        )
        .map_err(|e| helper(e, CWEBP))?;
        probe::bytes_with_data(decoder.args(out), &data, TIMEOUT)
    }
    .map_err(|e| helper(e, DWEBP))?;
    if !picture.unchanged() {
        return Err(INVALID);
    }
    Thumbnail::png(&result).ok_or(INVALID)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(target_os = "linux")]
    fn a_tile_must_still_match_its_readable_library_picture() {
        use std::{fs, io::Write, time::SystemTime};
        let dir = std::env::temp_dir().join(format!("native-tiles-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let photo = dir.join("one.bmp");
        let second = dir.join("two.bmp");
        // One padded BGR pixel. No external decoder or real photos.
        let mut bmp = [0_u8; 58];
        bmp[..2].copy_from_slice(b"BM");
        for (offset, value) in [
            (2, 58),
            (10, 54),
            (14, 40),
            (18, 1),
            (22, 1),
            (26, 1),
            (28, 24),
        ] {
            bmp[offset] = value;
        }
        let mut file = File::create_new(&photo).unwrap();
        file.write_all(&bmp).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        fs::write(&second, [0; 58]).unwrap();
        let pictures = Picture::in_open_folder(&File::open(&dir).unwrap(), &dir).unwrap();
        let find = |path: &std::path::Path| pictures.iter().find(|p| p.path() == path).unwrap();
        let one = find(&photo);
        let two = find(&second);
        let good = || tile(one, None, None).unwrap();
        let old = tile(one, None, Some(good())).unwrap();
        assert!(tile(two, None, Some(old)).is_err());
        let previous = good();
        let removed = good();
        fs::rename(&photo, dir.join("original.bmp")).unwrap();
        assert!(tile(one, None, Some(removed)).is_err());
        fs::rename(&second, &photo).unwrap();
        file = File::options().write(true).open(&photo).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        assert!(tile(one, None, Some(previous)).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn static_webp_dimensions_keep_the_preview_inside_both_limits() {
        let mut header = *b"RIFF....WEBPVP8 ..............";
        header[23..26].copy_from_slice(&[0x9d, 1, 0x2a]);
        header[26..28].copy_from_slice(&1440u16.to_le_bytes());
        header[28..].copy_from_slice(&1920u16.to_le_bytes());
        assert_eq!(webp_size(&header), Some(["384", "0"]));
        header[26..28].copy_from_slice(&1080u16.to_le_bytes());
        assert_eq!(webp_size(&header), Some(["0", "512"]));
        header[26..28].fill(0);
        assert_eq!(webp_size(&header), None);

        header[15] = b'L';
        header[20] = 0x2f;
        header[21..25].copy_from_slice(&(1079u32 | (1919 << 14)).to_le_bytes());
        assert_eq!(webp_size(&header[..25]), Some(["0", "512"]));
        assert_eq!(webp_size(&header[..24]), None);

        header[15] = b'X';
        header[20] = 0x10;
        header[24..].copy_from_slice(&[0x37, 0x04, 0, 0x7f, 0x07, 0]);
        assert_eq!(webp_size(&header), Some(["0", "512"]));
        header[20] |= 2; // animated
        assert_eq!(webp_size(&header), None);
        header[20] = 0;
        header[24..].copy_from_slice(&[0xff, 0x3f, 0, 0xff, 0x3f, 0]);
        assert_eq!(webp_size(&header), None);
        header[24..].fill(0xff);
        assert_eq!(webp_size(&header), None);
        for end in 0..header.len() {
            assert_eq!(webp_size(&header[..end]), None);
        }
    }

    #[test]
    fn png_checks_static_chunk_order_and_size_before_decoding() {
        let mut header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        header.extend(270u32.to_be_bytes());
        header.extend(480u32.to_be_bytes());
        header.extend([0; 9]);
        header.extend(b"\0\0\0\x04tEXttext....\0\0\0\x04IDAT");
        assert_eq!(png_preview(&header), Some(Preview::Resize(["0", "512"])));
        for end in 0..header.len() {
            assert_eq!(png_preview(&header[..end]), None);
        }
        assert!(jpeg_size(&header).is_none());
        header[37..41].copy_from_slice(b"acTL");
        assert!(png_preview(&header).is_none());
        header[37..41].copy_from_slice(b"tEXt");
        header[16..20].copy_from_slice(&16385u32.to_be_bytes());
        assert!(png_preview(&header).is_none());
        header[16..20].copy_from_slice(&270u32.to_be_bytes());
        header[33..37].fill(255);
        assert!(png_preview(&header).is_none());
    }

    #[test]
    fn only_complete_small_static_pngs_bypass_the_helpers() {
        use finn_native::{Renderer, Theme};

        let mut renderer = Renderer::new().unwrap();
        let frame = renderer.frame(384, 512, 1., Theme::default()).unwrap();
        let photo = frame.pixels.encode_png().unwrap();
        assert_eq!(png_preview(&photo), Some(Preview::Original));
        assert!(Thumbnail::png(&photo).is_some());
        for cut in 0..photo.len() {
            assert_ne!(png_preview(&photo[..cut]), Some(Preview::Original));
        }
        let mut extra = photo.clone();
        extra.extend([0; 4]);
        assert_ne!(png_preview(&extra), Some(Preview::Original));
        for (w, h) in [(385u32, 512u32), (384, 513)] {
            let mut large = photo.clone();
            large[16..20].copy_from_slice(&w.to_be_bytes());
            large[20..24].copy_from_slice(&h.to_be_bytes());
            assert_eq!(png_preview(&large), bounded(w, h).map(Preview::Resize));
        }
        let mut deep = photo.clone();
        deep[24] = 16;
        assert!(matches!(png_preview(&deep), Some(Preview::Resize(_))));
        let mut animation = photo.clone();
        animation.splice(33..33, *b"\0\0\0\x08acTL\0\0\0\x02\0\0\0\0....");
        assert_eq!(png_preview(&animation), None);
        animation[37..41].copy_from_slice(b"iCCP");
        assert!(matches!(png_preview(&animation), Some(Preview::Resize(_))));
    }

    #[test]
    fn png_plan_requires_every_data_chunk_and_the_end_marker() {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend(23u32.to_be_bytes());
        bytes.extend(29u32.to_be_bytes());
        bytes.extend([8, 3, 0, 0, 0, 0, 0, 0, 0]);
        bytes.extend(b"\0\0\0\x03PLTErgb....\0\0\0\x01tRNSx....");
        bytes.extend(b"\0\0\0\x01bKGD\0....");
        bytes.extend(b"\0\0\0\x03IDATabc....\0\0\0\x02IDATde....");
        let end = b"\0\0\0\0IEND\xaeB\x60\x82";
        bytes.extend(end);
        assert_eq!(png_preview(&bytes), Some(Preview::Original));
        // A full prefix could be followed by more data in the file.
        let padding = PREFIX_LIMIT as usize - bytes.len() - 12;
        let at = bytes.len() - end.len();
        bytes.splice(
            at..at,
            (padding as u32)
                .to_be_bytes()
                .into_iter()
                .chain(*b"IDAT")
                .chain(std::iter::repeat_n(0, padding + 4)),
        );
        assert_eq!(bytes.len(), PREFIX_LIMIT as usize);
        assert!(matches!(png_preview(&bytes), Some(Preview::Resize(_))));
    }

    #[test]
    fn jpeg_skips_app_data_and_rejects_truncation_or_unsupported_frames() {
        let mut header = b"\xff\xd8\xff\xe1\0\x06\xff\xc0\x00\x00\xff\xff\xc2\0\x0b\x08\x03\x00\x04\x00\x01\x01\x11\x00".to_vec();
        assert_eq!(jpeg_size(&header), Some(["384", "0"]));
        assert!(png_preview(&header).is_none());
        for end in 0..header.len() {
            assert!(jpeg_size(&header[..end]).is_none());
        }
        header[12] = 0xc0;
        header[16..18].copy_from_slice(&1800u16.to_be_bytes());
        assert_eq!(jpeg_size(&header), Some(["0", "512"]));
        header[18..20].fill(0);
        assert!(jpeg_size(&header).is_none());
        header[18..20].copy_from_slice(&8192u16.to_be_bytes());
        header[16..18].copy_from_slice(&8193u16.to_be_bytes());
        assert!(jpeg_size(&header).is_none());
        header[16..18].copy_from_slice(&8192u16.to_be_bytes());
        assert_eq!(jpeg_size(&header), Some(["384", "0"]));
        header[12] = 0xda;
        assert!(jpeg_size(&header).is_none());
        header[12] = 0xc0;
        header[5] = 0;
        assert!(jpeg_size(&header).is_none());
    }
}
