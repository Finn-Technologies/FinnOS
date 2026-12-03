// Pure C++20 surface alpha analysis for finn-comp behind-window backdrop blur.
//
// Determines directly from a committed client buffer:
//   1. Whether the window actually has translucent interior pixels (opaque apps
//      never get a behind-window blur that could bleed around corners or CSD shadows).
//   2. Any outer transparent CSD shadow margin (inset_l/r/t/b).
//   3. The exact physical corner radius in buffer pixels so the frosted backdrop
//      clips flush with the window's rounded corners at any DPI (1x, 2x, 3x).
//
// Zero Qt dependencies and zero app IDs; unit-tested under ASan/UBSan.

#ifndef FINN_COMP_CORE_BACKDROP_ANALYSIS_HPP
#define FINN_COMP_CORE_BACKDROP_ANALYSIS_HPP

#include <algorithm>
#include <cmath>
#include <cstdint>

namespace finn::comp {

struct SurfaceBackdropMetrics {
    bool analyzed = false;
    bool wants_blur = false;
    int inset_left = 0;
    int inset_right = 0;
    int inset_top = 0;
    int inset_bottom = 0;
    double corner_radius = 0.0;
};

template <typename AlphaAtFn>
SurfaceBackdropMetrics analyze_surface_backdrop(int w, int h,
                                                AlphaAtFn&& alpha_at) noexcept {
    SurfaceBackdropMetrics out;
    if (w < 32 || h < 32) return out;
    out.analyzed = true;

    // Threshold separating real window chrome/glass (alpha >= 80) from
    // soft transparent CSD drop shadows (alpha <= ~50).
    constexpr std::uint8_t kFrameAlpha = 80;
    const int max_inset_x = std::min(w / 4, 96);
    const int max_inset_y = std::min(h / 4, 96);
    const int mid_x = w / 2;
    const int mid_y = h / 2;

    int il = 0;
    while (il < max_inset_x && alpha_at(il, mid_y) < kFrameAlpha) ++il;
    int ir = 0;
    while (ir < max_inset_x && alpha_at(w - 1 - ir, mid_y) < kFrameAlpha) ++ir;
    int it = 0;
    while (it < max_inset_y && alpha_at(mid_x, it) < kFrameAlpha) ++it;
    int ib = 0;
    while (ib < max_inset_y && alpha_at(mid_x, h - 1 - ib) < kFrameAlpha) ++ib;

    out.inset_left = il;
    out.inset_right = ir;
    out.inset_top = it;
    out.inset_bottom = ib;

    const int cw = w - il - ir;
    const int ch = h - it - ib;
    if (cw < 32 || ch < 32) return out;

    // Sample a 7x5 interior grid (inset from edges so rounded corners are skipped)
    // to detect genuine translucent glass (like FinnOS sidebars or translucent terminals).
    const int pad_x = std::min(cw / 6, 36);
    const int pad_y = std::min(ch / 6, 36);
    const int x0 = il + pad_x;
    const int x1 = w - ir - 1 - pad_x;
    const int y0 = it + pad_y;
    const int y1 = h - ib - 1 - pad_y;

    bool has_translucent = false;
    for (int gy = 0; gy < 5 && !has_translucent; ++gy) {
        const int py = (y1 > y0) ? (y0 + (y1 - y0) * gy / 4) : mid_y;
        for (int gx = 0; gx < 7; ++gx) {
            const int px = (x1 > x0) ? (x0 + (x1 - x0) * gx / 6) : mid_x;
            const std::uint8_t a = alpha_at(px, py);
            if (a >= 16 && a <= 245) {
                has_translucent = true;
                break;
            }
        }
    }
    out.wants_blur = has_translucent;
    if (!has_translucent) return out;

    // Measure exact physical corner radius from top-left and top-right arcs.
    // On a rounded corner of radius R, at vertical offset b = dy from the top
    // edge, horizontal offset a = dx satisfies (R - a)^2 + (R - b)^2 = R^2,
    // which solves to R = a + b + sqrt(2 * a * b).
    const int max_r = std::min({cw / 4, ch / 4, 64});
    auto estimate_corner_r = [&](bool right_side) -> double {
        double best_r = 0.0;
        for (int dy : {1, 2, 3}) {
            const int py = it + dy;
            if (py >= h - ib) break;
            int dx = 0;
            while (dx < max_r) {
                const int px = right_side ? (w - 1 - ir - dx) : (il + dx);
                if (alpha_at(px, py) >= kFrameAlpha) break;
                ++dx;
            }
            if (dx == 0) continue;
            const double a = static_cast<double>(dx);
            const double b = static_cast<double>(dy) + 0.5;
            const double r = a + b + std::sqrt(2.0 * a * b);
            if (r > best_r) best_r = r;
        }
        return best_r;
    };

    const double rl = estimate_corner_r(false);
    const double rr = estimate_corner_r(true);
    const double r = std::max(rl, rr);
    // Add 1 px safety margin so the backdrop never pokes out of squircle corners.
    out.corner_radius = (r > 1.5) ? std::min(static_cast<double>(max_r), r + 1.0) : 0.0;
    return out;
}

}  // namespace finn::comp

#endif  // FINN_COMP_CORE_BACKDROP_ANALYSIS_HPP
