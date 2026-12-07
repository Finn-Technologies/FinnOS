// zwp_pointer_gestures_v1 (unstable) global for finn-comp.
//
// Qt 6 WaylandCompositor does not expose zwp_pointer_gestures_v1, so
// browsers and editors cannot receive native 2-finger trackpad pinch-to-zoom
// events. Serving the protocol directly on the underlying wl_display (the
// same pattern as fractional_scale.hpp) delivers smooth pinch begin/update/end
// events to any Wayland client that binds zwp_pointer_gestures_v1.

#ifndef FINN_COMP_POINTER_GESTURES_HPP
#define FINN_COMP_POINTER_GESTURES_HPP

#include <cstdint>

struct wl_display;
struct wl_global;
struct wl_resource;

namespace finn::comp {

class PointerGesturesManager {
public:
    explicit PointerGesturesManager(wl_display* display);
    ~PointerGesturesManager();

    PointerGesturesManager(const PointerGesturesManager&) = delete;
    PointerGesturesManager& operator=(const PointerGesturesManager&) = delete;

    // Returns true if the client owning surface_res has bound at least one
    // zwp_pointer_gesture_pinch_v1 object.
    bool hasPinchListener(wl_resource* surface_res) const;

    bool sendPinchBegin(wl_resource* surface_res, std::uint32_t serial,
                        std::uint32_t time_ms, std::uint32_t fingers);
    bool sendPinchUpdate(wl_resource* surface_res, std::uint32_t time_ms,
                         double dx, double dy, double scale, double rotation);
    bool sendPinchEnd(wl_resource* surface_res, std::uint32_t serial,
                      std::uint32_t time_ms, bool cancelled);

    struct Impl;

private:
    Impl* impl_ = nullptr;
    wl_global* global_ = nullptr;
};

}  // namespace finn::comp

#endif  // FINN_COMP_POINTER_GESTURES_HPP
