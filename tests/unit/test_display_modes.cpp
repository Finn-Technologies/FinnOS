#include "system/display_modes.hpp"

#include <cstdint>
#include <cstdio>
#include <filesystem>
#include <fstream>
#include <string>
#include <unistd.h>
#include <vector>

namespace {

namespace fs = std::filesystem;
using finn::sys::DisplayMode;

#define CHECK(condition)                                                        \
    do {                                                                        \
        if (!(condition)) {                                                     \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,         \
                         __LINE__, #condition);                                  \
            return false;                                                       \
        }                                                                       \
    } while (false)

class TempDir {
public:
    TempDir() {
        path_ = fs::temp_directory_path() /
                ("finn-display-modes-test-" + std::to_string(::getpid()));
        std::error_code ignored;
        fs::remove_all(path_, ignored);
        fs::create_directories(path_);
    }
    ~TempDir() {
        std::error_code ignored;
        fs::remove_all(path_, ignored);
    }
    const fs::path& path() const { return path_; }

private:
    fs::path path_;
};

void set_timing(std::vector<std::uint8_t>& edid, std::size_t offset, int pixel_clock_10khz,
                int h_active, int h_blank, int v_active, int v_blank, bool interlaced = false) {
    edid[offset] = static_cast<std::uint8_t>(pixel_clock_10khz & 0xFF);
    edid[offset + 1] = static_cast<std::uint8_t>((pixel_clock_10khz >> 8) & 0xFF);
    edid[offset + 2] = static_cast<std::uint8_t>(h_active & 0xFF);
    edid[offset + 3] = static_cast<std::uint8_t>(h_blank & 0xFF);
    edid[offset + 4] = static_cast<std::uint8_t>(((h_active >> 8) & 0x0F) << 4 |
                                                 ((h_blank >> 8) & 0x0F));
    edid[offset + 5] = static_cast<std::uint8_t>(v_active & 0xFF);
    edid[offset + 6] = static_cast<std::uint8_t>(v_blank & 0xFF);
    edid[offset + 7] = static_cast<std::uint8_t>(((v_active >> 8) & 0x0F) << 4 |
                                                 ((v_blank >> 8) & 0x0F));
    edid[offset + 17] = interlaced ? 0x80 : 0x00;
}

void checksum_block(std::vector<std::uint8_t>& edid, std::size_t start) {
    std::uint8_t sum = 0;
    for (std::size_t i = start; i < start + 127; ++i) sum += edid[i];
    edid[start + 127] = static_cast<std::uint8_t>(0 - sum);
}

std::vector<std::uint8_t> make_edid() {
    std::vector<std::uint8_t> edid(256, 0);
    edid[0] = 0x00;
    edid[1] = edid[2] = edid[3] = edid[4] = edid[5] = edid[6] = 0xFF;
    edid[7] = 0x00;
    edid[0x12] = 1;
    edid[0x13] = 4;
    edid[0x7E] = 1;

    // Standard timing: 1280x720 at 60 Hz.
    edid[38] = 0x81;
    edid[39] = 0xC0;
    for (std::size_t i = 40; i <= 52; i += 2) {
        edid[i] = edid[i + 1] = 0x01;
    }

    // The first detailed timing is the monitor's native mode.
    set_timing(edid, 54, 14850, 1920, 280, 1080, 45);             // 1920x1080@60
    set_timing(edid, 72, 14850, 1280, 370, 720, 30);              // 1280x720@120

    // CTA-861 extension: VIC 93 (3840x2160@24) and a 2560x1440@144 timing.
    edid[128] = 0x02;
    edid[129] = 3;
    edid[130] = 30;
    edid[132] = 0x41;
    edid[133] = 93;
    set_timing(edid, 128 + 30, 58008, 2560, 160, 1440, 41);
    checksum_block(edid, 0);
    checksum_block(edid, 128);
    return edid;
}

bool has_mode(const std::vector<DisplayMode>& modes, int width, int height, int hz,
              bool native = false) {
    for (const auto& mode : modes) {
        if (mode.width == width && mode.height == height && mode.refresh_mhz == hz &&
            mode.native == native) {
            return true;
        }
    }
    return false;
}

bool test_edid_parsing() {
    const auto edid = make_edid();
    const auto modes = finn::sys::parse_edid(edid.data(), edid.size());
    CHECK(has_mode(modes, 1920, 1080, 60, true));
    CHECK(has_mode(modes, 1280, 720, 120));
    CHECK(has_mode(modes, 1280, 720, 60));
    CHECK(has_mode(modes, 2560, 1440, 144));
    CHECK(has_mode(modes, 3840, 2160, 24));

    // CTA-861 parser must stop at timing_offset (bytes[base + 2]) and never
    // interpret DTD bytes beyond it as a video data block.
    auto edid_no_dbc = make_edid();
    edid_no_dbc[130] = 4;  // d = 4: zero data blocks, DTDs start at offset 4
    edid_no_dbc[132] = 0x41;  // looks like a video data block header if misread
    edid_no_dbc[133] = 16;    // VIC 16 (1920x1080@60)
    checksum_block(edid_no_dbc, 128);
    const auto modes_no_dbc = finn::sys::parse_edid(edid_no_dbc.data(), edid_no_dbc.size());
    CHECK(!has_mode(modes_no_dbc, 3840, 2160, 24));
    return true;
}

bool test_cta_modes_and_integrity() {
    auto edid = make_edid();
    edid[132] = 0x48;
    const std::uint8_t codes[] = {11, 12, 14, 15, 19, 41, 47, 0xDD};
    for (std::size_t i = 0; i < sizeof(codes); ++i) edid[133 + i] = codes[i];
    checksum_block(edid, 128);
    const auto modes = finn::sys::parse_edid(edid.data(), edid.size());
    CHECK(!has_mode(modes, 1152, 864, 75));
    CHECK(!has_mode(modes, 1280, 720, 30));
    CHECK(!has_mode(modes, 1920, 1080, 120));
    CHECK(has_mode(modes, 1440, 480, 60));
    CHECK(has_mode(modes, 1280, 720, 50));
    CHECK(has_mode(modes, 1280, 720, 100));
    CHECK(!has_mode(modes, 3840, 2160, 24));  // VIC 221 must not alias 93.

    edid[133] = 0x80 | 19;
    checksum_block(edid, 128);
    CHECK(has_mode(finn::sys::parse_edid(edid.data(), edid.size()), 1280, 720, 50, true));
    edid[133] = 93;
    const auto damaged = finn::sys::parse_edid(edid.data(), edid.size());
    CHECK(!has_mode(damaged, 3840, 2160, 24));
    CHECK(has_mode(damaged, 1920, 1080, 60, true));
    edid[130] = 200;
    checksum_block(edid, 128);
    CHECK(!has_mode(finn::sys::parse_edid(edid.data(), edid.size()), 3840, 2160, 24));
    edid[20] ^= 1;
    CHECK(finn::sys::parse_edid(edid.data(), edid.size()).empty());
    return true;
}

bool test_probe_and_intersection() {
    TempDir dir;
    const fs::path connector = dir.path() / "card0-HDMI-A-1";
    fs::create_directories(connector);
    {
        std::ofstream status(connector / "status");
        status << "connected\n";
        std::ofstream modes(connector / "modes");
        modes << "1920x1080\n1280x720\n3840x2160\n800x600\n";
        const auto edid = make_edid();
        std::ofstream raw(connector / "edid", std::ios::binary);
        raw.write(reinterpret_cast<const char*>(edid.data()), static_cast<std::streamsize>(edid.size()));
    }

    const auto probe = finn::sys::probe_display_modes(dir.path().string());
    CHECK(probe.hardware_detected);
    CHECK(probe.edid_present);
    CHECK(!has_mode(probe.matching_aspect_modes(), 800, 600, 0));
    CHECK(has_mode(probe.matching_aspect_modes(), 1280, 720, 120));
    CHECK(probe.connector == "HDMI-A-1");
    CHECK(probe.device == "/dev/dri/card0");
    CHECK(finn::sys::supports_mode(probe, {1920, 1080, 60}));
    CHECK(finn::sys::supports_mode(probe, {1920, 1080, 0}));
    CHECK(finn::sys::supports_mode(probe, {800, 600, 0}));
    CHECK(!finn::sys::supports_mode(probe, {800, 600, 60}));
    CHECK(!finn::sys::supports_mode(probe, {1920, 1080, 239}));
    CHECK(!finn::sys::supports_mode(probe, {2560, 1440, 144}));

    CHECK(has_mode(probe.modes, 1920, 1080, 60, true));
    CHECK(has_mode(probe.modes, 1280, 720, 120));
    CHECK(has_mode(probe.modes, 1280, 720, 60));
    CHECK(has_mode(probe.modes, 3840, 2160, 24));
    CHECK(has_mode(probe.modes, 800, 600, 0));  // no invented refresh rate
    CHECK(!has_mode(probe.modes, 2560, 1440, 144));  // EDID-only mode is not kernel-advertised
    CHECK(probe.modes.front().width == 1920 && probe.modes.front().native);
    CHECK(!probe.apple_display);

    const auto panel = dir.path() / "card2-eDP-1";
    const auto external = dir.path() / "card2-DP-1";
    for (const auto& port : {panel, external}) {
        fs::create_directories(port);
        std::ofstream(port / "status") << "connected\n";
        std::ofstream(port / "modes") << "3024x1964\n";
    }
    // A different driver keeps its existing output selection.
    CHECK(finn::sys::probe_display_modes(dir.path().string()).device == "/dev/dri/card0");
    fs::create_directories(dir.path() / "card2/device");
    std::ofstream(dir.path() / "card2/device/uevent") << "DRIVER=apple-drm\n";
    const auto dcp = finn::sys::probe_display_modes(dir.path().string());
    CHECK(dcp.apple_display && dcp.device == "/dev/dri/card2" && dcp.connector == "eDP-1");
    CHECK(finn::sys::qt_connector_name(dcp.connector) == "eDP1");
    std::ofstream(panel / "status") << "disconnected\n";
    CHECK(finn::sys::probe_display_modes(dir.path().string()).connector == "DP-1");
    std::ofstream(external / "modes") << "";
    CHECK(!finn::sys::probe_display_modes(dir.path().string()).apple_display);
    return true;
}

bool test_virtual_aspect() {
    TempDir dir;
    const auto connector = dir.path() / "card0-Virtual-1";
    fs::create_directories(connector);
    std::ofstream(connector / "status") << "connected\n";
    std::ofstream(connector / "modes") << "1280x800\n3840x2160\n1920x1200\n1280x1024\n";
    const auto probe = finn::sys::probe_display_modes(dir.path().string());
    const auto choices = probe.matching_aspect_modes();
    CHECK(choices.size() == 2);
    CHECK(has_mode(choices, 1280, 800, 0));
    CHECK(has_mode(choices, 1920, 1200, 0));
    std::ofstream(connector / "modes") << "1366x768\n1920x1080\n1280x800\n";
    CHECK(finn::sys::probe_display_modes(dir.path().string()).matching_aspect_modes().size() == 2);
    std::ofstream(connector / "modes") << "1280x800\n1920x1080\n";
    CHECK(finn::sys::probe_display_modes(dir.path().string()).matching_aspect_modes().size() == 1);
    return true;
}

bool test_honest_fallbacks() {
    TempDir dir;
    const auto empty = finn::sys::probe_display_modes(dir.path().string());
    CHECK(!empty.hardware_detected);
    CHECK(!empty.edid_present);
    CHECK(empty.modes.empty());

    const std::vector<std::string> drm_modes{"1024x768", "1920x1080@75"};
    const auto modes = finn::sys::intersect_modes(drm_modes, {});
    CHECK(modes.size() == 2);
    CHECK(has_mode(modes, 1024, 768, 0));
    CHECK(has_mode(modes, 1920, 1080, 75));

    DisplayMode parsed;
    CHECK(finn::sys::parse_mode_string("1440x900@120", parsed));
    CHECK(parsed.width == 1440 && parsed.height == 900 && parsed.refresh_mhz == 120);
    CHECK(finn::sys::format_mode(parsed) == "1440x900@120");
    CHECK(!finn::sys::parse_mode_string("9999", parsed));
    CHECK(!finn::sys::parse_mode_string("10x10", parsed));
    CHECK(finn::sys::parse_mode_string("3840x2160@240", parsed));
    CHECK(!finn::sys::parse_mode_string("1920x1080@600", parsed));
    for (const auto* text : {"1920x1200@60\n", "1920x1200@60@75", "1920x1200\tdevice", "-1x900",
                             "4294967296x1200", "1920x1200.0", "1920x1200@", "1920x1200@0"}) {
        CHECK(!finn::sys::parse_mode_string(text, parsed));
    }
    CHECK(finn::sys::qt_connector_name("Virtual-1") == "Virtual1");
    CHECK(finn::sys::qt_connector_name("HDMI-A-1") == "HDMI1");
    CHECK(finn::sys::qt_connector_name("DVI-I-2") == "DVI2");
    return true;
}

}  // namespace

int main() {
    if (!test_edid_parsing()) return 1;
    if (!test_cta_modes_and_integrity()) return 1;
    if (!test_probe_and_intersection()) return 1;
    if (!test_virtual_aspect()) return 1;
    if (!test_honest_fallbacks()) return 1;
    std::puts("display modes: all tests passed");
    return 0;
}
