#pragma once

#include <algorithm>
#include <array>
#include <cstddef>

namespace finn::comp {

inline constexpr std::array<double, 6> kScreenZoomLevels{1.0, 1.25, 1.5, 2.0, 3.0, 4.0};

inline constexpr double screen_zoom_offset(double extent, double pointer, double scale) {
    return (1.0 - scale) * std::clamp(pointer, 0.0, extent);
}

inline constexpr double screen_zoom_scene_coordinate(double position, double offset, double scale) {
    return (position - offset) / scale;
}

}  // namespace finn::comp
