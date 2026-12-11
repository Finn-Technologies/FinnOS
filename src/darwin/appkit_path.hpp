#pragma once

#include <algorithm>
#include <cmath>
#include <numbers>
#include <vector>

namespace finn::darwin::drawing {

struct Point { double x, y; };
struct Size { double width, height; };
struct Rect { Point origin; Size size; };

// Keep paths in the guest coordinate system. A flipped view changes the
// painter's transform, including the direction of every corner in the path.
class Path {
public:
    enum Kind { Move, Line, Arc, Close, Rectangle, Rounded, Oval };
    struct Element {
        Kind kind;
        Rect box;
        double a = 0;
        double b = 0;
    };

    Rect bounds() const { return bounds_; }
    Point current() const { return current_; }
    const auto& elements() const { return elements_; }

    void shape(Kind kind, Rect rect, double rx = 0, double ry = 0) {
        const auto [x, y] = rect.origin;
        const auto [w, h] = rect.size;
        if (!valid(rect.origin) || !valid({x + w, y + h}) || w <= 0 || h <= 0 ||
            !std::isfinite(rx) || !std::isfinite(ry)) return;
        include(rect.origin);
        include({x + w, y + h});
        rx = std::clamp(rx, 0., w / 2);
        ry = std::clamp(ry, 0., h / 2);
        elements_.push_back({kind, rect, rx, ry});
        start_ = current_ = kind == Oval ? Point{x + w, y + h / 2} : Point{x + rx, y};
    }

    void move(Point p) {
        if (!valid(p)) return;
        include(p);
        start_ = current_ = p;
        elements_.push_back({Move, {p, {}}});
    }
    void line(Point p) {
        if (!valid(p)) return;
        if (elements_.empty()) return move(p);
        include(p);
        current_ = p;
        elements_.push_back({Line, {p, {}}});
    }
    void close() {
        if (elements_.empty() || elements_.back().kind == Close) return;
        current_ = start_;
        elements_.push_back({Close, {}});
    }

    void corner(Point vertex, Point next, double radius) {
        if (!valid(vertex) || !valid(next) || !std::isfinite(radius)) return;
        const auto in = unit(current_, vertex), out = unit(vertex, next);
        const double cross = in.x * out.y - in.y * out.x;
        if (elements_.empty() || radius <= 0 || std::abs(cross) < 1e-10) return line(vertex);

        // The two legs meet at the vertex. The curve touches each leg at
        // radius * tan(turn/2) on either side of that intersection.
        const double turn = std::atan2(cross, in.x * out.x + in.y * out.y);
        const double distance = radius * std::tan(std::abs(turn) / 2);
        const double offset = std::copysign(radius, turn);
        const Point first{vertex.x - distance * in.x, vertex.y - distance * in.y};
        const Point last{vertex.x + distance * out.x, vertex.y + distance * out.y};
        const Point center{first.x - offset * in.y, first.y + offset * in.x};
        if (!valid({center.x - radius, center.y - radius}) ||
            !valid({center.x + radius, center.y + radius})) return;
        const double angle = std::atan2(-offset * in.x, offset * in.y);
        line(first);
        include(last);
        constexpr double quarter = std::numbers::pi / 2;
        for (int i = 0; i < 4; ++i) {
            const auto delta = std::remainder(i * quarter - angle, 4 * quarter);
            if (delta * turn > 0 && std::abs(delta) < std::abs(turn))
                include({center.x + radius * std::cos(i * quarter),
                         center.y + radius * std::sin(i * quarter)});
        }
        current_ = last;
        elements_.push_back({Arc, {{center.x - radius, center.y - radius},
                                   {2 * radius, 2 * radius}}, angle, turn});
    }

private:
    static bool valid(Point p) { return std::isfinite(p.x) && std::isfinite(p.y); }
    static Point unit(Point from, Point to) {
        const auto x = to.x - from.x, y = to.y - from.y;
        const auto length = std::hypot(x, y);
        if (length == 0 || !std::isfinite(length)) return {};
        return {x / length, y / length};
    }
    void include(Point p) {
        if (!has_bounds_) {
            has_bounds_ = true;
            bounds_.origin = p;
            return;
        }
        auto& [origin, size] = bounds_;
        const auto x = std::min(origin.x, p.x), y = std::min(origin.y, p.y);
        size = {std::max(origin.x + size.width, p.x) - x,
                std::max(origin.y + size.height, p.y) - y};
        origin = {x, y};
    }

    std::vector<Element> elements_;
    Point current_{}, start_{};
    Rect bounds_{};
    bool has_bounds_ = false;
};

}  // namespace finn::darwin::drawing
