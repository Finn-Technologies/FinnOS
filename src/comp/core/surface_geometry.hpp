#pragma once

#include <algorithm>
#include <cmath>
#include <limits>

namespace finn::comp {

// Clients can reuse a larger allocation and change just wp_viewport.source
// on resize. Qt exposes that rectangle *after* applying wl_buffer scale.
struct SurfaceAxis {
    int buffer;
    double source;
    int destination;
    int scale;

    int visible_pixels() const {
        return source > 0 && buffer > 0
            ? static_cast<int>(std::clamp(std::round(source * scale), 1.0, double(buffer)))
            : buffer;
    }

    int extent() const {
        const int limit = std::numeric_limits<int>::max();
        if (destination <= 0) return visible_pixels();
        return std::max(destination > limit / scale ? limit : destination * scale, visible_pixels());
    }

    // A viewport destination and XDG window geometry are logical units.
    // Backing pixels determine sharpness only, even without fractional-scale.
    int output_extent(int offset, int span, double zoom) const {
        const int logical = offset >= 0 && span > 16 && span <= destination &&
                            offset <= destination - span ? span : destination;
        return static_cast<int>(std::clamp(std::round(logical * zoom), 1.,
                                            double(std::numeric_limits<int>::max())));
    }

    int window_extent(int offset, int span) const {
        // XDG excludes client-side shadows. Preserve viewport scaling when
        // converting that logical rectangle to compositor pixels.
        if (offset < 0 || span <= 16 || span > destination || offset > destination - span)
            return extent();
        return std::max(1, static_cast<int>(std::round(double(span) * extent() / destination)));
    }

    double configure_scale(bool cropped, double preferred = 0) const {
        if (scale > 1 || destination <= 0) return scale;
        const double ratio = double(visible_pixels()) / destination;
        if (ratio <= 1) return 1;
        // A client following wp_fractional_scale still uses logical
        // coordinates at 200% and 300%. Only preserve the workaround for
        // clients forcing their own integer zoom on a full size buffer.
        if (!cropped && std::abs(ratio - std::round(ratio)) < 0.01 &&
            std::abs(ratio - preferred) >= 0.01) return 1;
        return ratio;
    }
};

// xdg_surface.window_geometry is already in surface-local coordinates.
// This is the inverse of the scene's offset and scale, including CSD insets.
inline double surface_coordinate(double pixel, int extent, int origin, int size) {
    return extent > 0 && size > 0 ? origin + pixel * size / extent : pixel;
}

// XDG configures the popup in its parent's local coordinates. Restrict the
// position against the output in those units before transforming the scene.
struct PopupPlacement {
    int position;
    int size;
};

inline PopupPlacement place_popup_axis(double origin, double scale, int output, int span,
                                        int desired, int length, int anchor, int anchor_size,
                                        bool flip, bool slide, bool resize) {
    if (!(scale > 0) || !std::isfinite(scale) || !std::isfinite(origin) || span <= 0 || length <= 0)
        return {desired, length};
    const double low = std::ceil((output - origin) / scale);
    const double high = std::floor((double(output) + span - origin) / scale);
    double at = desired;
    double size = length;
    auto fits = [&](double x) { return x >= low && x + size <= high; };
    if (!fits(at) && flip) {
        const double other = 2.0 * anchor + anchor_size - at - size;
        if (fits(other)) at = other;
    }
    if (!fits(at) && slide) at = std::clamp(at, low, std::max(low, high - size));
    if (!fits(at) && resize && high > low) {
        const double end = std::min(at + size, high);
        at = std::clamp(at, low, high - 1);
        size = std::max(1., end - at);
    }
    return {static_cast<int>(std::clamp(at, double(std::numeric_limits<int>::min()),
                                       double(std::numeric_limits<int>::max()))),
            static_cast<int>(size)};
}

}  // namespace finn::comp
