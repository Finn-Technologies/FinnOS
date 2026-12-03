// RoundedClipItem: QSGClipNode-based rounded rectangle clip container for finn-comp.
// Clips WaylandQuickItem client buffers cleanly to FinnOS's 12dp rounded window
// corners in both hardware (EGLFS/RHI) and software (QT_QUICK_BACKEND=software)
// Qt Quick renderers.

#ifndef FINN_COMP_ROUNDED_CLIP_ITEM_HPP
#define FINN_COMP_ROUNDED_CLIP_ITEM_HPP

#include <QPolygonF>
#include <QQuickItem>
#include <QSGClipNode>
#include <QSGGeometry>
#include <cmath>
#include <vector>

#include "ui/finn/components.hpp"

namespace finn::comp {

class RoundedClipItem : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(qreal radius READ radius WRITE setRadius NOTIFY radiusChanged)

public:
    explicit RoundedClipItem(QQuickItem* parent = nullptr) : QQuickItem(parent) {
        setFlag(ItemHasContents, true);
        setClip(true);
    }

    qreal radius() const { return radius_; }
    void setRadius(qreal r) {
        if (std::abs(r - radius_) < 0.01) return;
        radius_ = r;
        emit radiusChanged();
        update();
    }

signals:
    void radiusChanged();

protected:
    QSGNode* updatePaintNode(QSGNode* oldNode, UpdatePaintNodeData*) override {
        auto* clipNode = static_cast<QSGClipNode*>(oldNode);
        if (!clipNode) {
            clipNode = new QSGClipNode();
            clipNode->setFlag(QSGNode::OwnsGeometry, true);
        }

        const float w = static_cast<float>(width());
        const float h = static_cast<float>(height());
        if (w <= 0.0f || h <= 0.0f) {
            clipNode->setClipRect(QRectF(0, 0, 0, 0));
            clipNode->setIsRectangular(true);
            return clipNode;
        }

        const float r = std::clamp(static_cast<float>(radius_), 0.0f, std::min(w, h) * 0.5f);
        if (r < 0.5f) {
            clipNode->setClipRect(QRectF(0, 0, w, h));
            clipNode->setIsRectangular(true);
            return clipNode;
        }

        // Sample the exact FinnOS superellipse path (finn_rounded_path) so
        // every app window shares identical curvature with Start Menu & Taskbar pills.
        const QPolygonF poly =
            finn::ui::finn_rounded_path(QRectF(0.0, 0.0, w, h), r).toFillPolygon();
        if (poly.size() < 3) {
            clipNode->setClipRect(QRectF(0, 0, w, h));
            clipNode->setIsRectangular(true);
            return clipNode;
        }

        std::vector<QSGGeometry::Point2D> pts;
        pts.reserve(static_cast<std::size_t>(poly.size()) + 2);
        pts.push_back({w * 0.5f, h * 0.5f});
        for (const QPointF& pt : poly) {
            pts.push_back({static_cast<float>(pt.x()), static_cast<float>(pt.y())});
        }
        pts.push_back(pts[1]);

        auto* geom = new QSGGeometry(QSGGeometry::defaultAttributes_Point2D(),
                                     static_cast<int>(pts.size()));
        geom->setDrawingMode(QSGGeometry::DrawTriangleFan);
        auto* v = geom->vertexDataAsPoint2D();
        for (std::size_t i = 0; i < pts.size(); ++i) {
            v[i] = pts[i];
        }

        clipNode->setGeometry(geom);
        clipNode->setClipRect(QRectF(0, 0, w, h));
        clipNode->setIsRectangular(false);
        clipNode->markDirty(QSGNode::DirtyGeometry);
        return clipNode;
    }

private:
    qreal radius_ = 12.0;
};

}  // namespace finn::comp

#endif  // FINN_COMP_ROUNDED_CLIP_ITEM_HPP
