// Pure C++20 (zero-Qt) install progress, download speed, and ETA parsers
// shared between StoreController and headless ASan/UBSan unit tests.

#ifndef FINN_STORE_INSTALL_TELEMETRY_HPP
#define FINN_STORE_INSTALL_TELEMETRY_HPP

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <regex>
#include <string>
#include <string_view>

namespace finn::store {

struct FlatpakProgressSample {
    bool matched = false;
    int step = 0;
    int total = 0;
    int percent = -1;
    std::string speed;
    std::string eta;
};

struct Aria2ProgressSample {
    bool matched = false;
    bool has_percent = false;
    int percent = 0;
    std::string speed;
    std::string eta;
};

inline std::string strip_ansi_and_nbsp(std::string_view input) {
    std::string out;
    out.reserve(input.size());
    for (std::size_t i = 0; i < input.size(); ++i) {
        const unsigned char c = static_cast<unsigned char>(input[i]);
        // Strip ANSI CSI sequences (\x1b[...<final byte in 0x40..0x7E>).
        if (c == 0x1B && i + 1 < input.size() && input[i + 1] == '[') {
            i += 2;
            while (i < input.size()) {
                const unsigned char b = static_cast<unsigned char>(input[i]);
                if (b >= 0x40 && b <= 0x7E) break;
                ++i;
            }
            continue;
        }
        // Strip ANSI OSC sequences (\x1b]... terminated by BEL \x07 or ST \x1b\\),
        // e.g. Flatpak 1.18's terminal progress OSC 9;4;1;<pct>.
        if (c == 0x1B && i + 1 < input.size() && input[i + 1] == ']') {
            i += 2;
            while (i < input.size()) {
                if (input[i] == '\x07') break;
                if (input[i] == '\x1B' && i + 1 < input.size() && input[i + 1] == '\\') {
                    ++i;
                    break;
                }
                ++i;
            }
            continue;
        }
        // Normalize UTF-8 non-breaking space (U+00A0: 0xC2 0xA0) emitted by
        // GLib's g_format_size() to a regular ASCII space.
        if (c == 0xC2 && i + 1 < input.size() &&
            static_cast<unsigned char>(input[i + 1]) == 0xA0) {
            out.push_back(' ');
            ++i;
            continue;
        }
        out.push_back(static_cast<char>(c));
    }
    return out;
}

inline std::string format_speed_bps(double bps) {
    if (!(bps > 0.0) || !std::isfinite(bps)) return {};
    char buf[64];
    if (bps >= 1024.0 * 1024.0 * 1024.0) {
        std::snprintf(buf, sizeof(buf), "%.2f GB/s", bps / (1024.0 * 1024.0 * 1024.0));
        return buf;
    }
    if (bps >= 1024.0 * 1024.0) {
        std::snprintf(buf, sizeof(buf), "%.1f MB/s", bps / (1024.0 * 1024.0));
        return buf;
    }
    if (bps >= 1024.0) {
        std::snprintf(buf, sizeof(buf), "%.0f KB/s", bps / 1024.0);
        return buf;
    }
    std::snprintf(buf, sizeof(buf), "%ld B/s", std::lround(bps));
    return buf;
}

inline std::string format_eta_seconds(int total_seconds) {
    if (total_seconds < 0) return {};
    if (total_seconds == 0) return "< 1s";
    if (total_seconds < 60) {
        return std::to_string(total_seconds) + "s";
    }
    if (total_seconds < 3600) {
        const int mins = total_seconds / 60;
        const int secs = total_seconds % 60;
        if (secs == 0) return std::to_string(mins) + "m";
        return std::to_string(mins) + "m " + std::to_string(secs) + "s";
    }
    const int hours = total_seconds / 3600;
    const int mins = (total_seconds % 3600) / 60;
    if (mins == 0) return std::to_string(hours) + "h";
    return std::to_string(hours) + "h " + std::to_string(mins) + "m";
}

inline int compute_eta_seconds(std::int64_t received, std::int64_t total,
                               double elapsed_seconds) {
    if (received <= 0 || total <= 0 || received >= total || elapsed_seconds <= 0.1) {
        return -1;
    }
    const double bps = static_cast<double>(received) / elapsed_seconds;
    if (!(bps > 0.0) || !std::isfinite(bps)) return -1;
    const double remaining = static_cast<double>(total - received) / bps;
    if (!std::isfinite(remaining) || remaining < 0.0) return -1;
    return static_cast<int>(std::llround(remaining));
}

inline std::string normalize_speed_token(std::string_view raw_num, std::string_view raw_unit) {
    std::string unit(raw_unit);
    if (unit == "bytes" || unit == "B") unit = "B";
    else if (unit == "kB" || unit == "KB" || unit == "KiB" || unit == "Ki") unit = "KB";
    else if (unit == "MB" || unit == "MiB" || unit == "Mi") unit = "MB";
    else if (unit == "GB" || unit == "GiB" || unit == "Gi") unit = "GB";
    else if (unit == "TB" || unit == "TiB" || unit == "Ti") unit = "TB";
    return std::string(raw_num) + " " + unit + "/s";
}

inline std::string parse_colon_eta(std::string_view text) {
    // Matches HH:MM:SS or MM:SS at a token boundary.
    static const std::regex eta_re(
        R"((?:^|[\s|])(?:(\d{1,2}):)?(\d{2}):(\d{2})(?:$|[\s\r\n]))");
    std::string s(text);
    std::smatch m;
    std::string last;
    auto begin = s.cbegin();
    while (std::regex_search(begin, s.cend(), m, eta_re)) {
        const int hours = m[1].matched ? std::stoi(m[1].str()) : 0;
        const int mins = std::stoi(m[2].str());
        const int secs = std::stoi(m[3].str());
        if (mins < 60 && secs < 60) {
            const int total = hours * 3600 + mins * 60 + secs;
            if (total > 0) last = format_eta_seconds(total);
        }
        begin = m.suffix().first;
    }
    return last;
}

inline std::string parse_aria2_eta(std::string_view raw) {
    // aria2c formats ETA as e.g. "6s", "1m12s", "2h5m", "1h2m3s".
    static const std::regex part_re(R"((\d+)([hms]))");
    std::string s(raw);
    std::smatch m;
    int total = 0;
    bool any = false;
    auto begin = s.cbegin();
    while (std::regex_search(begin, s.cend(), m, part_re)) {
        const int val = std::stoi(m[1].str());
        const char unit = m[2].str()[0];
        if (unit == 'h') total += val * 3600;
        else if (unit == 'm') total += val * 60;
        else if (unit == 's') total += val;
        any = true;
        begin = m.suffix().first;
    }
    return any ? format_eta_seconds(total) : std::string{};
}

inline FlatpakProgressSample parse_flatpak_progress(std::string_view output_tail) {
    FlatpakProgressSample result;
    const std::string clean = strip_ansi_and_nbsp(output_tail);

    static const std::regex line_re(
        R"((Installing|Updating|Uninstalling)\s+(\d+)/(\d+)[^\r\n%]*?\b(100|[0-9]{1,2})%([^\r\n]*))");
    static const std::regex speed_re(
        R"(([0-9]+(?:\.[0-9]+)?)[\s?]*(bytes|[kKMGTP]i?B|B)/s)");

    std::smatch m;
    std::string last_tail;
    auto begin = clean.cbegin();
    while (std::regex_search(begin, clean.cend(), m, line_re)) {
        const int step = std::stoi(m[2].str());
        const int total = std::stoi(m[3].str());
        const int pct = std::stoi(m[4].str());
        if (step > 0 && step <= total) {
            result.matched = true;
            result.step = step;
            result.total = total;
            result.percent = std::clamp(pct, 0, 100);
            last_tail = m[5].str();
        }
        begin = m.suffix().first;
    }

    if (result.matched && !last_tail.empty()) {
        std::smatch sm;
        if (std::regex_search(last_tail, sm, speed_re)) {
            const double num = std::stod(sm[1].str());
            if (num > 0.0) {
                result.speed = normalize_speed_token(sm[1].str(), sm[2].str());
            }
        }
        result.eta = parse_colon_eta(last_tail);
    }
    return result;
}

// HTTP Range header for resuming a partial download from byte offset
// `existing_bytes`. Empty when there is nothing to resume, so callers
// only ever send a Range the server can honour with a 206.
inline std::string resume_range_header(std::int64_t existing_bytes) {
    if (existing_bytes <= 0) return {};
    return "bytes=" + std::to_string(existing_bytes) + "-";
}

// Exponentially smoothed instantaneous throughput. Download progress
// callbacks arrive in bursts; averaging since the start of the
// transfer understates the current rate after a slow start (and
// overstates it after a stall). EMA with alpha ~0.4 tracks the live
// rate within a few samples while staying stable enough to display.
inline double ema_speed_bps(double previous_bps, double instant_bps, double alpha = 0.4) {
    if (!std::isfinite(instant_bps) || instant_bps < 0.0) return previous_bps;
    if (!(previous_bps > 0.0) || !std::isfinite(previous_bps)) return instant_bps;
    const double a = std::clamp(alpha, 0.0, 1.0);
    return previous_bps * (1.0 - a) + instant_bps * a;
}

inline Aria2ProgressSample parse_aria2_progress(std::string_view chunk) {
    Aria2ProgressSample result;
    const std::string clean = strip_ansi_and_nbsp(chunk);

    static const std::regex pct_re(R"(\((\d{1,3})%\))");
    static const std::regex spd_re(R"(DL:([0-9]+(?:\.[0-9]+)?)\s*([kKMGTP]i?B?|B)(?:/s)?)");
    static const std::regex eta_re(R"(ETA:([0-9hms]+))");

    std::smatch m;
    auto begin = clean.cbegin();
    while (std::regex_search(begin, clean.cend(), m, pct_re)) {
        result.matched = true;
        result.has_percent = true;
        result.percent = std::clamp(std::stoi(m[1].str()), 0, 100);
        begin = m.suffix().first;
    }

    begin = clean.cbegin();
    while (std::regex_search(begin, clean.cend(), m, spd_re)) {
        result.matched = true;
        result.speed = normalize_speed_token(m[1].str(), m[2].str());
        begin = m.suffix().first;
    }

    begin = clean.cbegin();
    while (std::regex_search(begin, clean.cend(), m, eta_re)) {
        result.matched = true;
        result.eta = parse_aria2_eta(m[1].str());
        begin = m.suffix().first;
    }

    return result;
}

}  // namespace finn::store

#endif  // FINN_STORE_INSTALL_TELEMETRY_HPP
