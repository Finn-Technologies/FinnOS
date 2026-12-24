// KWin-inspired pure C++20 WorkspaceModel for finn-comp.
// Owns outputs, virtual desktops, managed windows, MRU focus stack, Overview
// grid layout, form-factor-aware window policies (Desktop, Tablet, Mobile, TV),
// and analytic 120Hz spring physics for every window transition.
//
// Contains ZERO app IDs (enforced by scripts/lint.sh).

#ifndef FINN_COMP_CORE_WORKSPACE_MODEL_HPP
#define FINN_COMP_CORE_WORKSPACE_MODEL_HPP

#include "comp/core/backdrop_analysis.hpp"
#include "comp/core/scene_stack.hpp"
#include "comp/core/snap_layout.hpp"
#include "ui/finn/form_factor.hpp"
#include "ui/finn/spring.hpp"

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <limits>
#include <string>
#include <vector>

namespace finn::comp {

// Single source of truth for the docked taskbar height in output pixels.
// Matches DesktopShell.qml's dockedBarHeight at every display width and scale
// so maximized and snapped windows meet the docked bar with zero overlap.
inline int compute_docked_bar_height(int output_width, double ui_scale) noexcept {
    const double clamped_scale = std::clamp(ui_scale, 0.5, 3.0);
    const double max_dock_scale =
        std::max(0.5, static_cast<double>(std::max(24, output_width) - 24) / 713.0);
    const double eff_dock_scale = std::min(clamped_scale, max_dock_scale);
    return std::max(28, static_cast<int>(std::lround(52.0 * eff_dock_scale)));
}

struct OutputInfo {
    std::uint32_t id = 0;
    std::string name;
    RectI geometry{0, 0, 1280, 832};
    RectI usable_area{0, 0, 1280, 780};
    double scale = 1.0;
    int refresh_mhz = 60000;
    bool tv_hint = false;
    bool primary = true;
};

enum ResizeEdge : std::uint8_t {
    ResizeEdgeNone = 0,
    ResizeEdgeLeft = 1 << 0,
    ResizeEdgeRight = 1 << 1,
    ResizeEdgeTop = 1 << 2,
    ResizeEdgeBottom = 1 << 3,
};

// Hit-tests whether screen point (px, py) lies on the resize border of rect g.
// Corners use a wider hit zone (corner_px) so diagonal resizing is easy to grab.
std::uint8_t hit_test_window_edges(const RectI& g, int px, int py,
                                   int edge_px = 12, int corner_px = 20) noexcept;

struct WindowNode {
    std::uint64_t id = 0;
    std::string title;
    std::string surface_role;
    int desktop_index = 0;  // 0-based virtual desktop (-1 = pinned to all desktops)

    bool mapped = true;
    bool minimized = false;
    bool maximized = false;
    bool fullscreen = false;
    bool server_decorated = false;
    bool focused = false;
    bool xwayland = false;
    bool initial_size_committed = false;
    SnapEdge snap = SnapEdge::None;

    RectI target_geometry{120, 80, 800, 500};
    RectI saved_geometry{120, 80, 800, 500};
    RectI overview_geometry{120, 80, 800, 500};
    int min_width = 380;
    int min_height = 280;
    bool has_minimize_target = false;
    int minimize_target_x = 0;
    int minimize_target_y = 0;
    SurfaceBackdropMetrics backdrop{};

    // Analytic spring state for smooth 60/120Hz compositing
    finn::ui::SpringAnimator spring_x{finn::ui::springs::kWindow, 120.0};
    finn::ui::SpringAnimator spring_y{finn::ui::springs::kWindow, 80.0};
    finn::ui::SpringAnimator spring_w{finn::ui::springs::kWindow, 800.0};
    finn::ui::SpringAnimator spring_h{finn::ui::springs::kWindow, 500.0};
    finn::ui::SpringAnimator spring_opacity{finn::ui::springs::kSnappy, 1.0};
    finn::ui::SpringAnimator spring_scale{finn::ui::springs::kWindow, 1.0};

    double layout_elapsed = -1;
    double start_x = 0, start_y = 0, start_width = 0, start_height = 0;

    static int titlebar_height(double scale) noexcept {
        return static_cast<int>(std::lround(44.0 * scale));
    }

    int content_inset(double scale) const noexcept {
        return server_decorated && !fullscreen ? titlebar_height(scale) : 0;
    }

    SceneLayer scene_layer() const noexcept {
        return fullscreen ? SceneLayer::Fullscreen : SceneLayer::Toplevels;
    }

    int z_index(int intra_order) const noexcept {
        return layer_z_base(scene_layer()) + intra_order;
    }
};

class WorkspaceModel {
public:
    WorkspaceModel();

    void set_outputs(const std::vector<OutputInfo>& outputs);
    const std::vector<OutputInfo>& outputs() const { return outputs_; }
    OutputInfo primary_output() const;

    void set_form_factor_override(std::string_view override_id);
    finn::ui::AdaptiveFormFactor form_factor() const { return form_factor_; }
    finn::ui::AdaptiveMetrics form_factor_metrics() const;

    void set_reduced_motion(bool reduced) { reduced_motion_ = reduced; }
    bool reduced_motion() const { return reduced_motion_; }

    // Display UI scale (e.g. 1.0, 1.25, 1.5, 1.75, 2.0) used to size the
    // exclusive dock zone even when wl_output.scale stays at 1.
    void set_ui_scale(double scale);
    double ui_scale() const { return ui_scale_; }

