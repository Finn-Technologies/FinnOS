#ifndef FINN_UI_SOFT_SHADOW_HPP
#define FINN_UI_SOFT_SHADOW_HPP

#include <QColor>
#include <QImage>
#include <QPainter>
#include <QPainterPath>
#include <QPointF>
#include <QSizeF>
#include <algorithm>
#include <cmath>
#include <cstddef>
#include <vector>

namespace finn::ui {

inline void soft_shadow_box_blur(std::vector<float>& data,
                                 std::vector<float>& scratch,
                                 int width,
                                 int height,
                                 int radius) {
    if (radius <= 0 || width <= 0 || height <= 0) return;
    const float inv = 1.0f / static_cast<float>(2 * radius + 1);

    for (int y = 0; y < height; ++y) {
        const float* src = data.data() + static_cast<std::size_t>(y) * width;
        float* dst = scratch.data() + static_cast<std::size_t>(y) * width;
        float sum = 0.0f;
        for (int k = 0; k <= radius && k < width; ++k) sum += src[k];
        for (int x = 0; x < width; ++x) {
            dst[x] = sum * inv;
            const int out = x - radius;
            if (out >= 0) sum -= src[out];
            const int in = x + radius + 1;
            if (in < width) sum += src[in];
        }
    }

    for (int x = 0; x < width; ++x) {
        float sum = 0.0f;
        for (int k = 0; k <= radius && k < height; ++k) {
            sum += scratch[static_cast<std::size_t>(k) * width + x];
        }
        for (int y = 0; y < height; ++y) {
            data[static_cast<std::size_t>(y) * width + x] = sum * inv;
            const int out = y - radius;
            if (out >= 0) {
                sum -= scratch[static_cast<std::size_t>(out) * width + x];
            }
            const int in = y + radius + 1;
            if (in < height) {
                sum += scratch[static_cast<std::size_t>(in) * width + x];
            }
        }
    }
}

// Renders a smooth, cached drop shadow for a rounded panel. The shadow is
// blurred outside the body and cleared underneath it so translucent glass
// surfaces never pick up a dark tint from their own shadow.
inline QImage render_soft_shadow(const QSizeF& canvas,
                                 const QPainterPath& body,
                                 const QPainterPath& cutout,
                                 qreal dpr,
                                 qreal sigma,
                                 const QPointF& offset,
                                 const QColor& color) {
    if (canvas.width() <= 0.0 || canvas.height() <= 0.0 ||
        body.isEmpty() || color.alpha() <= 0) {
        return {};
    }

    qreal scale = std::clamp<qreal>(dpr, 1.0, 2.0);
    const qreal max_pixels = 1400000.0;
    const qreal estimated = canvas.width() * canvas.height() * scale * scale;
    if (estimated > max_pixels) {
        scale *= std::sqrt(max_pixels / estimated);
    }
    scale = std::max<qreal>(scale, 0.25);

    const int pixel_w = std::max(1, static_cast<int>(std::ceil(canvas.width() * scale)));
    const int pixel_h = std::max(1, static_cast<int>(std::ceil(canvas.height() * scale)));

    QImage mask(pixel_w, pixel_h, QImage::Format_ARGB32_Premultiplied);
    mask.fill(Qt::transparent);
    {
        QPainter p(&mask);
        p.setRenderHint(QPainter::Antialiasing, true);
        p.scale(scale, scale);
        p.translate(offset);
        p.fillPath(body, QColor(0, 0, 0, 255));
    }

    std::vector<float> alpha(static_cast<std::size_t>(pixel_w) * pixel_h);
    std::vector<float> scratch(alpha.size());
    for (int y = 0; y < pixel_h; ++y) {
        const QRgb* line = reinterpret_cast<const QRgb*>(mask.constScanLine(y));
        float* row = alpha.data() + static_cast<std::size_t>(y) * pixel_w;
        for (int x = 0; x < pixel_w; ++x) {
            row[x] = static_cast<float>(qAlpha(line[x]));
        }
    }

    const qreal logical_sigma = std::max<qreal>(0.5, sigma * scale);
    const int box_radius = std::max(
        1, static_cast<int>(std::lround(logical_sigma - 0.5)));
    for (int pass = 0; pass < 3; ++pass) {
        soft_shadow_box_blur(alpha, scratch, pixel_w, pixel_h, box_radius);
    }

    QImage out(pixel_w, pixel_h, QImage::Format_ARGB32_Premultiplied);
    out.fill(Qt::transparent);
    const float color_alpha = static_cast<float>(color.alpha()) / 255.0f;
    const int color_r = color.red();
    const int color_g = color.green();
    const int color_b = color.blue();
    for (int y = 0; y < pixel_h; ++y) {
        QRgb* line = reinterpret_cast<QRgb*>(out.scanLine(y));
        const float* row = alpha.data() + static_cast<std::size_t>(y) * pixel_w;
        for (int x = 0; x < pixel_w; ++x) {
            const int a = std::clamp(
                static_cast<int>(std::lround(row[x] * color_alpha)), 0, 255);
            if (a == 0) {
                line[x] = 0;
                continue;
            }
            const int r = (color_r * a + 127) / 255;
            const int g = (color_g * a + 127) / 255;
            const int b = (color_b * a + 127) / 255;
            line[x] = qRgba(r, g, b, a);
        }
    }

    if (!cutout.isEmpty()) {
        QPainter cut(&out);
        cut.setRenderHint(QPainter::Antialiasing, true);
        cut.setCompositionMode(QPainter::CompositionMode_DestinationOut);
        cut.scale(scale, scale);
        cut.fillPath(cutout, QColor(0, 0, 0, 255));
    }
    return out;
}

}  // namespace finn::ui

#endif  // FINN_UI_SOFT_SHADOW_HPP
