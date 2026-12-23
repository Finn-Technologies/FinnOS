#include "system/display_modes.hpp"

#include <algorithm>
#include <charconv>
#include <cmath>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <string_view>
#include <system_error>
#include <sys/stat.h>
#include <utility>

namespace finn::sys {
namespace {

namespace fs = std::filesystem;

constexpr std::size_t kEdidBlockSize = 128;

std::string trim(std::string_view text) {
    const auto first = text.find_first_not_of(" \t\r\n");
    if (first == std::string_view::npos) return {};
    const auto last = text.find_last_not_of(" \t\r\n");
    return std::string(text.substr(first, last - first + 1));
}

bool parse_int(std::string_view text, int& out) {
    if (text.empty()) return false;
    int value = 0;
    const auto result = std::from_chars(text.data(), text.data() + text.size(), value);
    if (result.ec != std::errc{} || result.ptr != text.data() + text.size()) return false;
    out = value;
    return true;
}

void add_mode(std::vector<DisplayMode>& modes, int width, int height, int refresh_mhz,
              bool native, bool edid_reported = false) {
    if (width < 320 || height < 240) return;
    if (refresh_mhz != 0 && (refresh_mhz < 24 || refresh_mhz > 480)) return;
    for (auto& existing : modes) {
        if (existing.width == width && existing.height == height &&
            existing.refresh_mhz == refresh_mhz) {
            existing.native = existing.native || native;
            existing.edid_reported = existing.edid_reported || edid_reported;
            return;
        }
    }
    modes.push_back(DisplayMode{width, height, refresh_mhz, native, edid_reported});
}

int refresh_from_timing(int pixel_clock_10khz, int h_total, int v_total, bool interlaced) {
    if (pixel_clock_10khz <= 0 || h_total <= 0 || v_total <= 0) return 0;
    const double divisor = static_cast<double>(h_total) * static_cast<double>(v_total) *
                           (interlaced ? 2.0 : 1.0);
    const int hz = static_cast<int>(std::lround(static_cast<double>(pixel_clock_10khz) * 10000.0 /
                                                divisor));
    return (hz >= 24 && hz <= 480) ? hz : 0;
}

void parse_detailed_timing(const std::uint8_t* block, std::size_t offset, bool native,
                           std::vector<DisplayMode>& modes) {
    const int pixel_clock = block[offset] | (block[offset + 1] << 8);
    if (pixel_clock == 0) return;
    const int h_active = block[offset + 2] | ((block[offset + 4] & 0xF0) << 4);
    const int h_blank = block[offset + 3] | ((block[offset + 4] & 0x0F) << 8);
    const int v_active = block[offset + 5] | ((block[offset + 7] & 0xF0) << 4);
    const int v_blank = block[offset + 6] | ((block[offset + 7] & 0x0F) << 8);
    const bool interlaced = (block[offset + 17] & 0x80) != 0;
    const int hz = refresh_from_timing(pixel_clock, h_active + h_blank, v_active + v_blank,
                                      interlaced);
    add_mode(modes, h_active, v_active, hz, native, true);
}

struct VicTiming {
    int code;
    int width;
    int height;
    int refresh_hz;
};

// CTA-861 progressive timings. Keep each VIC next to its timing so a gap
// in the numbering cannot shift the rates for the remaining entries.
constexpr VicTiming kVicTimings[] = {
    {1, 640, 480, 60},     {2, 720, 480, 60},     {3, 720, 480, 60},
    {4, 1280, 720, 60},    {12, 2880, 240, 60},   {13, 2880, 240, 60},
    {14, 1440, 480, 60},   {15, 1440, 480, 60},   {16, 1920, 1080, 60},
    {17, 720, 576, 50},    {18, 720, 576, 50},    {19, 1280, 720, 50},
    {31, 1920, 1080, 50},  {32, 1920, 1080, 24},  {33, 1920, 1080, 25},
    {34, 1920, 1080, 30},  {41, 1280, 720, 100},  {47, 1280, 720, 120},
    {60, 1280, 720, 24},   {61, 1280, 720, 25},   {62, 1280, 720, 30},
    {63, 1920, 1080, 120}, {64, 1920, 1080, 100}, {86, 2560, 1080, 24},
    {87, 2560, 1080, 25},  {88, 2560, 1080, 30},  {89, 2560, 1080, 50},
    {90, 2560, 1080, 60},  {93, 3840, 2160, 24},  {94, 3840, 2160, 25},
    {95, 3840, 2160, 30},  {96, 3840, 2160, 50},  {97, 3840, 2160, 60},
    {98, 4096, 2160, 24},  {99, 4096, 2160, 25},  {100, 4096, 2160, 30},
    {101, 4096, 2160, 50}, {102, 4096, 2160, 60}, {125, 5120, 2160, 50},
    {126, 5120, 2160, 60},
};

bool valid_checksum(const std::uint8_t* block) {
    std::uint8_t sum = 0;
    for (std::size_t i = 0; i < kEdidBlockSize; ++i) sum += block[i];
    return sum == 0;
}

void parse_cta_video_block(const std::uint8_t* block, std::size_t block_offset,
                           std::size_t data_end, std::vector<DisplayMode>& modes) {
    const std::size_t limit = std::min(data_end, kEdidBlockSize);
    if (limit <= 4) return;
    std::size_t pos = 4;
    while (pos + 1 < limit) {
        const int tag = block[block_offset + pos] >> 5;
        const int length = block[block_offset + pos] & 0x1F;
        ++pos;
        if (length == 0 || pos + static_cast<std::size_t>(length) > limit) return;
        if (tag == 2) {
            for (int i = 0; i < length; ++i) {
                const int svd = block[block_offset + pos + static_cast<std::size_t>(i)];
                // Only VICs 1–64 have a separate native flag in bit 7.
                const bool native = svd >= 129 && svd <= 192;
                const int vic = native ? svd & 0x7F : svd;
                for (const auto& t : kVicTimings) {
                    if (t.code != vic) continue;
                    add_mode(modes, t.width, t.height, t.refresh_hz, native, true);
                    break;
                }
            }
        }
        pos += static_cast<std::size_t>(length);
    }
}

bool parse_drm_mode(const std::string& line, DisplayMode& out) {
    const std::string text = trim(line);
    const auto at = text.find('@');
    if (!parse_mode_string(text.substr(0, at), out)) return false;
    if (at != std::string::npos) {
        int hz = 0;
        if (!parse_int(std::string_view(text).substr(at + 1), hz) || hz < 24 || hz > 480) {
            return false;
        }
        out.refresh_mhz = hz;
    }
    return true;
}

std::vector<std::string> split_lines(const std::string& text) {
    std::vector<std::string> lines;
    std::size_t start = 0;
    while (start < text.size()) {
        const auto end = text.find('\n', start);
        const std::string line = trim(std::string_view(text).substr(
            start, end == std::string::npos ? std::string::npos : end - start));
        if (!line.empty()) lines.push_back(line);
        if (end == std::string::npos) break;
        start = end + 1;
    }
    return lines;
}

std::vector<char> read_bytes(const fs::path& path) {
    std::ifstream in(path, std::ios::binary);
    if (!in) return {};
    return std::vector<char>(std::istreambuf_iterator<char>(in), std::istreambuf_iterator<char>());
}

std::string read_text(const fs::path& path) {
    const auto bytes = read_bytes(path);
    return std::string(bytes.begin(), bytes.end());
}

}  // namespace

std::vector<DisplayMode> parse_edid(const std::uint8_t* bytes, std::size_t size) {
    std::vector<DisplayMode> modes;
    if (!bytes || size < kEdidBlockSize || !valid_checksum(bytes)) return modes;
    if (bytes[0] != 0x00 || bytes[1] != 0xFF || bytes[2] != 0xFF || bytes[3] != 0xFF ||
        bytes[4] != 0xFF || bytes[5] != 0xFF || bytes[6] != 0xFF || bytes[7] != 0x00) {
        return modes;
    }

    // EDID 1.3+ requires the first detailed timing descriptor to be the
    // monitor's preferred (native) timing.
    for (std::size_t offset = 54; offset + 18 <= 126; offset += 18) {
        parse_detailed_timing(bytes, offset, offset == 54, modes);
    }

    for (std::size_t offset = 38; offset <= 52; offset += 2) {
        if (bytes[offset] == 0x01 && bytes[offset + 1] == 0x01) continue;
        const int width = (bytes[offset] + 31) * 8;
        int height = 0;
        switch ((bytes[offset + 1] >> 6) & 0x03) {
            case 0: height = (width * 10) / 16; break;
            case 1: height = (width * 3) / 4; break;
            case 2: height = (width * 4) / 5; break;
            case 3: height = (width * 9) / 16; break;
        }
        const int hz = (bytes[offset + 1] & 0x3F) + 60;
        add_mode(modes, width, height, hz, false, true);
    }

    const std::size_t extension_count = std::min<std::size_t>(bytes[0x7E], size / kEdidBlockSize - 1);
    for (std::size_t index = 1; index <= extension_count; ++index) {
        const std::size_t base = index * kEdidBlockSize;
        if (base + kEdidBlockSize > size) break;
        if (bytes[base] != 0x02 || !valid_checksum(bytes + base)) continue;
        const std::size_t timing_offset = bytes[base + 2];
        if (timing_offset < 4 || timing_offset >= kEdidBlockSize) continue;
        if (timing_offset + 18 < kEdidBlockSize) {
            for (std::size_t offset = timing_offset; offset + 18 < kEdidBlockSize; offset += 18) {
                if (bytes[base + offset] == 0 && bytes[base + offset + 1] == 0) break;
                parse_detailed_timing(bytes + base, offset, false, modes);
            }
        }
        parse_cta_video_block(bytes, base, timing_offset, modes);
    }
    return modes;
}

std::vector<DisplayMode> intersect_modes(const std::vector<std::string>& drm_modes,
                                         const std::vector<DisplayMode>& edid_modes) {
    std::vector<DisplayMode> result;
    for (const std::string& line : drm_modes) {
        DisplayMode drm;
        if (!parse_drm_mode(line, drm)) continue;
        bool has_rate = drm.refresh_mhz != 0;
        bool native = false;
        bool edid_supported = false;
        for (const auto& edid : edid_modes) {
            if (edid.width != drm.width || edid.height != drm.height) continue;
            native = native || edid.native;
            edid_supported = true;
            if (drm.refresh_mhz == 0) {
                add_mode(result, edid.width, edid.height, edid.refresh_mhz, edid.native, true);
                has_rate = true;
            } else if (edid.refresh_mhz == drm.refresh_mhz) {
                native = native || edid.native;
            }
        }
        if (!has_rate) {
            add_mode(result, drm.width, drm.height, 0, native, edid_supported);
        } else if (drm.refresh_mhz != 0) {
            add_mode(result, drm.width, drm.height, drm.refresh_mhz, native, edid_supported);
        }
    }

    std::stable_sort(result.begin(), result.end(), [](const DisplayMode& a, const DisplayMode& b) {
        if (a.edid_reported != b.edid_reported) return a.edid_reported;
        if (a.native != b.native) return a.native;
        const long long a_area = static_cast<long long>(a.width) * a.height;
        const long long b_area = static_cast<long long>(b.width) * b.height;
        if (a_area != b_area) return a_area > b_area;
        if (a.refresh_mhz != b.refresh_mhz) return a.refresh_mhz > b.refresh_mhz;
        return a.width < b.width;
    });
    return result;
}

DisplayModeProbe probe_display_modes(const std::string& drm_root) {
    DisplayModeProbe probe;
    std::error_code ec;
    if (!fs::is_directory(drm_root, ec)) return probe;

    struct Connector {
        std::string name;
        bool apple;
        int priority;
    };
    // Apple silicon exposes the GPU and display controller separately.
    // On first boot, choose DCP over the boot framebuffer and prefer eDP.
    // A disconnected port or one without modes still falls through.
    std::vector<Connector> entries;
    for (const auto& entry : fs::directory_iterator(drm_root, ec)) {
        if (!entry.is_directory(ec)) continue;
        auto name = entry.path().filename().string();
        const auto dash = name.find('-');
        if (!name.starts_with("card") || dash == std::string::npos) continue;
        const auto card = fs::path(drm_root) / name.substr(0, dash);
        const bool apple = read_text(card / "device/uevent").find("DRIVER=apple-drm\n") != std::string::npos;
        const int priority = !apple ? 2 : (name.find("-eDP-") == dash ? 0 : 1);
        entries.push_back({std::move(name), apple, priority});
    }
    std::sort(entries.begin(), entries.end(), [](const Connector& a, const Connector& b) {
        return a.priority == b.priority ? a.name < b.name : a.priority < b.priority;
    });

    for (const auto& entry : entries) {
        const auto& name = entry.name;
        const auto dash = name.find('-');
        const fs::path connector_dir = fs::path(drm_root) / name;
        if (trim(read_text(connector_dir / "status")) != "connected") continue;

        std::vector<std::string> drm_modes;
        for (const std::string& line : split_lines(read_text(connector_dir / "modes"))) {
            DisplayMode parsed;
            if (parse_drm_mode(line, parsed)) drm_modes.push_back(line);
        }
        if (drm_modes.empty()) continue;

        const auto raw_edid = read_bytes(connector_dir / "edid");
        std::vector<std::uint8_t> edid(raw_edid.begin(), raw_edid.end());
        const auto edid_modes = parse_edid(edid.data(), edid.size());
        // Preserve the connector's ordering before sorting by area. The EDID
        // preferred timing can describe the panel even if the GPU cannot drive it.
        const auto preferred = std::find_if(edid_modes.begin(), edid_modes.end(),
                                            [](const DisplayMode& m) { return m.native; });
        if (preferred != edid_modes.end()) probe.aspect_reference = *preferred;
        else parse_drm_mode(drm_modes.front(), probe.aspect_reference);
        probe.edid_present = !edid_modes.empty();
        probe.modes = intersect_modes(drm_modes, edid_modes);
        probe.connector = name.substr(dash + 1);
        probe.device = "/dev/dri/" + name.substr(0, dash);
        // A local administrator may record tested timings absent from virtual EDID.
        struct stat st {};
        if (probe.connector.starts_with("Virtual-") &&
            read_text(fs::path(drm_root) / name.substr(0, dash) / "device/uevent")
                .find("PCI_ID=1AF4:1050\n") != std::string::npos &&
            ::lstat(finn::kVirtualModesPath, &st) == 0 && S_ISREG(st.st_mode) &&
            st.st_uid == 0 && !(st.st_mode & 0022) && st.st_size <= 4096) {
            for (const auto& line : split_lines(read_text(finn::kVirtualModesPath))) {
                const auto prefix = name + " ";
                DisplayMode mode;
                if (!line.starts_with(prefix) || !parse_mode_string(line.substr(prefix.size()), mode) ||
                    mode.refresh_mhz != 60 || mode.width > 3840 || mode.height > 2400 ||
                    mode.width < 640 || mode.height < 480 ||
                    mode.width * probe.aspect_reference.height !=
                        mode.height * probe.aspect_reference.width) continue;
                if (std::any_of(probe.modes.begin(), probe.modes.end(), [&](const auto& existing) {
                    return existing.width == mode.width && existing.height == mode.height;
                })) continue;
                mode.verified_virtual = true;
                probe.modes.push_back(mode);
            }
        }
        probe.hardware_detected = true;
        probe.apple_display = entry.apple;
        break;  // finn-comp currently composites a single output
    }
    return probe;
}

std::vector<DisplayMode> DisplayModeProbe::matching_aspect_modes() const {
    std::vector<DisplayMode> result;
    if (aspect_reference.width <= 0 || aspect_reference.height <= 0) return result;
    for (const auto& mode : modes) {
        // Allow pixel rounding such as 1366x768 on a 16:9 panel.
        const double a = double(mode.width) * aspect_reference.height;
        const double b = double(mode.height) * aspect_reference.width;
        if (b > 0 && std::abs(a - b) <= 0.005 * b) result.push_back(mode);
    }
    return result;
}

bool supports_mode(const DisplayModeProbe& probe, const DisplayMode& requested) {
    if (!probe.hardware_detected || probe.connector.empty() || probe.device.empty()) return false;
    return std::any_of(probe.modes.begin(), probe.modes.end(), [&](const DisplayMode& mode) {
        return mode.width == requested.width && mode.height == requested.height &&
               (requested.refresh_mhz == 0 || requested.refresh_mhz == mode.refresh_mhz);
    });
}

std::string qt_connector_name(const std::string& connector) {
    const auto dash = connector.rfind('-');
    if (dash == std::string::npos || dash + 1 == connector.size()) return connector;
    const std::string suffix = connector.substr(dash + 1);
    if (!std::all_of(suffix.begin(), suffix.end(), [](char c) { return c >= '0' && c <= '9'; })) {
        return connector;
    }
    std::string base = connector.substr(0, dash);
    if (base.rfind("DVI-", 0) == 0) base = "DVI";
    if (base == "HDMI-A" || base == "HDMI-B") base = "HDMI";
    return base + suffix;
}

std::string format_mode(const DisplayMode& mode) {
    const std::string resolution =
        std::to_string(mode.width) + "x" + std::to_string(mode.height);
    return mode.refresh_mhz > 0 ? resolution + "@" + std::to_string(mode.refresh_mhz) : resolution;
}

bool parse_mode_string(const std::string& text, DisplayMode& out) {
    const auto x = text.find('x');
    if (x == std::string::npos) return false;
    const auto at = text.find('@', x);
    int width = 0;
    int height = 0;
    if (!parse_int(std::string_view(text).substr(0, x), width) ||
        !parse_int(std::string_view(text).substr(x + 1, at == std::string::npos
                                                            ? std::string::npos
                                                            : at - x - 1),
                   height) ||
        width < 320 || height < 240) {
        return false;
    }
    DisplayMode mode{width, height, 0, false};
    if (at != std::string::npos) {
        if (!parse_int(std::string_view(text).substr(at + 1), mode.refresh_mhz) ||
            mode.refresh_mhz < 24 || mode.refresh_mhz > 480) {
            return false;
        }
    }
    out = mode;
    return true;
}

}  // namespace finn::sys
