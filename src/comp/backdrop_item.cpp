// Real-time compositor backdrop blur QQuickPaintedItem implementation.

#include "comp/backdrop_item.hpp"

#include "common/liquid_glass.hpp"
#include "comp/core/backdrop_crop.hpp"
#include "comp/server.hpp"
#include "ui/finn/components.hpp"

#include <QPainter>
#include <QPainterPath>
#include <algorithm>
#include <cmath>

namespace finn::comp {

namespace {

QPainterPath rounded_backdrop_path(const QRectF& rect, qreal radius) {
    const qreal half_min = std::min(rect.width(), rect.height()) * 0.5;
    const qreal r = std::clamp(radius, 0.0, half_min);
    if (r <= 0.5) {
        QPainterPath p;
        p.addRect(rect);
        return p;
    }
    return finn::ui::finn_rounded_path(rect, r);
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
    const bool was_rounded = radius_ > 0.5;
    radius_ = r;
    const bool is_rounded = radius_ > 0.5;
    if (was_rounded != is_rounded && width() > 0.0 && height() > 0.0) {
        const qreal scale = (window_id_ == 0 && is_rounded) ? 0.5 : 0.25;
        setTextureSize(QSize(
            std::max(2, static_cast<int>(std::lround(width() * scale))),
            std::max(2, static_cast<int>(std::lround(height() * scale)))));
    }
    update();
    emit changed();
}

void CompositorBackdropItem::setBackdropVersion(int v) {
    if (backdrop_version_ == v) return;
    backdrop_version_ = v;
    if (isVisible() && width() > 0.0 && height() > 0.0) {
        update();
    }
    emit changed();
}

void CompositorBackdropItem::setCornerMaskOnly(bool on) {
    if (corner_mask_only_ == on) return;
    corner_mask_only_ = on;
    if (width() > 0.0 && height() > 0.0) {
        const qreal scale = (corner_mask_only_ || (window_id_ == 0 && radius_ > 0.5)) ? 0.5 : 0.25;
        setTextureSize(QSize(
            std::max(2, static_cast<int>(std::lround(width() * scale))),
            std::max(2, static_cast<int>(std::lround(height() * scale)))));
    }
    update();
    emit changed();
}

void CompositorBackdropItem::geometryChange(const QRectF& newGeometry,
                                            const QRectF& oldGeometry) {
    QQuickPaintedItem::geometryChange(newGeometry, oldGeometry);
    if (newGeometry.size() != oldGeometry.size()) {
        // Match texture resolution to the quarter-res blur for square bars and
        // app windows (4x fewer pixels to rasterize and upload); keep half-res
        // only on rounded shell pills so their curved edges stay crisp.
        const qreal scale = (corner_mask_only_ || (window_id_ == 0 && radius_ > 0.5)) ? 0.5 : 0.25;
        const int tw = std::max(2, static_cast<int>(std::lround(newGeometry.width() * scale)));
        const int th = std::max(2, static_cast<int>(std::lround(newGeometry.height() * scale)));
        const QSize next_tex(tw, th);
        if (textureSize() != next_tex) {
            setTextureSize(next_tex);
        }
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
    if (cached_path_w_ != w || cached_path_h_ != h || std::abs(cached_path_r_ - radius_) > 0.05) {
        cached_path_ = rounded_backdrop_path(body, radius_);
        QPainterPath sp;
        sp.addRect(body);
        cached_spandrel_path_ = (radius_ > 0.5) ? sp.subtracted(cached_path_) : QPainterPath();
        cached_path_w_ = w;
        cached_path_h_ = h;
        cached_path_r_ = radius_;
    }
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

    if (corner_mask_only_) {
        if (radius_ <= 0.5) return;
        p->save();
        p->setClipPath(cached_spandrel_path_);
        p->drawImage(sampled, blur, blur_src);
        p->restore();
        return;
    }

    // Draw the pre-blurred backdrop directly for large app windows; keep
    // quarter-res SDF liquid-glass refraction on compact shell pills & popovers
    // using our zero-allocation fixed-point Liquid Glass kernel.
    const bool use_liquid_glass = (window_id_ == 0 && w * h <= 420.0 * 140.0);
    p->save();
    p->setClipPath(cached_path_);
    if (use_liquid_glass) {
        const int rw = std::max(2, static_cast<int>(std::lround(w * 0.35)));
        const int rh = std::max(2, static_cast<int>(std::lround(h * 0.35)));
        // Slice out the exact surface-aligned sub-rect of `blur` so compact
        // pills whose dimensions are not multiples of 4 do not drift or stretch.
        const qreal sx = std::clamp(geom.residual_x * kBackdropScale, 0.0,
                                    static_cast<qreal>(std::max(0, blur.width() - 1)));
        const qreal sy = std::clamp(geom.residual_y * kBackdropScale, 0.0,
                                    static_cast<qreal>(std::max(0, blur.height() - 1)));
        const qreal sw = std::clamp(w * kBackdropScale, 1.0,
                                    static_cast<qreal>(blur.width()) - sx);
        const qreal sh = std::clamp(h * kBackdropScale, 1.0,
                                    static_cast<qreal>(blur.height()) - sy);
        if (finn::glass::render_liquid_glass_into(
                refracted_buf_, blur, QRectF(sx, sy, sw, sh),
                rw, rh, radius_ * 0.35, srv->darkTheme())) {
            p->drawImage(body, refracted_buf_);
        } else {
            p->drawImage(sampled, blur, blur_src);
        }
    } else {
        p->drawImage(sampled, blur, blur_src);
    }
    p->restore();
}

}  // namespace finn::comp
