// Pure C++20 ASan/UBSan unit tests for finn-comp core:
// SceneStack, WorkspaceModel (Desktop/Tablet/Mobile/TV policies, virtual
// desktops, snapping, Overview, spring physics), and InputRouter (shortcuts,
// edge gestures, auto-lock, and session-lock security gating).

#include "common/pointer_tuning.hpp"
#include "comp/core/finger_scroll.hpp"
#include "comp/core/backdrop_analysis.hpp"
#include "comp/core/backdrop_crop.hpp"
#include "comp/core/input_router.hpp"
#include "comp/core/pointer_morph.hpp"
#include "comp/core/scene_stack.hpp"
#include "comp/core/screen_zoom.hpp"
#include "comp/core/surface_geometry.hpp"
#include "comp/core/workspace_model.hpp"

#include <algorithm>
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

bool test_viewport_geometry() {
    using finn::comp::SurfaceAxis;
    using finn::comp::surface_coordinate;
    for (int step = 3; step <= 12; ++step) {
        const double zoom = step / 4.0;
        for (const SurfaceAxis axis : {SurfaceAxis{820, 820, 820, 1},
                                       SurfaceAxis{1640, 820, 820, 2},
                                       SurfaceAxis{1536, 1435, 820, 1}}) {
            CHECK(axis.output_extent(10, 800, zoom) == 200 * step);
            CHECK(axis.output_extent(0, 0, zoom) == 205 * step);
        }
    }
    // Padded SHM allocation with a fractional viewport, then the same
    // allocation reused for a narrower window without a buffer resize.
    CHECK((SurfaceAxis{978, 978, 978, 1}.window_extent(79, 820) == 820));
    CHECK((SurfaceAxis{1956, 978, 978, 2}.window_extent(79, 820) == 1640));
    CHECK((SurfaceAxis{978, 978, 978, 1}.window_extent(79, 978) == 978));
    SurfaceAxis width{896, 855, 570, 1};
    const SurfaceAxis height{768, 641, 427, 1};
    CHECK(width.extent() == 855 && height.extent() == 641);
    CHECK(width.configure_scale(true) == 1.5);
    CHECK(std::lround(height.extent() / height.configure_scale(true)) == 427);
    width.source = 800;
    width.destination = 400;
    CHECK(width.extent() == 800 && width.configure_scale(true) == 2);
    const SurfaceAxis doubled{960, 960, 480, 1};
    CHECK(doubled.configure_scale(false) == 1);
    CHECK(doubled.configure_scale(false, 1.5) == 1);
    CHECK(doubled.configure_scale(false, 2) == 2);
    CHECK((SurfaceAxis{1440, 1440, 480, 1}.configure_scale(false, 3) == 3));
    CHECK((SurfaceAxis{800, 400, 400, 2}.extent() == 800));
    CHECK((SurfaceAxis{800, 320.5, 300, 2}.extent() == 641));
    CHECK((SurfaceAxis{800, 400, 500, 1}.extent() == 500));
    CHECK((SurfaceAxis{800, 0, 0, 1}.configure_scale(false) == 1));
    CHECK(surface_coordinate(825, 855, 0, 570) == 550);
    CHECK(surface_coordinate(120, 240, 8, 160) == 88);
    CHECK(surface_coordinate(12, 0, 8, 0) == 12);
    // Positioners use logical coordinates relative to the parent's
    // visible geometry. Only the renderer applies the parent's scale.
    using finn::comp::place_popup_axis;
    auto list = place_popup_axis(469, 1.5, 0, 1440, 146, 181, 146, 10, true, true, true);
    CHECK(list.position == 146 && list.size == 181);
    CHECK(469 + list.position * 1.5 == 688);
    auto flipped = place_popup_axis(1000, 1.5, 0, 1440, 200, 200, 200, 10, true, true, false);
    CHECK(flipped.position == 10 && flipped.size == 200);
    auto slid = place_popup_axis(1000, 1.5, 0, 1440, 200, 200, 200, 10, false, true, false);
    CHECK(slid.position == 93 && slid.size == 200);
    auto wide = place_popup_axis(1200, 2, 1080, 800, -90, 900, 0, 1, false, true, true);
    CHECK(wide.position == -60 && wide.size == 400);
    auto free = place_popup_axis(10, 1, 0, 600, -20, 12, 0, 1, false, false, false);
    CHECK(free.position == -20 && free.size == 12);
    finn::comp::WorkspaceModel ws;
    const auto id = ws.add_window("Dialog", 800, 500);
    CHECK(ws.commit_surface_size(id, 214, 176));
    const auto* dialog = ws.find_window(id);
    CHECK(dialog->target_geometry.width == 214 && dialog->target_geometry.height == 176);
    ws.set_maximized(id, true);
    ws.commit_surface_size(id, 600, 500);
    ws.restore_for_drag(id, 30, 50);
    CHECK(dialog->target_geometry.width == 214 && dialog->target_geometry.height == 176);
    ws.resize_window_rect(id, 30, 50, 180, 120);
    CHECK(dialog->target_geometry.width == dialog->min_width);
    CHECK(ws.commit_surface_size(id, 1020, 810));
    CHECK(dialog->target_geometry.y == 0 && dialog->target_geometry.height == 780);
    CHECK(!ws.commit_surface_size(id, 1020, 810));
    const auto second = ws.add_window("Scaled", 800, 500, true, false);
    CHECK(ws.commit_surface_size(second, 680, 400));
    CHECK(ws.commit_surface_size(second, 1020, 600));
    const auto* scaled = ws.find_window(second);
    CHECK(scaled->target_geometry.x == 130 && scaled->target_geometry.y == 68);
    CHECK(scaled->target_geometry.height == 644);
    ws.snap_window(second, finn::comp::SnapEdge::Left);
    CHECK(!ws.commit_surface_size(second, 992, 744));
    return true;
}

