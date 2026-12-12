// wp_fractional_scale_v1 manager for finn-comp.
//
// Qt 6.12's QWaylandCompositor advertises wl_output.scale=1 and has no
// fractional-scale support, so Chromium-family and GDK clients cannot
// follow the FinnOS display scale through the protocol: they either render
// 1:1 or need a forced device scale factor, which crops their frames
// inside their own buffers (layout at the forced scale, buffer sized for
// the output scale). This small libwayland global advertises the current
// UI scale in 1/120 units so clients render at exactly that scale:
// buffer = DIP * scale, configure sizes stay in surface-local (DIP)
// coordinates, and the scene's existing buffer/destination ratio math
// maps them back to output pixels.
//
// Only built when wayland-scanner and the staging protocol XML are
// available (FINN_HAVE_FRACTIONAL_SCALE); otherwise finn-comp behaves
// exactly as before.

#ifndef FINN_COMP_FRACTIONAL_SCALE_HPP
#define FINN_COMP_FRACTIONAL_SCALE_HPP

#include <cstdint>

struct wl_display;
struct wl_global;
struct wl_resource;

namespace finn::comp {

class FractionalScaleManager {
public:
    struct Impl;
    explicit FractionalScaleManager(wl_display* display);
    ~FractionalScaleManager();

    FractionalScaleManager(const FractionalScaleManager&) = delete;
    FractionalScaleManager& operator=(const FractionalScaleManager&) = delete;

    bool active() const { return global_ != nullptr; }
    void setPreferredScale(double scale);
    double preferredScaleFor(const wl_resource* surface) const;

private:
    Impl* impl_ = nullptr;
    wl_global* global_ = nullptr;
    uint32_t scale120_ = 120;
};

}  // namespace finn::comp

#endif  // FINN_COMP_FRACTIONAL_SCALE_HPP
