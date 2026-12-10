// Touchpad scroll distance to Qt wheel angle, kept pure so it can be tested
// without a display.

#ifndef FINN_COMP_CORE_FINGER_SCROLL_HPP
#define FINN_COMP_CORE_FINGER_SCROLL_HPP

#include "common/pointer_tuning.hpp"

namespace finn::comp {

// libinput reports finger and continuous scroll in pointer-motion units; about
// 15 of them are one wheel detent, which Qt counts as 120 angle units.
inline constexpr double kAnglePerScrollUnit = 8.0;
// QWaylandSeat forwards angle / 12 to clients as an integer, so anything below
// one such step has to be carried to the next event or it is lost.
inline constexpr int kAngleStep = 12;

struct FingerScroll {
    double carried = 0.0;

    // Positive libinput values scroll down; Qt's angle is negative for down.
    // Speed and direction are applied before the step carry so slow scrolling
    // still accumulates instead of rounding to zero.
    int take(double value, double speed = 1.0, bool natural = false) {
        if (value == 0.0) {
            carried = 0.0;
            return 0;
        }
        const double direction = natural ? -1.0 : 1.0;
        carried -= value * direction * finn::input::clamp_scroll_speed(speed) *
                   kAnglePerScrollUnit;
        const int angle = static_cast<int>(carried / kAngleStep) * kAngleStep;
        carried -= angle;
        return angle;
    }
};

}  // namespace finn::comp

#endif  // FINN_COMP_CORE_FINGER_SCROLL_HPP
