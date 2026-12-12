#pragma once

#include <algorithm>
#include <cstddef>

namespace finn::darwin {

// A C symbol has one function type even when AppKit and Core Graphics
// give its arguments different names. Keep the 64-bit layouts shared.
struct DarwinRange { std::size_t location, length; };

struct CATransform3D {
    double m11, m12, m13, m14;
    double m21, m22, m23, m24;
    double m31, m32, m33, m34;
    double m41, m42, m43, m44;
};

namespace drawing {

struct Point { double x, y; };
struct Size { double width, height; };
struct Rect { Point origin; Size size; };
static_assert(sizeof(Rect) == 32 && sizeof(DarwinRange) == 16 && sizeof(CATransform3D) == 128);

inline void divide(Rect r, Rect* slice, Rect* rest, double amount, std::size_t edge) {
    Rect piece{}, remaining = r;
    if (edge <= 3) {
        piece = r;
        const bool vertical = edge & 1;
        auto& length = vertical ? piece.size.height : piece.size.width;
        auto& leftover = vertical ? remaining.size.height : remaining.size.width;
        length = std::min(amount, length);
        leftover -= length;
        auto& moved = edge >= 2 ? piece : remaining;
        auto& origin = vertical ? moved.origin.y : moved.origin.x;
        origin += edge >= 2 ? leftover : length;
    }
    if (slice) *slice = piece;
    if (rest) *rest = remaining;
}

}  // namespace drawing
}  // namespace finn::darwin
