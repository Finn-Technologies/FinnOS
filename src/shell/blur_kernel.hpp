// Qt-free box-blur kernel used by finn-shell's layer-surface shadow cache.
//
// Kept free of Qt so the exact code that ships can be timed by `make bench`
// on the host (which has no Qt/wlroots toolchain). `box_blur_argb` in
// shell_layout.hpp is the only production caller.
//
// Pixels are packed QRgb words, i.e. 0xAARRGGBB. Channel arithmetic is done on
// unpacked integers: averaging packed words directly would carry bits between
// the alpha and colour bytes.

#ifndef FINN_SHELL_BLUR_KERNEL_HPP
#define FINN_SHELL_BLUR_KERNEL_HPP

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <vector>

namespace finn::shell::blur_kernel {

inline constexpr std::uint32_t make_argb(int a, int r, int g, int b) {
    return (static_cast<std::uint32_t>(a & 0xff) << 24) |
           (static_cast<std::uint32_t>(r & 0xff) << 16) |
           (static_cast<std::uint32_t>(g & 0xff) << 8) |
           static_cast<std::uint32_t>(b & 0xff);
}

inline void unpack_argb(std::uint32_t px, int& a, int& r, int& g, int& b) {
    a = static_cast<int>((px >> 24) & 0xff);
    r = static_cast<int>((px >> 16) & 0xff);
    g = static_cast<int>((px >> 8) & 0xff);
    b = static_cast<int>(px & 0xff);
}

// Exact integer floor-division by `n` using a precomputed 24-bit reciprocal:
// for any sum in [0, 255 * n] and n in [1, 1024], (sum * mult) >> 24 == sum / n.
inline constexpr std::uint32_t exact_recip_u24(int n) {
    return static_cast<std::uint32_t>(((1ULL << 24) + static_cast<std::uint64_t>(n) - 1ULL) /
                                      static_cast<std::uint64_t>(n));
}

// One separable horizontal pass over `length` contiguous pixels.
// Splits into left border, unclamped interior (constant window size 2*r+1 with
// zero integer division), and right border so the interior auto-vectorizes.
inline void box_blur_1d(const std::uint32_t* src, std::uint32_t* dst,
                        int stride, int length, int radius) {
    if (radius <= 0 || length <= 0) return;
    if (stride == 1 && length > 2 * radius + 2 && (2 * radius + 1) <= 1024) {
        const int span = 2 * radius + 1;
        const std::uint32_t inv_span = exact_recip_u24(span);
        int sum_a = 0, sum_r = 0, sum_g = 0, sum_b = 0;
        for (int k = 0; k <= radius; ++k) {
            const std::uint32_t px = src[k];
            sum_a += static_cast<int>((px >> 24) & 0xffu);
            sum_r += static_cast<int>((px >> 16) & 0xffu);
            sum_g += static_cast<int>((px >> 8) & 0xffu);
            sum_b += static_cast<int>(px & 0xffu);
        }
        // Left border: window grows from radius+1 to 2*radius+1
        for (int i = 0; i < radius; ++i) {
            const int n = i + radius + 1;
            const std::uint32_t inv_n = exact_recip_u24(n);
            dst[i] = make_argb(
                static_cast<int>((static_cast<std::uint64_t>(sum_a) * inv_n) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(sum_r) * inv_n) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(sum_g) * inv_n) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(sum_b) * inv_n) >> 24));
            const std::uint32_t add = src[i + radius + 1];
            sum_a += static_cast<int>((add >> 24) & 0xffu);
            sum_r += static_cast<int>((add >> 16) & 0xffu);
            sum_g += static_cast<int>((add >> 8) & 0xffu);
            sum_b += static_cast<int>(add & 0xffu);
        }
        // Unclamped interior: constant window size = 2*radius + 1
        const int mid_end = length - radius - 1;
        for (int i = radius; i < mid_end; ++i) {
            dst[i] = make_argb(
                static_cast<int>((static_cast<std::uint64_t>(sum_a) * inv_span) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(sum_r) * inv_span) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(sum_g) * inv_span) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(sum_b) * inv_span) >> 24));
            const std::uint32_t add = src[i + radius + 1];
            const std::uint32_t rem = src[i - radius];
            sum_a += static_cast<int>((add >> 24) & 0xffu) - static_cast<int>((rem >> 24) & 0xffu);
            sum_r += static_cast<int>((add >> 16) & 0xffu) - static_cast<int>((rem >> 16) & 0xffu);
            sum_g += static_cast<int>((add >> 8) & 0xffu) - static_cast<int>((rem >> 8) & 0xffu);
            sum_b += static_cast<int>(add & 0xffu) - static_cast<int>(rem & 0xffu);
        }
        // Right border: window shrinks from 2*radius+1 down to radius+1
        for (int i = mid_end; i < length; ++i) {
            const int n = length - (i - radius);
            const std::uint32_t inv_n = exact_recip_u24(n);
            dst[i] = make_argb(
                static_cast<int>((static_cast<std::uint64_t>(sum_a) * inv_n) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(sum_r) * inv_n) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(sum_g) * inv_n) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(sum_b) * inv_n) >> 24));
            const std::uint32_t rem = src[i - radius];
            sum_a -= static_cast<int>((rem >> 24) & 0xffu);
            sum_r -= static_cast<int>((rem >> 16) & 0xffu);
            sum_g -= static_cast<int>((rem >> 8) & 0xffu);
            sum_b -= static_cast<int>(rem & 0xffu);
        }
        return;
    }

    int sum_a = 0, sum_r = 0, sum_g = 0, sum_b = 0;
    int lo = 0, hi = -1;
    for (int i = 0; i < length; ++i) {
        const int want_lo = std::max(0, i - radius);
        const int want_hi = std::min(length - 1, i + radius);
        while (hi < want_hi) {
            int a, r, g, b;
            unpack_argb(src[++hi * stride], a, r, g, b);
            sum_a += a; sum_r += r; sum_g += g; sum_b += b;
        }
        while (lo < want_lo) {
            int a, r, g, b;
            unpack_argb(src[lo++ * stride], a, r, g, b);
            sum_a -= a; sum_r -= r; sum_g -= g; sum_b -= b;
        }
        const int n = hi - lo + 1;
        dst[i * stride] = make_argb(sum_a / n, sum_r / n, sum_g / n, sum_b / n);
    }
}