bool test_shell_top_reservation() {
    using namespace finn::comp;
    WorkspaceModel ws;
    const auto full = ws.primary_output().geometry;
    const auto area = ws.primary_output().usable_area;
    const auto large = ws.add_window("Large", 800, 500);
    ws.commit_surface_size(large, area.width, area.height);
    const auto normal = ws.add_window("Ordinary", 380, 300);
    const auto original = ws.find_window(normal)->target_geometry;
    const auto side = ws.add_window("Snapped", 600, 500);
    ws.snap_window(side, SnapEdge::Left);
    const auto zoom = ws.add_window("Maximized", 800, 500);
    ws.set_maximized(zoom, true);
    const auto presentation = ws.add_window("Fullscreen", 600, 500);
    ws.set_fullscreen(presentation, true);
    CHECK(ws.set_shell_top(45).size() == 3);
    const RectI below{0, 45, area.width, area.height - 45};
    CHECK(ws.primary_output().usable_area == below);
    CHECK(ws.find_window(large)->target_geometry == below);
    CHECK(ws.find_window(zoom)->target_geometry == below);
    CHECK(ws.find_window(side)->target_geometry.y == below.y);
    CHECK(ws.find_window(normal)->target_geometry == original);
    CHECK(ws.find_window(presentation)->target_geometry == full);
    CHECK(ws.set_shell_top(45).empty());
    CHECK(ws.set_shell_top(0).size() == 3);
    CHECK(ws.primary_output().usable_area == area);
    CHECK(ws.find_window(large)->target_geometry == area);
    ws.set_maximized(large, true);
    ws.set_shell_top(30);
    ws.set_maximized(large, false);
    CHECK(ws.find_window(large)->target_geometry.y == 30);
    ws.move_window(normal, 100, -5);
    CHECK(ws.find_window(normal)->target_geometry.y == 30);
    ws.set_shell_top(1000000);
    CHECK(ws.primary_output().usable_area.height >= area.height - full.height / 4);
    ws.set_shell_top(-1);
    CHECK(ws.primary_output().usable_area == area);
    return true;
}

bool test_decoration_inset() {
    finn::comp::WindowNode window;
    CHECK(window.content_inset(1.0) == 0);
    CHECK(window.content_inset(1.5) == 0);
    window.server_decorated = true;
    CHECK(window.content_inset(1.0) == 44);
    CHECK(window.content_inset(1.25) == 55);
    CHECK(window.content_inset(1.5) == 66);
    window.fullscreen = true;
    CHECK(window.content_inset(1.5) == 0);
    window.fullscreen = false;
    CHECK(window.content_inset(2.0) == 88);
    window.server_decorated = false;
    CHECK(window.content_inset(2.0) == 0);
    return true;
}

bool test_screen_zoom_geometry() {
    using finn::comp::screen_zoom_offset;
    using finn::comp::screen_zoom_scene_coordinate;
    constexpr double width = 1440;
    CHECK(screen_zoom_offset(width, 1000, 1) == 0);
    CHECK(screen_zoom_offset(width, -1, 2) == 0);
    CHECK(screen_zoom_offset(width, width + 1, 2) == -width);
    CHECK(screen_zoom_offset(width, width / 2, 2) == -width / 2);
    const double offset = screen_zoom_offset(width, 900, 2);
    CHECK(screen_zoom_scene_coordinate(900, offset, 2) == 900);
    CHECK(screen_zoom_scene_coordinate(0, offset, 2) == 450);
    CHECK(screen_zoom_scene_coordinate(width, offset, 2) == 1170);
    return true;
}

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

