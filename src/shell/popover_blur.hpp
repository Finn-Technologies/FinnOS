// SPDX-License-Identifier: MIT
#pragma once

#include <QPointer>
#include <QQuickItem>
#include <QRectF>
#include <vector>

namespace finn::shell {

// Search has two glass surfaces sharing one spring. The Loader can destroy
// both while switching form factors, including halfway through a fade.
struct PopoverBlur {
    QPointer<QQuickItem> panel;
    QPointer<QQuickItem> surface;
    qreal radius;
    QRectF bounds;
    qreal scaled_radius = 0;
    qreal opacity = 0;

    bool refresh() {
        // Clear a little ahead of the 1% visibility cutoff so the compositor
        // doesn't leave a trailing frame when the surface disappears.
        if (!panel || !surface || !surface->isVisible() || panel->opacity() <= 0.05 ||
            surface->width() <= 0 || surface->height() <= 0) {
            if (opacity == 0) return false;
            opacity = 0;
            return true;
        }
        const auto rect = surface->mapRectToScene(QRectF(QPointF(), surface->size()));
        const qreal next_radius = radius * rect.width() / surface->width();
        if (bounds == rect && opacity == panel->opacity() && scaled_radius == next_radius)
            return false;
        bounds = rect;
        scaled_radius = next_radius;
        opacity = panel->opacity();
        return true;
    }
};

// Repeater and Loader can retire a visible surface without a closing frame.
inline bool refresh_blurs(std::vector<PopoverBlur>& blurs) {
    bool changed = std::erase_if(blurs, [](const auto& blur) {
        return !blur.panel || !blur.surface;
    }) != 0;
    for (auto& blur : blurs) {
        if (blur.refresh()) changed = true;
    }
    return changed;
}

}  // namespace finn::shell
