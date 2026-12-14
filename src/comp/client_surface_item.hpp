// ClientSurfaceItem: a WaylandQuickItem whose hit area is the surface's input region.
//
// Qt Quick delivers hover to the first sibling whose contains() is true and then
// stops, even if that item ignores the event. QWaylandQuickItem keeps the default
// rectangular contains(), so the fullscreen shell overlay claimed hover everywhere
// and never offered it to the windows beneath its input-region holes. Honouring
// the input region here lets hover (and clicks and wheel) fall through naturally.

#ifndef FINN_COMP_CLIENT_SURFACE_ITEM_HPP
#define FINN_COMP_CLIENT_SURFACE_ITEM_HPP

#include <QtWaylandCompositor/QWaylandQuickItem>

namespace finn::comp {

class ClientSurfaceItem : public QWaylandQuickItem {
    Q_OBJECT

public:
    explicit ClientSurfaceItem(QQuickItem* parent = nullptr) : QWaylandQuickItem(parent) {}

    bool contains(const QPointF& point) const override {
        return surface() ? inputRegionContains(point) : QWaylandQuickItem::contains(point);
    }
};

}  // namespace finn::comp

#endif  // FINN_COMP_CLIENT_SURFACE_ITEM_HPP
