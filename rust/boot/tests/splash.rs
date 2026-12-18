use finn_boot::splash::{
    compute_layout, render_boot_splash, FramebufferInfo, PixelFormat, SplashError,
};

#[test]
fn reference_layout_matches_figma_spec() {
    let layout = compute_layout(1280, 832);
    assert_eq!(layout.mark_size, 50);
    assert_eq!(layout.mark_x, (1280 - 50) / 2);
    assert_eq!(layout.mark_y, (832 - 50) / 2);
    assert_eq!(layout.bar_width, 150);
    assert_eq!(layout.bar_height, 5);
    assert_eq!(layout.bar_x, (1280 - 150) / 2);
    assert_eq!(layout.bar_y, 541 - 2);
}

#[test]
fn layout_scales_proportionally_for_other_resolutions() {
    let hi = compute_layout(2560, 1664);
    assert_eq!(hi.mark_size, 100);
    assert_eq!(hi.bar_width, 300);
    assert_eq!(hi.bar_height, 10);
    assert_eq!(hi.bar_y, 1082 - 5);

    let tiny = compute_layout(320, 240);
    assert!(tiny.mark_x >= 0 && tiny.mark_y >= 0);
    assert!(tiny.bar_x >= 0 && tiny.bar_y >= 0);
    assert!(tiny.bar_x + tiny.bar_width as i32 <= 320);
    assert!(tiny.bar_y + tiny.bar_height as i32 <= 240);
}

#[test]
fn renders_black_background_mark_and_progress_bar() {
    let info = FramebufferInfo {
        width: 1280,
        height: 832,
        stride: 1280,
        format: PixelFormat::Bgrx32,
    };
    let mut fb = vec![0x00ff_00ffu32; (info.stride * info.height) as usize];
    let layout = render_boot_splash(&mut fb, info, 0.1).unwrap();

    // Corners must be pure black.
    assert_eq!(fb[0], 0);
    assert_eq!(fb[1279], 0);
    assert_eq!(fb[(831 * 1280) as usize], 0);

    // Top-left quadrant center of the mark should be solid white.
    let tl_x = layout.mark_x as usize + 11;
    let tl_y = layout.mark_y as usize + 11;
    assert_eq!(fb[tl_y * 1280 + tl_x], 0x00ff_ffff);

    // Top-right circle center should be white.
    let tr_x = layout.mark_x as usize + 39;
    let tr_y = layout.mark_y as usize + 11;
    assert_eq!(fb[tr_y * 1280 + tr_x], 0x00ff_ffff);

    // Progress bar start (10% fill) should be white.
    let bar_mid_y = layout.bar_y as usize + (layout.bar_height as usize / 2);
    let fill_px = fb[bar_mid_y * 1280 + layout.bar_x as usize + 4];
    assert_eq!(fill_px, 0x00ff_ffff);

    // Progress bar far right (unfilled track) should be muted grey (#6C6C6C @ 0x66 over #000000 ≈ 0x2B).
    let track_px = fb[bar_mid_y * 1280 + layout.bar_x as usize + layout.bar_width as usize - 10];
    let r = (track_px >> 16) & 0xff;
    let g = (track_px >> 8) & 0xff;
    let b = track_px & 0xff;
    assert_eq!(r, g);
    assert_eq!(g, b);
    assert!((40..=48).contains(&r), "unexpected track shade: {r}");
}

#[test]
fn respects_stride_and_rejects_invalid_buffers() {
    let info = FramebufferInfo {
        width: 640,
        height: 480,
        stride: 700,
        format: PixelFormat::Rgbx32,
    };
    let sentinel = 0x1122_3344u32;
    let mut fb = vec![sentinel; (info.stride * info.height) as usize];
    render_boot_splash(&mut fb, info, 1.0).unwrap();
    // Padding pixels past width must stay untouched.
    assert_eq!(fb[640], sentinel);
    assert_eq!(fb[699], sentinel);
    assert_eq!(fb[0], 0);

    // Invalid inputs return errors without panicking.
    assert_eq!(
        render_boot_splash(&mut fb, FramebufferInfo { width: 0, ..info }, 0.5),
        Err(SplashError::ZeroDimension)
    );
    assert_eq!(
        render_boot_splash(&mut fb, FramebufferInfo { stride: 100, ..info }, 0.5),
        Err(SplashError::InvalidStride)
    );
    let mut small = vec![0u32; 16];
    assert_eq!(
        render_boot_splash(&mut small, info, 0.5),
        Err(SplashError::BufferTooSmall)
    );
}
