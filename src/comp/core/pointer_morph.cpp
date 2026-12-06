// Implementation of the FinnOS Figma pointer vector definitions, continuous
// morph interpolation, and self-animating loading spinner.

#include "comp/core/pointer_morph.hpp"

#include <algorithm>
#include <cmath>
#include <vector>

namespace finn::comp {
namespace {

constexpr double kPi = 3.14159265358979323846;

inline Vec2 lerp_vec(Vec2 a, Vec2 b, double t) noexcept {
    return {a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t};
}

inline double lerp_val(double a, double b, double t) noexcept {
    return a + (b - a) * t;
}

inline Vec2 rotate_around(Vec2 p, Vec2 c, double rad) noexcept {
    const double cs = std::cos(rad);
    const double sn = std::sin(rad);
    const double dx = p.x - c.x;
    const double dy = p.y - c.y;
    return {c.x + dx * cs - dy * sn, c.y + dx * sn + dy * cs};
}

inline Vec2 eval_cubic(Vec2 p0, Vec2 p1, Vec2 p2, Vec2 p3, double t) noexcept {
    const double u = 1.0 - t;
    const double uu = u * u;
    const double tt = t * t;
    const double uuu = uu * u;
    const double ttt = tt * t;
    return {
        uuu * p0.x + 3.0 * uu * t * p1.x + 3.0 * u * tt * p2.x + ttt * p3.x,
        uuu * p0.y + 3.0 * uu * t * p1.y + 3.0 * u * tt * p2.y + ttt * p3.y,
    };
}

// Uniform arc-length resampling of a polyline into N points.
template <std::size_t N>
std::array<Vec2, N> resample_polyline(const std::vector<Vec2>& src) noexcept {
    std::array<Vec2, N> out{};
    if (src.empty()) return out;
    if (src.size() == 1) {
        out.fill(src.front());
        return out;
    }

    std::vector<double> cum(src.size(), 0.0);
    for (std::size_t i = 1; i < src.size(); ++i) {
        const double dx = src[i].x - src[i - 1].x;
        const double dy = src[i].y - src[i - 1].y;
        cum[i] = cum[i - 1] + std::hypot(dx, dy);
    }
    const double total = cum.back();
    if (total <= 1e-9) {
        out.fill(src.front());
        return out;
    }

    std::size_t seg = 0;
    for (std::size_t i = 0; i < N; ++i) {
        const double target =
            (N > 1) ? (total * static_cast<double>(i) / static_cast<double>(N - 1)) : 0.0;
        while (seg + 1 < cum.size() - 1 && cum[seg + 1] < target) {
            ++seg;
        }
        const double seg_len = cum[seg + 1] - cum[seg];
        const double local_t = (seg_len > 1e-9) ? std::clamp((target - cum[seg]) / seg_len, 0.0, 1.0) : 0.0;
        out[i] = lerp_vec(src[seg], src[seg + 1], local_t);
    }
    return out;
}

MorphStroke make_line_stroke(Vec2 a, Vec2 b, double width, double opacity) noexcept {
    MorphStroke s;
    s.width = width;
    s.opacity = opacity;
    for (int i = 0; i < kMorphStrokePoints; ++i) {
        const double t = static_cast<double>(i) / static_cast<double>(kMorphStrokePoints - 1);
        s.pts[static_cast<std::size_t>(i)] = lerp_vec(a, b, t);
    }
    return s;
}

MorphStroke make_collapsed_stroke(Vec2 c, double width = 1.25) noexcept {
    MorphStroke s;
    s.width = width;
    s.opacity = 0.0;
    s.pts.fill(c);
    return s;
}

MorphStroke make_arc_stroke(Vec2 center, double radius, double start_rad, double end_rad,
                            double width, double opacity) noexcept {
    MorphStroke s;
    s.width = width;
    s.opacity = opacity;
    for (int i = 0; i < kMorphStrokePoints; ++i) {
        const double t = static_cast<double>(i) / static_cast<double>(kMorphStrokePoints - 1);
        const double a = start_rad + (end_rad - start_rad) * t;
        s.pts[static_cast<std::size_t>(i)] = {
            center.x + radius * std::cos(a),
            center.y + radius * std::sin(a),
        };
    }
    return s;
}

MorphStroke make_cubic_stroke(Vec2 p0, Vec2 p1, Vec2 p2, Vec2 p3,
                              Vec2 p4, Vec2 p5, Vec2 p6,
                              double width, double opacity) noexcept {
    // Two joined cubic Bézier curves (p0..p3 and p3..p6), resampled to kMorphStrokePoints.
    std::vector<Vec2> dense;
    dense.reserve(33);
    for (int i = 0; i <= 16; ++i) {
        dense.push_back(eval_cubic(p0, p1, p2, p3, static_cast<double>(i) / 16.0));
    }
    for (int i = 1; i <= 16; ++i) {
        dense.push_back(eval_cubic(p3, p4, p5, p6, static_cast<double>(i) / 16.0));
    }
    MorphStroke s;
    s.pts = resample_polyline<kMorphStrokePoints>(dense);
    s.width = width;
    s.opacity = opacity;
    return s;
}

// Exact Figma Pointer=Default (node 2:6 / vector 2:10) closed teardrop Bézier contour.
// Path in 28x28 space:
//   M 11.8028 6.62973
//   L 17.8363 8.99069
//   C 21.3163 10.3524, 23.0563 11.0333, 22.9986 12.1133
//   C 22.9409 13.1934, 21.125 13.6886, 17.4932 14.6791
//   C 16.4119 14.974, 15.8712 15.1215, 15.4963 15.4963
//   C 15.1214 15.8712, 14.974 16.4119, 14.679 17.4933
//   C 13.6886 21.125, 13.1933 22.9409, 12.1133 22.9986
//   C 11.0333 23.0563, 10.3524 21.3163, 8.99069 17.8363
//   L 6.62973 11.8028
//   C 5.20405 8.15934, 4.49121 6.33764, 5.41442 5.41442
//   C 6.33764 4.49121, 8.15935 5.20405, 11.8028 6.62973 Z
std::array<Vec2, kMorphContourPoints> build_default_contour(double scale_about_tip = 1.0) noexcept {
    std::vector<Vec2> dense;
    dense.reserve(160);

    auto push_line = [&](Vec2 a, Vec2 b, int steps) {
        for (int i = 0; i < steps; ++i) {
            dense.push_back(lerp_vec(a, b, static_cast<double>(i) / static_cast<double>(steps)));
        }
    };
    auto push_cubic = [&](Vec2 p0, Vec2 p1, Vec2 p2, Vec2 p3, int steps) {
        for (int i = 0; i < steps; ++i) {
            dense.push_back(eval_cubic(p0, p1, p2, p3, static_cast<double>(i) / static_cast<double>(steps)));
        }
    };

    const Vec2 v0{11.8028, 6.62973};
    const Vec2 v1{17.8363, 8.99069};
    const Vec2 v2{22.9986, 12.1133};
    const Vec2 v3{17.4932, 14.6791};
    const Vec2 v4{15.4963, 15.4963};
    const Vec2 v5{14.6790, 17.4933};
    const Vec2 v6{12.1133, 22.9986};
    const Vec2 v7{8.99069, 17.8363};
    const Vec2 v8{6.62973, 11.8028};
    const Vec2 v9{5.41442, 5.41442};

    push_line(v0, v1, 10);
    push_cubic(v1, {21.3163, 10.3524}, {23.0563, 11.0333}, v2, 16);
    push_cubic(v2, {22.9409, 13.1934}, {21.125, 13.6886}, v3, 16);
    push_cubic(v3, {16.4119, 14.974}, {15.8712, 15.1215}, v4, 10);
    push_cubic(v4, {15.1214, 15.8712}, {14.974, 16.4119}, v5, 10);
    push_cubic(v5, {13.6886, 21.125}, {13.1933, 22.9409}, v6, 16);
    push_cubic(v6, {11.0333, 23.0563}, {10.3524, 21.3163}, v7, 16);
    push_line(v7, v8, 10);
    push_cubic(v8, {5.20405, 8.15934}, {4.49121, 6.33764}, v9, 16);
    push_cubic(v9, {6.33764, 4.49121}, {8.15935, 5.20405}, v0, 16);
    dense.push_back(v0);

    auto resampled = resample_polyline<kMorphContourPoints>(dense);
    if (std::abs(scale_about_tip - 1.0) > 1e-6) {
        const Vec2 tip{5.41442, 5.41442};
        for (auto& pt : resampled) {
            pt.x = tip.x + (pt.x - tip.x) * scale_about_tip;
            pt.y = tip.y + (pt.y - tip.y) * scale_about_tip;
        }
    }
    return resampled;
}

std::array<Vec2, kMorphContourPoints> build_circle_contour(Vec2 center, double radius) noexcept {
    std::array<Vec2, kMorphContourPoints> out{};
    for (int i = 0; i < kMorphContourPoints; ++i) {
        // Start near top-left (-3*pi/4) so morph from Default tip feels natural.
        const double a = -0.75 * kPi + (2.0 * kPi * static_cast<double>(i)) / static_cast<double>(kMorphContourPoints);
        out[static_cast<std::size_t>(i)] = {
            center.x + radius * std::cos(a),
            center.y + radius * std::sin(a),
        };
    }
    return out;
}

std::array<Vec2, kMorphContourPoints> build_segment_contour(Vec2 a, Vec2 b) noexcept {
    std::array<Vec2, kMorphContourPoints> out{};
    constexpr int half = kMorphContourPoints / 2;
    for (int i = 0; i < half; ++i) {
        const double t = static_cast<double>(i) / static_cast<double>(half);
        out[static_cast<std::size_t>(i)] = lerp_vec(a, b, t);
    }
    for (int i = half; i < kMorphContourPoints; ++i) {
        const double t = static_cast<double>(i - half) / static_cast<double>(kMorphContourPoints - half);
        out[static_cast<std::size_t>(i)] = lerp_vec(b, a, t);
    }
    return out;
}

void fill_resize_ew_strokes(std::array<MorphStroke, kMorphStrokeSlots>& strokes,
                            int base_slot, double rotation_rad) noexcept {
    const Vec2 c{14.0, 14.0};
    // Exact Figma assets/pointers/resize-ew.svg geometry:
    // Left shaft: (3.30539, 13.9981) -> (12.1105, 13.9989)
    // Right shaft: (15.8828, 13.9996) -> (24.688, 14.0004)
    // Left chevron: (5.68204, 11.3389) C (5.14376, 11.8621) (3.02091, 13.2547) (3.02093, 14)
    //               C (3.02094, 14.7453) (5.14375, 16.1379) (5.68203, 16.6611)
    // Right chevron: (22.318, 11.3389) C (22.8562, 11.8621) (24.9791, 13.2547) (24.9791, 14)
    //                C (24.9791, 14.7453) (22.8562, 16.1379) (22.318, 16.6611)
    strokes[static_cast<std::size_t>(base_slot + 0)] =
        make_line_stroke({3.30539, 13.9981}, {12.1105, 13.9989}, 1.5, 1.0);
    strokes[static_cast<std::size_t>(base_slot + 1)] =
        make_line_stroke({15.8828, 13.9996}, {24.688, 14.0004}, 1.5, 1.0);
    strokes[static_cast<std::size_t>(base_slot + 2)] = make_cubic_stroke(
        {5.68204, 11.3389}, {5.14376, 11.8621}, {3.02091, 13.2547}, {3.02093, 14.0},
        {3.02094, 14.7453}, {5.14375, 16.1379}, {5.68203, 16.6611},
        1.5, 1.0);
    strokes[static_cast<std::size_t>(base_slot + 3)] = make_cubic_stroke(
        {22.318, 11.3389}, {22.8562, 11.8621}, {24.9791, 13.2547}, {24.9791, 14.0},
        {24.9791, 14.7453}, {22.8562, 16.1379}, {22.318, 16.6611},
        1.5, 1.0);

    if (std::abs(rotation_rad) > 1e-6) {
        for (int k = 0; k < 4; ++k) {
            for (auto& pt : strokes[static_cast<std::size_t>(base_slot + k)].pts) {
                pt = rotate_around(pt, c, rotation_rad);
            }
        }
    }
}

}  // namespace

const char* pointer_shape_name(PointerShape shape) noexcept {
    switch (shape) {
        case PointerShape::Default:    return "default";
        case PointerShape::Pointer:    return "pointer";
        case PointerShape::Loading:    return "loading";
        case PointerShape::Text:       return "text";
        case PointerShape::Cross:      return "cross";
        case PointerShape::ZoomIn:     return "zoom-in";
        case PointerShape::ZoomOut:    return "zoom-out";
        case PointerShape::ResizeEW:   return "resize-ew";
        case PointerShape::ResizeNS:   return "resize-ns";
        case PointerShape::ResizeNWSE: return "resize-nwse";
        case PointerShape::ResizeNESW: return "resize-nesw";
        case PointerShape::Move:       return "move";
        case PointerShape::Forbidden:  return "forbidden";
        case PointerShape::Count:      break;
    }
    return "default";
}

PointerShape pointer_shape_from_name(std::string_view name) noexcept {
    if (name == "default" || name == "left_ptr" || name == "arrow" || name == "top_left_arrow") {
        return PointerShape::Default;
    }
    if (name == "pointer" || name == "hand2" || name == "hand1" || name == "pointing_hand" ||
        name == "openhand") {
        return PointerShape::Pointer;
    }
    if (name == "loading" || name == "wait" || name == "watch" || name == "progress" ||
        name == "left_ptr_watch" || name == "half-busy") {
        return PointerShape::Loading;
    }
    if (name == "text" || name == "xterm" || name == "ibeam" || name == "vertical-text") {
        return PointerShape::Text;
    }
    if (name == "cross" || name == "crosshair" || name == "tcross" || name == "plus" ||
        name == "cell") {
        return PointerShape::Cross;
    }
    if (name == "zoom-in" || name == "zoom_in") {
        return PointerShape::ZoomIn;
    }
    if (name == "zoom-out" || name == "zoom_out") {
        return PointerShape::ZoomOut;
    }
    if (name == "resize-ew" || name == "ew-resize" || name == "sb_h_double_arrow" ||
        name == "size_hor" || name == "e-resize" || name == "w-resize" || name == "col-resize") {
        return PointerShape::ResizeEW;
    }
    if (name == "resize-ns" || name == "ns-resize" || name == "sb_v_double_arrow" ||
        name == "size_ver" || name == "n-resize" || name == "s-resize" || name == "row-resize") {
        return PointerShape::ResizeNS;
    }
    if (name == "resize-nwse" || name == "nwse-resize" || name == "size_fdiag" ||
        name == "nw-resize" || name == "se-resize") {
        return PointerShape::ResizeNWSE;
    }
    if (name == "resize-nesw" || name == "nesw-resize" || name == "size_bdiag" ||
        name == "ne-resize" || name == "sw-resize") {
        return PointerShape::ResizeNESW;
    }
    if (name == "move" || name == "fleur" || name == "grab" || name == "grabbing" ||
        name == "all-scroll" || name == "size_all" || name == "closedhand") {
        return PointerShape::Move;
    }
    if (name == "forbidden" || name == "not-allowed" || name == "no-drop" ||
        name == "crossed_circle") {
        return PointerShape::Forbidden;
    }
    return PointerShape::Default;
}

PointerMorphFrame build_pointer_frame(PointerShape shape, double loading_angle_rad) noexcept {
    PointerMorphFrame f{};
    const Vec2 center{14.0, 14.0};
    for (auto& s : f.strokes) {
        s = make_collapsed_stroke(center);
    }

    switch (shape) {
        case PointerShape::Default: {
            f.contour = build_default_contour(1.0);
            f.fill_alpha = 1.0;
            f.rim_alpha = 1.0;
            f.badge_scale = 0.0;
            f.hot_x = 5.0;
            f.hot_y = 5.0;
            const Vec2 com{12.2, 12.2};
            for (auto& s : f.strokes) s = make_collapsed_stroke(com);
            break;
        }
        case PointerShape::Pointer: {
            // Subtle 1.05x lift + sleek accent dot for interactive hover.
            f.contour = build_default_contour(1.05);
            f.fill_alpha = 1.0;
            f.rim_alpha = 1.0;
            f.badge_scale = 1.0;
            f.badge_x = 19.6;
            f.badge_y = 19.6;
            f.hot_x = 5.0;
            f.hot_y = 5.0;
            const Vec2 com{12.4, 12.4};
            for (auto& s : f.strokes) s = make_collapsed_stroke(com);
            break;
        }
        case PointerShape::Loading: {
            // Exact Figma Pointer=Loading (node 2:13): 8 radial ticks (r = 6..9)
            // clockwise from 12 o'clock with graduated stroke weights and opacities.
            f.contour = build_circle_contour(center, 7.5);
            f.fill_alpha = 0.0;
            f.rim_alpha = 0.0;
            f.hot_x = 14.0;
            f.hot_y = 14.0;

            static constexpr double kTickWidths[8] = {
                1.75, 1.50, 1.40, 1.30, 1.20, 1.10, 1.00, 0.90
            };
            static constexpr double kTickOpacities[8] = {
                1.00, 0.90, 0.80, 0.70, 0.60, 0.50, 0.40, 0.30
            };

            for (int i = 0; i < 8; ++i) {
                // i=0 is 12 o'clock (-pi/2), stepping clockwise (+pi/4 each),
                // plus continuous clockwise rotation `loading_angle_rad`.
                const double angle = -0.5 * kPi + static_cast<double>(i) * (0.25 * kPi) + loading_angle_rad;
                const double cs = std::cos(angle);
                const double sn = std::sin(angle);
                const Vec2 outer{center.x + 9.0 * cs, center.y + 9.0 * sn};
                const Vec2 inner{center.x + 6.0 * cs, center.y + 6.0 * sn};
                f.strokes[static_cast<std::size_t>(i)] =
                    make_line_stroke(outer, inner, kTickWidths[i], kTickOpacities[i]);
            }
            break;
        }
        case PointerShape::Text: {
            // Exact Figma Pointer=Text Cursor (node 2:108): M 14 6 V 22, w=1.25.
            f.contour = build_segment_contour({14.0, 6.0}, {14.0, 22.0});
            f.hot_x = 14.0;
            f.hot_y = 14.0;
            f.strokes[0] = make_line_stroke({14.0, 6.0}, {14.0, 22.0}, 1.25, 1.0);
            break;
        }
        case PointerShape::Cross: {
            // Exact Figma Pointer=Cross (node 2:117): vertical + horizontal 16px arms, w=1.25.
            f.contour = build_circle_contour(center, 4.0);
            f.hot_x = 14.0;
            f.hot_y = 14.0;
            f.strokes[0] = make_line_stroke({14.0, 6.0}, {14.0, 22.0}, 1.25, 1.0);
            f.strokes[1] = make_line_stroke({6.00516, 13.995}, {22.0052, 13.995}, 1.25, 1.0);
            break;
        }
        case PointerShape::ZoomIn:
        case PointerShape::ZoomOut: {
            // Exact Figma Pointer=Zoom In (2:121) & Zoom Out (2:128):
            // Lens circle center (13, 12.995), radius 8, handle (19, 18.995)->(23, 22.995).
            const Vec2 lens{13.0, 12.995};
            f.contour = build_circle_contour(lens, 8.0);
            f.hot_x = 13.0;
            f.hot_y = 13.0;
            for (auto& s : f.strokes) s = make_collapsed_stroke(lens);
            if (shape == PointerShape::ZoomIn) {
                f.strokes[0] = make_line_stroke({12.9974, 8.995}, {12.9974, 16.995}, 1.25, 1.0);
            }
            f.strokes[1] = make_line_stroke({9.0, 12.9925}, {17.0, 12.9925}, 1.25, 1.0);
            f.strokes[2] = make_line_stroke({19.0, 18.995}, {23.0, 22.995}, 1.5, 1.0);
            f.strokes[3] = make_arc_stroke(lens, 8.0, -0.75 * kPi, -0.25 * kPi, 1.5, 1.0);
            f.strokes[4] = make_arc_stroke(lens, 8.0, -0.25 * kPi, 0.25 * kPi, 1.5, 1.0);
            f.strokes[5] = make_arc_stroke(lens, 8.0, 0.25 * kPi, 0.75 * kPi, 1.5, 1.0);
            f.strokes[6] = make_arc_stroke(lens, 8.0, 0.75 * kPi, 1.25 * kPi, 1.5, 1.0);
            break;
        }
        case PointerShape::ResizeEW: {
            f.contour = build_segment_contour({3.0, 14.0}, {25.0, 14.0});
            f.hot_x = 14.0;
            f.hot_y = 14.0;
            fill_resize_ew_strokes(f.strokes, 0, 0.0);
            break;
        }
        case PointerShape::ResizeNS: {
            f.contour = build_segment_contour({14.0, 3.0}, {14.0, 25.0});
            f.hot_x = 14.0;
            f.hot_y = 14.0;
            fill_resize_ew_strokes(f.strokes, 0, 0.5 * kPi);
            break;
        }
        case PointerShape::ResizeNWSE: {
            // Exact Figma assets/pointers/resize-nwse.svg (node 2:133).
            f.contour = build_segment_contour({5.3, 5.3}, {22.7, 22.7});
            f.hot_x = 14.0;
            f.hot_y = 14.0;
            f.strokes[0] = make_line_stroke({5.49401, 5.49097}, {12.4978, 12.4961}, 1.5, 1.0);
            f.strokes[1] = make_line_stroke({15.4981, 15.4974}, {22.5019, 22.5026}, 1.5, 1.0);
            f.strokes[2] = make_cubic_stroke(
                {9.5, 5.26621}, {8.6556, 5.25421}, {5.8591, 4.67328}, {5.2662, 5.26621},
                {4.6733, 5.85913}, {5.2542, 8.65559}, {5.2662, 9.5},
                1.5, 1.0);
            f.strokes[3] = make_cubic_stroke(
                {22.7338, 18.5}, {22.7458, 19.3444}, {23.3267, 22.1409}, {22.7338, 22.7338},
                {22.1409, 23.3267}, {19.3444, 22.7458}, {18.5, 22.7338},
                1.5, 1.0);
            break;
        }
        case PointerShape::ResizeNESW: {
            // Exact Figma assets/pointers/resize-nesw.svg (node 2:142).
            f.contour = build_segment_contour({5.3, 22.7}, {22.7, 5.3});
            f.hot_x = 14.0;
            f.hot_y = 14.0;
            f.strokes[0] = make_line_stroke({5.49096, 22.506}, {12.4961, 15.5022}, 1.5, 1.0);
            f.strokes[1] = make_line_stroke({15.4974, 12.5019}, {22.5026, 5.4981}, 1.5, 1.0);
            f.strokes[2] = make_cubic_stroke(
                {5.2662, 18.5}, {5.2542, 19.3444}, {4.67327, 22.1409}, {5.2662, 22.7338},
                {5.85912, 23.3267}, {8.65558, 22.7458}, {9.49999, 22.7338},
                1.5, 1.0);
            f.strokes[3] = make_cubic_stroke(
                {18.5, 5.2662}, {19.3444, 5.2542}, {22.1409, 4.6733}, {22.7338, 5.2662},
                {23.3267, 5.8591}, {22.7458, 8.6556}, {22.7338, 9.5},
                1.5, 1.0);
            break;
        }
        case PointerShape::Move: {
            f.contour = build_circle_contour(center, 6.0);
            f.hot_x = 14.0;
            f.hot_y = 14.0;
            fill_resize_ew_strokes(f.strokes, 0, 0.0);
            fill_resize_ew_strokes(f.strokes, 4, 0.5 * kPi);
            break;
        }
        case PointerShape::Forbidden: {
            f.contour = build_circle_contour(center, 7.4);
            f.hot_x = 14.0;
            f.hot_y = 14.0;
            f.strokes[0] = make_line_stroke({8.8, 8.8}, {19.2, 19.2}, 1.55, 1.0);
            f.strokes[3] = make_arc_stroke(center, 7.4, -0.75 * kPi, -0.25 * kPi, 1.55, 1.0);
            f.strokes[4] = make_arc_stroke(center, 7.4, -0.25 * kPi, 0.25 * kPi, 1.55, 1.0);
            f.strokes[5] = make_arc_stroke(center, 7.4, 0.25 * kPi, 0.75 * kPi, 1.55, 1.0);
            f.strokes[6] = make_arc_stroke(center, 7.4, 0.75 * kPi, 1.25 * kPi, 1.55, 1.0);
            break;
        }
        case PointerShape::Count:
            break;
    }

    return f;
}

PointerMorphFrame lerp_pointer_frame(const PointerMorphFrame& a,
                                     const PointerMorphFrame& b,
                                     double t) noexcept {
    const double u = std::clamp(t, 0.0, 1.0);
    PointerMorphFrame out{};
    for (std::size_t i = 0; i < kMorphContourPoints; ++i) {
        out.contour[i] = lerp_vec(a.contour[i], b.contour[i], u);
    }
    out.fill_alpha = std::clamp(lerp_val(a.fill_alpha, b.fill_alpha, u), 0.0, 1.0);
    out.rim_alpha = std::clamp(lerp_val(a.rim_alpha, b.rim_alpha, u), 0.0, 1.0);
    out.badge_scale = std::clamp(lerp_val(a.badge_scale, b.badge_scale, u), 0.0, 1.0);
    out.badge_x = lerp_val(a.badge_x, b.badge_x, u);
    out.badge_y = lerp_val(a.badge_y, b.badge_y, u);
    out.hot_x = lerp_val(a.hot_x, b.hot_x, u);
    out.hot_y = lerp_val(a.hot_y, b.hot_y, u);

    for (std::size_t s = 0; s < kMorphStrokeSlots; ++s) {
        for (std::size_t p = 0; p < kMorphStrokePoints; ++p) {
            out.strokes[s].pts[p] = lerp_vec(a.strokes[s].pts[p], b.strokes[s].pts[p], u);
        }
        out.strokes[s].width = std::max(0.1, lerp_val(a.strokes[s].width, b.strokes[s].width, u));
        out.strokes[s].opacity = std::clamp(lerp_val(a.strokes[s].opacity, b.strokes[s].opacity, u), 0.0, 1.0);
    }
    return out;
}

PointerMorphController::PointerMorphController() noexcept
    : from_frame_(build_pointer_frame(PointerShape::Default, 0.0)) {
    morph_spring_.set_reduced_motion_override(false);
    custom_spring_.set_reduced_motion_override(false);
    morph_spring_.set(1.0, 0.0);
    custom_spring_.set(0.0, 0.0);
}

void PointerMorphController::set_target(PointerShape shape) noexcept {
    if (shape == PointerShape::Count) shape = PointerShape::Default;
    if (shape == target_shape_) return;

    // Snapshot the current interpolated frame so rapid mid-flight switches
    // continue seamlessly from the exact on-screen geometry (C1 continuity).
    from_frame_ = evaluate();
    from_shape_ = target_shape_;
    target_shape_ = shape;

    if (reduced_motion_) {
        morph_spring_.set(1.0, 0.0);
    } else {
        morph_spring_.set(0.0, 0.0);
        morph_spring_.retarget(1.0);
    }
}

void PointerMorphController::set_custom_active(bool active) noexcept {
    const double dst = active ? 1.0 : 0.0;
    if (reduced_motion_) {
        custom_spring_.set(dst, 0.0);
    } else {
        custom_spring_.retarget(dst);
    }
}

void PointerMorphController::set_reduced_motion(bool reduced) noexcept {
    reduced_motion_ = reduced;
    morph_spring_.set_reduced_motion_override(reduced);
    custom_spring_.set_reduced_motion_override(reduced);
    if (reduced_motion_) {
        morph_spring_.set(1.0, 0.0);
        custom_spring_.set(custom_spring_.target(), 0.0);
    }
}

bool PointerMorphController::is_animating() const noexcept {
    const bool loading_visible =
        (target_shape_ == PointerShape::Loading ||
         (from_shape_ == PointerShape::Loading && !morph_spring_.settled())) &&
        custom_spring_.value() < 0.99;
    return loading_visible || !morph_spring_.settled() || !custom_spring_.settled();
}

bool PointerMorphController::step(double dt_sec) noexcept {
    const double dt = std::clamp(dt_sec, 0.0, 0.1);
    morph_spring_.step(dt);
    custom_spring_.step(dt);

    const bool loading_active =
        target_shape_ == PointerShape::Loading ||
        (from_shape_ == PointerShape::Loading && !morph_spring_.settled());
    if (loading_active) {
        // Under reduced motion, step gently at half speed so loading feedback
        // remains alive without rapid motion.
        const double speed = reduced_motion_ ? (kLoadingAngularVelocity * 0.45) : kLoadingAngularVelocity;
        loading_angle_rad_ = std::fmod(loading_angle_rad_ + speed * dt, 2.0 * kPi);
    }

    return is_animating();
}

PointerMorphFrame PointerMorphController::evaluate() const noexcept {
    const double t = morph_spring_.value();
    const bool settled = morph_spring_.settled();
    if (evaluate_cache_valid_ && evaluate_cache_target_ == target_shape_ &&
        evaluate_cache_from_ == from_shape_ &&
        evaluate_cache_angle_ == loading_angle_rad_ && evaluate_cache_t_ == t &&
        evaluate_cache_settled_ == settled) {
        return evaluate_cache_frame_;
    }
    const PointerMorphFrame target_frame = build_pointer_frame(target_shape_, loading_angle_rad_);
    PointerMorphFrame frame = target_frame;
    if (!(t >= 0.9999 && settled)) {
        frame = lerp_pointer_frame(from_frame_, target_frame, t);
    }
    evaluate_cache_valid_ = true;
    evaluate_cache_target_ = target_shape_;
    evaluate_cache_from_ = from_shape_;
    evaluate_cache_angle_ = loading_angle_rad_;
    evaluate_cache_t_ = t;
    evaluate_cache_settled_ = settled;
    evaluate_cache_frame_ = frame;
    return frame;
}

}  // namespace finn::comp
