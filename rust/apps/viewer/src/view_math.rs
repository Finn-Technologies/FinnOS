//! Pure zoom, fit, rotation, and directory-neighbor math for FinnOS Viewer.

use std::{
    fs,
    path::{Path, PathBuf},
};

pub const MIN_ZOOM: f64 = 0.05;
pub const MAX_ZOOM: f64 = 16.0;

pub const SUPPORTED_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "svg", "svgz"];

/// Returns true if the filename extension is decoded natively by `finn_ui::media`.
pub fn is_supported_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|ext| SUPPORTED_EXTENSIONS.contains(&ext.as_str()))
}

/// Returns true when `path` looks like a PDF file.
#[allow(dead_code)]
pub fn is_pdf(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

/// Returns the effective `(width, height)` after rotating by `quarter_turns` (mod 4).
pub fn rotated_dimensions(img_w: f64, img_h: f64, quarter_turns: i32) -> (f64, f64) {
    if quarter_turns.rem_euclid(2) == 1 {
        (img_h, img_w)
    } else {
        (img_w, img_h)
    }
}

/// Computes the scale factor that fits a (possibly rotated) image cleanly inside a stage,
/// never upscaling beyond `1.0`.
pub fn fit_scale(
    stage_w: f64,
    stage_h: f64,
    img_w: f64,
    img_h: f64,
    quarter_turns: i32,
) -> f64 {
    if img_w <= 0.0 || img_h <= 0.0 {
        return 1.0;
    }
    let (rw, rh) = rotated_dimensions(img_w, img_h, quarter_turns);
    let usable_w = (stage_w - 24.0).max(1.0);
    let usable_h = (stage_h - 24.0).max(1.0);
    (usable_w / rw).min(usable_h / rh).min(1.0)
}

/// Clamps zoom factors into safe rendering bounds.
pub fn clamp_zoom(zoom: f64) -> f64 {
    if !zoom.is_finite() {
        1.0
    } else {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    }
}

/// Clamps pan offset so the image cannot disappear completely off-stage.
pub fn clamp_pan(
    pan_x: f64,
    pan_y: f64,
    stage_w: f64,
    stage_h: f64,
    img_w: f64,
    img_h: f64,
    scale: f64,
    quarter_turns: i32,
) -> (f64, f64) {
    let (rw, rh) = rotated_dimensions(img_w * scale, img_h * scale, quarter_turns);
    let max_x = ((rw - stage_w) * 0.5).max(0.0);
    let max_y = ((rh - stage_h) * 0.5).max(0.0);
    (pan_x.clamp(-max_x, max_x), pan_y.clamp(-max_y, max_y))
}

/// Lists sorted supported image siblings in the parent directory of `current` and returns
/// `(siblings, current_index)`.
pub fn collect_neighbors(current: &Path) -> (Vec<PathBuf>, Option<usize>) {
    let Some(parent) = current.parent() else {
        return (vec![current.to_path_buf()], Some(0));
    };
    let dir = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return (vec![current.to_path_buf()], Some(0));
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| !n.starts_with('.'))
                && is_supported_image(p)
                && p.symlink_metadata().is_ok_and(|m| m.is_file())
        })
        .collect();
    files.sort_by(|a, b| {
        let ka = a.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let kb = b.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        ka.cmp(&kb).then_with(|| a.cmp(b))
    });
    let idx = files.iter().position(|p| p == current);
    (files, idx)
}

/// Steps index forward or backward with wrap-around.
pub fn step_index(current: usize, len: usize, delta: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let next = (current as isize + delta).rem_euclid(len as isize);
    Some(next as usize)
}

/// Formats a byte count concisely for the Info card.
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn fit_and_rotation_preserve_bounds() {
        assert!((fit_scale(624.0, 424.0, 1200.0, 400.0, 0) - 0.5).abs() < 1e-9);
        assert!((fit_scale(624.0, 424.0, 200.0, 1600.0, 0) - 0.25).abs() < 1e-9);
        assert_eq!(fit_scale(624.0, 424.0, 100.0, 100.0, 0), 1.0);
        // Rotated 90° swaps width and height.
        assert!((fit_scale(624.0, 424.0, 800.0, 400.0, 1) - 0.5).abs() < 1e-9);
        assert_eq!(rotated_dimensions(800.0, 400.0, -1), (400.0, 800.0));
    }

    #[test]
    fn zoom_and_pan_clamping() {
        assert_eq!(clamp_zoom(0.001), MIN_ZOOM);
        assert_eq!(clamp_zoom(99.0), MAX_ZOOM);
        assert_eq!(clamp_zoom(f64::NAN), 1.0);
        assert_eq!(clamp_pan(200.0, -200.0, 800.0, 600.0, 400.0, 300.0, 1.0, 0), (0.0, 0.0));
        assert_eq!(clamp_pan(200.0, -200.0, 800.0, 600.0, 1000.0, 800.0, 1.0, 0), (100.0, -100.0));
    }

    #[test]
    fn neighbor_filtering_and_wrapping() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("finn-viewer-test-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let a = dir.join("Alpha.png");
        let b = dir.join("beta.JPG");
        let c = dir.join("diagram.svg");
        let pdf = dir.join("doc.pdf");
        let hidden = dir.join(".thumb.png");
        let sub = dir.join("folder.png");
        for f in [&a, &b, &c, &pdf, &hidden] {
            fs::write(f, b"x").unwrap();
        }
        fs::create_dir(&sub).unwrap();

        assert!(is_pdf(&pdf));
        assert!(is_supported_image(&c));
        assert!(!is_supported_image(&pdf));
        assert!(is_supported_image(Path::new("scan.BMP")));
        assert!(is_supported_image(Path::new("page.tiff")));

        let (list, idx) = collect_neighbors(&b);
        assert_eq!(list, vec![a, b, c]);
        assert_eq!(idx, Some(1));
        assert_eq!(step_index(0, 3, -1), Some(2));
        assert_eq!(step_index(2, 3, 1), Some(0));
        assert_eq!(step_index(0, 0, 1), None);

        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KiB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.00 MiB");

        let _ = fs::remove_dir_all(&dir);
    }
}
