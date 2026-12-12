#include "comp/cursor_item.hpp"
#include "comp/server.hpp"

#include <algorithm>

namespace finn::comp {

CompositorCursorItem::CompositorCursorItem(QQuickItem* parent)
    : QQuickPaintedItem(parent) {
    setAcceptedMouseButtons(Qt::NoButton);
    setAntialiasing(true);
    setOpaquePainting(false);
    setRenderTarget(QQuickPaintedItem::Image);
}

void CompositorCursorItem::setServer(QObject* s) {
    if (server_ == s) return;
    server_ = s;
    emit serverChanged();
    update();
}

void CompositorCursorItem::setDarkTheme(bool dark) {
    if (dark_theme_ == dark) return;
    dark_theme_ = dark;
    emit darkThemeChanged();
    update();
}

void CompositorCursorItem::setCursorVersion(int v) {
    if (cursor_version_ == v) return;
    cursor_version_ = v;
    emit cursorVersionChanged();
    if (isVisible()) {
        update();
    }
}

void CompositorCursorItem::paint(QPainter* painter) {
    auto* comp_server = qobject_cast<CompositorServer*>(server_);
    if (!painter || !comp_server || width() <= 1.0 || height() <= 1.0) return;

    const qreal size = std::min(width(), height());
    const qreal custom_blend = std::clamp(comp_server->cursorCustomBlend(), 0.0, 1.0);

    // 1. Vector Figma pointer (fades smoothly out when morphing into a custom third-party cursor)
    if (custom_blend < 0.995) {
        const PointerMorphFrame frame = comp_server->evaluateCursorFrame();
        paint_pointer_morph_frame(painter, frame, size, dark_theme_, 1.0 - custom_blend);
    }

    // 2. Optional custom third-party Wayland client cursor buffer (cross-morphed smoothly)
    if (custom_blend > 0.005) {
        const QImage custom_img = comp_server->customCursorImage();
        if (!custom_img.isNull()) {
            painter->save();
            painter->setRenderHint(QPainter::SmoothPixmapTransform, true);
            painter->setOpacity(custom_blend);
            const qreal s = 0.88 + 0.12 * custom_blend;
            const QPointF c(size * 0.5, size * 0.5);
            painter->translate(c);
            painter->scale(s, s);
            painter->translate(-c);
            painter->drawImage(QRectF(0.0, 0.0, size, size), custom_img);
            painter->restore();
        }
    }
}

}  // namespace finn::comp