    // Layer exclusive zones update primary output usable work area
    void set_exclusive_margins(int top, int bottom, int left, int right);
    std::vector<std::uint64_t> set_shell_top(int pixels);

    // Virtual desktops (KWin-style)
    int desktop_count() const { return desktop_count_; }
    int current_desktop() const { return current_desktop_; }
    void switch_desktop(int index);
    void switch_desktop_relative(int delta);

    // Window lifecycle & management
    std::uint64_t add_window(const std::string& title, int preferred_w = 800,
                             int preferred_h = 500, bool server_decorated = false,
                             bool xwayland = false);
    bool remove_window(std::uint64_t id);
    WindowNode* find_window(std::uint64_t id);
    const WindowNode* find_window(std::uint64_t id) const;
    const std::vector<WindowNode>& windows() const { return windows_; }

    std::uint64_t focused_window_id() const { return focused_id_; }
    void focus_window(std::uint64_t id);
    void restore_focus(std::uint64_t dismissed_overlay = 0);
    void cycle_focus(bool forward = true);

    // Raise-on-interaction: the id of the topmost visible window whose
    // geometry contains the point, or 0 when the point is empty desktop.
    // raise_window_at() focuses that window, which puts it above every other
    // toplevel in the scene stack.
    std::uint64_t topmost_window_at(int x, int y) const;
    bool raise_window_at(int x, int y);

    void move_window(std::uint64_t id, int x, int y, bool animate = false);
    bool commit_surface_size(std::uint64_t id, int width, int height);
    void resize_window_rect(std::uint64_t id, int x, int y, int w, int h,
                            bool animate = false);
    void set_window_min_size(std::uint64_t id, int min_w, int min_h);
    void restore_for_drag(std::uint64_t id, int x, int y);
    void set_maximized(std::uint64_t id, bool maximized);
    void toggle_maximize(std::uint64_t id);
    void set_fullscreen(std::uint64_t id, bool fullscreen, bool animate = true);
    void set_minimized(std::uint64_t id, bool minimized);
    void set_minimize_target(std::uint64_t id, int cx, int cy);
    void snap_window(std::uint64_t id, SnapEdge edge);
    void toggle_show_desktop();

    // Split-screen assist (Windows-style second-window picker): after a
    // window is snapped, the remaining slots of the layout stay open for
    // the user to fill from the other windows on this desktop. The
    // compositor renders the picker; this model owns the state, the
    // candidate list, and the slot rectangles, and cancels the assist
    // when the anchor window goes away, is maximized/fullscreened/
    // minimized, the desktop switches, or Overview opens.
    bool snap_assist_active() const { return snap_assist_.active; }
    std::uint64_t snap_assist_anchor_id() const { return snap_assist_.anchor_id; }
    int snap_assist_slot_index() const {
        return snap_assist_.active ? snap_assist_.next_slot : 0;
    }
    int snap_assist_slot_count() const { return snap_assist_.layout_slots.count; }
    const std::vector<std::uint64_t>& snap_assist_placed_ids() const {
        return snap_assist_.placed_ids;
    }
    RectI snap_assist_slot_rect() const;
    std::vector<std::uint64_t> snap_assist_candidates() const;
    bool begin_snap_assist(std::uint64_t id, SnapLayoutPreset preset);
    bool begin_snap_assist(std::uint64_t id, SnapLayoutPreset preset, SnapEdge first_edge);
    bool snap_assist_pick(std::uint64_t id);
    void cancel_snap_assist();

    // KWin Overview / Present Windows
    bool overview_active() const { return overview_active_; }
    void toggle_overview();
    void exit_overview(std::uint64_t focus_target = 0);

    // Advance all window spring animations by dt seconds; returns true if any active
    bool step_animations(double dt_seconds);

private:
    void recompute_form_factor();
    void apply_form_factor_policy_to_window(WindowNode& win, bool is_new);
    void retarget_window_springs(WindowNode& win, bool animate);
    void animate_layout(WindowNode& win, bool animate);
    void keep_title_visible(RectI& rect) const;
    void compute_overview_layout();
    RectI cascade_geometry(int w, int h) const;

    std::vector<OutputInfo> outputs_;
    std::vector<WindowNode> windows_;
    std::vector<std::uint64_t> mru_order_;

    std::string form_factor_override_ = "auto";
    finn::ui::AdaptiveFormFactor form_factor_ = finn::ui::AdaptiveFormFactor::Desktop;
    bool reduced_motion_ = false;
    bool overview_active_ = false;
    bool show_desktop_active_ = false;

    int desktop_count_ = 4;
    int current_desktop_ = 0;
    int cascade_step_ = 0;
    double ui_scale_ = 1.0;
    int excl_top_ = 0;
    int shell_top_ = 0;
    int excl_bottom_ = 52;  // Desktop docked taskbar height (44px row + 2*4px inset)
    int excl_left_ = 0;
    int excl_right_ = 0;

    std::uint64_t next_id_ = 1;
    std::uint64_t focused_id_ = 0;

    struct SnapAssistState {
        bool active = false;
        SnapLayoutPreset preset = SnapLayoutPreset::HalvesLeft;
        SnapLayoutSlots layout_slots{};
        int next_slot = 0;  // slot the picker fills next
        std::uint64_t anchor_id = 0;
        std::vector<std::uint64_t> placed_ids;  // anchor first, then each pick
    };
    SnapAssistState snap_assist_;
    void cancel_snap_assist_for_anchor(std::uint64_t id);
};

}  // namespace finn::comp

#endif  // FINN_COMP_CORE_WORKSPACE_MODEL_HPP
