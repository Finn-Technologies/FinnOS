// The taskbar rule, kept pure so it can be tested without a display.
//
// A window that reaches the resting taskbar makes the taskbar dock: it drops
// to the bottom edge of the display and its glass surfaces unify into one
// full-width bar. Releasing the window restores the four separate pills.

#ifndef FINN_SHELL_DOCK_RULE_HPP
#define FINN_SHELL_DOCK_RULE_HPP

#include "comp/core/workspace_model.hpp"

#include <algorithm>

namespace finn::shell {

struct DockWindowRect {
    int x = 0;
    int y = 0;
    int width = 0;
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
inline constexpr int kDockGapPx = 15;
inline constexpr double kDockPillRadiusPx = 12.0;

// Resting apps-pill metrics (6 x 40px full-height tiles + 5 x 2px gaps + 4px padding = 254px).
inline constexpr int kDockAppTileWidthPx = 40;
inline constexpr int kDockAppTileSpacingPx = 2;
inline constexpr int kDockAppSepWidthPx = 11;
inline constexpr int kDockAppsBaseWidthPx = 254;
inline constexpr int kDockEdgeMarginPx = 12;

// WorkspaceModel reserves the greater of the wl_output scale (one on the
// desktop) and the UI scale. Convert its rounded pixel height only once.
inline double dock_reserved_height(int output_width, double ui_scale, double output_ratio) {
    const int pixels = finn::comp::compute_docked_bar_height(output_width, std::max(1.0, ui_scale));
    return pixels / (output_ratio > 0.0 ? output_ratio : 1.0);
}

inline int dock_apps_pill_width(int item_count, bool has_separator) {
    if (item_count <= 0) return 60;
    const int content = item_count * kDockAppTileWidthPx +
                        std::max(0, item_count - 1) * kDockAppTileSpacingPx +
                        (has_separator ? kDockAppSepWidthPx : 0);
    return std::max(60, content + 4);
}

// Anchors the right-hand pills (Search/Home/Overview, Hardware, Date/Time) at their
// resting centered X position so opening new apps expands the dock strictly to the left.
inline int dock_anchor_right_edge(int screen_width, int right_group_w) {
    // Home stays on the display centreline even when a battery adds a percentage.
    constexpr int nav_width = 130;
    return std::min(screen_width - kDockEdgeMarginPx,
                    (screen_width - nav_width) / 2 + right_group_w);
}

inline int dock_layout_x(int screen_width, int apps_pill_w, int right_group_w) {
    const int right_edge = dock_anchor_right_edge(screen_width, right_group_w);
    const int total_w = apps_pill_w + kDockGapPx + right_group_w;
    return std::max(kDockEdgeMarginPx, right_edge - total_w);
}

// Progress point (in [0, 1]) where the four expanding pills kiss and fuse into
// one continuous glass capsule (and split back into four pills in reverse).
inline constexpr double kDockFuseProgress = 0.42;

inline double dock_smoothstep(double edge0, double edge1, double x) {
    if (x <= edge0) return 0.0;
    if (x >= edge1) return 1.0;
    const double t = (x - edge0) / (edge1 - edge0);
    return t * t * (3.0 - 2.0 * t);
}

struct DockAnimatedBar {
    double x = 0.0;
    double y = 0.0;
    double width = 0.0;
    double height = 0.0;
    double radius = 0.0;
    double merge_t = 0.0;   // 0..1: four pills stretch across gaps until touching
    double expand_t = 0.0;  // 0..1: fused capsule expands to full-width docked bar
    bool fused = false;     // true once p >= kDockFuseProgress
};

// Unified liquid taskbar geometry for transition progress p in [0, 1].
// Used by both the QML glass surface and ShellCorona's blur-rects IPC so
// compositor blur and glass visuals stay in 1:1 pixel lockstep on every frame.
inline DockAnimatedBar dock_animated_bar(int screen_width,
                                         int screen_height,
                                         double dock_x,
                                         double dock_total_w,
                                         double progress) {
    const double p = std::clamp(progress, 0.0, 1.0);
    const double merge_t = dock_smoothstep(0.0, kDockFuseProgress, p);
    const double expand_t = dock_smoothstep(kDockFuseProgress, 1.0, p);

    const double rest_y = static_cast<double>(screen_height - kDockRestMarginPx - kDockHeightPx);
    const double docked_y = static_cast<double>(screen_height - kDockBarHeightPx);
    const double rest_h = static_cast<double>(kDockHeightPx);
    const double docked_h = static_cast<double>(kDockBarHeightPx);

    DockAnimatedBar bar;
    bar.merge_t = merge_t;
    bar.expand_t = expand_t;
    bar.fused = (p >= kDockFuseProgress);
    bar.x = dock_x * (1.0 - expand_t);
    const double rest_right = dock_x + dock_total_w;
    const double right = rest_right + (static_cast<double>(screen_width) - rest_right) * expand_t;
    bar.width = std::max(0.0, right - bar.x);
    bar.y = rest_y + (docked_y - rest_y) * expand_t;
    bar.height = rest_h + (docked_h - rest_h) * expand_t;
    bar.radius = kDockPillRadiusPx * (1.0 - expand_t);
    return bar;
}

// Horizontal bounds of pill i (0..3) during the pre-fuse stretch (merge_t in [0, 1]).
// Adjacent pills grow by half the gap toward each other so they meet edge-to-edge
// with zero overlap right at merge_t == 1.
inline void dock_animated_pill_span(int index,
                                    double base_x,
                                    double base_w,
                                    double merge_t,
                                    double& out_x,
                                    double& out_w,
                                    double scale = 1.0) {
    const double grow = kDockGapPx * scale * 0.5 * std::clamp(merge_t, 0.0, 1.0);
    const double left_grow = (index > 0) ? grow : 0.0;
    const double right_grow = (index < 3) ? grow : 0.0;
    out_x = base_x - left_grow;
    out_w = base_w + left_grow + right_grow;
}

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

// The compositor reports positions in output pixels. The shell window is
// can be smaller than the output, so a point used unconverted
// lands too far down and to the right.
inline int compositor_to_shell(int value, int output_extent, int shell_extent) {
    if (output_extent <= 0 || shell_extent <= 0) return value;
    return static_cast<int>(static_cast<long long>(value) * shell_extent / output_extent);
}

// True when any visible window touches the resting taskbar.
// When dock_width > 0, the window must also horizontally overlap the resting
// pill row [dock_x, dock_x + dock_width); otherwise only vertical reach is
// checked.
template <typename Range>
bool taskbar_docked(const Range& windows,
                    int screen_height,
                    int dock_x = 0,
                    int dock_width = 0) {
    const int dock_top = dock_bar_top(screen_height, false);
    for (const auto& w : windows) {
        if (w.minimized || w.height <= 0) continue;
        if (w.y + w.height < dock_top || w.y >= screen_height) continue;
        if (dock_width > 0 && w.width > 0) {
            if (w.x + w.width <= dock_x || w.x >= dock_x + dock_width) continue;
        }
        return true;
    }
    return false;
}

}  // namespace finn::shell

#endif  // FINN_SHELL_DOCK_RULE_HPP
