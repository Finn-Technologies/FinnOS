// Host-only tests for the taskbar docking rule (src/shell/dock_rule.hpp).
// No Qt and no display: the rule is pure geometry.

#include "shell/dock_rule.hpp"

#include <cmath>
#include <cstdio>
#include <vector>

namespace {

#define CHECK(cond)                                                        \
    do {                                                                   \
        if (!(cond)) {                                                     \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,    \
                         __LINE__, #cond);                                 \
            return false;                                                  \
        }                                                                  \
    } while (false)

using finn::shell::DockWindowRect;
using finn::shell::compositor_to_shell;
using finn::shell::dock_bar_top;
using finn::shell::dock_items_top;
using finn::shell::dock_surface_height;
using finn::shell::kDockBarHeightPx;
using finn::shell::kDockBarInsetPx;
using finn::shell::kDockHeightPx;
using finn::shell::kDockRestMarginPx;
using finn::shell::taskbar_docked;

bool test_workspace_reservation() {
    using finn::shell::dock_reserved_height;
    CHECK(dock_reserved_height(1280, 0.75, 1.0) == 52);
    CHECK(dock_reserved_height(1280, 1.0, 1.0) == 52);
    CHECK(dock_reserved_height(1280, 1.25, 1.0) == 65);
    CHECK(dock_reserved_height(2560, 2.0, 2.0) == 52);
    CHECK(dock_reserved_height(320, 0.75, 1.0) == 28);
    for (int width : {640, 1024, 1280, 1920, 2560}) {
        for (double scale : {0.75, 1.0, 1.25, 1.5, 2.0, 3.0}) {
            for (double ratio : {0.75, 1.0, 1.25, 2.0}) {
                const int reserved = finn::comp::compute_docked_bar_height(width, std::max(1.0, scale));
                const double top = 800.0 / ratio - dock_reserved_height(width, scale, ratio);
                CHECK(std::lround(top * ratio) == 800 - reserved);
            }
        }
    }
    return true;
}

bool test_empty_and_distant_windows() {
    const std::vector<DockWindowRect> none;
    CHECK(!taskbar_docked(none, 832));

    // A normal centered 800x500 window stops well above the taskbar.
    const std::vector<DockWindowRect> windows{{240, 166, 800, 500, false}};
    CHECK(!taskbar_docked(windows, 832, 283, 713));

    // Zero-height and minimized windows never count.
    const std::vector<DockWindowRect> hidden{
        {300, 700, 500, 0, false},
        {300, 700, 500, 132, true},
    };
    CHECK(!taskbar_docked(hidden, 832, 283, 713));
    return true;
}

bool test_touching_window_docks_the_taskbar() {
    const int screen_h = 832;
    const int dock_top = screen_h - kDockRestMarginPx - kDockHeightPx;  // 773
    const int dock_x = 283;
    const int dock_w = 713;

    const std::vector<DockWindowRect> touching{{300, dock_top - 500, 600, 500, false}};
    CHECK(taskbar_docked(touching, screen_h, dock_x, dock_w));

    // A window dragged over the taskbar docks it as well.
    const std::vector<DockWindowRect> overlapping{{300, dock_top - 300, 600, 600, false}};
    CHECK(taskbar_docked(overlapping, screen_h, dock_x, dock_w));

    // One pixel short is not a touch.
    const std::vector<DockWindowRect> short_of_it{{300, dock_top - 500, 600, 499, false}};
    CHECK(!taskbar_docked(short_of_it, screen_h, dock_x, dock_w));

    // A window beside the resting pills (not overlapping horizontally) does not
    // touch the taskbar, so it stays in floating pill mode.
    const std::vector<DockWindowRect> left_of_pills{{0, dock_top - 100, dock_x, 200, false}};
    CHECK(!taskbar_docked(left_of_pills, screen_h, dock_x, dock_w));
    const std::vector<DockWindowRect> right_of_pills{{dock_x + dock_w, dock_top - 100, 250, 200, false}};
    CHECK(!taskbar_docked(right_of_pills, screen_h, dock_x, dock_w));

    // Overlapping by even one pixel horizontally while reaching dock_top docks it.
    const std::vector<DockWindowRect> barely_touching_left{{0, dock_top - 100, dock_x + 1, 200, false}};
    CHECK(taskbar_docked(barely_touching_left, screen_h, dock_x, dock_w));

    // A window fully below the display cannot keep the dock docked.
    const std::vector<DockWindowRect> below{{300, screen_h + 10, 600, 400, false}};
    CHECK(!taskbar_docked(below, screen_h, dock_x, dock_w));
    return true;
}

bool test_one_docked_window_is_enough() {
    const std::vector<DockWindowRect> windows{
        {300, 100, 500, 200, false},   // far above
        {300, 773, 500, 0, false},     // zero height
        {300, 900, 500, 300, true},    // minimized
        {0, 700, 200, 132, false},     // bottom-left, does not touch pills
        {300, 700, 500, 132, false},   // overlaps pills, bottom edge 832
    };
    CHECK(taskbar_docked(windows, 832, 283, 713));
    return true;
}

// The docked bar must be taller than the pill row and end flush with the
// display edge, with the row fully inside it.
bool test_docked_bar_geometry() {
    const int screen_h = 832;

    // Resting: the glass is exactly the pill row, 15 px above the display edge.
    CHECK(dock_surface_height(false) == kDockHeightPx);
    CHECK(dock_bar_top(screen_h, false) == screen_h - 15 - kDockHeightPx);
    CHECK(dock_items_top(screen_h, false) == dock_bar_top(screen_h, false));

    // Docked: the bar is taller than the pills, its bottom edge is the display
    // edge, and the row sits inside it with an even inset top and bottom.
    CHECK(dock_surface_height(true) == kDockBarHeightPx);
    CHECK(kDockBarHeightPx > kDockHeightPx);
    CHECK(dock_bar_top(screen_h, true) + kDockBarHeightPx == screen_h);
    CHECK(dock_items_top(screen_h, true) ==
          dock_bar_top(screen_h, true) + kDockBarInsetPx);
    CHECK(dock_items_top(screen_h, true) + kDockHeightPx ==
          dock_bar_top(screen_h, true) + kDockBarHeightPx - kDockBarInsetPx);

    // Two different resolutions keep the same relationships.
    for (int h : {720, 832, 1080, 1440}) {
        CHECK(dock_bar_top(h, true) + kDockBarHeightPx == h);
        CHECK(dock_items_top(h, true) > dock_bar_top(h, true));
        CHECK(dock_items_top(h, true) + kDockHeightPx < h);
    }
    return true;
}

bool test_liquid_transition_continuity() {
    using finn::shell::DockAnimatedBar;
    using finn::shell::dock_animated_bar;
    using finn::shell::dock_animated_pill_span;
    using finn::shell::kDockFuseProgress;
    using finn::shell::kDockGapPx;
    using finn::shell::kDockPillRadiusPx;

    const int screen_w = 1472;
    const int screen_h = 956;
    const double ws[4] = {254.0, 130.0, 130.0, 154.0};
    const int dock_total_w = 254 + 15 + 130 + 15 + 130 + 15 + 154;  // 713
    const int dock_x = (screen_w - dock_total_w) / 2;               // 379
    const double xs[4] = {
        static_cast<double>(dock_x),
        static_cast<double>(dock_x + 254 + kDockGapPx),
        static_cast<double>(dock_x + 254 + kDockGapPx + 130 + kDockGapPx),
        static_cast<double>(dock_x + 254 + kDockGapPx + 130 + kDockGapPx + 130 + kDockGapPx),
    };

    // Resting (p = 0): unfused, zero stretch, resting bar bounds.
    const DockAnimatedBar rest = dock_animated_bar(screen_w, screen_h, dock_x, dock_total_w, 0.0);
    CHECK(!rest.fused);
    CHECK(std::abs(rest.merge_t) < 1e-9);
    CHECK(std::abs(rest.expand_t) < 1e-9);
    CHECK(std::abs(rest.x - dock_x) < 1e-9);
    CHECK(std::abs(rest.width - dock_total_w) < 1e-9);
    CHECK(std::abs(rest.y - (screen_h - 59)) < 1e-9);
    CHECK(std::abs(rest.height - kDockHeightPx) < 1e-9);
    CHECK(std::abs(rest.radius - kDockPillRadiusPx) < 1e-9);

    // At the fuse point (p = kDockFuseProgress): all 4 pills meet edge-to-edge
    // with zero overlap and match the fused capsule's exact bounds.
    const DockAnimatedBar fuse =
        dock_animated_bar(screen_w, screen_h, dock_x, dock_total_w, kDockFuseProgress);
    CHECK(fuse.fused);
    CHECK(std::abs(fuse.merge_t - 1.0) < 1e-9);
    CHECK(std::abs(fuse.expand_t) < 1e-9);
    double prev_right = 0.0;
    for (int i = 0; i < 4; ++i) {
        double px = 0.0, pw = 0.0;
        dock_animated_pill_span(i, xs[i], ws[i], fuse.merge_t, px, pw);
        if (i == 0) {
            CHECK(std::abs(px - fuse.x) < 1e-9);
        } else {
            CHECK(std::abs(px - prev_right) < 1e-9);
        }
        prev_right = px + pw;
    }
    CHECK(std::abs(prev_right - (fuse.x + fuse.width)) < 1e-9);

    for (const double scale : {0.75, 1.25, 1.5, 2.0}) {
        const double left = 42.375;
        prev_right = left;
        for (int i = 0; i < 4; ++i) {
            double px, pw;
            dock_animated_pill_span(i, left + (xs[i] - dock_x) * scale,
                                    ws[i] * scale, fuse.merge_t, px, pw, scale);
            CHECK(std::abs(px - prev_right) < 1e-9);
            prev_right = px + pw;
        }
        CHECK(std::abs(prev_right - (left + dock_total_w * scale)) < 1e-9);
    }

    // Mid-expansion: strictly between resting capsule and full-width docked bar.
    const DockAnimatedBar mid = dock_animated_bar(screen_w, screen_h, dock_x, dock_total_w, 0.71);
    CHECK(mid.fused);
    CHECK(mid.x > 0.0 && mid.x < dock_x);
    CHECK(mid.width > dock_total_w && mid.width < screen_w);
    CHECK(mid.y > screen_h - 59 && mid.y < screen_h - kDockBarHeightPx);
    CHECK(mid.height > kDockHeightPx && mid.height < kDockBarHeightPx);
    CHECK(mid.radius > 0.0 && mid.radius < kDockPillRadiusPx);

    // Fully docked (p = 1): edge-to-edge, flush with bottom, sharp corners.
    const DockAnimatedBar full = dock_animated_bar(screen_w, screen_h, dock_x, dock_total_w, 1.0);
    CHECK(full.fused);
    CHECK(std::abs(full.x) < 1e-9);
    CHECK(std::abs(full.width - screen_w) < 1e-9);
    CHECK(std::abs(full.y - (screen_h - kDockBarHeightPx)) < 1e-9);
    CHECK(std::abs(full.height - kDockBarHeightPx) < 1e-9);
    CHECK(std::abs(full.radius) < 1e-9);
    return true;
}

bool test_left_only_dock_expansion() {
    using finn::shell::dock_apps_pill_width;
    using finn::shell::dock_layout_x;
    using finn::shell::kDockAppsBaseWidthPx;
    using finn::shell::kDockGapPx;

    const int screen_w = 1472;
    const int right_group_w = 130 + kDockGapPx + 130 + kDockGapPx + 154;  // 444

    // Resting 6 pinned apps = 254px, Home centered on screen.
    const int base_apps_w = dock_apps_pill_width(6, false);
    CHECK(base_apps_w == kDockAppsBaseWidthPx);
    const int base_dock_x = dock_layout_x(screen_w, base_apps_w, right_group_w);
    const int base_nav_x = base_dock_x + base_apps_w + kDockGapPx;
    CHECK(base_nav_x + 65 == screen_w / 2);
    CHECK(dock_layout_x(1280, base_apps_w, right_group_w) == 306);
    CHECK(dock_layout_x(1280, base_apps_w, right_group_w + 34) == 306);
    CHECK(dock_layout_x(740, base_apps_w, right_group_w) == 15);

    // Opening 1, 2, or 4 unpinned apps expands appsPill strictly to the left:
    // navPill, hwPill, and timePill keep the exact same X coordinate.
    for (int extra : {1, 2, 4}) {
        const int apps_w = dock_apps_pill_width(6 + extra, true);
        CHECK(apps_w > base_apps_w);
        const int dx = dock_layout_x(screen_w, apps_w, right_group_w);
        const int nav_x = dx + apps_w + kDockGapPx;
        CHECK(dx < base_dock_x);
        CHECK(nav_x == base_nav_x);
    }

    // Unpinning down to 4 apps shrinks appsPill from the left while keeping right pills anchored.
    const int small_apps_w = dock_apps_pill_width(4, false);
    const int small_dx = dock_layout_x(screen_w, small_apps_w, right_group_w);
    CHECK(small_dx + small_apps_w + kDockGapPx == base_nav_x);
    return true;
}

}  // namespace

// The compositor reports a right-click in output pixels; the shell window is
// can have fewer logical pixels than the compositor output.
bool test_compositor_point_follows_the_shell_scale() {
    CHECK(compositor_to_shell(900, 1920, 1280) == 600);
    CHECK(compositor_to_shell(900, 2560, 1280) == 450);
    CHECK(compositor_to_shell(900, 1280, 1280) == 900);
    // Before either size is known there is nothing to convert by.
    CHECK(compositor_to_shell(900, 0, 1280) == 900);
    CHECK(compositor_to_shell(900, 1920, 0) == 900);
    return true;
}

int main() {
    bool ok = true;
    ok &= test_empty_and_distant_windows();
    ok &= test_touching_window_docks_the_taskbar();
    ok &= test_one_docked_window_is_enough();
    ok &= test_docked_bar_geometry();
    ok &= test_workspace_reservation();
    ok &= test_liquid_transition_continuity();
    ok &= test_left_only_dock_expansion();
    ok &= test_compositor_point_follows_the_shell_scale();
    if (!ok) return 1;
    std::puts("test_shell_dock: ok");
    return 0;
}
