// Shared continuous SDF Liquid Glass refraction renderer used by both
// libfinnui (FinnSquircle) and finn-comp (CompositorBackdropItem).
//
// Computes exact rounded-rectangle signed distance and outward surface normal
// along the outer curved bevel (zero hard interior seam), bending the backdrop
// smoothly with subtle RGB chromatic dispersion and a directional Fresnel rim.

#ifndef FINN_COMMON_LIQUID_GLASS_HPP
#define FINN_COMMON_LIQUID_GLASS_HPP

#include <QImage>
#include <QRectF>
#include <algorithm>
#include <cmath>
#include <cstdint>

namespace finn::glass {

namespace detail {

// Fast fixed-point (8 fractional bits) bilinear RGB sample from a contiguous
// 32-bit ARGB/RGB32 buffer. Zero scanLine() calls and zero float-to-int traps.
inline QRgb sample_bilinear_rgb_fp(const QRgb* bits, int stride_px,
                                   int max_x_fp, int max_y_fp,
                                   int fx_fp, int fy_fp) {
    const int cx = std::clamp(fx_fp, 0, max_x_fp);
    const int cy = std::clamp(fy_fp, 0, max_y_fp);
    const int x0 = cx >> 8;
    const int y0 = cy >> 8;
    const int tx = cx & 255;
    const int ty = cy & 255;
    const int x1 = x0 + (tx != 0);
    const int y1 = y0 + (ty != 0);

    const QRgb* row0 = bits + static_cast<std::size_t>(y0) * stride_px;
    const QRgb* row1 = bits + static_cast<std::size_t>(y1) * stride_px;
    const QRgb c00 = row0[x0];
    const QRgb c10 = row0[x1];
    const QRgb c01 = row1[x0];
    const QRgb c11 = row1[x1];

    const std::uint32_t itx = static_cast<std::uint32_t>(256 - tx);
    const std::uint32_t ity = static_cast<std::uint32_t>(256 - ty);
    const std::uint32_t utx = static_cast<std::uint32_t>(tx);
    const std::uint32_t uty = static_cast<std::uint32_t>(ty);

    const std::uint32_t w00 = itx * ity;
    const std::uint32_t w10 = utx * ity;
    const std::uint32_t w01 = itx * uty;
    const std::uint32_t w11 = utx * uty;

    const std::uint32_t r =
        (((c00 >> 16) & 0xffu) * w00 + ((c10 >> 16) & 0xffu) * w10 +
         ((c01 >> 16) & 0xffu) * w01 + ((c11 >> 16) & 0xffu) * w11 + 32768u) >> 16;
    const std::uint32_t g =
        (((c00 >> 8) & 0xffu) * w00 + ((c10 >> 8) & 0xffu) * w10 +
         ((c01 >> 8) & 0xffu) * w01 + ((c11 >> 8) & 0xffu) * w11 + 32768u) >> 16;
    const std::uint32_t b =
        ((c00 & 0xffu) * w00 + (c10 & 0xffu) * w10 +
         (c01 & 0xffu) * w01 + (c11 & 0xffu) * w11 + 32768u) >> 16;
    return 0xff000000u | (r << 16) | (g << 8) | b;
}

template <int Shift>
inline std::uint32_t sample_bilinear_ch_fp(const QRgb* bits, int stride_px,
                                           int max_x_fp, int max_y_fp,
                                           int fx_fp, int fy_fp) {
    const int cx = std::clamp(fx_fp, 0, max_x_fp);
    const int cy = std::clamp(fy_fp, 0, max_y_fp);
    const int x0 = cx >> 8;
    const int y0 = cy >> 8;
    const int tx = cx & 255;
    const int ty = cy & 255;
    const int x1 = x0 + (tx != 0);
    const int y1 = y0 + (ty != 0);

    const QRgb* row0 = bits + static_cast<std::size_t>(y0) * stride_px;
    const QRgb* row1 = bits + static_cast<std::size_t>(y1) * stride_px;
    const std::uint32_t c00 = (row0[x0] >> Shift) & 0xffu;
    const std::uint32_t c10 = (row0[x1] >> Shift) & 0xffu;
    const std::uint32_t c01 = (row1[x0] >> Shift) & 0xffu;
    const std::uint32_t c11 = (row1[x1] >> Shift) & 0xffu;

    const std::uint32_t itx = static_cast<std::uint32_t>(256 - tx);
    const std::uint32_t ity = static_cast<std::uint32_t>(256 - ty);
    const std::uint32_t utx = static_cast<std::uint32_t>(tx);
    const std::uint32_t uty = static_cast<std::uint32_t>(ty);

    return (c00 * (itx * ity) + c10 * (utx * ity) +
            c01 * (itx * uty) + c11 * (utx * uty) + 32768u) >> 16;
}

}  // namespace detail

inline void sample_bilinear_rgb(const QImage& img, float fx, float fy,
                                float& r, float& g, float& b) {
    const QRgb px = detail::sample_bilinear_rgb_fp(
        reinterpret_cast<const QRgb*>(img.constBits()),
        static_cast<int>(img.bytesPerLine() / 4),
        (img.width() - 1) << 8, (img.height() - 1) << 8,
        static_cast<int>(fx * 256.0f), static_cast<int>(fy * 256.0f));
    r = static_cast<float>(qRed(px));
    g = static_cast<float>(qGreen(px));
    b = static_cast<float>(qBlue(px));
}

inline float sample_bilinear_ch(const QImage& img, float fx, float fy, int ch) {
    const auto* bits = reinterpret_cast<const QRgb*>(img.constBits());
    const int stride = static_cast<int>(img.bytesPerLine() / 4);
    const int max_x = (img.width() - 1) << 8;
    const int max_y = (img.height() - 1) << 8;
    const int x_fp = static_cast<int>(fx * 256.0f);
    const int y_fp = static_cast<int>(fy * 256.0f);
    if (ch == 0) return static_cast<float>(detail::sample_bilinear_ch_fp<16>(bits, stride, max_x, max_y, x_fp, y_fp));
    if (ch == 1) return static_cast<float>(detail::sample_bilinear_ch_fp<8>(bits, stride, max_x, max_y, x_fp, y_fp));
    return static_cast<float>(detail::sample_bilinear_ch_fp<0>(bits, stride, max_x, max_y, x_fp, y_fp));
}

// Zero-allocation Liquid Glass renderer into caller-owned `out` buffer.
inline bool render_liquid_glass_into(QImage& out,
                                     const QImage& backdrop,
                                     const QRectF& src_rect,
                                     int dst_w,
                                     int dst_h,
                                     double radius,
                                     bool dark_mode,
                                     bool flat_right = false) {
    if (backdrop.isNull() || dst_w <= 1 || dst_h <= 1 ||
        src_rect.width() <= 0.0 || src_rect.height() <= 0.0) {
        return false;
    }

    const QImage src = (backdrop.format() == QImage::Format_RGB32 ||
                        backdrop.format() == QImage::Format_ARGB32 ||
                        backdrop.format() == QImage::Format_ARGB32_Premultiplied)
                           ? backdrop
                           : backdrop.convertToFormat(QImage::Format_ARGB32_Premultiplied);

    if (out.width() != dst_w || out.height() != dst_h ||
        out.format() != QImage::Format_ARGB32_Premultiplied) {
        out = QImage(dst_w, dst_h, QImage::Format_ARGB32_Premultiplied);
    }

    const auto* src_bits = reinterpret_cast<const QRgb*>(src.constBits());
    const int src_stride = static_cast<int>(src.bytesPerLine() / 4);
    const int max_sx_fp = (src.width() - 1) << 8;
    const int max_sy_fp = (src.height() - 1) << 8;

    const float fw = static_cast<float>(dst_w);
    const float fh = static_cast<float>(dst_h);
    const float hy = fh * 0.5f;
    const float r = std::clamp(static_cast<float>(radius), 0.0f, std::min(fw * 0.5f, hy));
    const float bevel = std::clamp(std::min(fw, fh) * 0.28f, 6.0f, 16.0f);
    const float inv_bevel = 1.0f / bevel;
    // When flat_right is enabled, extend the virtual right edge past bevel + r so
    // the right side is completely flat and unrefracted where it joins the content pane.
    const float eff_fw = flat_right ? (fw + bevel + r + 8.0f) : fw;
    const float hx = eff_fw * 0.5f;
    const float inner_hx = hx - r;
    const float inner_hy = hy - r;

    const float sx0 = static_cast<float>(src_rect.x());
    const float sy0 = static_cast<float>(src_rect.y());
    const float scale_x = static_cast<float>(src_rect.width()) / fw;
    const float scale_y = static_cast<float>(src_rect.height()) / fh;
    const float step_x_fp_f = scale_x * 256.0f;

    // Max optical displacement at the outer curved rim (in fixed-point source pixels)
    const float max_shift_x_fp = std::min(16.0f, bevel * 0.85f) * scale_x * 256.0f;
    const float max_shift_y_fp = std::min(16.0f, bevel * 0.85f) * scale_y * 256.0f;

    // Horizontal interior span guaranteed to be flat (dist_in >= bevel) when
    // inside the vertical safe zone: avoids all SDF math and sqrt() for ~80% of pixels.
    const int x_flat_lo = std::clamp(static_cast<int>(std::ceil(bevel)), 0, dst_w);
    const int x_flat_hi = flat_right
                              ? dst_w
                              : std::clamp(static_cast<int>(std::floor(fw - bevel)), 0, dst_w);
    const int x_arc_lo = std::clamp(static_cast<int>(std::ceil(r)), x_flat_lo, dst_w);
    const int x_arc_hi = flat_right
                             ? dst_w
                             : std::clamp(static_cast<int>(std::floor(fw - r)), 0, x_flat_hi);

    auto shade_perimeter_pixel = [&](int x, float qy, float dy, float my,
                                     float sx_fp_f, int sy_fp) -> QRgb {
        const float px = static_cast<float>(x) + 0.5f;
        const float dx = px - hx;
        const float qx = std::abs(dx) - inner_hx;

        float sdf = 0.0f;
        float out_d = 0.0f;
        const bool in_corner = (qx > 0.0f && qy > 0.0f);
        if (in_corner) {
            out_d = std::sqrt(qx * qx + my * my);
            sdf = out_d - r;
        } else {
            sdf = std::max(qx, qy) - r;
        }

        if (sdf > 1.0f) return 0;

        const float dist_in = std::max(0.0f, -sdf);
        if (dist_in >= bevel) {
            return detail::sample_bilinear_rgb_fp(
                src_bits, src_stride, max_sx_fp, max_sy_fp,
                static_cast<int>(sx_fp_f), sy_fp);
        }

        float nx = 0.0f;
        float ny = 0.0f;
        if (in_corner && out_d > 1e-4f) {
            const float inv_d = 1.0f / out_d;
            nx = std::copysign(qx * inv_d, dx);
            ny = std::copysign(my * inv_d, dy);
        } else if (qx > qy) {
            nx = std::copysign(1.0f, dx);
        } else {
            ny = std::copysign(1.0f, dy);
        }

        const float t = 1.0f - (dist_in * inv_bevel);
        const float lens = t * t * t;
        const float ox_fp = nx * lens * max_shift_x_fp;
        const float oy_fp = ny * lens * max_shift_y_fp;
        const float sy_fp_f = static_cast<float>(sy_fp);

        const std::uint32_t ri = detail::sample_bilinear_ch_fp<16>(
            src_bits, src_stride, max_sx_fp, max_sy_fp,
            static_cast<int>(sx_fp_f - ox_fp * 1.15f),
            static_cast<int>(sy_fp_f - oy_fp * 1.15f));
        const std::uint32_t gi = detail::sample_bilinear_ch_fp<8>(
            src_bits, src_stride, max_sx_fp, max_sy_fp,
            static_cast<int>(sx_fp_f - ox_fp),
            static_cast<int>(sy_fp_f - oy_fp));
        const std::uint32_t bi = detail::sample_bilinear_ch_fp<0>(
            src_bits, src_stride, max_sx_fp, max_sy_fp,
            static_cast<int>(sx_fp_f - ox_fp * 0.85f),
            static_cast<int>(sy_fp_f - oy_fp * 0.85f));
        (void)dark_mode;
        return 0xff000000u | (ri << 16) | (gi << 8) | bi;
    };

    for (int y = 0; y < dst_h; ++y) {
        auto* dst_row = reinterpret_cast<QRgb*>(out.scanLine(y));
        const float py = static_cast<float>(y) + 0.5f;
        const float dy = py - hy;
        const float qy = std::abs(dy) - inner_hy;
        const float my = std::max(qy, 0.0f);
        const int sy_fp = static_cast<int>((sy0 + py * scale_y) * 256.0f);
        const bool y_flat = (py >= bevel && py <= fh - bevel);

        // Determine the guaranteed-flat horizontal span [fl, fh_x) on this scanline.
        int fl = dst_w;
        int fh_x = dst_w;
        if (y_flat) {
            if (qy <= 0.0f) {
                fl = x_flat_lo;
                fh_x = x_flat_hi;
            } else if (x_arc_lo < x_arc_hi) {
                fl = x_arc_lo;
                fh_x = x_arc_hi;
            }
        }

        float sx_fp_f = (sx0 + 0.5f * scale_x) * 256.0f;
        if (fl < fh_x) {
            for (int x = 0; x < fl; ++x, sx_fp_f += step_x_fp_f) {
                dst_row[x] = shade_perimeter_pixel(x, qy, dy, my, sx_fp_f, sy_fp);
            }
            for (int x = fl; x < fh_x; ++x, sx_fp_f += step_x_fp_f) {
                dst_row[x] = detail::sample_bilinear_rgb_fp(
                    src_bits, src_stride, max_sx_fp, max_sy_fp,
                    static_cast<int>(sx_fp_f), sy_fp);
            }
            for (int x = fh_x; x < dst_w; ++x, sx_fp_f += step_x_fp_f) {
                dst_row[x] = shade_perimeter_pixel(x, qy, dy, my, sx_fp_f, sy_fp);
            }
        } else {
            for (int x = 0; x < dst_w; ++x, sx_fp_f += step_x_fp_f) {
                dst_row[x] = shade_perimeter_pixel(x, qy, dy, my, sx_fp_f, sy_fp);
            }
        }
    }
    return true;
}

// Render a continuous Liquid Glass refracted surface from `backdrop` over `src_rect`
// into an output image of pixel size `(dst_w, dst_h)` with corner radius `radius`.
// When `flat_right` is true, the top-right and bottom-right corners remain flat (0px)
// so a split-pane sidebar attaches flush against the main content pane.
inline QImage render_liquid_glass(const QImage& backdrop,
                                  const QRectF& src_rect,
                                  int dst_w,
                                  int dst_h,
                                  double radius,
                                  bool dark_mode,
                                  bool flat_right = false) {
    QImage out;
    if (!render_liquid_glass_into(out, backdrop, src_rect, dst_w, dst_h,
                                  radius, dark_mode, flat_right)) {
        return {};
    }
    return out;
}

}  // namespace finn::glass

#endif  // FINN_COMMON_LIQUID_GLASS_HPP
