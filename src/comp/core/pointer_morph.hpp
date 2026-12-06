// Pure C++20 vector pointer geometry, Figma cursor definitions, continuous
// morph interpolation, and self-animating loading spinner for finn-comp.
//
// Zero Qt dependencies and zero app IDs; unit-tested under ASan/UBSan.

#ifndef FINN_COMP_CORE_POINTER_MORPH_HPP
#define FINN_COMP_CORE_POINTER_MORPH_HPP

#include "ui/finn/spring.hpp"

#include <array>
#include <cstdint>
#include <string_view>

namespace finn::comp {

enum class PointerShape : std::uint8_t {
    Default = 0,
    Pointer,
    Loading,
    Text,
    Cross,
    ZoomIn,
    ZoomOut,
    ResizeEW,
    ResizeNS,
    ResizeNWSE,
    ResizeNESW,
    Move,
    Forbidden,
    Count
};

inline constexpr int kPointerShapeCount = static_cast<int>(PointerShape::Count);
inline constexpr int kMorphContourPoints = 48;
inline constexpr int kMorphStrokeSlots = 8;
inline constexpr int kMorphStrokePoints = 9;
inline constexpr double kPointerCanonicalSize = 28.0;

struct Vec2 {
    double x = 0.0;
    double y = 0.0;
};

struct MorphStroke {
    std::array<Vec2, kMorphStrokePoints> pts{};
    double width = 1.25;
    double opacity = 0.0;  // 0..1
};

// Interpolatable 28x28 canonical vector frame for any Figma pointer or
// in-flight morph between any two pointers.
struct PointerMorphFrame {
    std::array<Vec2, kMorphContourPoints> contour{};
    double fill_alpha = 0.0;   // 0..1 (Figma Default teardrop fill)
    double rim_alpha = 0.0;    // 0..1 (subtle contrast rim on teardrop)
    double badge_scale = 0.0;  // 0..1 (subtle accent dot for Pointer/hand)
    double badge_x = 18.8;
    double badge_y = 18.8;
    double hot_x = 5.0;        // canonical 28x28 hotspot X
    double hot_y = 5.0;        // canonical 28x28 hotspot Y
    std::array<MorphStroke, kMorphStrokeSlots> strokes{};
};

const char* pointer_shape_name(PointerShape shape) noexcept;
PointerShape pointer_shape_from_name(std::string_view name) noexcept;

// Builds the exact canonical 28x28 Figma vector frame for `shape`.
// `loading_angle_rad` rotates the 8 graduated radial ticks of PointerShape::Loading.
PointerMorphFrame build_pointer_frame(PointerShape shape,
                                      double loading_angle_rad = 0.0) noexcept;

// Smoothly interpolates every contour point, stroke polyline, width, opacity,
// badge scale, and hotspot between `a` and `b` for parameter `t` in [0, 1].
PointerMorphFrame lerp_pointer_frame(const PointerMorphFrame& a,
                                     const PointerMorphFrame& b,
                                     double t) noexcept;

// Spring-driven pointer morph controller with C1 mid-flight retargeting,
// reduced-motion support, and continuous Loading spinner animation.
class PointerMorphController {
public:
    PointerMorphController() noexcept;

    void set_target(PointerShape shape) noexcept;
    void set_custom_active(bool active) noexcept;
    void set_reduced_motion(bool reduced) noexcept;

    // Advance morph springs and loading rotation by `dt_sec`.
    // Returns true while any morph or loading animation is still active.
    bool step(double dt_sec) noexcept;

    PointerMorphFrame evaluate() const noexcept;

    PointerShape target_shape() const noexcept { return target_shape_; }
    PointerShape from_shape() const noexcept { return from_shape_; }
    bool is_animating() const noexcept;
    bool reduced_motion() const noexcept { return reduced_motion_; }
    double morph_progress() const noexcept { return morph_spring_.value(); }
    double custom_blend() const noexcept { return custom_spring_.value(); }
    double loading_angle_rad() const noexcept { return loading_angle_rad_; }

private:
    static constexpr finn::ui::SpringParams kMorphSpring{484.0, 44.0, 1.0};
    // 1.25 revolutions per second (800 ms per full turn).
    static constexpr double kLoadingAngularVelocity = 2.0 * 3.14159265358979323846 * 1.25;

    PointerShape from_shape_ = PointerShape::Default;
    PointerShape target_shape_ = PointerShape::Default;
    PointerMorphFrame from_frame_{};
    // evaluate() memo: build_pointer_frame heap-allocates per call, and the
    // hotspot bindings plus paint evaluate it several times per mouse-move
    // with no intervening step(). Keyed on its exact inputs, so a hit is
    // identical to recomputing; step() moves the key every animation frame.
    mutable bool evaluate_cache_valid_ = false;
    mutable PointerShape evaluate_cache_target_ = PointerShape::Default;
    mutable PointerShape evaluate_cache_from_ = PointerShape::Default;
    mutable double evaluate_cache_angle_ = 0.0;
    mutable double evaluate_cache_t_ = 0.0;
    mutable bool evaluate_cache_settled_ = false;
    mutable PointerMorphFrame evaluate_cache_frame_{};
    finn::ui::SpringAnimator morph_spring_{kMorphSpring, 1.0};
    finn::ui::SpringAnimator custom_spring_{kMorphSpring, 0.0};
    double loading_angle_rad_ = 0.0;
    bool reduced_motion_ = false;
};

}  // namespace finn::comp

#endif  // FINN_COMP_CORE_POINTER_MORPH_HPP
