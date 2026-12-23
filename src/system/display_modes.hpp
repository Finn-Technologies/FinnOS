// Display mode detection shared by Settings and finn-display.
// A mode is only listed when the kernel advertises it for the connected
// connector; EDID supplies the refresh rates and the native timing.

#ifndef FINN_SYSTEM_DISPLAY_MODES_HPP
#define FINN_SYSTEM_DISPLAY_MODES_HPP

#include "common/paths.hpp"

#include <cstddef>
#include <cstdint>
#include <string>
#include <vector>

namespace finn::sys {

struct DisplayMode {
    int width = 0;
    int height = 0;
    int refresh_mhz = 0;  // 0: let Qt choose the preferred rate for this resolution
    bool native = false;       // EDID detailed timing with the display's native aspect
    bool edid_reported = false;
    bool verified_virtual = false;
};

struct DisplayModeProbe {
    std::string connector;
    std::string device;
    std::vector<DisplayMode> modes;
    bool hardware_detected = false;
    bool edid_present = false;
    bool apple_display = false;
    DisplayMode aspect_reference;

    std::vector<DisplayMode> matching_aspect_modes() const;
};

std::vector<DisplayMode> parse_edid(const std::uint8_t* bytes, std::size_t size);
std::vector<DisplayMode> intersect_modes(const std::vector<std::string>& drm_modes,
                                         const std::vector<DisplayMode>& edid_modes);
DisplayModeProbe probe_display_modes(const std::string& drm_root = finn::kDrmClassPath);
std::string qt_connector_name(const std::string& connector);
std::string format_mode(const DisplayMode& mode);
bool parse_mode_string(const std::string& text, DisplayMode& out);
bool supports_mode(const DisplayModeProbe& probe, const DisplayMode& requested);

}  // namespace finn::sys

#endif  // FINN_SYSTEM_DISPLAY_MODES_HPP
