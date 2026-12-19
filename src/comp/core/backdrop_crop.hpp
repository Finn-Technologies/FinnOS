// The backdrop sample's geometry, kept pure so it can be tested without a
// display.
//
// Frosted glass samples the scene at quarter resolution and draws the result
// back over itself at four screen pixels per sampled pixel. Two things have to
// line up for the frost to show the pixels it is covering:
//
//  * the crop is taken from whole sampled pixels, because QPainter snaps a 1:1
//    image blit to an integer position;
//  * the sub-pixel remainder between that grid and the surface's own position
//    is applied when the sample is scaled back up, where the transform is a
//    scale and QPainter is sub-pixel accurate.
//
// Doing neither left the scene behind the glass up to three pixels to the
// right of the content it covered.

#ifndef FINN_COMP_CORE_BACKDROP_CROP_HPP
#define FINN_COMP_CORE_BACKDROP_CROP_HPP

#include <algorithm>
#include <cmath>

namespace finn::comp {

// Sampled pixels per screen pixel, and the blur context kept on each side of
// the crop so the box blur has real neighbours at the surface's edges.
inline constexpr double kBackdropScale = 0.25;
// Three quarter-res box passes of radius 4 reach 3 * 4 = 12 sampled pixels on
// each side; keeping that full margin prevents border clamping from darkening
// or flattening frosted glass edges.
inline constexpr int kBackdropMarginPx = 12;

struct BackdropCrop {
    // Sampled-pixel index of the crop origin: the whole sampled pixel at or
    // before the surface's screen position.
    int origin_x = 0;
    int origin_y = 0;
    // Screen offset between that grid origin and the surface's own position,
    // in [0, 4). Applied by the item when it draws the sample back.
    double residual_x = 0.0;
    double residual_y = 0.0;
    // Returned image, in sampled pixels.
    int width = 0;
    int height = 0;
    // Pre-blur canvas: the image plus the margin on both sides.
    int canvas_width = 0;
    int canvas_height = 0;
};

inline BackdropCrop backdrop_crop(const double x, const double y,
                                  const double w, const double h) {
    BackdropCrop c;
    c.origin_x = static_cast<int>(std::floor(x * kBackdropScale));
    c.origin_y = static_cast<int>(std::floor(y * kBackdropScale));
    c.residual_x = x - static_cast<double>(c.origin_x) / kBackdropScale;
    c.residual_y = y - static_cast<double>(c.origin_y) / kBackdropScale;
    // Cover the surface from the grid origin, offset included.
    c.width = std::max(2, static_cast<int>(std::ceil((w + c.residual_x) * kBackdropScale)));
    c.height = std::max(2, static_cast<int>(std::ceil((h + c.residual_y) * kBackdropScale)));
    c.canvas_width = c.width + 2 * kBackdropMarginPx;
    c.canvas_height = c.height + 2 * kBackdropMarginPx;
    return c;
}

// Screen extent of a sampled image with this many pixels. The image is drawn
// back at exactly one sampled pixel per kBackdropScale, never stretched to the
// surface's size: a stretched copy drifts across any surface whose width is not
// a multiple of four.
inline double backdrop_sample_extent(const int pixels) {
    return static_cast<double>(pixels) / kBackdropScale;
}

}  // namespace finn::comp

#endif  // FINN_COMP_CORE_BACKDROP_CROP_HPP
