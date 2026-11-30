// Pure C++20 ASan/UBSan unit tests for finn-comp core:
// SceneStack, WorkspaceModel (Desktop/Tablet/Mobile/TV policies, virtual
// desktops, snapping, Overview, spring physics), and InputRouter (shortcuts,
// edge gestures, auto-lock, and session-lock security gating).

#include "comp/core/backdrop_crop.hpp"
#include "comp/core/input_router.hpp"
#include "comp/core/pointer_morph.hpp"
#include "comp/core/scene_stack.hpp"
#include "comp/core/workspace_model.hpp"

#include <cmath>
#include <cstdio>

namespace {

#define CHECK(cond)                                                        \
    do {                                                                   \
        if (!(cond)) {                                                     \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,    \
                         __LINE__, #cond);                                 \
            return false;                                                  \
        }                                                                  \
    } while (false)

bool test_scene_stack_order_and_lock() {
    using finn::comp::SceneLayer;
    CHECK(finn::comp::layer_z_base(SceneLayer::Background) <
          finn::comp::layer_z_base(SceneLayer::LayerBackground));
    CHECK(finn::comp::layer_z_base(SceneLayer::LayerBackground) <
          finn::comp::layer_z_base(SceneLayer::LayerBottom));
    CHECK(finn::comp::layer_z_base(SceneLayer::LayerBottom) <
          finn::comp::layer_z_base(SceneLayer::Toplevels));
    CHECK(finn::comp::layer_z_base(SceneLayer::Toplevels) <
          finn::comp::layer_z_base(SceneLayer::LayerTop));
    CHECK(finn::comp::layer_z_base(SceneLayer::LayerTop) <
          finn::comp::layer_z_base(SceneLayer::Fullscreen));
    CHECK(finn::comp::layer_z_base(SceneLayer::Fullscreen) <
          finn::comp::layer_z_base(SceneLayer::LayerOverlay));
    CHECK(finn::comp::layer_z_base(SceneLayer::LayerOverlay) <
          finn::comp::layer_z_base(SceneLayer::SessionLock));

    CHECK(!finn::comp::layer_accepts_input(SceneLayer::Toplevels, true));
    CHECK(!finn::comp::layer_accepts_input(SceneLayer::LayerTop, true));
    CHECK(finn::comp::layer_accepts_input(SceneLayer::SessionLock, true));
    CHECK(finn::comp::layer_accepts_input(SceneLayer::Toplevels, false));
    return true;
}

bool test_workspace_desktop_and_virtual_desktops() {
    finn::comp::WorkspaceModel ws;
    CHECK(ws.form_factor() == finn::ui::AdaptiveFormFactor::Desktop);
    CHECK(ws.desktop_count() == 4);
    CHECK(ws.current_desktop() == 0);

    const auto w1 = ws.add_window("First", 700, 480);
    const auto w2 = ws.add_window("Second", 700, 480);
    CHECK(ws.focused_window_id() == w2);

    ws.cycle_focus(true);
    CHECK(ws.focused_window_id() == w1);

    ws.snap_window(w1, finn::comp::SnapEdge::Left);
    CHECK(ws.find_window(w1)->snap == finn::comp::SnapEdge::Left);
    CHECK(ws.find_window(w1)->target_geometry.x == 0);
    CHECK(ws.find_window(w1)->target_geometry.width < 700);

    ws.toggle_overview();
    CHECK(ws.overview_active());
    CHECK(ws.find_window(w1)->overview_geometry.width > 100);
    CHECK(ws.find_window(w2)->overview_geometry.x != ws.find_window(w1)->overview_geometry.x);
    ws.exit_overview(w2);
    CHECK(!ws.overview_active());
    CHECK(ws.focused_window_id() == w2);

    // Step springs to settle
    for (int i = 0; i < 200; ++i) ws.step_animations(0.008);
    CHECK(std::fabs(ws.find_window(w2)->spring_opacity.value() - 1.0) < 0.01);

    ws.switch_desktop(1);
    CHECK(ws.current_desktop() == 1);
    CHECK(ws.focused_window_id() == 0);
    ws.switch_desktop(0);
    CHECK(ws.focused_window_id() == w2);
    return true;
}

bool test_workspace_adaptive_form_factors() {
    finn::comp::WorkspaceModel ws;

    // Tablet hybrid: 1st window fills usable area, 2nd triggers 50/50 split!
    ws.set_outputs({{1, "tablet-0", {0, 0, 900, 1200}, {0, 32, 900, 1100}, 2.0, 120000, false, true}});
    CHECK(ws.form_factor() == finn::ui::AdaptiveFormFactor::Tablet);
    const auto t1 = ws.add_window("Pane A", 500, 500);
    CHECK(ws.find_window(t1)->maximized);
    const auto t2 = ws.add_window("Pane B", 500, 500);
    CHECK(ws.find_window(t1)->snap == finn::comp::SnapEdge::Left);
    CHECK(ws.find_window(t2)->snap == finn::comp::SnapEdge::Right);

    // Mobile card stack: edge-to-edge fullscreen, 1 desktop
    ws.set_outputs({{1, "phone-0", {0, 0, 390, 844}, {0, 34, 390, 786}, 3.0, 120000, false, true}});
    CHECK(ws.form_factor() == finn::ui::AdaptiveFormFactor::Mobile);
    CHECK(ws.desktop_count() == 1);
    CHECK(ws.find_window(t2)->maximized);

    // TV 10-foot Bigscreen mode
    ws.set_outputs({{1, "hdmi-tv", {0, 0, 1920, 1080}, {0, 72, 1920, 1008}, 1.0, 60000, true, true}});
    CHECK(ws.form_factor() == finn::ui::AdaptiveFormFactor::TV);
    CHECK(ws.form_factor_metrics().dpad_focus_navigation);
    CHECK(ws.form_factor_metrics().type_scale == 1.5);
    return true;
}

bool test_input_router_and_lock_security() {
    finn::comp::InputRouter router;
    using namespace finn::comp;

    // Unlocked shortcuts
    CHECK(router.match_key(ModSuper, keys::kKey_l, false) == ShortcutAction::RequestLock);
    CHECK(router.match_key(ModAlt, keys::kKey_space, false) == ShortcutAction::ToggleSearch);
    CHECK(router.match_key(ModSuper, keys::kKey_Tab, false) == ShortcutAction::ToggleOverview);
    CHECK(router.match_key(ModAlt, keys::kKey_Tab, false) == ShortcutAction::CycleFocusForward);
    CHECK(router.match_key(ModAlt | ModShift, keys::kKey_Tab, false) == ShortcutAction::CycleFocusBackward);
    CHECK(router.match_key(ModCtrl | ModAlt, keys::kKey_Right, false) == ShortcutAction::SwitchDesktopNext);

    // Locked: ALL WM shortcuts MUST be blocked except rescue VT2
    CHECK(router.match_key(ModSuper, keys::kKey_q, true) == ShortcutAction::None);
    CHECK(router.match_key(ModAlt, keys::kKey_F4, true) == ShortcutAction::None);
    CHECK(router.match_key(ModAlt, keys::kKey_Tab, true) == ShortcutAction::None);
    CHECK(router.match_key(ModSuper, keys::kKey_d, true) == ShortcutAction::None);
    CHECK(router.match_key(ModCtrl | ModAlt, keys::kKey_F2, true) == ShortcutAction::SwitchVT2);

    // Edge gestures
    CHECK(router.recognize_edge_swipe(195, 840, 195, 700, 390, 844, false) ==
          ShortcutAction::EdgeSwipeHome);
    CHECK(router.recognize_edge_swipe(320, 10, 320, 120, 390, 844, false) ==
          ShortcutAction::EdgeSwipeQuickSettings);
    CHECK(router.recognize_edge_swipe(6, 400, 120, 400, 390, 844, false) ==
          ShortcutAction::EdgeSwipeBack);
    CHECK(router.recognize_edge_swipe(195, 840, 195, 700, 390, 844, true) ==
          ShortcutAction::None);

    // Multi-finger trackpad gestures (unlocked & locked gating)
    CHECK(router.recognize_trackpad_swipe(3, 0, -90, false) == ShortcutAction::ToggleOverview);
    CHECK(router.recognize_trackpad_swipe(3, 0, 90, false) == ShortcutAction::ToggleShowDesktop);
    CHECK(router.recognize_trackpad_swipe(3, -90, 0, false) == ShortcutAction::SwitchDesktopNext);
    CHECK(router.recognize_trackpad_swipe(3, 90, 0, false) == ShortcutAction::SwitchDesktopPrev);
    CHECK(router.recognize_trackpad_swipe(4, 0, -90, false) == ShortcutAction::ToggleLauncher);
    CHECK(router.recognize_trackpad_swipe(4, -90, 0, false) == ShortcutAction::CycleFocusForward);
    CHECK(router.recognize_trackpad_swipe(4, 90, 0, false) == ShortcutAction::CycleFocusBackward);
    CHECK(router.recognize_trackpad_swipe(3, 0, -90, true) == ShortcutAction::None);
    CHECK(router.recognize_trackpad_pinch(3, 0.65, false) == ShortcutAction::ToggleOverview);
    CHECK(router.recognize_trackpad_pinch(3, 1.35, false) == ShortcutAction::ToggleShowDesktop);
    CHECK(router.recognize_trackpad_pinch(3, 0.65, true) == ShortcutAction::None);

    // Auto-lock timer
    CHECK(!InputRouter::should_auto_lock(600000, 0, 0, false));       // 0 = never
    CHECK(!InputRouter::should_auto_lock(299000, 0, 5, false));       // < 5 min
    CHECK(InputRouter::should_auto_lock(300000, 0, 5, false));        // == 5 min
    CHECK(!InputRouter::should_auto_lock(999999, 0, 5, true));        // already locked
    return true;
}

bool test_pointer_morph_and_loading_animation() {
    using namespace finn::comp;

    // 1. Canonical name round-trip & XCursor aliases
    CHECK(pointer_shape_from_name("left_ptr") == PointerShape::Default);
    CHECK(pointer_shape_from_name("hand2") == PointerShape::Pointer);
    CHECK(pointer_shape_from_name("watch") == PointerShape::Loading);
    CHECK(pointer_shape_from_name("progress") == PointerShape::Loading);
    CHECK(pointer_shape_from_name("xterm") == PointerShape::Text);
    CHECK(pointer_shape_from_name("crosshair") == PointerShape::Cross);
    CHECK(pointer_shape_from_name("zoom-in") == PointerShape::ZoomIn);
    CHECK(pointer_shape_from_name("zoom-out") == PointerShape::ZoomOut);
    CHECK(pointer_shape_from_name("ew-resize") == PointerShape::ResizeEW);
    CHECK(pointer_shape_from_name("ns-resize") == PointerShape::ResizeNS);
    CHECK(pointer_shape_from_name("nwse-resize") == PointerShape::ResizeNWSE);
    CHECK(pointer_shape_from_name("nesw-resize") == PointerShape::ResizeNESW);
    CHECK(pointer_shape_from_name("fleur") == PointerShape::Move);
    CHECK(pointer_shape_from_name("not-allowed") == PointerShape::Forbidden);

    for (int i = 0; i < kPointerShapeCount; ++i) {
        const auto s = static_cast<PointerShape>(i);
        CHECK(pointer_shape_from_name(pointer_shape_name(s)) == s);
    }

    // 2. Canonical Figma frame geometry checks
    const auto def = build_pointer_frame(PointerShape::Default, 0.0);
    CHECK(def.fill_alpha > 0.99);
    CHECK(std::fabs(def.hot_x - 5.0) < 1e-6);
    CHECK(std::fabs(def.hot_y - 5.0) < 1e-6);

    const auto txt = build_pointer_frame(PointerShape::Text, 0.0);
    CHECK(txt.fill_alpha < 0.01);
    CHECK(txt.strokes[0].opacity > 0.99);
    CHECK(std::fabs(txt.strokes[0].width - 1.25) < 1e-6);
    CHECK(std::fabs(txt.hot_x - 14.0) < 1e-6);

    const auto load0 = build_pointer_frame(PointerShape::Loading, 0.0);
    const auto load1 = build_pointer_frame(PointerShape::Loading, 0.785398);  // 45 deg
    // All 8 Figma radial ticks must be visible with graduated widths/opacities
    for (int i = 0; i < 8; ++i) {
        CHECK(load0.strokes[i].opacity > 0.25);
        CHECK(load0.strokes[i].width >= 0.89);
    }
    CHECK(load0.strokes[0].width > load0.strokes[7].width);
    CHECK(load0.strokes[0].opacity > load0.strokes[7].opacity);
    // Rotating Loading moves tick endpoints
    CHECK(std::hypot(load1.strokes[0].pts[0].x - load0.strokes[0].pts[0].x,
                     load1.strokes[0].pts[0].y - load0.strokes[0].pts[0].y) > 2.0);

    // 3. Spring morph controller: Default -> Text
    PointerMorphController ctrl;
    CHECK(!ctrl.is_animating());
    ctrl.set_target(PointerShape::Text);
    CHECK(ctrl.is_animating());
    CHECK(ctrl.target_shape() == PointerShape::Text);

    // Step mid-morph (~50ms): hotspot & fill_alpha must be strictly between Default and Text
    for (int i = 0; i < 4; ++i) ctrl.step(0.016);
    const auto mid = ctrl.evaluate();
    CHECK(mid.hot_x > 5.2 && mid.hot_x < 13.8);
    CHECK(mid.fill_alpha > 0.02 && mid.fill_alpha < 0.98);
    CHECK(mid.strokes[0].opacity > 0.02 && mid.strokes[0].opacity < 0.98);

    // Mid-flight C1 retarget to ZoomIn: immediate evaluate() must stay continuous with `mid`
    ctrl.set_target(PointerShape::ZoomIn);
    const auto retargeted = ctrl.evaluate();
    CHECK(std::fabs(retargeted.hot_x - mid.hot_x) < 1e-4);
    CHECK(std::fabs(retargeted.fill_alpha - mid.fill_alpha) < 1e-4);

    // Settle ZoomIn
    for (int i = 0; i < 120; ++i) ctrl.step(0.016);
    CHECK(!ctrl.is_animating());
    const auto zoom = ctrl.evaluate();
    CHECK(std::fabs(zoom.hot_x - 13.0) < 0.05);
    CHECK(zoom.strokes[0].opacity > 0.99);  // '+' vertical bar present

    // 4. Self-animating Loading pointer stays animating indefinitely and rotates smoothly
    ctrl.set_target(PointerShape::Loading);
    for (int i = 0; i < 120; ++i) ctrl.step(0.016);
    CHECK(ctrl.is_animating());  // Loading MUST stay animating even after morph settles!
    const double ang_a = ctrl.loading_angle_rad();
    ctrl.step(0.05);
    const double ang_b = ctrl.loading_angle_rad();
    CHECK(std::fabs(ang_b - ang_a) > 0.1);

    // Switching back to Default stops animation once settled
    ctrl.set_target(PointerShape::Default);
    for (int i = 0; i < 120; ++i) ctrl.step(0.016);
    CHECK(!ctrl.is_animating());

    // 5. Reduced motion snaps switches immediately while Loading still rotates gently
    ctrl.set_reduced_motion(true);
    ctrl.set_target(PointerShape::Cross);
    CHECK(!ctrl.is_animating());
    CHECK(ctrl.evaluate().strokes[1].opacity > 0.99);

    ctrl.set_target(PointerShape::Loading);
    CHECK(ctrl.is_animating());
    const double rm_a = ctrl.loading_angle_rad();
    ctrl.step(0.1);
    CHECK(std::fabs(ctrl.loading_angle_rad() - rm_a) > 0.05);

    return true;
}

bool test_raise_on_interaction() {
    finn::comp::WorkspaceModel ws;
    const auto w1 = ws.add_window("Editor", 400, 300);
    const auto w2 = ws.add_window("Browser", 400, 300);
    ws.move_window(w1, 100, 100, false);
    ws.move_window(w2, 200, 200, false);

    // The newest window is on top and receives the point first.
    CHECK(ws.topmost_window_at(250, 250) == w2);
    // A point only the lower window covers still resolves to that window.
    CHECK(ws.topmost_window_at(110, 110) == w1);
    // Empty desktop resolves to nothing.
    CHECK(ws.topmost_window_at(1200, 700) == 0);

    // Interacting with the lower window raises it above every other window.
    CHECK(ws.raise_window_at(110, 110));
    CHECK(ws.focused_window_id() == w1);
    CHECK(ws.topmost_window_at(250, 250) == w1);
    // Pressing the already-focused window is a no-op, not a restack.
    CHECK(!ws.raise_window_at(150, 150));

    // Minimized windows are not interactable and never win the hit test.
    ws.set_minimized(w1, true);
    CHECK(ws.topmost_window_at(250, 250) == w2);
    CHECK(ws.topmost_window_at(110, 110) == 0);

    // Windows on another virtual desktop are not reachable either.
    ws.set_minimized(w1, false);
    ws.move_window(w1, 100, 100, false);
    ws.switch_desktop(1);
    CHECK(ws.topmost_window_at(110, 110) == 0);
    ws.switch_desktop(0);
    CHECK(ws.topmost_window_at(110, 110) == w1);
    return true;
}

// The frost has to sample the pixels it is covering: the crop starts on whole
// sampled pixels, the surface's offset from that grid is kept as a residual for
// the upscale, and one sampled pixel covers exactly four screen pixels.
bool test_backdrop_crop_alignment() {
    using finn::comp::BackdropCrop;
    using finn::comp::backdrop_crop;
    using finn::comp::backdrop_sample_extent;
    using finn::comp::kBackdropMarginPx;

    // Real glass positions: a docked bar at 0, pills and popovers at arbitrary
    // places, and a full-width overlay.
    for (const double x : {0.0, 1.0, 2.0, 3.0, 61.0, 1234.0, 1237.0, 1279.0}) {
        for (const double w : {52.0, 160.0, 322.0, 421.0, 1280.0}) {
            const BackdropCrop c = backdrop_crop(x, 780.0, w, 52.0);
            // Grid origin plus the residual is the surface's own x, exactly.
            CHECK(std::abs(static_cast<double>(c.origin_x) * 4.0 + c.residual_x - x) < 1e-9);
            CHECK(std::abs(static_cast<double>(c.origin_y) * 4.0 + c.residual_y - 780.0) < 1e-9);
            // The residual never reaches a whole sampled pixel, so the crop
            // cannot fall a pixel behind the surface.
            CHECK(c.residual_x >= 0.0 && c.residual_x < 4.0);
            CHECK(c.residual_y >= 0.0 && c.residual_y < 4.0);
            // The sample covers the surface from the grid origin, offset too.
            CHECK(backdrop_sample_extent(c.width) >= w + c.residual_x);
            CHECK(backdrop_sample_extent(c.height) >= 52.0 + c.residual_y);
            CHECK(c.canvas_width == c.width + 2 * kBackdropMarginPx);
            CHECK(c.canvas_height == c.height + 2 * kBackdropMarginPx);
        }
    }

    const BackdropCrop whole = backdrop_crop(1024.0, 512.0, 320.0, 44.0);
    CHECK(whole.origin_x == 256 && whole.origin_y == 128);
    CHECK(whole.residual_x == 0.0 && whole.residual_y == 0.0);
    CHECK(whole.width == 80 && whole.height == 11);
    CHECK(std::abs(backdrop_sample_extent(80) - 320.0) < 1e-9);

    // A surface off the grid keeps its offset as a residual that the item
    // subtracts when it scales the sample up, instead of snapping the crop.
    const BackdropCrop partial = backdrop_crop(1025.0, 513.0, 320.0, 44.0);
    CHECK(partial.origin_x == 256 && partial.origin_y == 128);
    CHECK(std::abs(partial.residual_x - 1.0) < 1e-9);
    CHECK(std::abs(partial.residual_y - 1.0) < 1e-9);
    CHECK(partial.width == 81 && partial.height == 12);  // ceil((w + residual) / 4)
    return true;
}

}  // namespace

int main() {
    bool ok = true;
    ok &= test_scene_stack_order_and_lock();
    ok &= test_workspace_desktop_and_virtual_desktops();
    ok &= test_workspace_adaptive_form_factors();
    ok &= test_input_router_and_lock_security();
    ok &= test_pointer_morph_and_loading_animation();
    ok &= test_raise_on_interaction();
    ok &= test_backdrop_crop_alignment();
    if (!ok) return 1;
    std::puts("test_compositor: ok");
    return 0;
}