bool test_workspace_focus_after_disconnect() {
    finn::comp::WorkspaceModel ws;
    const auto document = ws.add_window("Document");
    const auto hidden = ws.add_window("Hidden");
    ws.set_minimized(hidden, true);
    const auto overlay = ws.add_window("Overlay");
    ws.set_fullscreen(overlay, true);
    const auto dialog = ws.add_window("Dialog");
    const auto helper = ws.add_window("Helper");
    CHECK(ws.remove_window(helper));
    CHECK(ws.remove_window(dialog));
    CHECK(ws.focused_window_id() == overlay);
    ws.restore_focus(overlay);
    CHECK(ws.focused_window_id() == document);
    CHECK(!ws.find_window(overlay)->focused);
    CHECK(ws.find_window(hidden)->minimized);

    // The overlay may still own focus when its menu action closes the
    // source. The current MRU order covers either order of delivery.
    const auto source = ws.add_window("Menu source");
    ws.focus_window(overlay);
    ws.restore_focus(overlay);
    CHECK(ws.focused_window_id() == source);
    CHECK(ws.remove_window(source));
    CHECK(ws.focused_window_id() == document);
    const auto closing = ws.add_window("Closing source");
    ws.focus_window(overlay);
    CHECK(ws.remove_window(closing));
    CHECK(ws.focused_window_id() == overlay);
    ws.restore_focus(overlay);
    CHECK(ws.focused_window_id() == document);
    CHECK(ws.find_window(hidden)->minimized);
    ws.remove_window(document);
    ws.restore_focus(overlay);
    CHECK(ws.focused_window_id() == 0);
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
    CHECK(router.match_key(ModSuper | ModCtrl, keys::kKey_q, false) == ShortcutAction::RequestLock);
    CHECK(router.match_key(ModSuper | ModCtrl, keys::kKey_q, true) == ShortcutAction::None);
    CHECK(router.match_key(ModSuper, keys::kKey_q, false) == ShortcutAction::CloseFocused);
    CHECK(router.match_key(ModCtrl, keys::kKey_l, false) == ShortcutAction::None);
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

bool test_fullscreen_reversal() {
    using namespace finn::comp;
    WorkspaceModel ws;
    const auto id = ws.add_window("Client", 640, 420);
    ws.move_window(id, 120, 100, false);
    const auto* w = ws.find_window(id);
    ws.set_fullscreen(id, true);
    ws.step_animations(0.05);
    const auto mid = w->spring_w.value();
    CHECK(mid > 640 && mid < w->target_geometry.width);
    ws.set_fullscreen(id, false);
    CHECK(w->spring_w.value() == mid);
    ws.step_animations(0.016);
    CHECK(w->spring_w.value() < mid);
    ws.set_fullscreen(id, true);
    ws.set_maximized(id, true);
    CHECK(w->target_geometry.height == ws.primary_output().geometry.height);
    ws.set_fullscreen(id, false);
    CHECK(w->target_geometry.height == ws.primary_output().usable_area.height);
    for (int i = 0; i < 30; ++i) ws.step_animations(0.016);
    ws.set_maximized(id, false);
    const double full = w->spring_w.value();
    for (int i = 0; i < 10; ++i) ws.step_animations(0.020);
    const double fraction = (full - w->spring_w.value()) / (full - 640);
    CHECK(fraction > 0.75 && fraction < 0.90);
    CHECK(std::abs(w->spring_x.value() / 120 - fraction) < 0.0001);
    for (int i = 0; i < 11; ++i) {
        const double before = w->spring_w.value();
        ws.step_animations(0.020);
        CHECK(w->spring_w.value() <= before && w->spring_w.value() >= 640);
    }
    CHECK(w->spring_w.value() == 640);
    ws.set_reduced_motion(true);
    ws.set_maximized(id, true);
    ws.set_maximized(id, false);
    CHECK(w->spring_w.value() == 640 && w->spring_x.value() == 120);
    ws.snap_window(id, SnapEdge::Left);
    const auto snapped = w->target_geometry;
    ws.set_fullscreen(id, true);
    ws.set_fullscreen(id, false);
    CHECK(w->spring_w.value() == snapped.width && w->spring_x.value() == snapped.x);
    return true;
}

bool test_maximize_restore_drag_unmaximize_and_resize() {
    using namespace finn::comp;
    WorkspaceModel ws;
    const auto wid = ws.add_window("TestWindow", 640, 420);
    ws.move_window(wid, 310, 145, false);

    // 1. Maximize saves original position/size and animates smoothly from (310, 145)
    ws.set_maximized(wid, true);
    const auto* w = ws.find_window(wid);
    CHECK(w != nullptr);
    CHECK(w->maximized);
    CHECK(w->saved_geometry.x == 310 && w->saved_geometry.y == 145);
    CHECK(w->saved_geometry.width == 640 && w->saved_geometry.height == 420);
    // Mid-animation must NOT jump instantly to (0, 0)
    ws.step_animations(0.016);
    CHECK(w->spring_x.value() > 10.0 && w->spring_x.value() < 310.0);
    CHECK(w->spring_y.value() > 5.0 && w->spring_y.value() < 145.0);
    for (int i = 0; i < 200; ++i) ws.step_animations(0.016);
    CHECK(std::fabs(w->spring_x.value() - 0.0) < 0.5);
    CHECK(std::fabs(w->spring_w.value() - 1280.0) < 0.5);
    // Bottom edge meets the docked 52px taskbar top border (832 - 52 = 780) with zero gap/overlap.
    CHECK(w->target_geometry.y == 0 && w->target_geometry.height == 832 - 52);
    CHECK(std::fabs(w->spring_h.value() - 780.0) < 0.5);

    // 1b. On a 2x HiDPI Desktop output (2944x1912 @ 2x), the docked taskbar is 104 physical px tall.
    {
        WorkspaceModel hidpi_ws;
        hidpi_ws.set_outputs({{1, "primary", {0, 0, 2944, 1912}, {0, 0, 2944, 1808}, 2.0, 60000, false, true}});
        const auto hw = hidpi_ws.add_window("HiDpiWindow", 800, 500);
        hidpi_ws.set_maximized(hw, true);
        const auto* hnode = hidpi_ws.find_window(hw);
        CHECK(hnode != nullptr);
        CHECK(hnode->target_geometry.y == 0);
        CHECK(hnode->target_geometry.width == 2944);
        CHECK(hnode->target_geometry.height == 1912 - 52 * 2);
    }

    // 1c. With wl_output.scale=1 and fractional ui_scale (1.0..2.5), maximized
    // windows must stop at the exact top edge of the scaled docked taskbar.
    {
        WorkspaceModel scaled_ws;
        scaled_ws.set_outputs({{1, "primary", {0, 0, 1920, 1080}, {0, 0, 1920, 1028}, 1.0, 60000, false, true}});
        const auto sw = scaled_ws.add_window("ScaledWindow", 800, 500);
        scaled_ws.set_maximized(sw, true);
        for (double sc : {0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0}) {
            scaled_ws.set_ui_scale(sc);
            const int expected_bar = compute_docked_bar_height(1920, sc);
            const auto* snode = scaled_ws.find_window(sw);
            CHECK(snode != nullptr);
            CHECK(scaled_ws.primary_output().usable_area.height == 1080 - expected_bar);
            CHECK(snode->target_geometry.height == 1080 - expected_bar);
        }
    }

    // 2. Unmaximize restores exact original (310, 145, 640, 420), never top-left (0, 0)
    ws.set_maximized(wid, false);
    CHECK(!w->maximized);
    CHECK(w->target_geometry.x == 310 && w->target_geometry.y == 145);
    CHECK(w->target_geometry.width == 640 && w->target_geometry.height == 420);
    for (int i = 0; i < 200; ++i) ws.step_animations(0.016);
    CHECK(std::fabs(w->spring_x.value() - 310.0) < 0.5);
    CHECK(std::fabs(w->spring_y.value() - 145.0) < 0.5);

    // 3. Drag-to-unmaximize restores saved windowed size while pinning to drag anchor
    ws.set_maximized(wid, true);
    for (int i = 0; i < 200; ++i) ws.step_animations(0.016);
    ws.restore_for_drag(wid, 220, 40);
    CHECK(!w->maximized);
    CHECK(w->target_geometry.x == 220 && w->target_geometry.y == 40);
    CHECK(w->target_geometry.width == 640 && w->target_geometry.height == 420);
    CHECK(std::fabs(w->spring_x.value() - 220.0) < 0.01);
    CHECK(std::fabs(w->spring_y.value() - 40.0) < 0.01);
    // Size shrinks smoothly from maximized 1280 -> 640
    ws.step_animations(0.016);
    CHECK(w->spring_w.value() > 640.0 && w->spring_w.value() < 1280.0);

    // 4. Interactive resize_window_rect clamps to window minimum size and updates saved_geometry
    ws.set_window_min_size(wid, 540, 400);
    ws.resize_window_rect(wid, 180, 60, 200, 100, false);
    CHECK(w->target_geometry.x == 180 && w->target_geometry.y == 60);
    CHECK(w->target_geometry.width == 540 && w->target_geometry.height == 400);
    CHECK(w->saved_geometry.width == 540 && w->saved_geometry.height == 400);

    // 5. Edge & corner hit-testing for resize cursors
    const RectI r{100, 100, 500, 400};
    CHECK(hit_test_window_edges(r, 102, 102) == (ResizeEdgeTop | ResizeEdgeLeft));
    CHECK(hit_test_window_edges(r, 598, 102) == (ResizeEdgeTop | ResizeEdgeRight));
    CHECK(hit_test_window_edges(r, 102, 498) == (ResizeEdgeBottom | ResizeEdgeLeft));
    CHECK(hit_test_window_edges(r, 598, 498) == (ResizeEdgeBottom | ResizeEdgeRight));
    CHECK(hit_test_window_edges(r, 101, 250) == ResizeEdgeLeft);
    CHECK(hit_test_window_edges(r, 598, 250) == ResizeEdgeRight);
    CHECK(hit_test_window_edges(r, 300, 101) == ResizeEdgeTop);
    CHECK(hit_test_window_edges(r, 300, 498) == ResizeEdgeBottom);
    CHECK(hit_test_window_edges(r, 300, 250) == ResizeEdgeNone);
    CHECK(hit_test_window_edges(r, 50, 50) == ResizeEdgeNone);

    // 6. Minimize animates window center smoothly into taskbar icon target & shrinks; focus restores
    ws.set_minimize_target(wid, 420, 800);
    ws.set_minimized(wid, true);
    CHECK(w->minimized);
    for (int i = 0; i < 200; ++i) ws.step_animations(0.016);
    CHECK(w->spring_opacity.value() < 0.01);
    CHECK(std::fabs(w->spring_scale.value() - 0.12) < 0.02);
    CHECK(std::fabs((w->spring_x.value() + w->target_geometry.width * 0.5) - 420.0) < 1.0);
    CHECK(std::fabs((w->spring_y.value() + w->target_geometry.height * 0.5) - 800.0) < 1.0);
    ws.focus_window(wid);
    CHECK(!w->minimized);
    for (int i = 0; i < 200; ++i) ws.step_animations(0.016);
    CHECK(std::fabs(w->spring_opacity.value() - 1.0) < 0.01);
    CHECK(std::fabs(w->spring_scale.value() - 1.0) < 0.01);
    CHECK(std::fabs(w->spring_x.value() - 180.0) < 1.0);
    CHECK(std::fabs(w->spring_y.value() - 60.0) < 1.0);
    return true;
}

bool test_snap_layouts_and_assist() {
    using namespace finn::comp;

    // Usable area of the default 1280x832 output: 1280x780 (52px dock).
    const RectI ua{0, 0, 1280, 780};

    // Drag zones: edges, corners (which reach further down the side),
    // top-center maximize, and the untouched middle.
    CHECK(snap_zone_at(ua, 640, 390) == SnapZone::None);
    CHECK(snap_zone_at(ua, 2, 390) == SnapZone::Left);
    CHECK(snap_zone_at(ua, 1278, 390) == SnapZone::Right);
    CHECK(snap_zone_at(ua, 640, 2) == SnapZone::Maximize);
    CHECK(snap_zone_at(ua, 640, 778) == SnapZone::None);  // bottom edge: no zone
    CHECK(snap_zone_at(ua, 2, 20) == SnapZone::TopLeft);
    CHECK(snap_zone_at(ua, 2, 760) == SnapZone::BottomLeft);
    CHECK(snap_zone_at(ua, 1278, 20) == SnapZone::TopRight);
    CHECK(snap_zone_at(ua, 1278, 760) == SnapZone::BottomRight);
    CHECK(snap_zone_at(ua, 12, 2) == SnapZone::Maximize);     // top band only
    CHECK(snap_zone_at(ua, 12, 12) == SnapZone::None);        // past both bands
    CHECK(snap_zone_at(ua, 12, 390) == SnapZone::None);       // past edge band

    // Single-window snap rectangles (gap 8, as in the live compositor).
    const RectI left = snap_rect_for(ua, SnapEdge::Left);
    CHECK(left.x == 0 && left.y == 0 && left.width == 636 && left.height == 780);
    const RectI right = snap_rect_for(ua, SnapEdge::Right);
    CHECK(right.x == 1280 - 636 && right.width == 636);
    const RectI tl = snap_rect_for(ua, SnapEdge::TopLeft);
    CHECK(tl.width == 636 && tl.height == 386);  // (780-8)/2
    const RectI wide = snap_rect_for(ua, SnapEdge::LeftTwoThirds);
    CHECK(wide.width == 848);  // floor(1272 * 2 / 3)
    const RectI third_l = snap_rect_for(ua, SnapEdge::LeftThird);
    const RectI third_c = snap_rect_for(ua, SnapEdge::CenterThird);
    const RectI third_r = snap_rect_for(ua, SnapEdge::RightThird);
    CHECK(third_l.width == 422 && third_c.width == 421 && third_r.width == 421);
    CHECK(third_c.x == 422 + 8 && third_r.x == 1280 - 421);

    // Minimum sizes grow from the snapped edge, never off-screen.
    const RectI big_left = snap_rect_for(ua, SnapEdge::Left, 800, 0);
    CHECK(big_left.x == 0 && big_left.width == 800);
    const RectI big_right = snap_rect_for(ua, SnapEdge::Right, 800, 0);
    CHECK(big_right.x == 480 && big_right.width == 800);
    const RectI huge = snap_rect_for(ua, SnapEdge::Left, 5000, 5000);
    CHECK(huge.width == 1280 && huge.height == 780);

    // Preset tiling: slots meet edge to edge with the gap between them.
    const auto halves = snap_layout_slot_rects(ua, SnapLayoutPreset::HalvesLeft);
    CHECK(halves[1].x - (halves[0].x + halves[0].width) == 8);
    const auto thirds = snap_layout_slot_rects(ua, SnapLayoutPreset::Thirds);
    CHECK(thirds[1].x - (thirds[0].x + thirds[0].width) == 8);
    CHECK(thirds[2].x - (thirds[1].x + thirds[1].width) == 8);
    CHECK(thirds[2].x + thirds[2].width == 1280);
    const auto wide_left = snap_layout_slot_rects(ua, SnapLayoutPreset::WideLeft);
    CHECK(wide_left[0].width == 848);
    CHECK(wide_left[1].x == 848 + 8 && wide_left[1].x + wide_left[1].width == 1280);
    const auto quarters = snap_layout_slot_rects(ua, SnapLayoutPreset::Quarters);
    CHECK(quarters[0].width == 636 && quarters[0].height == 386);
    CHECK(quarters[3].y + quarters[3].height == 780);

    // Assist state machine over a real workspace.
    WorkspaceModel ws;
    const auto w1 = ws.add_window("One", 700, 480);
    const auto w2 = ws.add_window("Two", 700, 480);
    const auto w3 = ws.add_window("Three", 700, 480);

    CHECK(!ws.snap_assist_active());
    CHECK(ws.begin_snap_assist(w1, SnapLayoutPreset::HalvesLeft));
    CHECK(ws.snap_assist_active());
    CHECK(ws.find_window(w1)->snap == SnapEdge::Left);
    CHECK(ws.snap_assist_anchor_id() == w1);
    CHECK(ws.snap_assist_slot_index() == 1 && ws.snap_assist_slot_count() == 2);
    const RectI slot = ws.snap_assist_slot_rect();
    CHECK(slot.x == 1280 - 636 && slot.width == 636 && slot.height == 780);
    const auto cands = ws.snap_assist_candidates();
    CHECK(cands.size() == 2 &&
          std::find(cands.begin(), cands.end(), w2) != cands.end() &&
          std::find(cands.begin(), cands.end(), w3) != cands.end());

    // A fullscreen system surface must never be moved into the other
    // half. The picker also hides minimized windows.
    ws.set_fullscreen(w3, true);
    CHECK(ws.snap_assist_candidates() == std::vector<std::uint64_t>{w2});
    CHECK(!ws.snap_assist_pick(w3));
    ws.set_fullscreen(w3, false);
    ws.set_minimized(w3, true);
    CHECK(!ws.snap_assist_pick(w3));
    ws.set_minimized(w3, false);
    // Only candidates may be picked.
    CHECK(!ws.snap_assist_pick(w1));
    CHECK(!ws.snap_assist_pick(9999));
    CHECK(ws.snap_assist_pick(w2));
    CHECK(ws.find_window(w2)->snap == SnapEdge::Right);
    CHECK(ws.find_window(w2)->target_geometry == slot);
    CHECK(ws.focused_window_id() == w2);
    CHECK(!ws.snap_assist_active());  // both halves filled

    // Thirds walks two more slots before the assist ends.
    CHECK(ws.begin_snap_assist(w1, SnapLayoutPreset::Thirds));
    CHECK(ws.find_window(w1)->snap == SnapEdge::LeftThird);
    CHECK(ws.snap_assist_pick(w3));
    CHECK(ws.find_window(w3)->snap == SnapEdge::CenterThird);
    CHECK(ws.snap_assist_active());
    CHECK(ws.snap_assist_slot_rect().x == 1280 - 421);
    CHECK(ws.snap_assist_pick(w2));
    CHECK(ws.find_window(w2)->snap == SnapEdge::RightThird);
    CHECK(!ws.snap_assist_active());

    // Dragging to a corner rotates the quarter slots to start there.
    ws.snap_window(w1, SnapEdge::BottomRight);
    CHECK(ws.begin_snap_assist(w1, SnapLayoutPreset::Quarters, SnapEdge::BottomRight));
    const RectI bl = ws.snap_assist_slot_rect();
    const RectI expect_bl = snap_rect_for(ua, SnapEdge::BottomLeft);
    CHECK(bl == expect_bl);

    // Guards: losing the anchor, minimizing it, or leaving the desktop
    // ends the assist instead of offering a picker for a gone window.
    ws.cancel_snap_assist();
    CHECK(ws.begin_snap_assist(w1, SnapLayoutPreset::HalvesLeft));
    ws.set_minimized(w1, true);
    CHECK(!ws.snap_assist_active());
    ws.set_minimized(w1, false);
    CHECK(ws.begin_snap_assist(w1, SnapLayoutPreset::HalvesLeft));
    ws.switch_desktop(1);
    CHECK(!ws.snap_assist_active());
    ws.switch_desktop(0);
    CHECK(ws.begin_snap_assist(w1, SnapLayoutPreset::HalvesLeft));
    ws.remove_window(w1);
    CHECK(!ws.snap_assist_active());
    return true;
}

bool test_surface_backdrop_analysis() {
    using namespace finn::comp;

    // 1. Fully opaque app (e.g. Prism Launcher): never gets behind-window blur
    const auto opaque = analyze_surface_backdrop(800, 600, [](int, int) noexcept -> std::uint8_t {
        return 255;
    });
    CHECK(opaque.analyzed && !opaque.wants_blur);

    // 2. Opaque app with 16px transparent CSD shadow margin: still no behind-window blur
    const auto opaque_csd = analyze_surface_backdrop(800, 600, [](int x, int y) noexcept -> std::uint8_t {
        const bool in_body = (x >= 16 && x < 784 && y >= 16 && y < 584);
        return in_body ? 255 : 24;
    });
    CHECK(opaque_csd.analyzed && !opaque_csd.wants_blur);
    CHECK(opaque_csd.inset_left == 16 && opaque_csd.inset_right == 16);
    CHECK(opaque_csd.inset_top == 16 && opaque_csd.inset_bottom == 16);

    // 3. Translucent FinnOS glass-sidebar window at 2x HiDPI (corner radius = 24px)
    const auto glass_2x = analyze_surface_backdrop(1600, 1080, [](int x, int y) noexcept -> std::uint8_t {
        const double r = 24.0;
        auto outside_corner = [&](double cx, double cy) {
            const double dx = (x + 0.5) - cx;
            const double dy = (y + 0.5) - cy;
            return (dx * dx + dy * dy) > r * r;
        };
        if (x < r && y < r && outside_corner(r, r)) return 0;
        if (x >= 1600 - r && y < r && outside_corner(1600 - r, r)) return 0;
        if (x < r && y >= 1080 - r && outside_corner(r, 1080 - r)) return 0;
        if (x >= 1600 - r && y >= 1080 - r && outside_corner(1600 - r, 1080 - r)) return 0;
        return (x < 500) ? 120 : 255;  // Translucent sidebar + opaque content
    });
    CHECK(glass_2x.analyzed && glass_2x.wants_blur);
    CHECK(glass_2x.inset_left == 0 && glass_2x.inset_top == 0);
    CHECK(glass_2x.corner_radius >= 23.0 && glass_2x.corner_radius <= 27.0);

    // 4. Translucent window with 10px shadow margin + 16px rounded frame
    const auto glass_shadow = analyze_surface_backdrop(800, 600, [](int x, int y) noexcept -> std::uint8_t {
        if (x < 10 || x >= 790 || y < 10 || y >= 590) return 20;
        const int lx = x - 10;
        const int ly = y - 10;
        const double r = 16.0;
        if (lx < r && ly < r) {
            const double dx = (lx + 0.5) - r;
            const double dy = (ly + 0.5) - r;
            if (dx * dx + dy * dy > r * r) return 20;
        }
        return 140;
    });
    CHECK(glass_shadow.analyzed && glass_shadow.wants_blur);
    CHECK(glass_shadow.inset_left == 10 && glass_shadow.inset_top == 10);
    CHECK(glass_shadow.corner_radius >= 15.0 && glass_shadow.corner_radius <= 19.0);
    return true;
}

}  // namespace

