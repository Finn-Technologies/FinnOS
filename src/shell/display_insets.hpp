// SPDX-License-Identifier: MIT
// Display notch / safe-area inset detection for finn-shell.
// Pure C++20 header with zero Qt dependency so host unit tests can exercise it.

#ifndef FINN_SHELL_DISPLAY_INSETS_HPP
#define FINN_SHELL_DISPLAY_INSETS_HPP

#include <algorithm>
#include <array>
#include <cctype>
#include <cmath>
#include <cstdlib>
#include <fstream>
#include <sstream>
#include <string>
#include <string_view>

namespace finn::shell {

struct DisplayInsets {
    bool has_notch = false;
    int notch_height_px = 0;        // physical pixels
    int notch_width_px = 0;         // physical pixels
    double device_pixel_ratio = 1.0;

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
inline constexpr int kDefaultProNotchHeightPx = 74;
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

struct NotchedModelSpec {
    std::string_view compatible;
    int height_px;
    int width_px;
};

// Known notched Apple Silicon MacBook Device Tree compatibles.
// Non-notched models (e.g. apple,j313 M1 Air, apple,j700) are intentionally omitted.
inline constexpr std::array<NotchedModelSpec, 15> kNotchedAppleCompatibles = {{
    // MacBook Air 13" / 15" (M2, M3, M4)
    {"apple,j413", kDefaultAirNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j415", kDefaultAirNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j613", kDefaultAirNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j615", kDefaultAirNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j713", kDefaultAirNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j715", kDefaultAirNotchHeightPx, kDefaultNotchWidthPx},
    // MacBook Pro 14" / 16" (M1, M2, M3, M4)
    {"apple,j314", kDefaultProNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j316", kDefaultProNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j414", kDefaultProNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j416", kDefaultProNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j514", kDefaultProNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j516", kDefaultProNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j604", kDefaultProNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j614", kDefaultProNotchHeightPx, kDefaultNotchWidthPx},
    {"apple,j616", kDefaultProNotchHeightPx, kDefaultNotchWidthPx},
}};

inline bool matches_notched_compatible(std::string_view token, const NotchedModelSpec& spec) {
    if (token == spec.compatible) return true;
    // Some Device Trees use a trailing Pro/Max silicon suffix (e.g. apple,j314s / apple,j314c).
    if (token.size() == spec.compatible.size() + 1 &&
        token.starts_with(spec.compatible) &&
        (token.back() == 's' || token.back() == 'c')) {
        return true;
    }
    return false;
}

inline std::string read_file_bytes(const char* path) {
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

    // Priority 3: Known notched Apple Silicon Device Tree compatibles.
    // /proc/device-tree/compatible is NUL-delimited; also accept newline/space separation.
    if (!dt_compatible.empty()) {
        std::size_t pos = 0;
        while (pos < dt_compatible.size()) {
            while (pos < dt_compatible.size() &&
                   (dt_compatible[pos] == '\0' ||
                    std::isspace(static_cast<unsigned char>(dt_compatible[pos])))) {
                ++pos;
            }
            if (pos >= dt_compatible.size()) break;
            std::size_t end = pos;
            while (end < dt_compatible.size() &&
                   dt_compatible[end] != '\0' &&
                   !std::isspace(static_cast<unsigned char>(dt_compatible[end]))) {
                ++end;
            }
            const std::string_view token = dt_compatible.substr(pos, end - pos);
            pos = end;

            for (const auto& spec : detail::kNotchedAppleCompatibles) {
                if (detail::matches_notched_compatible(token, spec)) {
                    return DisplayInsets{true, spec.height_px, spec.width_px, safe_dpr};
                }
            }
        }
    }

    return DisplayInsets{false, 0, 0, safe_dpr};
}

inline DisplayInsets detect_live_display_insets(double dpr = 1.0) {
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

    const std::string dt_compatible = detail::read_file_bytes("/proc/device-tree/compatible");
    const char* env_h = std::getenv("FINN_NOTCH_HEIGHT_PX");
    const char* env_w = std::getenv("FINN_NOTCH_WIDTH_PX");

    return detect_display_insets_from_env_and_dt(dt_compatible, combined_conf, env_h, env_w, dpr);
}

}  // namespace finn::shell

#endif  // FINN_SHELL_DISPLAY_INSETS_HPP
