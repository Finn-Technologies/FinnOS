// The taskbar rule, kept pure so it can be tested without a display.
//
// A window that reaches the resting taskbar makes the taskbar dock: it drops
// to the bottom edge of the display and its glass surfaces unify into one
// full-width bar. Releasing the window restores the four separate pills.

#ifndef FINN_SHELL_DOCK_RULE_HPP
#define FINN_SHELL_DOCK_RULE_HPP

namespace finn::shell {

struct DockWindowRect {
    int y = 0;
    int height = 0;
    bool minimized = false;
};

// Pill row height (the four resting pills and the items inside them).
inline constexpr int kDockHeightPx = 44;
// Breathing room the unified bar keeps above and below the pill row, so the
// icons and their running dots sit inside the full-width glass instead of on
// its border.
inline constexpr int kDockBarInsetPx = 4;
inline constexpr int kDockBarHeightPx = kDockHeightPx + 2 * kDockBarInsetPx;
inline constexpr int kDockRestMarginPx = 15;

// Top edge of the taskbar glass. Docked it ends flush with the display edge;
// resting it keeps the 15 px margin under the four pills.
inline int dock_bar_top(int screen_height, bool docked) {
    return docked ? screen_height - kDockBarHeightPx
                  : screen_height - kDockRestMarginPx - kDockHeightPx;
}

// Top edge of the pill row. Docked it is tucked one inset below the glass top
// edge, so the row is vertically centred in the bar.
inline int dock_items_top(int screen_height, bool docked) {
    return docked ? screen_height - kDockBarHeightPx + kDockBarInsetPx
                  : screen_height - kDockRestMarginPx - kDockHeightPx;
}

// Height of the glass surface: the whole bar when docked, the pill height
// (four separate pills, each kDockHeightPx tall) otherwise.
inline int dock_surface_height(bool docked) {
    return docked ? kDockBarHeightPx : kDockHeightPx;
}

// True when any visible window's bottom edge reaches the taskbar's resting top.
template <typename Range>
bool taskbar_docked(const Range& windows, int screen_height) {
    const int dock_top = dock_bar_top(screen_height, false);
    for (const auto& w : windows) {
        if (w.minimized || w.height <= 0) continue;
        if (w.y + w.height >= dock_top && w.y < screen_height) return true;
    }
    return false;
}

}  // namespace finn::shell

#endif  // FINN_SHELL_DOCK_RULE_HPP
