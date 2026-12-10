// Shared pointer and scroll tuning ranges. Settings clamps the saved values and
// finn-comp applies them, so both sides use the same limits and math.

#ifndef FINN_COMMON_POINTER_TUNING_HPP
#define FINN_COMMON_POINTER_TUNING_HPP

#include <algorithm>
#include <cmath>

namespace finn::input {

inline constexpr double kPointerSpeedMin = 0.25;
inline constexpr double kPointerSpeedMax = 3.0;
inline constexpr double kScrollSpeedMin = 0.25;
inline constexpr double kScrollSpeedMax = 3.0;

inline double clamp_pointer_speed(double speed) {
    return std::clamp(speed, kPointerSpeedMin, kPointerSpeedMax);
}

inline double clamp_scroll_speed(double speed) {
    return std::clamp(speed, kScrollSpeedMin, kScrollSpeedMax);
}

inline double apply_pointer_speed(double delta, double speed) {
    return delta * clamp_pointer_speed(speed);
}

// Qt wheel angles are positive up. Natural scrolling reverses the direction.
inline int apply_scroll_angle(int angle, double speed, bool natural) {
    if (angle == 0) return 0;
    const double direction = natural ? -1.0 : 1.0;
    return static_cast<int>(
        std::lround(angle * direction * clamp_scroll_speed(speed)));
}

}  // namespace finn::input

#endif  // FINN_COMMON_POINTER_TUNING_HPP
