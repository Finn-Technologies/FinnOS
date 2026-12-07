// Snap-layout geometry for finn-comp multitasking, kept pure so it can be
// tested without a display (same pattern as backdrop_crop.hpp).
//
// Three jobs live here:
//
//  * snap_zone_at(): which edge/corner zone a pointer is in while a window
//    is being dragged. Corners win over edges. The compositor turns the
//    zone into a preview rectangle and, on release, snaps the window. The
//    zone only changes a handful of times per drag, so the preview ghost
//    repaints on zone changes, never per pointer-motion event.
//
//  * snap_rect_for(): the rectangle one window occupies for a single
//    SnapEdge (halves, quarters, thirds, wide splits), clamped to the
//    usable area and grown from its snapped edge when the window's minimum
//    size is larger than the slot, so a snapped window can never spill
//    off-screen.
//
//  * snap_layout_slot_rects(): the tiling rectangles of a whole snap
//    layout preset (the hover-maximize menu's arrangements). Rectangles
//    are computed for the preset as a set, so the picked windows tile the
//    usable area exactly; snap_rect_for() alone cannot promise that for
//    the companion slots (its RightThird is the thirds-grid column).
//
// Preset indices are part of the QML contract: FinnWindowControls.qml
// emits them and CompositorServer::applySnapLayout() consumes them. Keep
// the two lists in step.

#ifndef FINN_COMP_CORE_SNAP_LAYOUT_HPP
#define FINN_COMP_CORE_SNAP_LAYOUT_HPP

#include <algorithm>
#include <array>
#include <cstdint>
#include <initializer_list>

