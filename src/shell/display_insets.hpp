// SPDX-License-Identifier: MIT
// Display notch / safe-area inset detection for finn-shell.
// Pure C++20 header with zero Qt dependency so host unit tests can exercise it.

#ifndef FINN_SHELL_DISPLAY_INSETS_HPP
#define FINN_SHELL_DISPLAY_INSETS_HPP

#include "common/paths.hpp"
#include "system/apple_silicon_profile.hpp"

#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <optional>
#include <sstream>
#include <string>
#include <string_view>

namespace finn::shell {

struct DisplayInsets {
    bool has_notch = false;
    int notch_height_px = 0;        // physical pixels
    int notch_width_px = 0;         // physical pixels
    double device_pixel_ratio = 1.0;
    int left_margin = 0;   // logical clearance for the top display corners
    int right_margin = 0;

    int logical_top_inset() const {
        return has_notch
                   ? std::max(0, static_cast<int>(std::lround(
                                     notch_height_px / std::max(1.0, device_pixel_ratio))))
                   : 0;
    }

    int logical_notch_width() const {
        return has_notch
                   ? std::max(0, static_cast<int>(std::lround(
                                     notch_width_px / std::max(1.0, device_pixel_ratio))))
                   : 0;
    }
};

namespace detail {

inline constexpr int kDefaultAirNotchHeightPx = 64;
inline constexpr int kDefaultNotchWidthPx = 360;

inline std::string_view trim_ws(std::string_view sv) {
    while (!sv.empty() && std::isspace(static_cast<unsigned char>(sv.front()))) {
        sv.remove_prefix(1);
    }
    while (!sv.empty() && std::isspace(static_cast<unsigned char>(sv.back()))) {
        sv.remove_suffix(1);
    }
    return sv;
}

inline std::string_view strip_quotes(std::string_view sv) {
    sv = trim_ws(sv);
    if (sv.size() >= 2 &&
        ((sv.front() == '"' && sv.back() == '"') ||
         (sv.front() == '\'' && sv.back() == '\''))) {
        sv.remove_prefix(1);
        sv.remove_suffix(1);
    }
    return trim_ws(sv);
}

inline bool parse_nonneg_int(std::string_view sv, int& out) {
    sv = strip_quotes(sv);
    if (sv.empty()) return false;
    long val = 0;
    for (char c : sv) {
        if (c < '0' || c > '9') return false;
        val = val * 10 + (c - '0');
        if (val > 100000) return false;
    }
    out = static_cast<int>(val);
    return true;
}

inline bool parse_bool_flag(std::string_view sv, bool& out) {
    sv = strip_quotes(sv);
    if (sv == "1" || sv == "true" || sv == "TRUE" || sv == "yes" || sv == "YES") {
        out = true;
        return true;
    }
    if (sv == "0" || sv == "false" || sv == "FALSE" || sv == "no" || sv == "NO") {
        out = false;
        return true;
    }
    return false;
}

inline std::string read_file_bytes(const std::filesystem::path& path) {
    std::ifstream in(path, std::ios::in | std::ios::binary);
    if (!in.is_open()) return {};
    std::ostringstream ss;
    ss << in.rdbuf();
    return ss.str();
}

}  // namespace detail

inline DisplayInsets detect_display_insets_from_env_and_dt(std::string_view dt_compatible,
                                                           std::string_view hw_conf_contents,
                                                           const char* env_notch_h,
                                                           const char* env_notch_w,
                                                           double dpr = 2.0) {
    const double safe_dpr = dpr > 0.0 ? dpr : 1.0;

    // Priority 1: Explicit environment variables FINN_NOTCH_HEIGHT_PX / FINN_NOTCH_WIDTH_PX.
    if (env_notch_h && *env_notch_h != '\0') {
        int h = 0;
        if (detail::parse_nonneg_int(env_notch_h, h) && h > 0) {
            int w = 0;
            if (!(env_notch_w && detail::parse_nonneg_int(env_notch_w, w) && w > 0)) {
                w = detail::kDefaultNotchWidthPx;
            }
            return DisplayInsets{true, h, w, safe_dpr};
        }
    }

    // Priority 2: Hardware config (/etc/finn/hardware/apple-silicon.conf or
    // /run/finn/hardware-display.env).
    if (!hw_conf_contents.empty()) {
        bool has_notch_flag_seen = false;
        bool has_notch_flag = false;
        int conf_h = 0;
        int conf_w = 0;

        std::size_t pos = 0;
        while (pos < hw_conf_contents.size()) {
            std::size_t end = hw_conf_contents.find('\n', pos);
            if (end == std::string_view::npos) end = hw_conf_contents.size();
            std::string_view line = detail::trim_ws(hw_conf_contents.substr(pos, end - pos));
            pos = end + 1;

            if (line.empty() || line.front() == '#') continue;
            if (line.starts_with("export ")) {
                line = detail::trim_ws(line.substr(7));
            }
            const std::size_t eq = line.find('=');
            if (eq == std::string_view::npos) continue;
            const std::string_view key = detail::trim_ws(line.substr(0, eq));
            const std::string_view val = line.substr(eq + 1);

            if (key == "FINN_HAS_NOTCH") {
                bool parsed = false;
                if (detail::parse_bool_flag(val, parsed)) {
                    has_notch_flag_seen = true;
                    has_notch_flag = parsed;
                }
            } else if (key == "FINN_NOTCH_HEIGHT_PX") {
                int parsed = 0;
                if (detail::parse_nonneg_int(val, parsed)) {
                    conf_h = parsed;
                }
            } else if (key == "FINN_NOTCH_WIDTH_PX") {
                int parsed = 0;
                if (detail::parse_nonneg_int(val, parsed)) {
                    conf_w = parsed;
                }
            }
        }

        if (has_notch_flag_seen && !has_notch_flag) {
            return DisplayInsets{false, 0, 0, safe_dpr};
        }
        if (has_notch_flag || conf_h > 0) {
            const int h = conf_h > 0 ? conf_h : detail::kDefaultAirNotchHeightPx;
            const int w = conf_w > 0 ? conf_w : detail::kDefaultNotchWidthPx;
            return DisplayInsets{true, h, w, safe_dpr};
        }
    }

    // Use the same board and suffix resolution as the runtime setup.
    const auto profile = finn::hw::classify_apple_silicon_compatible(dt_compatible);
    if (profile.has_notch) {
        return DisplayInsets{true, profile.notch_height_px, detail::kDefaultNotchWidthPx, safe_dpr};
    }
    return DisplayInsets{false, 0, 0, safe_dpr};
}

// Aurora sysfs-class-drm-apple-cutout. Coordinates describe the full panel,
// including any rows the current display timing already omits.
inline std::optional<DisplayInsets> panel_insets(const std::string& geometry, double dpr,
                                                 int logical_width = 0, int logical_height = 0) {
    int width = -1, height = -1, offset = -1, rows = -1, left = 0, right = 0;
    int x = 0, y = 0, w = 0, h = 0, join_left = 0, join_right = 0;
    std::istringstream source(geometry);
    for (std::string line; std::getline(source, line);) {
        std::istringstream parts(line);
        std::string key;
        parts >> key;
        if (key == "panel_width") parts >> width;
        else if (key == "panel_height") parts >> height;
        else if (key == "scanout_offset_y") parts >> offset;
        else if (key == "notch_rows") parts >> rows;
        else if (key == "safe_area_top_insets") parts >> left >> right;
        else if (key == "cutout") {
            int top_radius, bottom_radius;
            parts >> x >> y >> w >> h >> top_radius >> bottom_radius >> join_left >> join_right;
        } else continue;
        if (!parts) return std::nullopt;
    }
    if (width < 640 || height < 480 || width > 32768 || height > 32768 ||
        rows < 0 || rows >= height / 3 || (offset != 0 && offset != rows) ||
        left < 0 || right < 0 || left > width / 4 || right > width / 4 ||
        w < 0 || w > width / 2 || h < 0 || h > height / 3 || (w == 0) != (h == 0) ||
        x < 0 || x > width - w || y < 0 || y > height / 3 - h ||
        join_left < 0 || join_left > x || join_right < 0 || join_right > width - x - w)
        return std::nullopt;

    const double scale = dpr > 0.0 ? dpr : 1.0;
    const double sx = logical_width >= 640 ? double(logical_width) / width : 1.0 / scale;
    const double sy = logical_height >= 400 ? double(logical_height) / (height - offset) : 1.0 / scale;
    const int top = std::max(rows, y + h) - offset;
    // The menu bar reserves a centered band. Include both curved joins and
    // cover a camera pill even on a panel with no reserved notch rows.
    const int gap = w ? std::max(width - 2 * (x - join_left), 2 * (x + w + join_right) - width)
                      : detail::kDefaultNotchWidthPx;
    if (w && gap > width / 2) return std::nullopt;
    return DisplayInsets{top > 0, int(std::ceil(top * sy * scale)),
                         top > 0 ? int(std::ceil(gap * sx * scale)) : 0, scale,
                         int(std::ceil(left * sx)), int(std::ceil(right * sx))};
}

inline DisplayInsets active_panel_insets(const std::filesystem::path& drm, DisplayInsets fallback,
                                         int logical_width = 0, int logical_height = 0) {
    namespace fs = std::filesystem;
    std::error_code ec;
    bool external = false;
    for (fs::directory_iterator it(drm, ec), end; !ec && it != end; it.increment(ec)) {
        const auto path = it->path();
        const auto name = path.filename().string();
        if (!name.starts_with("card") || name.find('-') == std::string::npos) continue;
        if (detail::trim_ws(detail::read_file_bytes(path / "status")) != "connected" ||
            detail::trim_ws(detail::read_file_bytes(path / "enabled")) != "enabled") continue;
        if (name.find("-eDP-") == std::string::npos) {
            external |= name.find("-HDMI-") != std::string::npos || name.find("-DP-") != std::string::npos;
            continue;
        }
        auto live = panel_insets(detail::read_file_bytes(path / "panel_geometry"),
                                 fallback.device_pixel_ratio, logical_width, logical_height);
        if (live) return *live;
        if (detail::trim_ws(detail::read_file_bytes(path / "notch")) == "hidden")
            return DisplayInsets{false, 0, 0, fallback.device_pixel_ratio};
        return fallback;
    }
    return external ? DisplayInsets{false, 0, 0, fallback.device_pixel_ratio} : fallback;
}

inline DisplayInsets detect_live_display_insets(double dpr = 1.0, int logical_width = 0,
                                                int logical_height = 0) {
    // Load static hardware config first, then runtime display env so runtime
    // overrides static when both exist.
    std::string combined_conf = detail::read_file_bytes("/etc/finn/hardware/apple-silicon.conf");
    const std::string runtime_env = detail::read_file_bytes("/run/finn/hardware-display.env");
    if (!runtime_env.empty()) {
        if (!combined_conf.empty() && combined_conf.back() != '\n') {
            combined_conf.push_back('\n');
        }
        combined_conf += runtime_env;
    }

    const std::string dt_compatible = detail::read_file_bytes(finn::kDeviceTreeCompatible);
    const char* env_h = std::getenv("FINN_NOTCH_HEIGHT_PX");
    const char* env_w = std::getenv("FINN_NOTCH_WIDTH_PX");

    const auto fallback = detect_display_insets_from_env_and_dt(dt_compatible, combined_conf, env_h, env_w, dpr);
    if ((env_h && *env_h) || (!dt_compatible.starts_with("apple,") && combined_conf.empty())) return fallback;
    return active_panel_insets(finn::kDrmClassPath, fallback, logical_width, logical_height);
}

}  // namespace finn::shell

#endif  // FINN_SHELL_DISPLAY_INSETS_HPP