// libinput reports finger scroll in pointer-motion units, about 15 of which
// make one wheel detent (120 angle units). Qt's compositor forwards angle / 12
// to clients as an integer, so only multiples of 12 may be handed to it.
bool test_finger_scroll_angle() {
    finn::comp::FingerScroll scroll;
    // 15 units down is one detent down; Qt's angle is negative for down.
    int total = 0;
    for (int i = 0; i < 10; ++i) {
        const int angle = scroll.take(1.5);
        if (angle % 12 != 0) return false;
        total += angle;
    }
    if (total != -120) return false;
    // Direction reverses cleanly, and tiny movements are carried, not lost.
    finn::comp::FingerScroll up;
    int rise = 0;
    for (int i = 0; i < 30; ++i) rise += up.take(-0.5);
    if (rise != 120) return false;
    // A zero axis value ends the gesture; the next one starts independently.
    finn::comp::FingerScroll separate;
    return separate.take(1.0) == 0 && separate.take(0.0) == 0 && separate.take(0.5) == 0;
}

bool test_pointer_tuning() {
    using namespace finn::input;
    if (clamp_pointer_speed(0.1) != 0.25) return false;
    if (clamp_pointer_speed(4.0) != 3.0) return false;
    if (clamp_scroll_speed(0.1) != 0.25) return false;
    if (clamp_scroll_speed(9.0) != 3.0) return false;
    if (std::abs(apply_pointer_speed(10.0, 0.5) - 5.0) > 1e-9) return false;
    if (apply_scroll_angle(0, 2.0, true) != 0) return false;
    if (apply_scroll_angle(120, 1.0, false) != 120) return false;
    if (apply_scroll_angle(120, 1.0, true) != -120) return false;
    if (apply_scroll_angle(120, 0.5, false) != 60) return false;

    // Speed is applied before the wheel-detent quantization, so a half-speed
    // gesture still accumulates whole 12-unit steps instead of being lost.
    finn::comp::FingerScroll half;
    int total = 0;
    for (int i = 0; i < 30; ++i) {
        const int angle = half.take(1.0, 0.5);
        if (angle % 12 != 0) return false;
        total += angle;
    }
    if (total != -120) return false;

    finn::comp::FingerScroll natural;
    total = 0;
    for (int i = 0; i < 30; ++i) {
        const int angle = natural.take(1.0, 0.5, true);
        if (angle % 12 != 0) return false;
        total += angle;
    }
    if (total != 120) return false;
    if (!qemu_pointer("QEMU QEMU USB Tablet") || !qemu_pointer("QEMU QEMU USB Mouse") ||
        qemu_pointer("USB Mouse")) return false;
    for (int angle : {-120, 120}) {
        if (forwarded_angle(angle, ScrollSource::VirtualPointer, 1, 2, true, false) != -angle)
            return false;
        if (forwarded_angle(angle, ScrollSource::VirtualPointer, 1, 2, false, false) != angle)
            return false;
    }
    if (forwarded_angle(total, ScrollSource::Tuned, 2, 0.5, true, false) != 120) return false;
    if (forwarded_angle(-120, ScrollSource::Wheel, 1, 2, true, false) != -120) return false;
    if (forwarded_angle(-120, ScrollSource::Touchpad, 2, 1, true, false) != 120) return false;
    if (forwarded_angle(120, ScrollSource::Touchpad, 2, 1, true, true) != 120) return false;
    return forwarded_angle(-120, ScrollSource::Touchpad, 2, 1, false, false) == -120;
}

int main() {
    bool ok = true;
    ok &= test_finger_scroll_angle();
    ok &= test_pointer_tuning();
    ok &= test_viewport_geometry();
    ok &= test_shell_top_reservation();
    ok &= test_decoration_inset();
    ok &= test_screen_zoom_geometry();
    ok &= test_scene_stack_order_and_lock();
    ok &= test_workspace_desktop_and_virtual_desktops();
    ok &= test_workspace_focus_after_disconnect();
    ok &= test_workspace_adaptive_form_factors();
    ok &= test_input_router_and_lock_security();
    ok &= test_pointer_morph_and_loading_animation();
    ok &= test_raise_on_interaction();
    ok &= test_backdrop_crop_alignment();
    ok &= test_fullscreen_reversal();
    ok &= test_maximize_restore_drag_unmaximize_and_resize();
    ok &= test_snap_layouts_and_assist();
    ok &= test_surface_backdrop_analysis();
    if (!ok) return 1;
    std::puts("test_compositor: ok");
    return 0;
}
