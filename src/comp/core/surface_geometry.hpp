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

    double configure_scale(bool cropped) const {
        if (scale > 1 || destination <= 0) return scale;
        const double ratio = double(visible_pixels()) / destination;
        // Clients forcing an integer scale on a full size, scale-1 buffer
        // divide configure sizes themselves. Preserve that convention.
        if (ratio <= 1 || (!cropped && std::abs(ratio - std::round(ratio)) < 0.01)) return 1;
        return ratio;
    }
};

// xdg_surface.window_geometry is already in surface-local coordinates.
// This is the inverse of the scene's offset and scale, including CSD insets.
inline double surface_coordinate(double pixel, int extent, int origin, int size) {
    return extent > 0 && size > 0 ? origin + pixel * size / extent : pixel;
}

}  // namespace finn::comp
