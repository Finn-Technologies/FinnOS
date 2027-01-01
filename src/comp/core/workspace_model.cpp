#include "comp/core/workspace_model.hpp"

#include <algorithm>
#include <cmath>
#include <limits>

namespace finn::comp {

std::uint8_t hit_test_window_edges(const RectI& g, int px, int py,
                                   int edge_px, int corner_px) noexcept {
    if (g.width <= 0 || g.height <= 0) return ResizeEdgeNone;
    const int e = std::max(1, edge_px);
    const int c = std::max(e, corner_px);
    if (px < g.x - 2 || px >= g.x + g.width + 2 ||
        py < g.y - 2 || py >= g.y + g.height + 2) {
        return ResizeEdgeNone;
    }

    const int dl = px - g.x;
    const int dr = (g.x + g.width - 1) - px;
    const int dt = py - g.y;
    const int db = (g.y + g.height - 1) - py;

    const bool near_l = dl < e;
    const bool near_r = dr < e;
    const bool near_t = dt < e;
    const bool near_b = db < e;
    if (!near_l && !near_r && !near_t && !near_b) return ResizeEdgeNone;

    std::uint8_t mask = ResizeEdgeNone;
    if (near_l) mask |= ResizeEdgeLeft;
    if (near_r) mask |= ResizeEdgeRight;
    if (near_t) mask |= ResizeEdgeTop;
    if (near_b) mask |= ResizeEdgeBottom;

    // Expand corners so grabbing diagonal resize handles feels effortless.
    if ((near_l || near_r) && dt < c) mask |= ResizeEdgeTop;
    if ((near_l || near_r) && db < c) mask |= ResizeEdgeBottom;
    if ((near_t || near_b) && dl < c) mask |= ResizeEdgeLeft;
    if ((near_t || near_b) && dr < c) mask |= ResizeEdgeRight;
    return mask;
}

WorkspaceModel::WorkspaceModel() {
    OutputInfo def;
    def.id = 1;
    def.name = "default-0";
    def.geometry = {0, 0, 1280, 832};
    def.usable_area = {0, 0, 1280, 780};
    def.scale = 1.0;
    def.refresh_mhz = 60000;
    def.primary = true;
    outputs_.push_back(def);
    recompute_form_factor();
}

void WorkspaceModel::set_outputs(const std::vector<OutputInfo>& outputs) {
    if (outputs.empty()) return;
    outputs_ = outputs;
    set_exclusive_margins(excl_top_, excl_bottom_, excl_left_, excl_right_);
    recompute_form_factor();
}

OutputInfo WorkspaceModel::primary_output() const {
    for (const auto& o : outputs_) {
        if (o.primary) return o;
    }
    return outputs_.empty() ? OutputInfo{} : outputs_.front();
}

void WorkspaceModel::set_form_factor_override(std::string_view override_id) {
    form_factor_override_ = std::string(override_id);
    recompute_form_factor();
}

finn::ui::AdaptiveMetrics WorkspaceModel::form_factor_metrics() const {
    const auto out = primary_output();
    return finn::ui::compute_adaptive_metrics(form_factor_, out.geometry.width,
                                              out.geometry.height);
}

void WorkspaceModel::set_exclusive_margins(int top, int bottom, int left, int right) {
    excl_top_ = std::max(0, top);
    excl_bottom_ = std::max(0, bottom);
    excl_left_ = std::max(0, left);
    excl_right_ = std::max(0, right);
    for (auto& o : outputs_) {
        const int top_px = std::max(excl_top_, std::min(shell_top_, o.geometry.height / 4));
        o.usable_area.x = o.geometry.x + excl_left_;
        o.usable_area.y = o.geometry.y + top_px;
        o.usable_area.width = std::max(160, o.geometry.width - excl_left_ - excl_right_);
        o.usable_area.height = std::max(160, o.geometry.height - top_px - excl_bottom_);
    }
}

void WorkspaceModel::keep_title_visible(RectI& rect) const {
    if (!shell_top_) return;
    const auto area = primary_output().usable_area;
    rect.y = std::max(area.y, rect.y);
    rect.height = std::min(area.height, rect.height);
}

std::vector<std::uint64_t> WorkspaceModel::set_shell_top(int pixels) {
    std::vector<std::uint64_t> changed;
    pixels = std::clamp(pixels, 0, 256);
    if (shell_top_ == pixels) return changed;
    const auto previous = primary_output().usable_area;
    shell_top_ = pixels;
    set_exclusive_margins(excl_top_, excl_bottom_, excl_left_, excl_right_);
    const auto area = primary_output().usable_area;
    if (area == previous) return changed;
    for (auto& w : windows_) {
        if (w.fullscreen) continue;
        auto& g = w.target_geometry;
        const auto old = g;
        if (w.maximized) g = area;
        else if (w.snap != SnapEdge::None)
            g = snap_rect_for(area, w.snap, w.min_width, w.min_height);
        else {
            // A temporary panel must leave the user's original position
            // available when focus changes and the panel disappears.
            if (old.y == previous.y && w.saved_geometry.y < previous.y)
                g = w.saved_geometry;
            keep_title_visible(g);
        }
        if (g == old) continue;
        retarget_window_springs(w, false);
        changed.push_back(w.id);
    }
    return changed;
}

void WorkspaceModel::set_ui_scale(double scale) {
    const double clamped = std::clamp(scale, 0.5, 3.0);
    if (std::abs(clamped - ui_scale_) < 0.001) return;
    const double ratio = clamped / ui_scale_;
    for (auto& w : windows_) {
        auto rescale = [&](RectI& g) {
            const int width = std::max(1, int(std::lround(g.width * ratio)));
            const int height = std::max(1, int(std::lround(g.height * ratio)));
            g.x += (g.width - width) / 2;
            g.y += (g.height - height) / 2;
            g.width = width;
            g.height = height;
        };
        rescale(w.saved_geometry);
        if (!w.fullscreen && !w.maximized && w.snap == SnapEdge::None)
            rescale(w.target_geometry);
    }
    ui_scale_ = clamped;
    recompute_form_factor();
}

void WorkspaceModel::recompute_form_factor() {
    const auto out = primary_output();
    const auto next = finn::ui::resolve_adaptive_form_factor(
        out.geometry.width, out.geometry.height, form_factor_override_, out.tv_hint);
    form_factor_ = next;
    const auto m = finn::ui::compute_adaptive_metrics(form_factor_, out.geometry.width,
                                                      out.geometry.height);
    desktop_count_ = std::max(1, m.virtual_desktop_count);
    current_desktop_ = std::clamp(current_desktop_, 0, desktop_count_ - 1);

    // Update default shell exclusive zones for this form factor (scaled into
    // compositor output pixels). On Desktop, maximized/snapped windows dock
    // the taskbar to its 52 dp unified bar scaled by ui_scale_, so their
    // bottom edge meets its top border with zero gap and zero overlap even
    // when wl_output.scale stays at 1.
    const double scale = out.scale > 1.0 ? std::max(out.scale, ui_scale_) : ui_scale_;
    const int bottom_px =
        (form_factor_ == finn::ui::AdaptiveFormFactor::Desktop)
            ? compute_docked_bar_height(out.geometry.width, scale)
            : static_cast<int>(std::lround(m.bottom_dock_bar_height * scale));
    set_exclusive_margins(static_cast<int>(std::lround(m.top_bar_height * scale)),
                          bottom_px, 0, 0);

    const auto area = primary_output().usable_area;
    auto fit = [&](RectI& g) {
        g.width = std::min(g.width, area.width);
        g.height = std::min(g.height, area.height);
        g.x = std::clamp(g.x, area.x, area.x + area.width - g.width);
        g.y = std::clamp(g.y, area.y, area.y + area.height - g.height);
    };
    for (auto& w : windows_) {
        fit(w.saved_geometry);
        if (w.snap != SnapEdge::None && !w.fullscreen && !w.maximized)
            w.target_geometry = snap_rect_for(area, w.snap, w.min_width, w.min_height);
        else if (!w.fullscreen && !w.maximized)
            fit(w.target_geometry);
        if (w.desktop_index >= desktop_count_) {
            w.desktop_index = desktop_count_ - 1;
        }
        if (w.fullscreen) {
            w.target_geometry = out.geometry;
            retarget_window_springs(w, false);
        } else {
            apply_form_factor_policy_to_window(w, false);
        }
    }
    if (overview_active_) compute_overview_layout();
}

void WorkspaceModel::switch_desktop(int index) {
    const int clamped = std::clamp(index, 0, desktop_count_ - 1);
    if (clamped == current_desktop_) return;
    current_desktop_ = clamped;
    overview_active_ = false;
    // The picker only ever offers windows from the desktop the anchor was
    // snapped on; leaving it ends the assist.
    cancel_snap_assist();
    restore_focus();
}

void WorkspaceModel::restore_focus(std::uint64_t dismissed_overlay) {
    // A menu action may close its source before the new input mask arrives.
    // Leave the dismissed overlay out of the MRU until it takes focus again.
    if (dismissed_overlay != 0) std::erase(mru_order_, dismissed_overlay);
    std::uint64_t next_focus = 0;
    for (std::uint64_t wid : mru_order_) {
        const auto* w = find_window(wid);
        if (w && w->mapped && !w->minimized &&
            (w->desktop_index == current_desktop_ || w->desktop_index < 0)) {
            next_focus = wid;
            break;
        }
    }
    focus_window(next_focus);
}

void WorkspaceModel::switch_desktop_relative(int delta) {
    if (desktop_count_ <= 1) return;
    const int next = (current_desktop_ + delta % desktop_count_ + desktop_count_) % desktop_count_;
    switch_desktop(next);
}

RectI WorkspaceModel::cascade_geometry(int w, int h) const {
    const RectI ua = primary_output().usable_area;
    const int cw = std::clamp(w, 280, std::max(280, ua.width - 24));
    const int ch = std::clamp(h, 200, std::max(200, ua.height - 24));
    const int base_x = ua.x + std::max(12, (ua.width - cw) / 2);
    const int base_y = ua.y + std::max(12, (ua.height - ch) / 2);
    const int offset = (cascade_step_ % 5) * 24 - 24;
    const int x = std::clamp(base_x + offset, ua.x + 12,
                             std::max(ua.x + 12, ua.x + ua.width - cw - 12));
    const int y = std::clamp(base_y + offset, ua.y + 12,
                             std::max(ua.y + 12, ua.y + ua.height - ch - 12));
    return {x, y, cw, ch};
}

void WorkspaceModel::apply_form_factor_policy_to_window(WindowNode& win, bool is_new) {
    const RectI ua = primary_output().usable_area;
    const auto m = form_factor_metrics();
    if (m.window_policy == finn::ui::WindowPolicy::FullscreenCardStack ||
        m.window_policy == finn::ui::WindowPolicy::TenFootFullscreen) {
        win.maximized = true;
        win.target_geometry = ua;
    } else if (m.window_policy == finn::ui::WindowPolicy::HybridSplitAndFloat) {
        if (is_new) {
            // Tablet hybrid: first window fills usable area, second pairs side-by-side 50/50
            std::size_t visible_count = 0;
            for (const auto& other : windows_) {
                if (other.id != win.id && other.mapped && !other.minimized &&
                    other.desktop_index == current_desktop_) {
                    ++visible_count;
                }
            }
            if (visible_count == 0) {
                win.maximized = true;
                win.target_geometry = ua;
            } else {
                const int gap = 8;
                const int half = std::max(320, (ua.width - gap) / 2);
                win.maximized = false;
                win.snap = SnapEdge::Right;
                win.target_geometry = {ua.x + ua.width - half, ua.y, half, ua.height};
                // Snap previous top window to Left half
                for (auto& other : windows_) {
                    if (other.id != win.id && other.mapped && !other.minimized &&
                        other.desktop_index == current_desktop_) {
                        other.maximized = false;
                        other.snap = SnapEdge::Left;
                        other.target_geometry = {ua.x, ua.y, half, ua.height};
                        retarget_window_springs(other, true);
                        break;
                    }
                }
            }
        }
    } else if (win.maximized) {
        win.target_geometry = ua;
    }
    retarget_window_springs(win, !is_new);
}

void WorkspaceModel::retarget_window_springs(WindowNode& win, bool animate) {
    win.layout_elapsed = -1;
    const RectI& g = overview_active_ ? win.overview_geometry : win.target_geometry;
    double target_x = static_cast<double>(g.x);
    double target_y = static_cast<double>(g.y);
    double target_op = 1.0;
    double target_sc = 1.0;
    if (win.minimized) {
        const RectI out_g = primary_output().geometry;
        const double tx = win.has_minimize_target
                              ? static_cast<double>(win.minimize_target_x)
                              : static_cast<double>(out_g.x + out_g.width / 2);
        const double ty = win.has_minimize_target
                              ? static_cast<double>(win.minimize_target_y)
                              : static_cast<double>(out_g.y + out_g.height - 28);
        // Move the window center directly onto the taskbar icon while shrinking.
        target_x = tx - static_cast<double>(g.width) * 0.5;
        target_y = ty - static_cast<double>(g.height) * 0.5;
        target_op = 0.0;
        target_sc = 0.12;
    }
    if (!animate || reduced_motion_) {
        win.spring_x.set(target_x, 0.0);
        win.spring_y.set(target_y, 0.0);
        win.spring_w.set(g.width, 0.0);
        win.spring_h.set(g.height, 0.0);
        win.spring_opacity.set(target_op, 0.0);
        win.spring_scale.set(target_sc, 0.0);
        return;
    }
    win.spring_x.retarget(target_x);
    win.spring_y.retarget(target_y);
    win.spring_w.retarget(g.width);
    win.spring_h.retarget(g.height);
    win.spring_opacity.retarget(target_op);
    win.spring_scale.retarget(target_sc);
}

std::uint64_t WorkspaceModel::add_window(const std::string& title,
                                         int preferred_w,
                                         int preferred_h,
                                         bool server_decorated,
                                         bool xwayland) {
    WindowNode win;
    // Settle at visual precision, not solver precision. The SpringAnimator
    // defaults (1e-4) keep geometry springs alive ~2x past the last visible
    // sub-pixel motion, and while any spring is unsettled the compositor
    // repaints every window and re-blurs every backdrop at refresh rate.
    // 0.5 px / 2 px-per-second is below perception; opacity 1% and scale
    // 0.2% likewise. (Thresholds are unit-relative, so the unitless springs
    // get their own values -- this must NOT become a global default.)
    win.spring_x.set_thresholds(0.5, 2.0);
    win.spring_y.set_thresholds(0.5, 2.0);
    win.spring_w.set_thresholds(0.5, 2.0);
    win.spring_h.set_thresholds(0.5, 2.0);
    win.spring_opacity.set_thresholds(0.01, 0.05);
    win.spring_scale.set_thresholds(0.002, 0.02);
    win.id = next_id_++;
    win.title = title;
    win.desktop_index = current_desktop_;
    win.server_decorated = server_decorated;
    win.xwayland = xwayland;
    win.target_geometry = cascade_geometry(preferred_w, preferred_h);
    win.saved_geometry = win.target_geometry;
    ++cascade_step_;

    windows_.push_back(win);
    mru_order_.insert(mru_order_.begin(), win.id);

    auto& stored = windows_.back();
    apply_form_factor_policy_to_window(stored, true);

    // Clean centered scale entrance: 0.94 -> 1.0 (subtle, crisp, zero jump)
    if (reduced_motion_) {
        retarget_window_springs(stored, false);
    } else {
        stored.spring_x.set(stored.target_geometry.x, 0.0);
        stored.spring_y.set(stored.target_geometry.y, 0.0);
        stored.spring_w.set(stored.target_geometry.width, 0.0);
        stored.spring_h.set(stored.target_geometry.height, 0.0);
        stored.spring_opacity.set(0.0, 0.0);
        stored.spring_scale.set(0.94, 0.0);
        retarget_window_springs(stored, true);
    }

    overview_active_ = false;
    show_desktop_active_ = false;
    focus_window(stored.id);
    return stored.id;
}

bool WorkspaceModel::remove_window(std::uint64_t id) {
    const auto it = std::find_if(windows_.begin(), windows_.end(),
                                 [id](const WindowNode& w) { return w.id == id; });
    if (it == windows_.end()) return false;
    cancel_snap_assist_for_anchor(id);
    windows_.erase(it);
    mru_order_.erase(std::remove(mru_order_.begin(), mru_order_.end(), id),
                     mru_order_.end());
    if (focused_id_ == id) restore_focus();
    if (overview_active_) compute_overview_layout();
    return true;
}

WindowNode* WorkspaceModel::find_window(std::uint64_t id) {
    for (auto& w : windows_) {
        if (w.id == id) return &w;
    }
    return nullptr;
}

const WindowNode* WorkspaceModel::find_window(std::uint64_t id) const {
    for (const auto& w : windows_) {
        if (w.id == id) return &w;
    }
    return nullptr;
}

void WorkspaceModel::focus_window(std::uint64_t id) {
    focused_id_ = id;
    for (auto& w : windows_) {
        w.focused = (w.id == id);
    }
    if (id != 0) {
        mru_order_.erase(std::remove(mru_order_.begin(), mru_order_.end(), id),
                         mru_order_.end());
        mru_order_.insert(mru_order_.begin(), id);
        if (auto* w = find_window(id); w && w->minimized) {
            w->minimized = false;
            retarget_window_springs(*w, true);
        }
    }
}

std::uint64_t WorkspaceModel::topmost_window_at(int x, int y) const {
    std::uint64_t hit = 0;
    int best_z = std::numeric_limits<int>::min();
    for (std::size_t i = 0; i < windows_.size(); ++i) {
        const auto& w = windows_[i];
        if (!w.mapped || w.minimized) continue;
        if (w.desktop_index >= 0 && w.desktop_index != current_desktop_) continue;
        const RectI& g = w.target_geometry;
        if (x < g.x || y < g.y || x >= g.x + g.width || y >= g.y + g.height) continue;
        const int z = w.z_index(static_cast<int>(i) + (w.focused ? 500 : 0));
        if (z > best_z) {
            best_z = z;
            hit = w.id;
        }
    }
    return hit;
}

bool WorkspaceModel::raise_window_at(int x, int y) {
    const std::uint64_t id = topmost_window_at(x, y);
    if (id == 0 || id == focused_id_) return false;
    focus_window(id);
    return true;
}

void WorkspaceModel::cycle_focus(bool forward) {
    std::vector<std::uint64_t> candidates;
    for (std::uint64_t wid : mru_order_) {
        const auto* w = find_window(wid);
        if (w && w->mapped &&
            (w->desktop_index == current_desktop_ || w->desktop_index < 0)) {
            candidates.push_back(wid);
        }
    }
    if (candidates.size() < 2) {
        if (candidates.size() == 1) focus_window(candidates.front());
        return;
    }
    if (forward) {
        focus_window(candidates[1]);
    } else {
        focus_window(candidates.back());
    }
}

void WorkspaceModel::move_window(std::uint64_t id, int x, int y, bool animate) {
    auto* w = find_window(id);
    if (!w) return;
    w->maximized = false;
    w->snap = SnapEdge::None;
    w->target_geometry.x = x;
    w->target_geometry.y = y;
    keep_title_visible(w->target_geometry);
    w->saved_geometry = w->target_geometry;
    retarget_window_springs(*w, animate);
}

bool WorkspaceModel::commit_surface_size(std::uint64_t id, int width, int height) {
    auto* w = find_window(id);
    if (!w || width <= 0 || height <= 0 || w->fullscreen) return false;
    const bool first = !w->initial_size_committed;
    w->initial_size_committed = true;
    if (w->maximized || w->snap != SnapEdge::None) return false;

    // A fixed-size dialog may be smaller than the interactive resize floor.
    // A late scale change may also grow a window beyond the usable area.
    const auto ua = primary_output().usable_area;
    const int inset = w->content_inset(ui_scale_);
    width = std::min(width, ua.width);
    height = std::min(height, ua.height - inset) + inset;
    auto& g = w->target_geometry;
    if (!first && g.width == width && g.height == height) return false;
    const bool centered = first || (g.x == ua.x + (ua.width - g.width) / 2 &&
                                    g.y == ua.y + (ua.height - g.height) / 2);
    g.width = width;
    g.height = height;
    g.x = centered ? ua.x + (ua.width - width) / 2 : std::clamp(g.x, ua.x, ua.x + ua.width - width);
    g.y = centered ? ua.y + (ua.height - height) / 2 : std::clamp(g.y, ua.y, ua.y + ua.height - height);
    w->saved_geometry = g;
    retarget_window_springs(*w, false);
    return true;
}

void WorkspaceModel::resize_window_rect(std::uint64_t id, int x, int y,
                                        int width, int height, bool animate) {
    auto* w = find_window(id);
    if (!w) return;
    w->layout_elapsed = -1;
    w->maximized = false;
    w->fullscreen = false;
    w->snap = SnapEdge::None;
    w->target_geometry.x = x;
    w->target_geometry.y = y;
    w->target_geometry.width = std::max(w->min_width, width);
    w->target_geometry.height = std::max(w->min_height, height);
    keep_title_visible(w->target_geometry);
    w->saved_geometry = w->target_geometry;
    retarget_window_springs(*w, animate);
}

void WorkspaceModel::set_window_min_size(std::uint64_t id, int min_w, int min_h) {
    auto* w = find_window(id);
    if (!w) return;
    w->min_width = std::max(280, min_w > 0 ? min_w : 380);
    w->min_height = std::max(200, min_h > 0 ? min_h : 280);
}

void WorkspaceModel::restore_for_drag(std::uint64_t id, int x, int y) {
    auto* w = find_window(id);
    if (!w) return;
    const int rw = w->saved_geometry.width > 0 ? w->saved_geometry.width : 800;
    const int rh = w->saved_geometry.height > 0 ? w->saved_geometry.height : 500;
    w->layout_elapsed = -1;
    w->maximized = false;
    w->fullscreen = false;
    w->snap = SnapEdge::None;
    w->target_geometry = {x, y, rw, rh};
    keep_title_visible(w->target_geometry);
    w->saved_geometry = w->target_geometry;
    if (reduced_motion_) {
        retarget_window_springs(*w, false);
    } else {
        // Pin position to the pointer immediately while smoothly shrinking size
        // back to the restored windowed dimensions.
        w->spring_x.set(static_cast<double>(x), 0.0);
        w->spring_y.set(static_cast<double>(w->target_geometry.y), 0.0);
        w->spring_w.retarget(static_cast<double>(rw));
        w->spring_h.retarget(static_cast<double>(w->target_geometry.height));
    }
}

void WorkspaceModel::animate_layout(WindowNode& w, bool animate) {
    retarget_window_springs(w, animate);
    if (!animate || reduced_motion_ || w.minimized || overview_active_) return;
    w.start_x = w.spring_x.value();
    w.start_y = w.spring_y.value();
    w.start_width = w.spring_w.value();
    w.start_height = w.spring_h.value();
    w.layout_elapsed = 0;
}

void WorkspaceModel::set_maximized(std::uint64_t id, bool maximized) {
    auto* w = find_window(id);
    if (!w || w->maximized == maximized) return;
    // While fullscreen, maximize describes the layout to restore on exit.
    if (w->fullscreen) {
        w->maximized = maximized;
        if (maximized) w->snap = SnapEdge::None;
        return;
    }
    if (maximized) cancel_snap_assist_for_anchor(id);
    if (maximized) {
        if (!w->fullscreen && w->snap == SnapEdge::None) {
            w->saved_geometry = w->target_geometry;
        }
        w->maximized = true;
        w->snap = SnapEdge::None;
        w->target_geometry = primary_output().usable_area;
    } else {
        w->maximized = false;
        w->target_geometry = w->saved_geometry;
        keep_title_visible(w->target_geometry);
    }
    animate_layout(*w, true);
}

void WorkspaceModel::toggle_maximize(std::uint64_t id) {
    if (const auto* w = find_window(id)) {
        set_maximized(id, !w->maximized);
    }
}

void WorkspaceModel::set_fullscreen(std::uint64_t id, bool fullscreen, bool animate) {
    auto* w = find_window(id);
    if (!w) return;
    if (fullscreen) cancel_snap_assist_for_anchor(id);
    if (fullscreen) {
        if (!w->fullscreen && !w->maximized && w->snap == SnapEdge::None) {
            w->saved_geometry = w->target_geometry;
        }
        w->fullscreen = true;
        w->target_geometry = primary_output().geometry;
        animate_layout(*w, animate);
    } else if (w->fullscreen) {
        w->fullscreen = false;
        const auto area = primary_output().usable_area;
        if (w->maximized) w->target_geometry = area;
        else if (w->snap != SnapEdge::None)
            w->target_geometry = snap_rect_for(area, w->snap, w->min_width, w->min_height);
        else w->target_geometry = w->saved_geometry;
        keep_title_visible(w->target_geometry);
        animate_layout(*w, animate);
    }
}

void WorkspaceModel::set_minimized(std::uint64_t id, bool minimized) {
    auto* w = find_window(id);
    if (!w || w->minimized == minimized) return;
    if (minimized) cancel_snap_assist_for_anchor(id);
    w->minimized = minimized;
    retarget_window_springs(*w, true);
    if (minimized && focused_id_ == id) {
        focused_id_ = 0;
        w->focused = false;
        for (std::uint64_t wid : mru_order_) {
            if (wid != id) {
                if (auto* next = find_window(wid);
                    next && next->mapped && !next->minimized &&
                    next->desktop_index == current_desktop_) {
                    focus_window(wid);
                    break;
                }
            }
        }
    }
}

void WorkspaceModel::set_minimize_target(std::uint64_t id, int cx, int cy) {
    auto* w = find_window(id);
    if (!w) return;
    w->has_minimize_target = true;
    w->minimize_target_x = cx;
    w->minimize_target_y = cy;
}

void WorkspaceModel::snap_window(std::uint64_t id, SnapEdge edge) {
    auto* w = find_window(id);
    if (!w) return;
    if (w->snap == SnapEdge::None && !w->maximized && !w->fullscreen) {
        w->saved_geometry = w->target_geometry;
    }
    w->maximized = false;
    w->snap = edge;
    if (edge == SnapEdge::None) {
        w->target_geometry = w->saved_geometry;
        keep_title_visible(w->target_geometry);
    } else {
        w->target_geometry = snap_rect_for(primary_output().usable_area, edge,
                                           w->min_width, w->min_height);
    }
    retarget_window_springs(*w, true);
}

void WorkspaceModel::cancel_snap_assist_for_anchor(std::uint64_t id) {
    if (snap_assist_.active && snap_assist_.anchor_id == id) {
        cancel_snap_assist();
    }
}

void WorkspaceModel::cancel_snap_assist() {
    snap_assist_ = SnapAssistState{};
}

RectI WorkspaceModel::snap_assist_slot_rect() const {
    if (!snap_assist_.active) return RectI{};
    const auto* anchor = find_window(snap_assist_.anchor_id);
    const int min_w = anchor ? anchor->min_width : 0;
    const int min_h = anchor ? anchor->min_height : 0;
    const int idx = std::clamp(snap_assist_.next_slot, 0, snap_assist_.layout_slots.count - 1);
    return snap_layout_slot_rect_for(primary_output().usable_area, snap_assist_.preset,
                                     snap_assist_.layout_slots.edges[static_cast<std::size_t>(idx)],
                                     min_w, min_h);
}

std::vector<std::uint64_t> WorkspaceModel::snap_assist_candidates() const {
    std::vector<std::uint64_t> out;
    if (!snap_assist_.active) return out;
    const auto placed = [&snap_assist = snap_assist_](std::uint64_t id) {
        return std::find(snap_assist.placed_ids.begin(), snap_assist.placed_ids.end(),
                         id) != snap_assist.placed_ids.end();
    };
    for (std::uint64_t wid : mru_order_) {
        if (wid == snap_assist_.anchor_id || placed(wid)) continue;
        const auto* w = find_window(wid);
        if (!w || !w->mapped || w->fullscreen || w->minimized) continue;
        if (w->desktop_index >= 0 && w->desktop_index != current_desktop_) continue;
        out.push_back(wid);
    }
    return out;
}

bool WorkspaceModel::begin_snap_assist(std::uint64_t id, SnapLayoutPreset preset) {
    SnapLayoutSlots layout_slots = snap_layout_slots(preset);
    if (layout_slots.count == 0) return false;
    return begin_snap_assist(id, preset, layout_slots.edges[0]);
}

bool WorkspaceModel::begin_snap_assist(std::uint64_t id, SnapLayoutPreset preset,
                                       SnapEdge first_edge) {
    auto* w = find_window(id);
    if (!w) return false;
    SnapLayoutSlots layout_slots = snap_layout_slots(preset);
    if (layout_slots.count <= 1) {
        snap_window(id, layout_slots.count == 1 ? layout_slots.edges[0] : first_edge);
        cancel_snap_assist();
        return false;
    }
    // Rotate so the corner/edge the user actually chose fills first and
    // the picker walks the remaining slots clockwise from there.
    int start = 0;
    for (int i = 0; i < layout_slots.count; ++i) {
        if (layout_slots.edges[static_cast<std::size_t>(i)] == first_edge) {
            start = i;
            break;
        }
    }
    if (start > 0) {
        std::rotate(layout_slots.edges.begin(), layout_slots.edges.begin() + start,
                    layout_slots.edges.begin() + layout_slots.count);
    }
    if (w->fullscreen) set_fullscreen(id, false, false);
    snap_window(id, layout_slots.edges[0]);
    snap_assist_ = SnapAssistState{};
    snap_assist_.active = true;
    snap_assist_.preset = preset;
    snap_assist_.layout_slots = layout_slots;
    snap_assist_.next_slot = 1;
    snap_assist_.anchor_id = id;
    snap_assist_.placed_ids.push_back(id);
    return true;
}

bool WorkspaceModel::snap_assist_pick(std::uint64_t id) {
    if (!snap_assist_.active) return false;
    const std::vector<std::uint64_t> candidates = snap_assist_candidates();
    if (std::find(candidates.begin(), candidates.end(), id) == candidates.end()) {
        return false;
    }
    auto* w = find_window(id);
    if (!w) return false;
    const RectI ua = primary_output().usable_area;
    const int slot = snap_assist_.next_slot;
    const SnapEdge edge = snap_assist_.layout_slots.edges[static_cast<std::size_t>(slot)];
    const RectI rect = snap_layout_slot_rect_for(ua, snap_assist_.preset, edge,
                                                 w->min_width, w->min_height);
    if (w->snap == SnapEdge::None && !w->maximized && !w->fullscreen) {
        w->saved_geometry = w->target_geometry;
    }
    w->fullscreen = false;
    w->maximized = false;
    w->minimized = false;
    w->snap = edge;
    w->target_geometry = rect;
    snap_assist_.placed_ids.push_back(id);
    ++snap_assist_.next_slot;
    if (snap_assist_.next_slot >= snap_assist_.layout_slots.count) {
        snap_assist_.active = false;
        snap_assist_.anchor_id = 0;
    }
    focus_window(id);
    retarget_window_springs(*w, true);
    return true;
}

void WorkspaceModel::toggle_show_desktop() {
    show_desktop_active_ = !show_desktop_active_;
    if (show_desktop_active_) cancel_snap_assist();
    for (auto& w : windows_) {
        if (w.desktop_index == current_desktop_ || w.desktop_index < 0) {
            w.minimized = show_desktop_active_;
            retarget_window_springs(w, true);
        }
    }
}

void WorkspaceModel::compute_overview_layout() {
    std::vector<WindowNode*> visible;
    for (auto& w : windows_) {
        if (w.mapped && (w.desktop_index == current_desktop_ || w.desktop_index < 0)) {
            visible.push_back(&w);
        }
    }
    if (visible.empty()) return;

    const RectI ua = primary_output().usable_area;
    const int n = static_cast<int>(visible.size());
    const int cols = std::max(1, static_cast<int>(std::ceil(std::sqrt(static_cast<double>(n)))));
    const int rows = std::max(1, (n + cols - 1) / cols);
    const int pad = 32;
    const int gap = 20;
    const int cell_w = std::max(160, (ua.width - pad * 2 - gap * (cols - 1)) / cols);
    const int cell_h = std::max(120, (ua.height - pad * 2 - gap * (rows - 1)) / rows);

    for (int i = 0; i < n; ++i) {
        const int r = i / cols;
        const int c = i % cols;
        auto* w = visible[static_cast<std::size_t>(i)];
        w->overview_geometry = {
            ua.x + pad + c * (cell_w + gap),
            ua.y + pad + r * (cell_h + gap),
            cell_w,
            cell_h,
        };
        retarget_window_springs(*w, true);
    }
}

void WorkspaceModel::toggle_overview() {
    if (overview_active_) {
        exit_overview(focused_id_);
    } else {
        cancel_snap_assist();
        overview_active_ = true;
        compute_overview_layout();
    }
}

void WorkspaceModel::exit_overview(std::uint64_t focus_target) {
    overview_active_ = false;
    for (auto& w : windows_) {
        retarget_window_springs(w, true);
    }
    if (focus_target != 0) focus_window(focus_target);
}

bool WorkspaceModel::step_animations(double dt_seconds) {
    bool any_active = false;
    const double dt = std::clamp(dt_seconds, 0.001, 0.05);
    for (auto& w : windows_) {
        if (w.layout_elapsed >= 0) {
            // One clock keeps all four edges aligned, even after a reversal.
            w.layout_elapsed += dt;
            // Peak velocity at one quarter, followed by a soft, non-overshooting landing.
            const double duration = w.maximized || w.fullscreen ? 0.44 : 0.40;
            const double t = reduced_motion_ ? 1.0 : std::min(1.0, w.layout_elapsed / duration);
            const double u = 1.0 - t;
            const double progress = 1.0 - u * u * u * u * (1.0 + 4.0 * t);
            auto advance = [progress](auto& spring, double start) {
                const double end = spring.target();
                spring.set(std::lerp(start, end, progress));
                spring.retarget(end);
            };
            advance(w.spring_x, w.start_x);
            advance(w.spring_y, w.start_y);
            advance(w.spring_w, w.start_width);
            advance(w.spring_h, w.start_height);
            if (t >= 1.0) w.layout_elapsed = -1;
            any_active = true;
        } else {
            if (!w.spring_x.settled()) { w.spring_x.step(dt); any_active = true; }
            if (!w.spring_y.settled()) { w.spring_y.step(dt); any_active = true; }
            if (!w.spring_w.settled()) { w.spring_w.step(dt); any_active = true; }
            if (!w.spring_h.settled()) { w.spring_h.step(dt); any_active = true; }
        }
        if (!w.spring_opacity.settled()) { w.spring_opacity.step(dt); any_active = true; }
        if (!w.spring_scale.settled()) { w.spring_scale.step(dt); any_active = true; }
    }
    return any_active;
}

}  // namespace finn::comp
