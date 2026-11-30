// Host-only tests for the taskbar docking rule (src/shell/dock_rule.hpp).
// No Qt and no display: the rule is pure geometry.

#include "shell/dock_rule.hpp"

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
using finn::shell::dock_bar_top;
using finn::shell::dock_items_top;
using finn::shell::dock_surface_height;
using finn::shell::kDockBarHeightPx;
using finn::shell::kDockBarInsetPx;
using finn::shell::kDockHeightPx;
using finn::shell::kDockRestMarginPx;
using finn::shell::taskbar_docked;

bool test_empty_and_distant_windows() {
    const std::vector<DockWindowRect> none;
    CHECK(!taskbar_docked(none, 832));

    // A normal centered 800x500 window stops well above the taskbar.
    const std::vector<DockWindowRect> windows{{166, 500, false}};
    CHECK(!taskbar_docked(windows, 832));

    // Zero-height and minimized windows never count.
    const std::vector<DockWindowRect> hidden{{700, 0, false}, {700, 132, true}};
    CHECK(!taskbar_docked(hidden, 832));
    return true;
}

bool test_touching_window_docks_the_taskbar() {
    const int screen_h = 832;
    const int dock_top = screen_h - kDockRestMarginPx - kDockHeightPx;  // 773

    const std::vector<DockWindowRect> touching{{dock_top - 500, 500, false}};
    CHECK(taskbar_docked(touching, screen_h));

    // A window dragged over the taskbar docks it as well.
    const std::vector<DockWindowRect> overlapping{{dock_top - 300, 600, false}};
    CHECK(taskbar_docked(overlapping, screen_h));

    // One pixel short is not a touch.
    const std::vector<DockWindowRect> short_of_it{{dock_top - 500, 499, false}};
    CHECK(!taskbar_docked(short_of_it, screen_h));

    // A window fully below the display cannot keep the dock docked.
    const std::vector<DockWindowRect> below{{screen_h + 10, 400, false}};
    CHECK(!taskbar_docked(below, screen_h));
    return true;
}

bool test_one_docked_window_is_enough() {
    const std::vector<DockWindowRect> windows{
        {100, 200, false},   // far above
        {773, 0, false},     // zero height
        {900, 300, true},    // minimized
        {700, 132, false},   // bottom edge 832
    };
    CHECK(taskbar_docked(windows, 832));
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

}  // namespace

int main() {
    bool ok = true;
    ok &= test_empty_and_distant_windows();
    ok &= test_touching_window_docks_the_taskbar();
    ok &= test_one_docked_window_is_enough();
    ok &= test_docked_bar_geometry();
    if (!ok) return 1;
    std::puts("test_shell_dock: ok");
    return 0;
}
