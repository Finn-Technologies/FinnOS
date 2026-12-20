#include "ui/qml/finn_qml_types.hpp"

#include "common/liquid_glass.hpp"
#include "ui/soft_shadow.hpp"
#include "common/paths.hpp"
#include "ui/finn/components.hpp"

#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QPainter>
#include <QPainterPath>
#include <QQmlContext>
#include <QQmlEngine>
#include <QQuickWindow>
#include <QScreen>
#include <QUrlQuery>
#include <QtMath>
#include <algorithm>
#include <cmath>

namespace finn::ui::qml {
namespace {

QString resolve_existing_asset_file(const QString& preferred_path,
                                    const QString& rel_fallback) {
    if (!preferred_path.isEmpty() && QFileInfo::exists(preferred_path)) {
        return preferred_path;
    }
    const QString installed = QString::fromLatin1(finn::kDefaultWallpaperPath);
    if (rel_fallback == QLatin1String("wallpaper/default.webp") &&
        QFileInfo::exists(installed)) {
        return installed;
    }
    // Development repo fallbacks relative to executable or CWD
    const QStringList roots = {
        QDir::currentPath() + QStringLiteral("/assets/"),
        QCoreApplication::applicationDirPath() + QStringLiteral("/../assets/"),
        QCoreApplication::applicationDirPath() + QStringLiteral("/../../assets/"),
        QCoreApplication::applicationDirPath() + QStringLiteral("/../../../assets/"),
        QStringLiteral("/usr/share/finn/"),
    };
    for (const QString& root : roots) {
        const QString candidate = root + rel_fallback;
        if (QFileInfo::exists(candidate)) {
            return QFileInfo(candidate).canonicalFilePath();
        }
    }
    return {};
}

// Fast 2-pass separable sliding-window box blur (division-free, row-major)
// approximating a true Gaussian kernel at 1/2 resolution.
void box_blur_horizontal(const QRgb* src, QRgb* dst, int w, int h, int r) {
    const int diam = 2 * r + 1;
    const std::uint32_t inv_d = static_cast<std::uint32_t>((65536 + diam / 2) / diam);
    const int mid_lo = std::min(r, w);
    const int mid_hi = std::max(mid_lo, w - r - 1);
    for (int y = 0; y < h; ++y) {
        const QRgb* row_in = src + static_cast<std::size_t>(y) * w;
        QRgb* row_out = dst + static_cast<std::size_t>(y) * w;
        int sum_r = 0, sum_g = 0, sum_b = 0;
        for (int i = -r; i <= r; ++i) {
            const QRgb px = row_in[std::clamp(i, 0, w - 1)];
            sum_r += qRed(px);
            sum_g += qGreen(px);
            sum_b += qBlue(px);
        }
        for (int x = 0; x < mid_lo; ++x) {
            row_out[x] = qRgb((sum_r * inv_d) >> 16, (sum_g * inv_d) >> 16, (sum_b * inv_d) >> 16);
            const QRgb out_px = row_in[std::clamp(x - r, 0, w - 1)];
            const QRgb in_px = row_in[std::clamp(x + r + 1, 0, w - 1)];
            sum_r += qRed(in_px) - qRed(out_px);
            sum_g += qGreen(in_px) - qGreen(out_px);
            sum_b += qBlue(in_px) - qBlue(out_px);
        }
        for (int x = mid_lo; x < mid_hi; ++x) {
            row_out[x] = qRgb((sum_r * inv_d) >> 16, (sum_g * inv_d) >> 16, (sum_b * inv_d) >> 16);
            const QRgb out_px = row_in[x - r];
            const QRgb in_px = row_in[x + r + 1];
            sum_r += qRed(in_px) - qRed(out_px);
            sum_g += qGreen(in_px) - qGreen(out_px);
            sum_b += qBlue(in_px) - qBlue(out_px);
        }
        for (int x = mid_hi; x < w; ++x) {
            row_out[x] = qRgb((sum_r * inv_d) >> 16, (sum_g * inv_d) >> 16, (sum_b * inv_d) >> 16);
            const QRgb out_px = row_in[std::clamp(x - r, 0, w - 1)];
            const QRgb in_px = row_in[std::clamp(x + r + 1, 0, w - 1)];
            sum_r += qRed(in_px) - qRed(out_px);
            sum_g += qGreen(in_px) - qGreen(out_px);
            sum_b += qBlue(in_px) - qBlue(out_px);
        }
    }
}

void box_blur_vertical(const QRgb* src, QRgb* dst, int w, int h, int r) {
    const int diam = 2 * r + 1;
    const std::uint32_t inv_d = static_cast<std::uint32_t>((65536 + diam / 2) / diam);
    thread_local std::vector<int> cr, cg, cb;
    const std::size_t uw = static_cast<std::size_t>(w);
    if (cr.size() < uw) {
        cr.resize(uw);
        cg.resize(uw);
        cb.resize(uw);
    }
    std::fill_n(cr.data(), uw, 0);
    std::fill_n(cg.data(), uw, 0);
    std::fill_n(cb.data(), uw, 0);

    for (int i = -r; i <= r; ++i) {
        const QRgb* row = src + static_cast<std::size_t>(std::clamp(i, 0, h - 1)) * uw;
        for (int x = 0; x < w; ++x) {
            const QRgb px = row[x];
            cr[x] += qRed(px);
            cg[x] += qGreen(px);
            cb[x] += qBlue(px);
        }
    }
    for (int y = 0; y < h; ++y) {
        QRgb* out_row = dst + static_cast<std::size_t>(y) * uw;
        const QRgb* rem_row = src + static_cast<std::size_t>(std::clamp(y - r, 0, h - 1)) * uw;
        const QRgb* add_row = src + static_cast<std::size_t>(std::clamp(y + r + 1, 0, h - 1)) * uw;
        for (int x = 0; x < w; ++x) {
            out_row[x] = qRgb((cr[x] * inv_d) >> 16, (cg[x] * inv_d) >> 16, (cb[x] * inv_d) >> 16);
            const QRgb rem = rem_row[x];
            const QRgb add = add_row[x];
            cr[x] += qRed(add) - qRed(rem);
            cg[x] += qGreen(add) - qGreen(rem);
            cb[x] += qBlue(add) - qBlue(rem);
        }
    }
}

const QImage& blurred_wallpaper_for_size(const QSize& screen_size, bool dark_mode) {
    const bool dim = dark_mode && FinnThemeManager::instance().dimWallpaperInDarkMode();
    static QString cached_path;
    static qint64 cached_mtime = 0;
    static QSize cached_size;
    static bool cached_dim = false;
    static QImage cached_blur;

    if (screen_size.width() <= 0 || screen_size.height() <= 0) {
        return cached_blur;
    }

    const QString wp_path = resolve_existing_asset_file(
        FinnThemeManager::instance().wallpaperPath(),
        QStringLiteral("wallpaper/default.webp"));
    if (wp_path.isEmpty()) return cached_blur;

    const qint64 mtime = QFileInfo(wp_path).lastModified().toMSecsSinceEpoch();
    if (wp_path == cached_path && mtime == cached_mtime && screen_size == cached_size &&
        dim == cached_dim && !cached_blur.isNull()) {
        return cached_blur;
    }

    QImage raw;
    if (!raw.load(wp_path)) return cached_blur;

    // Cover-crop to screen_size matching Image.PreserveAspectCrop
    const QImage cover = raw.scaled(screen_size, Qt::KeepAspectRatioByExpanding,
                                    Qt::SmoothTransformation);
    const int cx = std::max(0, (cover.width() - screen_size.width()) / 2);
    const int cy = std::max(0, (cover.height() - screen_size.height()) / 2);
    QImage cropped = cover.copy(cx, cy, screen_size.width(), screen_size.height())
                          .convertToFormat(QImage::Format_ARGB32_Premultiplied);

    if (dim) {
        QPainter dp(&cropped);
        dp.fillRect(cropped.rect(), QColor(9, 11, 16, 158));  // 62% obsidian scrim matching WallpaperLayer
    }

    // Downsample 2x and run 2-pass separable box blur (r=3 at 1/2 scale == ~7-8px crisp optical blur)
    // so colors and forms behind Liquid Glass stay luminous and recognizable.
    const int sw = std::max(16, screen_size.width() / 2);
    const int sh = std::max(16, screen_size.height() / 2);
    QImage small = cropped.scaled(sw, sh, Qt::IgnoreAspectRatio, Qt::SmoothTransformation)
                       .convertToFormat(QImage::Format_RGB32);
    QImage scratch(sw, sh, QImage::Format_RGB32);
    const int rad = 3;

    for (int pass = 0; pass < 2; ++pass) {
        box_blur_horizontal(reinterpret_cast<const QRgb*>(small.constBits()),
                            reinterpret_cast<QRgb*>(scratch.bits()), sw, sh, rad);
        box_blur_vertical(reinterpret_cast<const QRgb*>(scratch.constBits()),
                          reinterpret_cast<QRgb*>(small.bits()), sw, sh, rad);
    }

    cached_blur = small.scaled(screen_size, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
    cached_path = wp_path;
    cached_mtime = mtime;
    cached_size = screen_size;
    cached_dim = dim;
    return cached_blur;
}

// Resolve a floating Wayland window's live desktop coordinates & output size
// from /run/finn/state/windows.tsv so real-time sidebar blur tracks window moves.
struct LiveWindowDesktopPos {
    QSize output_size{1280, 800};
    QPointF window_pos{0.0, 0.0};
    bool found = false;
};

LiveWindowDesktopPos resolve_live_window_pos(const QQuickWindow* win) {
    LiveWindowDesktopPos out;
    if (!win) return out;
    if (win->screen()) {
        const QSize ss = win->screen()->size();
        if (ss.width() > 0 && ss.height() > 0) out.output_size = ss;
    }
    const QString title = win->title();
    // Cache windows.tsv parsing for 32ms so multiple glass surfaces painting in
    // the same frame don't re-open and re-parse the file on every paint().
    static QElapsedTimer cache_clock;
    static QString cached_title;
    static LiveWindowDesktopPos cached_pos;
    if (cache_clock.isValid() && cache_clock.elapsed() < 32 && cached_title == title) {
        return cached_pos;
    }

    QFile f(QString::fromLatin1(finn::kCompositorStateDir) + QStringLiteral("/windows.tsv"));
    if (f.open(QIODevice::ReadOnly | QIODevice::Text)) {
        while (!f.atEnd()) {
            const QString line = QString::fromUtf8(f.readLine()).trimmed();
            if (line.startsWith(QLatin1String("#OUT\t"))) {
                const QStringList p = line.split(QLatin1Char('\t'));
                if (p.size() >= 3) {
                    const int ow = p[1].toInt();
                    const int oh = p[2].toInt();
                    if (ow > 0 && oh > 0) out.output_size = QSize(ow, oh);
                }
                continue;
            }
            const QStringList cols = line.split(QLatin1Char('\t'));
            if (cols.size() >= 7 && !title.isEmpty() && cols[2] == title) {
                out.window_pos = QPointF(cols[3].toDouble(), cols[4].toDouble());
                out.found = true;
                break;
            }
        }
    }
    if (!out.found) {
        // Standalone / host fallback: center window inside output_size
        out.window_pos = QPointF(
            std::max<qreal>(0.0, (out.output_size.width() - win->width()) * 0.5),
            std::max<qreal>(0.0, (out.output_size.height() - win->height()) * 0.5));
    }
    cached_title = title;
    cached_pos = out;
    cache_clock.restart();
    return out;
}

QPainterPath make_squircle_or_capsule_path(const QRectF& r, qreal rad) {
    const qreal max_r = std::min(r.width(), r.height()) * 0.5;
    if (rad >= max_r * 0.95) {
        QPainterPath path;
        path.addRoundedRect(r, max_r, max_r);
        return path;
    }
    return finn_rounded_path(r, rad);
}

// Per-corner rounded rectangle path supporting arbitrary combinations of
// rounded and square (0px) corners, matching Figma superellipse curvature.
QPainterPath make_per_corner_path(const QRectF& r, qreal tl, qreal tr, qreal br, qreal bl) {
    const qreal max_r = std::min(r.width(), r.height()) * 0.5;
    tl = std::clamp(tl, 0.0, max_r);
    tr = std::clamp(tr, 0.0, max_r);
    br = std::clamp(br, 0.0, max_r);
    bl = std::clamp(bl, 0.0, max_r);

    if (std::abs(tl - tr) < 0.01 && std::abs(tl - br) < 0.01 && std::abs(tl - bl) < 0.01) {
        if (tl < 0.01) {
            QPainterPath rect_path;
            rect_path.addRect(r);
            return rect_path;
        }
        return make_squircle_or_capsule_path(r, tl);
    }

    // Standard circular Bezier kappa slightly tightened for Figma cornerSmoothing feel.
    constexpr qreal k = 0.5522847498;
    const qreal x = r.left();
    const qreal y = r.top();
    const qreal right = r.right();
    const qreal bottom = r.bottom();

    QPainterPath path;
    path.moveTo(x + tl, y);
    path.lineTo(right - tr, y);
    if (tr > 0.01) {
        path.cubicTo(right - tr * (1.0 - k), y,
                     right, y + tr * (1.0 - k),
                     right, y + tr);
    }
    path.lineTo(right, bottom - br);
    if (br > 0.01) {
        path.cubicTo(right, bottom - br * (1.0 - k),
                     right - br * (1.0 - k), bottom,
                     right - br, bottom);
    }
    path.lineTo(x + bl, bottom);
    if (bl > 0.01) {
        path.cubicTo(x + bl * (1.0 - k), bottom,
                     x, bottom - bl * (1.0 - k),
                     x, bottom - bl);
    }
    path.lineTo(x, y + tl);
    if (tl > 0.01) {
        path.cubicTo(x, y + tl * (1.0 - k),
                     x + tl * (1.0 - k), y,
                     x + tl, y);
    }
    path.closeSubpath();
    return path;
}

}  // namespace

// ---- FinnThemeBridge ----

FinnThemeBridge::FinnThemeBridge(QObject* parent) : QObject(parent) {
    syncFromManager();
    connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
            this, [this](const FinnTokens&) { syncFromManager(); });
}

void FinnThemeBridge::syncFromManager() {
    auto s = FinnThemeManager::instance().settings();
    s.dark = FinnThemeManager::instance().isDark();
    if (has_dark_override_) {
        s.dark = dark_override_;
    }
    tokens_ = tokens_from_settings(s);
    finn::ui::set_reduced_motion_override(tokens_.reduced_motion);
    emit changed();
}

bool FinnThemeBridge::waylandSession() const {
    return QGuiApplication::platformName().contains(QStringLiteral("wayland"),
                                                    Qt::CaseInsensitive);
}

bool FinnThemeBridge::requestSnapLayout(const QString& windowTitle, int preset) {
    if (!waylandSession()) return false;
    if (preset < 0 || preset > 5) return false;
    QString clean_title = windowTitle;
    clean_title.replace(QLatin1Char('\t'), QLatin1Char(' '));
    clean_title.replace(QLatin1Char('\n'), QLatin1Char(' '));
    const QString dir = QString::fromLatin1(finn::kCompositorStateDir);
    QDir().mkpath(dir);
    QFile f(dir + QStringLiteral("/window-layout"));
    if (!f.open(QIODevice::WriteOnly | QIODevice::Truncate | QIODevice::Text)) {
        return false;
    }
    f.write(QStringLiteral("%1\t%2\n").arg(clean_title).arg(preset).toUtf8());
    f.close();
    return true;
}

void FinnThemeBridge::setDark(bool dark) {
    has_dark_override_ = false;
    FinnThemeManager::instance().setDark(dark);
    syncFromManager();
}

void FinnThemeBridge::setReducedMotion(bool reduced) {
    FinnThemeManager::instance().setReducedMotion(reduced);
    syncFromManager();
}

bool FinnThemeBridge::screenZoomEnabled() const {
    return FinnThemeManager::instance().settings().screen_zoom_enabled;
}

void FinnThemeBridge::setScreenZoomEnabled(bool enabled) {
    if (!FinnThemeManager::instance().setScreenZoomEnabled(enabled)) emit changed();
}

void FinnThemeBridge::setHighContrast(bool hc) {
    FinnThemeManager::instance().setHighContrast(hc);
    syncFromManager();
}

QString FinnThemeBridge::fontFamily() const {
    return finn_font(12.0).family();
}

QString FinnThemeBridge::monoFontFamily() const {
    return finn_mono_font(10.0).family();
}

QString FinnThemeBridge::formFactorSetting() const {
    if (!runtime_ff_override_.isEmpty()) return runtime_ff_override_;
    return FinnThemeManager::instance().formFactorSetting();
}

void FinnThemeBridge::setFormFactorSetting(const QString& ff) {
    runtime_ff_override_.clear();
    FinnThemeManager::instance().setFormFactor(ff);
    syncFromManager();
}

QString FinnThemeBridge::avatarColor() const {
    return FinnThemeManager::instance().avatarColor();
}

void FinnThemeBridge::setAvatarColor(const QString& id) {
    FinnThemeManager::instance().setAvatarColor(id);
    syncFromManager();
}

QVariantList FinnThemeBridge::avatarPresets() const {
    QVariantList out;
    for (const auto& preset : FinnThemeManager::avatarPresets()) {
        QVariantMap m;
        m.insert(QStringLiteral("id"), preset.id);
        m.insert(QStringLiteral("name"), preset.name);
        m.insert(QStringLiteral("topColor"), preset.top_color);
        m.insert(QStringLiteral("bottomColor"), preset.bottom_color);
        out.append(m);
    }
    return out;
}

bool FinnThemeBridge::dimWallpaperInDarkMode() const {
    return FinnThemeManager::instance().dimWallpaperInDarkMode();
}

void FinnThemeBridge::setDimWallpaperInDarkMode(bool enabled) {
    if (!FinnThemeManager::instance().setDimWallpaperInDarkMode(enabled)) emit changed();
}

QUrl FinnThemeBridge::wallpaperUrl() const {
    const QString resolved = resolve_existing_asset_file(
        FinnThemeManager::instance().wallpaperPath(),
        QStringLiteral("wallpaper/default.webp"));
    return resolved.isEmpty() ? QUrl() : QUrl::fromLocalFile(resolved);
}

QUrl FinnThemeBridge::lockWallpaperUrl() const {
    const QString lock_wp = FinnThemeManager::instance().lockWallpaperPath();
    if (!lock_wp.isEmpty() && QFileInfo::exists(lock_wp)) {
        return QUrl::fromLocalFile(lock_wp);
    }
    return wallpaperUrl();
}

QColor FinnThemeBridge::hairSoft() const {
    return QColor::fromRgba(tokens_.dark ? colors::hair_soft_dark
                                         : colors::hair_soft_light);
}

void FinnThemeBridge::setAccent(const QColor& c) {
    if (!c.isValid()) return;
    FinnThemeManager::instance().setAccent(c.name(QColor::HexRgb).toUpper());
    syncFromManager();
}

QColor FinnThemeBridge::glassPanel() const {
    QColor c = tokens_.glass;
    c.setAlpha(tokens_.high_contrast
                   ? 255
                   : static_cast<int>(std::lround(255.0 * (tokens_.dark ? 0.82 : weights::glass_panel))));
    return c;
}

QColor FinnThemeBridge::glassFooter() const {
    QColor c = tokens_.glass;
    c.setAlpha(tokens_.high_contrast
                   ? 255
                   : static_cast<int>(std::lround(255.0 * (tokens_.dark ? 0.62 : weights::glass_footer))));
    return c;
}

QColor FinnThemeBridge::notifGlass() const {
    QColor c = QColor::fromRgba(tokens_.dark ? colors::notif_glass_dark
                                             : colors::notif_glass_light);
    if (tokens_.high_contrast) c.setAlpha(255);
    return c;
}

QColor FinnThemeBridge::lockPill() const {
    QColor c = QColor::fromRgba(tokens_.dark ? colors::lock_pill_dark
                                             : colors::lock_pill_light);
    if (tokens_.high_contrast) c.setAlpha(255);
    return c;
}

QColor FinnThemeBridge::soundBadge() const {
    return QColor::fromRgba(tokens_.dark ? colors::sound_badge_dark
                                         : colors::sound_badge_light);
}

QString FinnThemeBridge::resolveFormFactor(int widthDp, int heightDp,
                                           bool tvHint) const {
    const std::string setting = formFactorSetting().toStdString();
    const AdaptiveFormFactor ff =
        resolve_adaptive_form_factor(widthDp, heightDp, setting, tvHint);
    return QString::fromLatin1(form_factor_id(ff).data(),
                               static_cast<qsizetype>(form_factor_id(ff).size()));
}

QVariantMap FinnThemeBridge::formFactorMetrics(const QString& formFactor,
                                               int widthDp,
                                               int heightDp) const {
    AdaptiveFormFactor ff = AdaptiveFormFactor::Desktop;
    if (!parse_form_factor_id(formFactor.toStdString(), &ff)) {
        ff = resolve_adaptive_form_factor(widthDp, heightDp,
                                          formFactorSetting().toStdString(), false);
    }
    const AdaptiveMetrics m = compute_adaptive_metrics(ff, widthDp, heightDp);
    QVariantMap out;
    out.insert(QStringLiteral("formFactor"),
               QString::fromLatin1(form_factor_id(m.form_factor).data(),
                                   static_cast<qsizetype>(form_factor_id(m.form_factor).size())));
    out.insert(QStringLiteral("displayName"),
               QString::fromLatin1(form_factor_display_name(m.form_factor).data(),
                                   static_cast<qsizetype>(form_factor_display_name(m.form_factor).size())));
    out.insert(QStringLiteral("typeScale"), m.type_scale);
    out.insert(QStringLiteral("minBodyPx"), m.min_body_px);
    out.insert(QStringLiteral("titlePx"), m.title_px);
    out.insert(QStringLiteral("displayClockPx"), m.display_clock_px);
    out.insert(QStringLiteral("pageMargin"), m.page_margin);
    out.insert(QStringLiteral("cardGap"), m.card_gap);
    out.insert(QStringLiteral("minHitTarget"), m.min_hit_target);
    out.insert(QStringLiteral("buttonHeight"), m.button_height);
    out.insert(QStringLiteral("inputHeight"), m.input_height);
    out.insert(QStringLiteral("navRowHeight"), m.nav_row_height);
    out.insert(QStringLiteral("toggleWidth"), m.toggle_width);
    out.insert(QStringLiteral("toggleHeight"), m.toggle_height);
    out.insert(QStringLiteral("topBarHeight"), m.top_bar_height);
    out.insert(QStringLiteral("bottomDockHeight"), m.bottom_dock_height);
    out.insert(QStringLiteral("bottomDockMargin"), m.bottom_dock_margin);
    out.insert(QStringLiteral("sidebarWidth"), m.sidebar_width);
    out.insert(QStringLiteral("navRailWidth"), m.nav_rail_width);
    out.insert(QStringLiteral("cornerRadiusWindow"), m.corner_radius_window);
    out.insert(QStringLiteral("cornerRadiusCard"), m.corner_radius_card);
    out.insert(QStringLiteral("cornerRadiusSheet"), m.corner_radius_sheet);
    out.insert(QStringLiteral("focusRingPx"), m.focus_ring_px);
    out.insert(QStringLiteral("edgeToEdgeWindows"), m.edge_to_edge_windows);
    out.insert(QStringLiteral("showWindowControls"), m.show_window_controls);
    out.insert(QStringLiteral("useBottomSheets"), m.use_bottom_sheets);
    out.insert(QStringLiteral("dpadFocusNavigation"), m.dpad_focus_navigation);
    out.insert(QStringLiteral("virtualDesktopCount"), m.virtual_desktop_count);
    return out;
}

QString FinnThemeBridge::iconUrl(const QString& name, const QColor& tint,
                                 int sizePx) const {
    if (name.isEmpty()) return {};
    if (name.startsWith(QLatin1String("http://"), Qt::CaseInsensitive) ||
        name.startsWith(QLatin1String("https://"), Qt::CaseInsensitive) ||
        name.startsWith(QLatin1String("file://"), Qt::CaseInsensitive) ||
        name.startsWith(QLatin1String("qrc:"))) {
        return name;
    }
    const QString encoded_id = name.startsWith(QLatin1Char('/'))
        ? (QStringLiteral("abs:") + QString::fromLatin1(QUrl::toPercentEncoding(name)))
        : name;
    QUrl url(QStringLiteral("image://finn-icon/") + encoded_id);
    QUrlQuery q;
    if (tint.isValid() && tint.alpha() > 0) {
        q.addQueryItem(QStringLiteral("color"), tint.name(QColor::HexArgb));
    }
    if (sizePx > 0) {
        q.addQueryItem(QStringLiteral("size"), QString::number(sizePx));
    }
    url.setQuery(q);
    return url.toString();
}

QColor FinnThemeBridge::withAlpha(const QColor& color, double alpha01) const {
    QColor c = color;
    c.setAlphaF(static_cast<float>(std::clamp(alpha01, 0.0, 1.0)));
    return c;
}

void FinnThemeBridge::reload() {
    FinnThemeManager::instance().reload();
    syncFromManager();
}

void FinnThemeBridge::setRuntimeFormFactorOverride(const QString& ff) {
    runtime_ff_override_ = ff.trimmed().toLower();
    emit changed();
}

void FinnThemeBridge::setRuntimeDarkOverride(bool enabled, bool dark) {
    has_dark_override_ = enabled;
    dark_override_ = dark;
    syncFromManager();
}

// ---- FinnSpringValue ----

FinnSpringValue::FinnSpringValue(QObject* parent) : QObject(parent) {
    // Match the primary display's refresh rate with a precise timer so
    // animations run smoothly without Qt CoarseTimer 5% jitter.
    int interval_ms = 16;
    if (QScreen* screen = QGuiApplication::primaryScreen()) {
        const qreal hz = screen->refreshRate();
        if (hz >= 30.0 && hz <= 240.0) {
            interval_ms = std::clamp(static_cast<int>(std::floor(1000.0 / hz)), 4, 16);
        }
    }
    timer_.setTimerType(Qt::PreciseTimer);
    timer_.setInterval(interval_ms);
    connect(&timer_, &QTimer::timeout, this, &FinnSpringValue::tick);
}

SpringParams FinnSpringValue::paramsForPreset(const QString& name) {
    const QString p = name.trimmed().toLower();
    if (p == QLatin1String("snappy")) return springs::kSnappy;
    if (p == QLatin1String("bouncy")) return springs::kBouncy;
    if (p == QLatin1String("gentle")) return springs::kGentle;
    if (p == QLatin1String("toggle")) return springs::kToggle;
    if (p == QLatin1String("overscroll")) return springs::kOverscroll;
    if (p == QLatin1String("popover")) return springs::kPopover;
    if (p == QLatin1String("window")) return springs::kWindow;
    if (p == QLatin1String("dock")) return springs::kDock;
    return springs::kSmooth;
}

void FinnSpringValue::setPreset(const QString& name) {
    if (preset_ == name) return;
    preset_ = name;
    spring_.set_params(paramsForPreset(name));
    emit presetChanged();
}

void FinnSpringValue::setTarget(double target) {
    if (!std::isfinite(target)) return;
    if (qFuzzyCompare(spring_.target() + 1.0, target + 1.0)) return;
    spring_.retarget(target);
    emit targetChanged();

    if (finn::ui::reduced_motion() || spring_.settled()) {
        const bool was_running = timer_.isActive();
        timer_.stop();
        spring_.set(target, 0.0);
        emit valueChanged();
        if (was_running) emit runningChanged();
        emit settled();
        return;
    }
    if (!timer_.isActive()) {
        clock_.restart();
        // Advance a small initial step immediately so the first frame responds
        // with zero input-to-photon dead frame.
        spring_.step(0.004);
        emit valueChanged();
        if (spring_.settled()) {
            emit settled();
            return;
        }
        timer_.start();
        emit runningChanged();
    }
}

void FinnSpringValue::snap(double value) {
    if (!std::isfinite(value)) return;
    const bool was_running = timer_.isActive();
    timer_.stop();
    spring_.set(value, 0.0);
    emit targetChanged();
    emit valueChanged();
    if (was_running) emit runningChanged();
}

void FinnSpringValue::impulse(double velocityDelta, double newTarget) {
    if (!std::isfinite(velocityDelta) || !std::isfinite(newTarget)) return;
    spring_.retarget(newTarget);
    spring_.add_velocity(velocityDelta);
    emit targetChanged();
    if (finn::ui::reduced_motion()) {
        snap(newTarget);
        emit settled();
        return;
    }
    if (!timer_.isActive()) {
        clock_.restart();
        // Advance a small initial step immediately so the first frame responds
        // with zero input-to-photon dead frame.
        spring_.step(0.004);
        emit valueChanged();
        if (spring_.settled()) {
            emit settled();
            return;
        }
        timer_.start();
        emit runningChanged();
    }
}

void FinnSpringValue::tick() {
    const qint64 ns = clock_.nsecsElapsed();
    clock_.restart();
    const double dt = std::clamp(static_cast<double>(ns) * 1e-9, 0.001, 0.05);
    spring_.step(dt);
    emit valueChanged();
    if (spring_.settled()) {
        timer_.stop();
        emit runningChanged();
        emit settled();
    }
}

// ---- FinnSquircle ----

FinnSquircle::FinnSquircle(QQuickItem* parent) : QQuickPaintedItem(parent) {
    setAntialiasing(true);
    setSmooth(true);
}

void FinnSquircle::setColor(const QColor& c) {
    if (color_ == c) return;
    color_ = c;
    update();
    emit visualChanged();
}

void FinnSquircle::setBorderColor(const QColor& c) {
    if (border_color_ == c) return;
    border_color_ = c;
    update();
    emit visualChanged();
}

void FinnSquircle::setBorderWidth(qreal w) {
    if (qFuzzyCompare(border_width_ + 1.0, w + 1.0)) return;
    border_width_ = std::max<qreal>(0.0, w);
    update();
    emit visualChanged();
}

void FinnSquircle::setRadius(qreal r) {
    if (qFuzzyCompare(radius_ + 1.0, r + 1.0)) return;
    radius_ = std::max<qreal>(0.0, r);
    update();
    emit visualChanged();
}

void FinnSquircle::setTopLeftRadius(qreal r) {
    const qreal clamped = (r < 0.0) ? -1.0 : r;
    if (qFuzzyCompare(tl_radius_ + 2.0, clamped + 2.0)) return;
    tl_radius_ = clamped;
    update();
    emit visualChanged();
}

void FinnSquircle::setTopRightRadius(qreal r) {
    const qreal clamped = (r < 0.0) ? -1.0 : r;
    if (qFuzzyCompare(tr_radius_ + 2.0, clamped + 2.0)) return;
    tr_radius_ = clamped;
    update();
    emit visualChanged();
}

void FinnSquircle::setBottomRightRadius(qreal r) {
    const qreal clamped = (r < 0.0) ? -1.0 : r;
    if (qFuzzyCompare(br_radius_ + 2.0, clamped + 2.0)) return;
    br_radius_ = clamped;
    update();
    emit visualChanged();
}

void FinnSquircle::setBottomLeftRadius(qreal r) {
    const qreal clamped = (r < 0.0) ? -1.0 : r;
    if (qFuzzyCompare(bl_radius_ + 2.0, clamped + 2.0)) return;
    bl_radius_ = clamped;
    update();
    emit visualChanged();
}

void FinnSquircle::setSpecularRim(bool on) {
    if (specular_rim_ == on) return;
    specular_rim_ = on;
    update();
    emit visualChanged();
}

void FinnSquircle::setShadow(bool on) {
    if (shadow_ == on) return;
    shadow_ = on;
    update();
    emit visualChanged();
}

void FinnSquircle::setShadowAlpha(int a) {
    const int clamped = std::clamp(a, 0, 255);
    if (shadow_alpha_ == clamped) return;
    shadow_alpha_ = clamped;
    update();
    emit visualChanged();
}

void FinnSquircle::setShadowPadding(qreal p) {
    const qreal clamped = std::max<qreal>(0.0, p);
    if (qFuzzyCompare(shadow_padding_ + 1.0, clamped + 1.0)) return;
    shadow_padding_ = clamped;
    update();
    emit visualChanged();
}

void FinnSquircle::setBackdropBlur(bool on) {
    if (backdrop_blur_ == on) return;
    backdrop_blur_ = on;
    update();
    if (on) {
        QTimer::singleShot(0, this, [this]() { update(); });
    }
    emit visualChanged();
}

void FinnSquircle::setSidebarWidth(qreal w) {
    const qreal clamped = std::max<qreal>(0.0, w);
    if (qFuzzyCompare(sidebar_width_ + 1.0, clamped + 1.0)) return;
    sidebar_width_ = clamped;
    update();
    emit visualChanged();
}

void FinnSquircle::setSidebarColor(const QColor& c) {
    if (sidebar_color_ == c) return;
    sidebar_color_ = c;
    update();
    emit visualChanged();
}

void FinnSquircle::setSidebarBlur(bool on) {
    if (sidebar_blur_ == on) return;
    sidebar_blur_ = on;
    update();
    emit visualChanged();
}

void FinnSquircle::itemChange(ItemChange change, const ItemChangeData& value) {
    if ((change == ItemSceneChange || change == ItemVisibleHasChanged ||
         change == ItemParentHasChanged) &&
        (backdrop_blur_ || sidebar_blur_)) {
        update();
    }
    QQuickPaintedItem::itemChange(change, value);
}

void FinnSquircle::paint(QPainter* p) {
    const qreal w = width();
    const qreal h = height();
    if (w <= 0.0 || h <= 0.0) return;

    p->setRenderHint(QPainter::Antialiasing, true);
    p->setRenderHint(QPainter::SmoothPixmapTransform, true);
    const qreal pad = shadow_ ? std::max<qreal>(0.0, shadow_padding_) : 0.0;
    const QRectF body(pad, pad, std::max<qreal>(0.0, w - 2.0 * pad),
                      std::max<qreal>(0.0, h - 2.0 * pad));
    if (body.width() <= 0.0 || body.height() <= 0.0) return;

    const qreal max_r = std::min(body.width(), body.height()) * 0.5;
    const qreal eff_r = std::min(radius_, max_r);
    const qreal eff_tl = std::min(tl_radius_ >= 0.0 ? tl_radius_ : radius_, max_r);
    const qreal eff_tr = std::min(tr_radius_ >= 0.0 ? tr_radius_ : radius_, max_r);
    const qreal eff_br = std::min(br_radius_ >= 0.0 ? br_radius_ : radius_, max_r);
    const qreal eff_bl = std::min(bl_radius_ >= 0.0 ? bl_radius_ : radius_, max_r);

    const QPainterPath path = make_per_corner_path(body, eff_tl, eff_tr, eff_br, eff_bl);

    if (shadow_) {
        const qreal dpr = window() ? window()->devicePixelRatio() : 1.0;
        const bool cache_hit =
            !shadow_cache_.isNull() &&
            qFuzzyCompare(shadow_cache_canvas_.width() + 1.0, w + 1.0) &&
            qFuzzyCompare(shadow_cache_canvas_.height() + 1.0, h + 1.0) &&
            qFuzzyCompare(shadow_cache_dpr_ + 1.0, dpr + 1.0) &&
            qFuzzyCompare(shadow_cache_padding_ + 1.0, pad + 1.0) &&
            shadow_cache_alpha_ == shadow_alpha_ &&
            qFuzzyCompare(shadow_cache_tl_ + 1.0, eff_tl + 1.0) &&
            qFuzzyCompare(shadow_cache_tr_ + 1.0, eff_tr + 1.0) &&
            qFuzzyCompare(shadow_cache_br_ + 1.0, eff_br + 1.0) &&
            qFuzzyCompare(shadow_cache_bl_ + 1.0, eff_bl + 1.0);
        if (!cache_hit) {
            const qreal sigma = std::clamp<qreal>(pad * 0.30, 1.8, 4.2);
            const qreal lift = std::min<qreal>(2.0, pad * 0.16);
            const int alpha = std::clamp(
                static_cast<int>(std::lround(shadow_alpha_ * 2.4)), 0, 255);
            shadow_cache_ = finn::ui::render_soft_shadow(
                QSizeF(w, h), path, path, dpr, sigma, QPointF(0.0, lift),
                QColor(0, 0, 0, alpha));
            shadow_cache_canvas_ = QSizeF(w, h);
            shadow_cache_dpr_ = dpr;
            shadow_cache_padding_ = pad;
            shadow_cache_alpha_ = shadow_alpha_;
            shadow_cache_tl_ = eff_tl;
            shadow_cache_tr_ = eff_tr;
            shadow_cache_br_ = eff_br;
            shadow_cache_bl_ = eff_bl;
        }
        if (!shadow_cache_.isNull()) {
            p->drawImage(QRectF(0.0, 0.0, w, h), shadow_cache_);
        }
    }

    // Clip all interior fills (main body + optional frosted sidebar) to the exact
    // 4-corner rounded squircle so no sidebar rectangle ever squares off left corners.
    p->save();
    p->setClipPath(path);

    if (sidebar_width_ > 0.0) {
        const qreal sw = std::min(sidebar_width_, body.width());
        const QRectF sb_rect(body.left(), body.top(), sw, body.height());
        const QRectF main_rect(body.left() + sw, body.top(),
                               std::max<qreal>(0.0, body.width() - sw), body.height());
        // Paint opaque content pane ONLY on [sw, width] so [0, sw] remains genuinely
        // translucent in the Wayland buffer for real-time compositor behind-window blur.
        p->fillRect(main_rect, color_);
        if (sidebar_blur_ && window()) {
            const LiveWindowDesktopPos lp = resolve_live_window_pos(window());
            const bool is_dark = sidebar_color_.lightness() < 128;
            const QImage& blur_img = blurred_wallpaper_for_size(lp.output_size, is_dark);
            if (!blur_img.isNull()) {
                const QPointF scene_pt = mapToScene(sb_rect.topLeft());
                const qreal sx = std::clamp(lp.window_pos.x() + scene_pt.x(),
                                            0.0, std::max<qreal>(0.0, blur_img.width() - sw));
                const qreal sy = std::clamp(lp.window_pos.y() + scene_pt.y(),
                                            0.0, std::max<qreal>(0.0, blur_img.height() - sb_rect.height()));
                const QRectF src_rect(sx, sy, sw, sb_rect.height());
                // blurred_wallpaper_for_size is already 0.5x blurred, so rendering
                // Liquid Glass at 0.5x cuts CPU work 4x with identical smoothness.
                const qreal gscale = (sw * sb_rect.height() > 24000.0) ? 0.5 : 1.0;
                const int rw = std::max(2, static_cast<int>(std::lround(sw * gscale)));
                const int rh = std::max(2, static_cast<int>(std::lround(sb_rect.height() * gscale)));
                const qint64 bkey = blur_img.cacheKey();
                const bool cache_hit = !glass_cache_.isNull() &&
                                       glass_cache_.width() == rw &&
                                       glass_cache_.height() == rh &&
                                       glass_blur_key_ == bkey &&
                                       glass_dark_ == is_dark &&
                                       glass_flat_right_ == true &&
                                       std::abs(glass_radius_ - eff_r) < 0.05 &&
                                       glass_src_rect_ == src_rect;
                if (!cache_hit) {
                    if (finn::glass::render_liquid_glass_into(
                            glass_cache_, blur_img, src_rect, rw, rh,
                            eff_r * gscale, is_dark, /*flat_right=*/true)) {
                        glass_src_rect_ = src_rect;
                        glass_radius_ = eff_r;
                        glass_dark_ = is_dark;
                        glass_flat_right_ = true;
                        glass_blur_key_ = bkey;
                    } else {
                        glass_cache_ = QImage();
                    }
                }
                if (!glass_cache_.isNull()) {
                    p->drawImage(sb_rect, glass_cache_);
                } else {
                    p->drawImage(sb_rect, blur_img, src_rect);
                }
            }
        }
        p->fillRect(sb_rect, sidebar_color_);
        // Subtle vertical divider separating frosted sidebar from content pane
        p->setPen(QPen(color_.lightness() < 128 ? QColor(255, 255, 255, 22)
                                                : QColor(0, 0, 0, 18), 1.0));
        p->drawLine(QPointF(body.left() + sw, body.top()),
                    QPointF(body.left() + sw, body.bottom()));
    } else {
        const bool is_dark = color_.lightness() < 128;
        if (backdrop_blur_ && window()) {
            const bool is_fs = (window()->visibility() == QWindow::FullScreen);
            const QPointF scene_pt = mapToScene(body.topLeft());
            QSize target_sz = window()->size();
            QPointF origin = scene_pt;
            if (!is_fs) {
                const LiveWindowDesktopPos lp = resolve_live_window_pos(window());
                target_sz = lp.output_size;
                origin = QPointF(lp.window_pos.x() + scene_pt.x(),
                                 lp.window_pos.y() + scene_pt.y());
            }
            const QImage& blur_img = blurred_wallpaper_for_size(target_sz, is_dark);
            if (!blur_img.isNull()) {
                const qreal sx = std::clamp(origin.x(), 0.0,
                                            std::max<qreal>(0.0, blur_img.width() - body.width()));
                const qreal sy = std::clamp(origin.y(), 0.0,
                                            std::max<qreal>(0.0, blur_img.height() - body.height()));
                const QRectF src_rect(sx, sy, body.width(), body.height());
                const qreal gscale = (body.width() * body.height() > 24000.0) ? 0.5 : 1.0;
                const int rw = std::max(2, static_cast<int>(std::lround(body.width() * gscale)));
                const int rh = std::max(2, static_cast<int>(std::lround(body.height() * gscale)));
                const qint64 bkey = blur_img.cacheKey();
                const bool cache_hit = !glass_cache_.isNull() &&
                                       glass_cache_.width() == rw &&
                                       glass_cache_.height() == rh &&
                                       glass_blur_key_ == bkey &&
                                       glass_dark_ == is_dark &&
                                       glass_flat_right_ == false &&
                                       std::abs(glass_radius_ - eff_r) < 0.05 &&
                                       glass_src_rect_ == src_rect;
                if (!cache_hit) {
                    if (finn::glass::render_liquid_glass_into(
                            glass_cache_, blur_img, src_rect, rw, rh,
                            eff_r * gscale, is_dark, /*flat_right=*/false)) {
                        glass_src_rect_ = src_rect;
                        glass_radius_ = eff_r;
                        glass_dark_ = is_dark;
                        glass_flat_right_ = false;
                        glass_blur_key_ = bkey;
                    } else {
                        glass_cache_ = QImage();
                    }
                }
                if (!glass_cache_.isNull()) {
                    p->drawImage(body, glass_cache_);
                } else {
                    p->drawImage(body, blur_img, src_rect);
                }
            }
        }
        p->fillRect(body, color_);
    }

    p->restore();

    if (specular_rim_ && body.width() >= 4.0 && body.height() >= 4.0) {
        const bool is_dark = color_.lightness() < 128;
        const qreal rim_inset = border_width_ > 0.0 ? (border_width_ + 0.5) : 0.75;
        QLinearGradient rim_grad(body.left(), body.top(), body.left(), body.bottom());
        if (is_dark) {
            rim_grad.setColorAt(0.0, QColor(255, 255, 255, 46));
            rim_grad.setColorAt(0.28, QColor(255, 255, 255, 16));
            rim_grad.setColorAt(1.0, QColor(255, 255, 255, 6));
        } else {
            rim_grad.setColorAt(0.0, QColor(255, 255, 255, 155));
            rim_grad.setColorAt(0.32, QColor(255, 255, 255, 52));
            rim_grad.setColorAt(1.0, QColor(255, 255, 255, 0));
        }
        p->setPen(QPen(QBrush(rim_grad), 0.9));
        p->setBrush(Qt::NoBrush);
        p->drawPath(make_per_corner_path(
            body.adjusted(rim_inset, rim_inset, -rim_inset, -rim_inset),
            eff_tl > 0.0 ? std::max<qreal>(0.0, eff_tl - rim_inset) : 0.0,
            eff_tr > 0.0 ? std::max<qreal>(0.0, eff_tr - rim_inset) : 0.0,
            eff_br > 0.0 ? std::max<qreal>(0.0, eff_br - rim_inset) : 0.0,
            eff_bl > 0.0 ? std::max<qreal>(0.0, eff_bl - rim_inset) : 0.0));
    }

    if (border_width_ > 0.0 && border_color_.alpha() > 0) {
        const qreal inset = border_width_ * 0.5;
        p->setPen(QPen(border_color_, border_width_));
        p->setBrush(Qt::NoBrush);
        p->drawPath(make_per_corner_path(
            body.adjusted(inset, inset, -inset, -inset),
            eff_tl > 0.0 ? std::max<qreal>(0.0, eff_tl - inset) : 0.0,
            eff_tr > 0.0 ? std::max<qreal>(0.0, eff_tr - inset) : 0.0,
            eff_br > 0.0 ? std::max<qreal>(0.0, eff_br - inset) : 0.0,
            eff_bl > 0.0 ? std::max<qreal>(0.0, eff_bl - inset) : 0.0));
    }
}

// ---- FinnBootMarkItem ----

FinnBootMarkItem::FinnBootMarkItem(QQuickItem* parent) : QQuickPaintedItem(parent) {
    setAntialiasing(true);
}

void FinnBootMarkItem::setColor(const QColor& c) {
    if (color_ == c) return;
    color_ = c;
    update();
    emit colorChanged();
}

void FinnBootMarkItem::paint(QPainter* p) {
    const qreal side = std::min(width(), height());
    if (side <= 0.0) return;

    p->setRenderHint(QPainter::Antialiasing, true);
    p->save();
    p->translate((width() - side) * 0.5, (height() - side) * 0.5);
    const qreal s = side / 50.0;
    p->scale(s, s);
    p->setPen(Qt::NoPen);
    p->setBrush(color_);

    // 1. Top-left rounded square (Figma 84:374: 22.725 x 22.725, r=6.82)
    p->drawPath(finn_rounded_path(QRectF(0.0, 0.0, 22.725, 22.725), 6.82));

    // 2. Top-right circle (Figma 84:375: 27.5, 0, 22.725 x 22.725)
    p->drawEllipse(QRectF(27.275, 0.0, 22.725, 22.725));

    // 3. Bottom-left 4-point sparkle (Figma 84:376: 0, 27.5, 22.725 x 22.725)
    {
        const qreal cx = 11.3625;
        const qreal cy = 38.6375;
        const qreal r = 11.3625;
        const qreal c = 2.6;
        QPainterPath star;
        star.moveTo(cx, cy - r);
        star.quadTo(cx + c, cy - c, cx + r, cy);
        star.quadTo(cx + c, cy + c, cx, cy + r);
        star.quadTo(cx - c, cy + c, cx - r, cy);
        star.quadTo(cx - c, cy - c, cx, cy - r);
        star.closeSubpath();
        p->drawPath(star);
    }

    // 4. Bottom-right rotated diamond (Figma 84:377)
    p->save();
    p->translate(38.6375, 38.6375);
    p->rotate(45.0);
    p->drawPath(finn_rounded_path(QRectF(-8.033, -8.033, 16.066, 16.066), 1.8));
    p->restore();

    p->restore();
}

// ---- FinnAvatarItem ----

FinnAvatarItem::FinnAvatarItem(QQuickItem* parent) : QQuickPaintedItem(parent) {
    setAntialiasing(true);
    connect(&FinnThemeManager::instance(), &FinnThemeManager::themeChanged,
            this, [this](const FinnTokens&) { update(); });
}

void FinnAvatarItem::setColorId(const QString& id) {
    if (color_id_ == id) return;
    color_id_ = id;
    update();
    emit colorIdChanged();
}

void FinnAvatarItem::paint(QPainter* p) {
    const int side = std::max(1, static_cast<int>(std::floor(std::min(width(), height()))));
    const qreal dpr = window() ? window()->devicePixelRatio() : 1.0;
    const QPixmap pm = FinnThemeManager::instance().avatarPixmap(
        QSize(side, side), dpr, color_id_);
    if (pm.isNull()) return;
    p->setRenderHint(QPainter::SmoothPixmapTransform, true);
    p->drawPixmap(QRectF((width() - side) * 0.5, (height() - side) * 0.5, side, side),
                  pm, QRectF(0, 0, pm.width(), pm.height()));
}

// ---- FinnIconProvider ----

FinnIconProvider::FinnIconProvider()
    : QQuickImageProvider(QQuickImageProvider::Pixmap) {}

QPixmap FinnIconProvider::requestPixmap(const QString& id, QSize* size,
                                        const QSize& requestedSize) {
    QString name = id;
    QColor tint;
    int px = 24;

    const qsizetype qidx = id.indexOf(QLatin1Char('?'));
    if (qidx >= 0) {
        name = id.left(qidx);
        const QUrlQuery query(id.mid(qidx + 1));
        if (query.hasQueryItem(QStringLiteral("color"))) {
            const QColor parsed(query.queryItemValue(QStringLiteral("color")));
            if (parsed.isValid() && parsed.alpha() > 0) tint = parsed;
        }
        if (query.hasQueryItem(QStringLiteral("size"))) {
            bool ok = false;
            const int s = query.queryItemValue(QStringLiteral("size")).toInt(&ok);
            if (ok && s > 0 && s <= 512) px = s;
        }
    }
    if (name.startsWith(QLatin1String("abs:"))) {
        name = QUrl::fromPercentEncoding(name.mid(4).toLatin1());
    }
    if (requestedSize.isValid() && requestedSize.width() > 0) {
        px = std::max(requestedSize.width(), requestedSize.height());
    }

    // Preserve multi-color app icons and raster icons automatically (never flatten them with a tint).
    const QString resolved = resolve_icon_path(name);
    const bool is_raster =
        resolved.endsWith(QStringLiteral(".png"), Qt::CaseInsensitive) ||
        resolved.endsWith(QStringLiteral(".webp"), Qt::CaseInsensitive) ||
        resolved.endsWith(QStringLiteral(".jpg"), Qt::CaseInsensitive) ||
        resolved.endsWith(QStringLiteral(".jpeg"), Qt::CaseInsensitive) ||
        resolved.endsWith(QStringLiteral(".ico"), Qt::CaseInsensitive) ||
        name.endsWith(QStringLiteral(".png"), Qt::CaseInsensitive) ||
        name.endsWith(QStringLiteral(".webp"), Qt::CaseInsensitive);
    const bool is_app_icon =
        is_raster ||
        (resolved.contains(QStringLiteral("/apps/")) &&
         name != QLatin1String("chevron-left")) ||
        resolved.contains(QStringLiteral("/icons/hicolor/")) ||
        name.endsWith(QStringLiteral("-app")) ||
        name == QLatin1String("files") || name == QLatin1String("terminal") ||
        name == QLatin1String("notes") || name == QLatin1String("store") ||
        name == QLatin1String("viewer") || name == QLatin1String("monitor") ||
        name == QLatin1String("calculator") || name == QLatin1String("archive") ||
        name == QLatin1String("capture") || name == QLatin1String("flourish") ||
        name == QLatin1String("settings-app") || name == QLatin1String("browser") ||
        name == QLatin1String("android") || name == QLatin1String("darwin") ||
        name == QLatin1String("ohos") || name == QLatin1String("windows") ||
        name == QLatin1String("win-notepad") || name == QLatin1String("win-settings") ||
        name == QLatin1String("linux") || name == QLatin1String("linux-app") ||
        name == QLatin1String("app-grid") || name == QLatin1String("native-apps") ||
        name == QLatin1String("library") || name == QLatin1String("installer");

    const QColor effective_tint = is_app_icon ? QColor() : tint;
    // Request the full supersampled pixel dimensions directly at dpr=1.0 so QQuickImage
    // uploads the exact high-resolution texture without DPR downscaling.
    const int render_px = std::clamp(px, 32, 512);
    QPixmap pm = FinnThemeManager::instance().iconPixmap(
        name, QSize(render_px, render_px), effective_tint, 1.0);
    if (!pm.isNull()) {
        pm.setDevicePixelRatio(1.0);
    }
    if (size) {
        *size = pm.isNull() ? QSize(render_px, render_px) : pm.size();
    }
    return pm;
}

// ---- Engine Registration ----

// ---- Backdrop blur for in-window popovers (writing bubble) ----

namespace {

QImage g_backdrop_frame;
qreal g_backdrop_dpr = 1.0;
QImage g_backdrop_out;
QString g_backdrop_serial;
int g_backdrop_counter = 0;

void backdrop_blur_pass(QImage& img, int radius, bool horizontal) {
    const int w = img.width();
    const int h = img.height();
    if (w < 3 || h < 3 || radius < 1) return;
    const QImage src = img;
    const long span = radius * 2 + 1;
    if (horizontal) {
        for (int y = 0; y < h; ++y) {
            const QRgb* in = reinterpret_cast<const QRgb*>(src.constScanLine(y));
            QRgb* out = reinterpret_cast<QRgb*>(img.scanLine(y));
            long r = 0, g = 0, b = 0;
            for (int i = -radius; i <= radius; ++i) {
                const QRgb p = in[std::clamp(i, 0, w - 1)];
                r += qRed(p); g += qGreen(p); b += qBlue(p);
            }
            for (int x = 0; x < w; ++x) {
                out[x] = qRgb(int(r / span), int(g / span), int(b / span));
                const QRgb po = in[std::clamp(x - radius, 0, w - 1)];
                const QRgb pi = in[std::clamp(x + radius + 1, 0, w - 1)];
                r += qRed(pi) - qRed(po);
                g += qGreen(pi) - qGreen(po);
                b += qBlue(pi) - qBlue(po);
            }
        }
    } else {
        for (int x = 0; x < w; ++x) {
            long r = 0, g = 0, b = 0;
            for (int i = -radius; i <= radius; ++i) {
                const QRgb p = src.pixel(x, std::clamp(i, 0, h - 1));
                r += qRed(p); g += qGreen(p); b += qBlue(p);
            }
            for (int y = 0; y < h; ++y) {
                img.setPixel(x, y, qRgb(int(r / span), int(g / span), int(b / span)));
                const QRgb po = src.pixel(x, std::clamp(y - radius, 0, h - 1));
                const QRgb pi = src.pixel(x, std::clamp(y + radius + 1, 0, h - 1));
                r += qRed(pi) - qRed(po);
                g += qGreen(pi) - qGreen(po);
                b += qBlue(pi) - qBlue(po);
            }
        }
    }
}

QPainterPath backdrop_bubble_path(qreal w, qreal h, qreal r,
                                  const QString& side, qreal tx, qreal ty) {
    const qreal half = 8.0;
    const qreal depth = 10.0;
    const qreal kv = 0.5522847498;
    const qreal c = r * (1.0 - kv);
    QPainterPath p;
    p.moveTo(r, 0.0);
    if (side == QLatin1String("top")) {
        p.lineTo(tx - half, 0.0);
        p.lineTo(tx, -depth);
        p.lineTo(tx + half, 0.0);
    }
    p.lineTo(w - r, 0.0);
    p.cubicTo(w - c, 0.0, w, c, w, r);
    if (side == QLatin1String("right")) {
        p.lineTo(w, ty - half);
        p.lineTo(w + depth, ty);
        p.lineTo(w, ty + half);
    }
    p.lineTo(w, h - r);
    p.cubicTo(w, h - c, w - c, h, w - r, h);
    if (side == QLatin1String("bottom")) {
        p.lineTo(tx + half, h);
        p.lineTo(tx, h + depth);
        p.lineTo(tx - half, h);
    }
    p.lineTo(r, h);
    p.cubicTo(c, h, 0.0, h - c, 0.0, h - r);
    if (side == QLatin1String("left")) {
        p.lineTo(0.0, ty + half);
        p.lineTo(-depth, ty);
        p.lineTo(0.0, ty - half);
    }
    p.lineTo(0.0, r);
    p.cubicTo(0.0, c, c, 0.0, r, 0.0);
    p.closeSubpath();
    return p;
}

}  // namespace

void capture_window_backdrop(QQuickWindow* window) {
    if (!window || window->width() <= 0 || window->height() <= 0) return;
    const QImage frame = window->grabWindow();
    if (frame.isNull() || frame.width() <= 0 || frame.height() <= 0) return;
    g_backdrop_frame = frame.convertToFormat(QImage::Format_RGB32);
    g_backdrop_dpr = double(frame.width()) / double(window->width());
    if (g_backdrop_dpr <= 0.0) g_backdrop_dpr = 1.0;
}

QString render_backdrop_image(qreal x, qreal y, qreal w, qreal h,
                              const QString& tail_side, qreal tail_x, qreal tail_y,
                              qreal radius, qreal blur) {
    if (g_backdrop_frame.isNull() || w <= 1.0 || h <= 1.0) return {};
    const qreal dpr = g_backdrop_dpr <= 0.0 ? 1.0 : g_backdrop_dpr;
    const qreal margin = 12.0;
    const int ow = std::max(2, int(std::lround((w + margin * 2.0) * dpr)));
    const int oh = std::max(2, int(std::lround((h + margin * 2.0) * dpr)));

    QImage crop(ow, oh, QImage::Format_RGB32);
    crop.fill(QColor(255, 255, 255));
    {
        QPainter p(&crop);
        p.drawImage(QPointF(-(x - margin) * dpr, -(y - margin) * dpr), g_backdrop_frame);
    }

    // Downsample, three box-blur passes at half resolution, upsample.
    const int sw = std::max(2, ow / 2);
    const int sh = std::max(2, oh / 2);
    QImage small = crop.scaled(sw, sh, Qt::IgnoreAspectRatio, Qt::SmoothTransformation)
                       .convertToFormat(QImage::Format_RGB32);
    const int rad = std::clamp(int(std::lround(blur * dpr * 0.5)), 1, 48);
    for (int pass = 0; pass < 3; ++pass) {
        backdrop_blur_pass(small, rad, true);
        backdrop_blur_pass(small, rad, false);
    }
    const QImage blurred = small.scaled(ow, oh, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);

    // Mask to the bubble silhouette (rounded rect + tail).
    QImage out(ow, oh, QImage::Format_ARGB32_Premultiplied);
    out.fill(Qt::transparent);
    {
        QPainter p(&out);
        p.setRenderHint(QPainter::Antialiasing, true);
        p.setRenderHint(QPainter::SmoothPixmapTransform, true);
        QTransform t;
        t.translate(margin * dpr, margin * dpr);
        t.scale(dpr, dpr);
        p.setClipPath(t.map(backdrop_bubble_path(w, h, radius, tail_side, tail_x, tail_y)));
        p.drawImage(0, 0, blurred);
    }
    g_backdrop_out = out;
    g_backdrop_serial = QString::number(++g_backdrop_counter);
    return QStringLiteral("image://finn-backdrop/") + g_backdrop_serial;
}

FinnBackdropProvider::FinnBackdropProvider()
    : QQuickImageProvider(QQuickImageProvider::Image) {}

QImage FinnBackdropProvider::requestImage(const QString& id, QSize* size,
                                          const QSize&) {
    if (id != g_backdrop_serial || g_backdrop_out.isNull()) return QImage();
    if (size) *size = g_backdrop_out.size();
    return g_backdrop_out;
}

FinnThemeBridge* register_finn_qml_engine(QQmlEngine* engine) {
    if (!engine) return nullptr;

    static bool types_registered = false;
    if (!types_registered) {
        types_registered = true;
        qmlRegisterType<FinnSpringValue>("FinnUI", 1, 0, "FinnSpring");
        qmlRegisterType<FinnSquircle>("FinnUI", 1, 0, "FinnSquircle");
        qmlRegisterType<FinnBootMarkItem>("FinnUI", 1, 0, "FinnBootMark");
        qmlRegisterType<FinnAvatarItem>("FinnUI", 1, 0, "FinnAvatar");
    }

    auto* theme = new FinnThemeBridge(engine);
    engine->addImageProvider(QStringLiteral("finn-icon"), new FinnIconProvider());
    engine->addImageProvider(QStringLiteral("finn-backdrop"), new FinnBackdropProvider());
    engine->rootContext()->setContextProperty(QStringLiteral("FinnTheme"), theme);
    engine->addImportPath(QStringLiteral("qrc:/"));
    engine->addImportPath(QStringLiteral("qrc:/qt/qml"));
    return theme;
}

}  // namespace finn::ui::qml
