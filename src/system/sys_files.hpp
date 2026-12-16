// Pure C++20 persistence and sysfs parsers for FinnOS settings, recent apps,
// hardware discovery (backlight, battery, network interfaces), and /proc stats.

#ifndef FINN_SYSTEM_SYS_FILES_HPP
#define FINN_SYSTEM_SYS_FILES_HPP

#include "common/paths.hpp"

#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace finn::sys {

constexpr bool in_daily_window(int minute, int start, int end) {
    return start <= end ? minute >= start && minute < end
                        : minute >= start || minute < end;
}

struct SettingsData {
    bool tap_to_click = true;
    bool eye_care = false;
    bool eye_schedule = false;
    int eye_start = 1200;
    int eye_end = 420;
    bool dark_schedule = false;
    int dark_start = 1200;
    int dark_end = 420;

    bool dark = false;
    bool reduced_motion = false;
    bool high_contrast = false;
    std::string color_filter = "none";   // none, grayscale, protanopia, deuteranopia, tritanopia, inverted
    bool screen_reader = false;
    bool screen_zoom_enabled = false;
    bool sticky_keys = false;
    bool filter_keys = false;
    int cursor_size = 28;                // 28, 36, 48, 64
    double text_scale = 1.0;             // 0.85 .. 1.75
    double pointer_speed = 1.0;          // 0.25 .. 3.0 relative pointer speed
    double finger_speed = 1.0;          // 0.25 .. 3.0 relative pointer speed
    double trackpad_speed = 0.85;          // 0.25 .. 3.0 relative pointer speed
    double scroll_speed = 1.0;           // 0.25 .. 3.0 scroll amount multiplier
    bool natural_scroll = false;         // true = content follows the fingers
    int auto_lock_minutes = 5;           // 0 = never
    bool lock_on_sleep = true;
    std::string accent = "#007BFF";
    std::string avatar_color = "blue";   // blue, indigo, mint, amber, coral, pink, teal, slate
    bool dim_wallpaper_in_dark_mode = true;
    std::string wallpaper;               // Empty means default wallpaper
    std::string lock_wallpaper;          // Empty means use the desktop wallpaper
    std::string form_factor = "auto";    // auto, desktop, tablet, mobile, tv
    std::string kb_layout = "us";        // XKB layout code (e.g. us, gb, de, fr, jp)
    std::string kb_variant;              // Optional XKB variant (e.g. dvorak, colemak, intl)
    std::string alert_sound = "Default"; // Figma Settings - Sound (71:239)
    int alert_volume = 75;               // 0..100
    bool startup_sound = true;
    bool ui_sounds = true;
    bool volume_feedback = true;
    double scale = 1.0;
    std::string resolution;              // Last requested KMS mode, e.g. 1920x1080
    int refresh_rate_hz = 0;             // 0 lets Qt choose the preferred rate
    std::vector<std::string> dock_pins;  // Ordered app ids pinned to the dock
};

struct BacklightInfo {
    bool available = false;
    std::string device;
    int brightness = 0;
    int max_brightness = 0;
    int percent = 0;
    std::string sysfs_path;
};

struct BatteryInfo {
    bool available = false;
    std::string name;
    int capacity_percent = 0;
    bool charging = false;
    bool discharging = false;
    bool ac_online = false;
    std::string state;
    std::string status_text;
};

struct MemoryInfo {
    std::uint64_t total_kib = 0;
    std::uint64_t available_kib = 0;
    std::uint64_t used_kib = 0;
};

struct CpuSample {
    std::string name;
    std::uint64_t idle = 0;
    std::uint64_t total = 0;
};

struct ProcessInfo {
    int pid = 0;
    int ppid = 0;
    std::string name;
    std::string state;
    std::uint64_t rss_kib = 0;
    std::uint64_t cpu_ticks = 0;
};

// Settings helpers
std::string user_settings_path();
std::string read_locale_preference(const std::string& path);
std::string configured_locale();
std::string primary_user_settings_path();
SettingsData parse_settings(std::string_view text);
std::string serialize_settings(const SettingsData& data);
SettingsData load_merged_settings();
bool save_settings(const SettingsData& data, std::string* error = nullptr);

// Recent apps tracking (~/.local/state/finn/recent-apps)
std::string recent_apps_path();
std::vector<std::string> load_recent_apps(const std::string& path = {});
bool record_recent_app(std::string_view id, const std::string& path = {},
                       std::size_t max_entries = 16);

// Honest sysfs hardware readers (take optional root dir for unit testing)
BacklightInfo read_keyboard_light(const std::string& leds = kLedClassPath);
bool write_keyboard_light(int percent, const std::string& leds = kLedClassPath);
bool sync_caps_lock(bool locked, const std::string& leds = kLedClassPath);
BacklightInfo read_backlight(const std::string& sysfs_base = finn::kBacklightClassPath);
bool write_backlight_percent(int percent,
                             const std::string& sysfs_base = finn::kBacklightClassPath,
                             std::string* error = nullptr);
BatteryInfo read_battery(const std::string& sysfs_base = "/sys/class/power_supply");

// /proc readers
MemoryInfo parse_meminfo(std::string_view meminfo_text);
MemoryInfo read_meminfo();
std::vector<CpuSample> parse_proc_stat(std::string_view stat_text);
std::vector<CpuSample> read_proc_stat();
std::vector<ProcessInfo> read_processes(const std::string& proc_root = "/proc");

// Inline math helper for Search (returns empty string if not an arithmetic expr)
std::string evaluate_math_expression(std::string_view expr);

}  // namespace finn::sys

#endif
