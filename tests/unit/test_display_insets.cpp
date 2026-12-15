// SPDX-License-Identifier: MIT
// Unit tests for finn-shell display notch / safe-area inset detection.

#include "shell/display_insets.hpp"

#include <cassert>
#include <cstdio>
#include <string>
#include <unistd.h>

using namespace finn::shell;

int main() {
    // 1. MacBook Air M4 13" (apple,j713) — NUL-separated Device Tree compatible
    {
        const std::string dt("apple,j713\0apple,t8132\0apple,arm-platform\0", 39);
        const auto in = detect_display_insets_from_env_and_dt(dt, "", nullptr, nullptr, 2.0);
        assert(in.has_notch);
        assert(in.notch_height_px == 64);
        assert(in.notch_width_px == 360);
        assert(in.logical_top_inset() == 32);
        assert(in.logical_notch_width() == 180);
    }

    // 2. MacBook Air M4 15" (apple,j715)
    {
        const auto in = detect_display_insets_from_env_and_dt("apple,j715", "", nullptr, nullptr, 2.0);
        assert(in.has_notch);
        assert(in.notch_height_px == 64);
        assert(in.notch_width_px == 360);
        assert(in.logical_top_inset() == 32);
        assert(in.logical_notch_width() == 180);
    }

    // 3. Other notched Apple Silicon MacBooks (M2/M3 Air & M1-M4 Pro 14"/16")
    for (const char* air : {"apple,j413", "apple,j415", "apple,j613", "apple,j615", "apple,j813", "apple,j815"}) {
        const auto in = detect_display_insets_from_env_and_dt(air, "", nullptr, nullptr, 2.0);
        assert(in.has_notch);
        assert(in.notch_height_px == 64);
        assert(in.logical_top_inset() == 32);
        assert(in.logical_notch_width() == 180);
    }
    for (const char* pro : {"apple,j314", "apple,j314s", "apple,j316", "apple,j414",
                            "apple,j416", "apple,j514", "apple,j516", "apple,j604",
                            "apple,j614", "apple,j616", "apple,j616c", "apple,j704", "apple,j714c",
                            "apple,j716s", "apple,j804"}) {
        const auto in = detect_display_insets_from_env_and_dt(pro, "", nullptr, nullptr, 2.0);
        assert(in.has_notch);
        assert(in.notch_height_px == 74);
        assert(in.logical_top_inset() == 37);
        assert(in.logical_notch_width() == 180);
    }

    // 4. Non-notched Apple Silicon models: MacBook Neo (apple,j700) and M1 Air (apple,j313)
    for (const char* flat : {"apple,j700", "apple,j313"}) {
        const auto in = detect_display_insets_from_env_and_dt(flat, "", nullptr, nullptr, 2.0);
        assert(!in.has_notch);
        assert(in.notch_height_px == 0);
        assert(in.notch_width_px == 0);
        assert(in.logical_top_inset() == 0);
        assert(in.logical_notch_width() == 0);
    }

    // 5. Generic x86 / VM / empty Device Tree
    for (const char* dt : {"", "linux,dummy-virt", "qemu,virt"}) {
        const auto in = detect_display_insets_from_env_and_dt(dt, "", nullptr, nullptr, 1.0);
        assert(!in.has_notch);
        assert(in.notch_height_px == 0);
        assert(in.notch_width_px == 0);
        assert(in.logical_top_inset() == 0);
        assert(in.logical_notch_width() == 0);
    }

    // 6. Hardware config parsing (/etc/finn/hardware/apple-silicon.conf)
    {
        const std::string conf =
            "# Auto-generated hardware display profile\n"
            "FINN_HAS_NOTCH=1\n"
            "FINN_NOTCH_HEIGHT_PX=\"68\"\n"
            "export FINN_NOTCH_WIDTH_PX='380'\n";
        const auto in = detect_display_insets_from_env_and_dt("", conf, nullptr, nullptr, 2.0);
        assert(in.has_notch);
        assert(in.notch_height_px == 68);
        assert(in.notch_width_px == 380);
        assert(in.logical_top_inset() == 34);
        assert(in.logical_notch_width() == 190);
    }

    // 7. Explicit config disable (FINN_HAS_NOTCH=0) overrides Device Tree
    {
        const std::string conf = "FINN_HAS_NOTCH=0\n";
        const auto in = detect_display_insets_from_env_and_dt("apple,j713", conf, nullptr, nullptr, 2.0);
        assert(!in.has_notch);
        assert(in.notch_height_px == 0);
        assert(in.logical_top_inset() == 0);
    }

    // 8. Env var overrides take highest priority over hw_conf and DT
    {
        const std::string conf = "FINN_HAS_NOTCH=0\n";
        const auto in = detect_display_insets_from_env_and_dt("apple,j700", conf, "80", "400", 2.0);
        assert(in.has_notch);
        assert(in.notch_height_px == 80);
        assert(in.notch_width_px == 400);
        assert(in.logical_top_inset() == 40);
        assert(in.logical_notch_width() == 200);
    }

    // 9. Env var height with omitted width uses default width; DPR <= 0 clamps safely
    {
        const auto in = detect_display_insets_from_env_and_dt("", "", "64", nullptr, 0.0);
        assert(in.has_notch);
        assert(in.notch_height_px == 64);
        assert(in.notch_width_px == 360);
        assert(in.logical_top_inset() == 64);
        assert(in.logical_notch_width() == 360);
    }

    // The Apple DRM driver can crop the camera rows before scanout.
    {
        const std::string panel =
            "panel_width 3024\npanel_height 1964\nnotch_rows 74\n"
            "cutout 1312 0 400 70 0 8 4 4\n";
        const auto shown = panel_insets(panel + "scanout_offset_y 0\n", 2.0);
        assert(shown && shown->logical_top_inset() == 37 && shown->logical_notch_width() == 204);
        const auto cropped = panel_insets(panel + "scanout_offset_y 74\n", 2.0);
        assert(cropped && !cropped->has_notch && cropped->logical_top_inset() == 0);
        assert(!panel_insets(panel, 2.0));
        assert(!panel_insets(panel + "scanout_offset_y -1\n", 2.0));
        assert(!panel_insets(panel + "scanout_offset_y 74\ncutout 99 25 99999 80 0 0 0 0\n", 2.0));
        assert(!panel_insets("panel_width -1\n", 1.0));
    }

    // K114 has a floating 118 x 64 camera pill starting at y=16.
    {
        const auto pill = panel_insets("panel_width 3024\npanel_height 1986\nnotch_rows 0\n"
                                       "scanout_offset_y 0\ncutout 1453 16 118 64 32 32 0 0\n"
                                       "safe_area_top_insets 62 62\n", 1.0, 1512, 993);
        assert(pill && pill->logical_top_inset() == 40 && pill->logical_notch_width() == 59);
        assert(pill->left_margin == 31 && pill->right_margin == 31);
    }
    {
        namespace fs = std::filesystem;
        char pattern[] = "/tmp/finn-panel-XXXXXX";
        assert(mkdtemp(pattern));
        const fs::path root(pattern);
        const auto external = root / "card0-DP-1";
        const auto panel = root / "card1-eDP-1";
        const DisplayInsets fallback{true, 74, 400, 2.0};
        assert(active_panel_insets(root, fallback).has_notch);
        for (const auto& dir : {external, panel}) {
            fs::create_directory(dir);
            std::ofstream(dir / "status") << "connected\n";
            std::ofstream(dir / "enabled") << "enabled\n";
        }
        std::ofstream(panel / "notch") << "shown\n";
        assert(active_panel_insets(root, fallback).has_notch);
        std::ofstream(panel / "notch") << "hidden\n";
        assert(!active_panel_insets(root, fallback).has_notch);
        std::ofstream(panel / "notch") << "shown\n";
        std::ofstream(panel / "enabled") << "disabled\n";
        assert(!active_panel_insets(root, fallback).has_notch);
        fs::remove_all(root);
    }

    std::puts("test_display_insets: ok");
    return 0;
}