// Row-major vertical pass: traverses scanlines linearly so L1 cache stays hot
// and GCC/Clang auto-vectorize the inner x-loop across columns.
inline void box_blur_vertical_rowmajor(const std::uint32_t* src,
                                       std::uint32_t* dst,
                                       int w, int h, int radius) {
    if (radius <= 0 || w <= 0 || h <= 0) return;
    thread_local std::vector<int> ca, cr, cg, cb;
    const std::size_t uw = static_cast<std::size_t>(w);
    if (ca.size() < uw) {
        ca.resize(uw);
        cr.resize(uw);
        cg.resize(uw);
        cb.resize(uw);
    }
    std::fill_n(ca.data(), uw, 0);
    std::fill_n(cr.data(), uw, 0);
    std::fill_n(cg.data(), uw, 0);
    std::fill_n(cb.data(), uw, 0);

    int lo = 0, hi = -1;
    for (int y = 0; y < h; ++y) {
        const int want_lo = std::max(0, y - radius);
        const int want_hi = std::min(h - 1, y + radius);
        while (hi < want_hi) {
            const std::uint32_t* row = src + static_cast<std::size_t>(++hi) * uw;
            for (int x = 0; x < w; ++x) {
                const std::uint32_t px = row[x];
                ca[x] += static_cast<int>((px >> 24) & 0xffu);
                cr[x] += static_cast<int>((px >> 16) & 0xffu);
                cg[x] += static_cast<int>((px >> 8) & 0xffu);
                cb[x] += static_cast<int>(px & 0xffu);
            }
        }
        while (lo < want_lo) {
            const std::uint32_t* row = src + static_cast<std::size_t>(lo++) * uw;
            for (int x = 0; x < w; ++x) {
                const std::uint32_t px = row[x];
                ca[x] -= static_cast<int>((px >> 24) & 0xffu);
                cr[x] -= static_cast<int>((px >> 16) & 0xffu);
                cg[x] -= static_cast<int>((px >> 8) & 0xffu);
                cb[x] -= static_cast<int>(px & 0xffu);
            }
        }
        const int n = hi - lo + 1;
        const std::uint32_t inv_n = exact_recip_u24(n);
        std::uint32_t* out = dst + static_cast<std::size_t>(y) * uw;
        for (int x = 0; x < w; ++x) {
            out[x] = make_argb(
                static_cast<int>((static_cast<std::uint64_t>(ca[x]) * inv_n) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(cr[x]) * inv_n) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(cg[x]) * inv_n) >> 24),
                static_cast<int>((static_cast<std::uint64_t>(cb[x]) * inv_n) >> 24));
        }
    }
}

// Three separable passes approximate the Gaussian falloff of the elevation
// token. `buf` and `tmp` must each hold w * h packed pixels; the caller owns
// them so a redraw never allocates inside this function.
inline void box_blur_argb_u32(std::uint32_t* buf, std::uint32_t* tmp,
                              int w, int h, int radius) {
    if (radius <= 0 || w <= 0 || h <= 0) return;
    for (int pass = 0; pass < 3; ++pass) {
        for (int y = 0; y < h; ++y) {
            box_blur_1d(buf + static_cast<std::size_t>(y) * w,
                        tmp + static_cast<std::size_t>(y) * w, 1, w, radius);
        }
        box_blur_vertical_rowmajor(tmp, buf, w, h, radius);
    }
}

}  // namespace finn::shell::blur_kernel

#endif  // FINN_SHELL_BLUR_KERNEL_HPP
