// Real-time compositor backdrop blur QQuickPaintedItem implementation.

#include "comp/backdrop_item.hpp"

#include "common/liquid_glass.hpp"
#include "comp/core/backdrop_crop.hpp"
#include "comp/server.hpp"

#include <QPainter>
#include <QPainterPath>
#include <algorithm>
#include <cmath>

namespace finn::comp {

namespace {

QPainterPath rounded_backdrop_path(const QRectF& rect, qreal radius) {
    const qreal half_min = std::min(rect.width(), rect.height()) * 0.5;
    const qreal r = std::clamp(radius, 0.0, half_min);
    QPainterPath p;
    if (r <= 0.5) {
        p.addRect(rect);
    } else {
        p.addRoundedRect(rect, r, r);
    }
    return p;
}

}  // namespace

CompositorBackdropItem::CompositorBackdropItem(QQuickItem* parent)
    : QQuickPaintedItem(parent) {
    setAntialiasing(true);
    setOpaquePainting(false);
    setRenderTarget(QQuickPaintedItem::Image);
}

void CompositorBackdropItem::setServer(QObject* s) {
    if (server_ == s) return;
    server_ = s;
    update();
    emit changed();
}

void CompositorBackdropItem::setWindowId(quint64 id) {
    if (window_id_ == id) return;
    window_id_ = id;
    update();
    emit changed();
}

void CompositorBackdropItem::setScreenX(qreal x) {
    if (std::abs(screen_x_ - x) < 0.5) return;
    screen_x_ = x;
    update();
    emit changed();
}

void CompositorBackdropItem::setScreenY(qreal y) {
    if (std::abs(screen_y_ - y) < 0.5) return;
    screen_y_ = y;
    update();
    emit changed();
}

void CompositorBackdropItem::setRadius(qreal r) {
    if (std::abs(radius_ - r) < 0.1) return;
    radius_ = r;
    update();
    emit changed();
}

void CompositorBackdropItem::setBackdropVersion(int v) {
    if (backdrop_version_ == v) return;
    backdrop_version_ = v;
    update();
    emit changed();
}

void CompositorBackdropItem::geometryChange(const QRectF& newGeometry,
                                            const QRectF& oldGeometry) {
    QQuickPaintedItem::geometryChange(newGeometry, oldGeometry);
    if (newGeometry.size() != oldGeometry.size()) {
        // Backing a frosted blur at half resolution cuts CPU rasterization and
        // GPU texture upload bandwidth by 4x with zero visible softness loss.
        const int tw = std::max(2, static_cast<int>(std::lround(newGeometry.width() * 0.5)));
        const int th = std::max(2, static_cast<int>(std::lround(newGeometry.height() * 0.5)));
        setTextureSize(QSize(tw, th));
        update();
    }
}

void CompositorBackdropItem::paint(QPainter* p) {
    const qreal w = width();
    const qreal h = height();
    if (w <= 0.0 || h <= 0.0 || !server_) return;
    auto* srv = qobject_cast<CompositorServer*>(server_);
    if (!srv) return;

    const QImage blur = srv->sampleBlurredBackdrop(
        window_id_, QRectF(screen_x_, screen_y_, w, h));
    if (blur.isNull()) return;

    p->setRenderHint(QPainter::Antialiasing, true);
    p->setRenderHint(QPainter::SmoothPixmapTransform, true);
    const QRectF body(0.0, 0.0, w, h);
    const QPainterPath outer_path = rounded_backdrop_path(body, radius_);
    // The sample is quarter resolution and starts on whole sampled pixels: draw
    // it back at exactly four screen pixels per sampled pixel, offset by the
    // fraction between that grid and this item's own position. Stretching it to
    // the item's width instead made the scene drift sideways on any surface
    // whose size was not a multiple of four, and snapping the grid to the item
    // moved it up to two pixels.
    const BackdropCrop geom = backdrop_crop(screen_x_, screen_y_, w, h);
    const QRectF sampled(-geom.residual_x, -geom.residual_y,
                         backdrop_sample_extent(blur.width()),
                         backdrop_sample_extent(blur.height()));
    const QRectF blur_src(0.0, 0.0, blur.width(), blur.height());

    // Draw the pre-blurred backdrop directly for large app windows; keep
    // quarter-res SDF liquid-glass refraction only on compact shell pills so
    // integrated GPUs and dual-core CPUs stay at full 60 fps.
    const bool use_liquid_glass = (window_id_ == 0 && w * h <= 420.0 * 140.0);
    p->save();
    p->setClipPath(outer_path);
    if (use_liquid_glass) {
        const int rw = std::max(2, static_cast<int>(std::lround(w * 0.35)));
        const int rh = std::max(2, static_cast<int>(std::lround(h * 0.35)));
        const QImage refracted = finn::glass::render_liquid_glass(
            blur, QRectF(0.0, 0.0, blur.width(), blur.height()),
            rw, rh, radius_ * 0.35, srv->darkTheme());
        if (!refracted.isNull()) {
            p->drawImage(sampled, refracted);
        } else {
            p->drawImage(sampled, blur, blur_src);
        }
    } else {
        p->drawImage(sampled, blur, blur_src);
    }
    p->restore();
}

}  // namespace finn::comp
