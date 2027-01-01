#pragma once

#include <QtWaylandCompositor/QWaylandCompositor>
#include <QtWaylandCompositor/QWaylandKeyboard>
#include <QtWaylandCompositor/QWaylandSeat>
#include <QtWaylandCompositor/QWaylandSurface>

namespace finn::comp {

// Qt keeps separate keyboard and seat focus pointers. During client teardown
// a view can give focus back to a surface after the resource destroy listeners
// have fired. Clear it before Qt releases the surface, even for subsurfaces
// which have no window model entry. A later wl_keyboard bind reads this pointer.
inline void watchKeyboardLifetime(QWaylandCompositor* compositor) {
    QObject::connect(compositor, &QWaylandCompositor::surfaceCreated, compositor,
                     [compositor](QWaylandSurface* surface) {
        QObject::connect(surface, &QWaylandSurface::surfaceDestroyed, compositor,
                         [compositor, surface]() {
            auto* seat = compositor->defaultSeat();
            if (!seat) return;
            if (seat->keyboardFocus() == surface) seat->setKeyboardFocus(nullptr);
            if (auto* keyboard = seat->keyboard(); keyboard && keyboard->focus() == surface)
                keyboard->setFocus(nullptr);
        }, Qt::DirectConnection);
    });
}

}  // namespace finn::comp
