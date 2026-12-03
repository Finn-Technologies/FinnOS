// Implementation of CompositorCursorItem and shared Figma vector cursor painter.

#include "comp/cursor_item.hpp"
#include "comp/server.hpp"
#include "finn/theme.hpp"

#include <QPainterPath>
#include <QPen>
#include <algorithm>
#include <cmath>

namespace finn::comp {

void paint_pointer_morph_frame(QPainter* painter,
                               const PointerMorphFrame& frame,
                               qreal target_size,
                               bool dark_theme,
                               qreal opacity) {
    if (!painter || target_size <= 1.0 || opacity <= 0.004) return;

    const qreal scale = target_size / kPointerCanonicalSize;
    const QColor body = dark_theme ? QColor(0xF4, 0xF6, 0xFA) : QColor(0x14, 0x16, 0x1B);
    const QColor outline = dark_theme ? QColor(0x0B, 0x0E, 0x14) : QColor(0xFF, 0xFF, 0xFF);
    const QColor accent = finn::ui::FinnThemeManager::instance().tokens().accent;

    painter->save();
    painter->setRenderHint(QPainter::Antialiasing, true);
    painter->setRenderHint(QPainter::SmoothPixmapTransform, true);

    // 1. Filled teardrop contour (Default / Pointer / morphing to & from arrow)
    const qreal fill_a = std::clamp(frame.fill_alpha, 0.0, 1.0) * opacity;
    if (fill_a > 0.005) {
        QPainterPath contour_path;
        contour_path.moveTo(frame.contour[0].x * scale, frame.contour[0].y * scale);
        for (std::size_t i = 1; i < kMorphContourPoints; ++i) {
            contour_path.lineTo(frame.contour[i].x * scale, frame.contour[i].y * scale);
        }
        contour_path.closeSubpath();

        // Whisper-soft drop shadow
        painter->save();
        painter->translate(0.0, 0.55 * scale);
        QColor shadow_col(0, 0, 0, static_cast<int>(std::lround(255.0 * 0.14 * fill_a)));
        painter->setPen(Qt::NoPen);
        painter->setBrush(shadow_col);
        painter->drawPath(contour_path);
        painter->restore();

        // Translucent Figma fill (#000000@0.56 on light, #F4F6FA@0.62 on dark)
        const qreal base_fill = dark_theme ? 0.62 : 0.56;
        QColor fill_col = body;
        fill_col.setAlphaF(std::clamp(base_fill * fill_a, 0.0, 1.0));

        const qreal rim_a = std::clamp(frame.rim_alpha, 0.0, 1.0) * opacity;
        if (rim_a > 0.005) {
            QColor rim_col = outline;
            rim_col.setAlphaF(std::clamp(0.72 * rim_a, 0.0, 1.0));
            painter->setPen(QPen(rim_col, std::max<qreal>(0.75, 0.9 * scale),
                                 Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        } else {
            painter->setPen(Qt::NoPen);
        }
        painter->setBrush(fill_col);
        painter->drawPath(contour_path);
    }

    // 2. Interactive Pointer subtle accent dot (morphs cleanly on hover)
    const qreal badge = std::clamp(frame.badge_scale, 0.0, 1.0);
    if (badge > 0.01) {
        const QPointF center(frame.badge_x * scale, frame.badge_y * scale);
        const qreal r = 2.7 * scale * badge;
        QColor rim_col = outline;
        rim_col.setAlphaF(std::clamp(0.85 * badge * opacity, 0.0, 1.0));
        QColor dot_col = accent;
        dot_col.setAlphaF(std::clamp(badge * opacity, 0.0, 1.0));
        painter->setPen(QPen(rim_col, std::max<qreal>(0.85, 1.0 * scale)));
        painter->setBrush(dot_col);
        painter->drawEllipse(center, r, r);
    }

    // 3. Stroke-based Figma primitives (Loading ticks, Text, Cross, Zoom, Resize, Move, Forbidden)
    //    First pass: delicate contrast halo; second pass: crisp foreground strokes.
    for (int pass = 0; pass < 2; ++pass) {
        const bool is_halo = (pass == 0);
        for (const auto& st : frame.strokes) {
            const qreal st_a = std::clamp(st.opacity, 0.0, 1.0) * opacity;
            if (st_a <= 0.005) continue;

            QPainterPath path;
            path.moveTo(st.pts[0].x * scale, st.pts[0].y * scale);
            for (std::size_t i = 1; i < kMorphStrokePoints; ++i) {
                path.lineTo(st.pts[i].x * scale, st.pts[i].y * scale);
            }

            if (is_halo) {
                QColor halo_col = outline;
                halo_col.setAlphaF(std::clamp(0.68 * st_a, 0.0, 1.0));
                painter->setPen(QPen(halo_col, (st.width + 1.45) * scale,
                                     Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
            } else {
                QColor fg_col = body;
                fg_col.setAlphaF(std::clamp(st_a, 0.0, 1.0));
                painter->setPen(QPen(fg_col, st.width * scale,
                                     Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
            }
            painter->setBrush(Qt::NoBrush);
            painter->drawPath(path);
        }
    }

    painter->restore();
}

QImage render_pointer_shape_image(PointerShape shape,
                                  int size,
                                  bool dark_theme,
                                  double loading_angle_rad) {
    const int sz = std::max(8, size);
    QImage img(sz, sz, QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::transparent);
    QPainter p(&img);
    paint_pointer_morph_frame(&p, build_pointer_frame(shape, loading_angle_rad),
                              static_cast<qreal>(sz), dark_theme, 1.0);
    p.end();
    return img;
}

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