namespace finn::comp {

struct RectI {
    int x = 0;
    int y = 0;
    int width = 0;
    int height = 0;
    bool operator==(const RectI&) const = default;
};

enum class SnapEdge {
    None,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    // Append only: existing values are persisted nowhere, but QML and the
    // window-state file agree on ordering by construction, not by value.
    LeftTwoThirds,
    RightTwoThirds,
    LeftThird,
    CenterThird,
    RightThird,
};

// Drop-target zone while dragging a window. Maximize is the top edge;
// the bottom edge alone deliberately has no zone (Windows has none
// either, and bottom is where the dock lives).
enum class SnapZone : std::uint8_t {
    None = 0,
    Maximize = 1,
    Left = 2,
    Right = 3,
    TopLeft = 4,
    TopRight = 5,
    BottomLeft = 6,
    BottomRight = 7,
};

// Hover-maximize snap layouts, in menu order. Slots are filled anchor
// first, then by the split-screen picker for each remaining slot.
enum class SnapLayoutPreset : int {
    HalvesLeft = 0,   // this window left half, picker fills right half
    HalvesRight = 1,  // this window right half, picker fills left half
    WideLeft = 2,     // this window left 2/3, picker fills right 1/3
    WideRight = 3,    // this window right 2/3, picker fills left 1/3
    Thirds = 4,       // this window left 1/3, picker fills middle, then right
    Quarters = 5,     // this window top-left, picker fills clockwise
};

struct SnapLayoutSlots {
    std::array<SnapEdge, 4> edges{};
    int count = 0;
};

inline SnapLayoutSlots snap_layout_slots(SnapLayoutPreset preset) noexcept {
    SnapLayoutSlots s;
    const auto set = [&s](std::initializer_list<SnapEdge> edges) {
        s.count = static_cast<int>(edges.size());
        int i = 0;
        for (const SnapEdge e : edges) s.edges[static_cast<std::size_t>(i++)] = e;
    };
    switch (preset) {
        case SnapLayoutPreset::HalvesLeft:
            set({SnapEdge::Left, SnapEdge::Right});
            break;
        case SnapLayoutPreset::HalvesRight:
            set({SnapEdge::Right, SnapEdge::Left});
            break;
        case SnapLayoutPreset::WideLeft:
            set({SnapEdge::LeftTwoThirds, SnapEdge::RightThird});
            break;
        case SnapLayoutPreset::WideRight:
            set({SnapEdge::RightTwoThirds, SnapEdge::LeftThird});
            break;
        case SnapLayoutPreset::Thirds:
            set({SnapEdge::LeftThird, SnapEdge::CenterThird, SnapEdge::RightThird});
            break;
        case SnapLayoutPreset::Quarters:
            set({SnapEdge::TopLeft, SnapEdge::TopRight, SnapEdge::BottomRight,
                 SnapEdge::BottomLeft});
            break;
    }
    return s;
}

inline SnapEdge snap_edge_for_zone(SnapZone zone) noexcept {
    switch (zone) {
        case SnapZone::Left: return SnapEdge::Left;
        case SnapZone::Right: return SnapEdge::Right;
        case SnapZone::TopLeft: return SnapEdge::TopLeft;
        case SnapZone::TopRight: return SnapEdge::TopRight;
        case SnapZone::BottomLeft: return SnapEdge::BottomLeft;
        case SnapZone::BottomRight: return SnapEdge::BottomRight;
        case SnapZone::None:
        case SnapZone::Maximize: return SnapEdge::None;
    }
    return SnapEdge::None;
}

// The preset a drag-to-edge release should continue with: halves offer
// the other half in the split picker, a corner offers the remaining
// quarters clockwise from the dropped corner.
inline SnapLayoutPreset snap_preset_for_zone(SnapZone zone) noexcept {
    switch (zone) {
        case SnapZone::Left: return SnapLayoutPreset::HalvesLeft;
        case SnapZone::Right: return SnapLayoutPreset::HalvesRight;
        case SnapZone::TopLeft:
        case SnapZone::TopRight:
        case SnapZone::BottomLeft:
        case SnapZone::BottomRight: return SnapLayoutPreset::Quarters;
        case SnapZone::None:
        case SnapZone::Maximize: return SnapLayoutPreset::HalvesLeft;
    }
    return SnapLayoutPreset::HalvesLeft;
}

inline SnapZone snap_zone_at(const RectI& usable, int px, int py,
                             int edge_px = 6, int corner_px = 28) noexcept {
    if (usable.width <= 0 || usable.height <= 0) return SnapZone::None;
    const int edge = std::clamp(edge_px, 1, std::max(1, std::min(usable.width, usable.height) / 4));
    const int corner = std::max(edge, corner_px);
    const int right = usable.x + usable.width - 1;
    const int bottom = usable.y + usable.height - 1;

    const bool near_l = px <= usable.x + edge;
    const bool near_r = px >= right - edge;
    const bool near_t = py <= usable.y + edge;
    // Corners reach further along the vertical axis than the top/bottom
    // edge bands: a pointer hard against the left edge and within
    // corner_px of the top names the top-left quarter, not Left.
    if ((near_l || near_r) && (py <= usable.y + corner || py >= bottom - corner)) {
        if (near_l) return (py <= usable.y + corner) ? SnapZone::TopLeft : SnapZone::BottomLeft;
        return (py <= usable.y + corner) ? SnapZone::TopRight : SnapZone::BottomRight;
    }
    if (near_l) return SnapZone::Left;
    if (near_r) return SnapZone::Right;
    if (near_t) return SnapZone::Maximize;
    return SnapZone::None;
}

namespace snap_layout_detail {

inline int clamp_size(int want, int min_size, int area_size) noexcept {
    // Grow to the window minimum, but never past the usable area: a
    // snapped window stays fully on-screen even when its minimum is
    // larger than the slot.
    return std::clamp(std::max(want, min_size), 0, std::max(0, area_size));
}

// Re-anchor a slot rectangle after a minimum-size clamp grew it: left
// slots keep their left edge, right slots their right edge, centre
// slots their centre. Vertical anchoring mirrors the same rule.
inline RectI clamp_slot(RectI r, SnapEdge edge, const RectI& usable,
                        int min_w, int min_h) noexcept {
    const int w = clamp_size(r.width, min_w, usable.width);
    const int h = clamp_size(r.height, min_h, usable.height);
    switch (edge) {
        case SnapEdge::Left:
        case SnapEdge::LeftTwoThirds:
        case SnapEdge::LeftThird:
        case SnapEdge::TopLeft:
        case SnapEdge::BottomLeft:
            r.x = usable.x;
            break;
        case SnapEdge::Right:
        case SnapEdge::RightTwoThirds:
        case SnapEdge::RightThird:
        case SnapEdge::TopRight:
        case SnapEdge::BottomRight:
            r.x = usable.x + usable.width - w;
            break;
        case SnapEdge::CenterThird:
            r.x = r.x + (r.width - w) / 2;
            break;
        case SnapEdge::None:
            break;
    }
    switch (edge) {
        case SnapEdge::TopLeft:
        case SnapEdge::TopRight:
            r.y = usable.y;
            break;
        case SnapEdge::BottomLeft:
        case SnapEdge::BottomRight:
            r.y = usable.y + usable.height - h;
            break;
        case SnapEdge::Left:
        case SnapEdge::Right:
        case SnapEdge::LeftTwoThirds:
        case SnapEdge::RightTwoThirds:
        case SnapEdge::LeftThird:
        case SnapEdge::CenterThird:
        case SnapEdge::RightThird:
        case SnapEdge::None:
            r.y = usable.y;
            break;
    }
    r.width = w;
    r.height = h;
    return r;
}

inline int half_span(int area, int gap) noexcept {
    return std::max(240, (area - gap) / 2);
}

inline int wide_span(int area, int gap) noexcept {
    const int unit = std::max(0, area - gap);
    return unit * 2 / 3;
}

inline void third_spans(int area, int gap, int& first, int& second, int& third) noexcept {
    const int inner = std::max(0, area - 2 * gap);
    const int base = inner / 3;
    const int rem = inner % 3;
    first = base + (rem > 0 ? 1 : 0);
    second = base + (rem > 1 ? 1 : 0);
    third = base;
}

}  // namespace snap_layout_detail

// Rectangle for a single snapped window. min_w/min_h are the window's own
// minimums; the slot grows from its snapped edge to fit them.
inline RectI snap_rect_for(const RectI& usable, SnapEdge edge,
                           int min_w = 0, int min_h = 0, int gap = 8) noexcept {
    using namespace snap_layout_detail;
    const int g = std::max(0, gap);
    const int W = usable.width;
    const int H = usable.height;
    const int hw = half_span(W, g);
    const int hh = std::max(160, (H - g) / 2);
    int first = 0, second = 0, third = 0;
    third_spans(W, g, first, second, third);
    const int wide = wide_span(W, g);

    RectI r{usable.x, usable.y, W, H};
    switch (edge) {
        case SnapEdge::None: break;
        case SnapEdge::Left: r = {usable.x, usable.y, hw, H}; break;
        case SnapEdge::Right: r = {usable.x + W - hw, usable.y, hw, H}; break;
        case SnapEdge::LeftTwoThirds: r = {usable.x, usable.y, wide, H}; break;
        case SnapEdge::RightTwoThirds: r = {usable.x + W - wide, usable.y, wide, H}; break;
        case SnapEdge::LeftThird: r = {usable.x, usable.y, first, H}; break;
        case SnapEdge::CenterThird: r = {usable.x + first + g, usable.y, second, H}; break;
        case SnapEdge::RightThird: r = {usable.x + W - third, usable.y, third, H}; break;
        case SnapEdge::TopLeft: r = {usable.x, usable.y, hw, hh}; break;
        case SnapEdge::TopRight: r = {usable.x + W - hw, usable.y, hw, hh}; break;
        case SnapEdge::BottomLeft: r = {usable.x, usable.y + H - hh, hw, hh}; break;
        case SnapEdge::BottomRight:
            r = {usable.x + W - hw, usable.y + H - hh, hw, hh};
            break;
    }
    if (edge == SnapEdge::None) return r;
    return clamp_slot(r, edge, usable, min_w, min_h);
}

// Tiling rectangles for every slot of a preset, in slot order. Computed
// as a set so picked windows meet edge to edge with exactly `gap`
// between them; each rectangle is then grown from its snapped edge if
// the window minimum needs more room.
inline std::array<RectI, 4> snap_layout_slot_rects(const RectI& usable,
                                                   SnapLayoutPreset preset,
                                                   int min_w = 0, int min_h = 0,
                                                   int gap = 8) noexcept {
    using namespace snap_layout_detail;
    const int g = std::max(0, gap);
    const int W = usable.width;
    const int H = usable.height;
    const int hw = half_span(W, g);
    const int hh = std::max(160, (H - g) / 2);
    const int wide = wide_span(W, g);
    int first = 0, second = 0, third = 0;
    third_spans(W, g, first, second, third);

    std::array<RectI, 4> rects{};
    const auto put = [&rects, &usable, min_w, min_h](int i, RectI r, SnapEdge e) {
        rects[static_cast<std::size_t>(i)] = clamp_slot(r, e, usable, min_w, min_h);
    };
    const int x = usable.x;
    const int y = usable.y;
    switch (preset) {
        case SnapLayoutPreset::HalvesLeft:
            put(0, {x, y, hw, H}, SnapEdge::Left);
            put(1, {x + W - hw, y, hw, H}, SnapEdge::Right);
            break;
        case SnapLayoutPreset::HalvesRight:
            put(0, {x + W - hw, y, hw, H}, SnapEdge::Right);
            put(1, {x, y, hw, H}, SnapEdge::Left);
            break;
        case SnapLayoutPreset::WideLeft:
            put(0, {x, y, wide, H}, SnapEdge::LeftTwoThirds);
            put(1, {x + wide + g, y, W - wide - g, H}, SnapEdge::RightThird);
            break;
        case SnapLayoutPreset::WideRight:
            put(0, {x + W - wide, y, wide, H}, SnapEdge::RightTwoThirds);
            put(1, {x, y, W - wide - g, H}, SnapEdge::LeftThird);
            break;
        case SnapLayoutPreset::Thirds:
            put(0, {x, y, first, H}, SnapEdge::LeftThird);
            put(1, {x + first + g, y, second, H}, SnapEdge::CenterThird);
            put(2, {x + W - third, y, third, H}, SnapEdge::RightThird);
            break;
        case SnapLayoutPreset::Quarters:
            put(0, {x, y, hw, hh}, SnapEdge::TopLeft);
            put(1, {x + W - hw, y, hw, hh}, SnapEdge::TopRight);
            put(2, {x + W - hw, y + H - hh, hw, hh}, SnapEdge::BottomRight);
            put(3, {x, y + H - hh, hw, hh}, SnapEdge::BottomLeft);
            break;
    }
    return rects;
}

// Rectangle of one named slot inside a preset's tiling. The assist
// rotates slot order (a window dropped on BottomRight fills the
// remaining quarters clockwise from there), so rects must be looked up
// by edge, never by position in the rotated order.
inline RectI snap_layout_slot_rect_for(const RectI& usable, SnapLayoutPreset preset,
                                       SnapEdge edge, int min_w = 0, int min_h = 0,
                                       int gap = 8) noexcept {
    const SnapLayoutSlots layout_slots = snap_layout_slots(preset);
    const std::array<RectI, 4> rects =
        snap_layout_slot_rects(usable, preset, min_w, min_h, gap);
    for (int i = 0; i < layout_slots.count; ++i) {
        if (layout_slots.edges[static_cast<std::size_t>(i)] == edge) {
            return rects[static_cast<std::size_t>(i)];
        }
    }
    return snap_rect_for(usable, edge, min_w, min_h, gap);
}

}  // namespace finn::comp

#endif  // FINN_COMP_CORE_SNAP_LAYOUT_HPP
