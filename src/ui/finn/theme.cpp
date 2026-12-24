// Implements FinnThemeManager: live file watcher, cached SVG renderer, settings writer.

#include "ui/finn/theme.hpp"
#include "ui/finn/animation.hpp"
#include "common/pointer_tuning.hpp"

#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QHash>
#include <QFileSystemWatcher>
#include <QIconEngine>
#include <QImage>
#include <QLinearGradient>
#include <QPainter>
#include <QPixmapCache>
#include <QRegularExpression>
#include <QSet>
#include <QStandardPaths>
#include <QSvgRenderer>
#include <QTimer>
#include <QTime>
#include <algorithm>
#include <cmath>
#include <cstring>
#include <unistd.h>

namespace finn::ui {

namespace {

// A monochrome glyph (one paint colour, or none beyond `none`) is recoloured
// with the theme ink; a multi-colour app icon keeps its own colours. The
// installed icon directory is flat, so the answer comes from the file's
// content, not from the folder it was copied from.
bool svg_is_monochrome(const QString& path) {
    static QHash<QString, bool> memo;
    if (const auto it = memo.constFind(path); it != memo.constEnd()) return *it;
    QFile f(path);
    bool mono = false;
    if (f.open(QIODevice::ReadOnly)) {
        const QString text = QString::fromUtf8(f.readAll());
        static const QRegularExpression re(
            QStringLiteral("(?:fill|stroke|stop-color)=\"([^\"]+)\""));
        QSet<QString> colours;
        auto it = re.globalMatch(text);
        while (it.hasNext()) {
            const QString v = it.next().captured(1).toLower();
            if (v != QLatin1String("none") && !v.startsWith(QLatin1String("url(")))
                colours.insert(v);
        }
        mono = colours.size() <= 1 && !text.contains(QLatin1String("<linearGradient")) &&
               !text.contains(QLatin1String("<radialGradient")) &&
               !text.contains(QLatin1String("<image"));
    }
    memo.insert(path, mono);
    return mono;
}

bool svg_uses_current_color(const QString& path) {
    static QHash<QString, bool> memo;
    if (const auto it = memo.constFind(path); it != memo.constEnd()) return *it;
    QFile f(path);
    bool uses = false;
    if (f.open(QIODevice::ReadOnly)) {
        const QString text = QString::fromUtf8(f.readAll());
        uses = text.contains(QLatin1String("currentColor"), Qt::CaseInsensitive);
    }
    memo.insert(path, uses);
    return uses;
}

class FinnThemeIconEngine final : public QIconEngine {
   public:
    FinnThemeIconEngine(QString path, QColor tint)
        : path_(std::move(path)), tint_(tint) {}

    void paint(QPainter* painter, const QRect& rect, QIcon::Mode mode,
               QIcon::State /*state*/) override {
        if (!painter || rect.isEmpty()) return;
        const qreal dpr =
            painter->device() ? painter->device()->devicePixelRatioF() : 1.0;
        const QPixmap pm =
            FinnThemeManager::instance().iconPixmap(path_, rect.size(), tint_, dpr);
        if (pm.isNull()) return;
        painter->save();
        if (mode == QIcon::Disabled) {
            painter->setOpacity(0.4);
        }
        painter->drawPixmap(rect, pm);
        painter->restore();
    }

    QPixmap pixmap(const QSize& size, QIcon::Mode mode,
                   QIcon::State state) override {
        return scaledPixmap(size, mode, state, 1.0);
    }

    QPixmap scaledPixmap(const QSize& size, QIcon::Mode mode,
                         QIcon::State /*state*/, qreal scale) override {
        QPixmap pm = FinnThemeManager::instance().iconPixmap(path_, size, tint_, scale);
        if (pm.isNull() || mode != QIcon::Disabled) return pm;
        QImage img(pm.size(), QImage::Format_ARGB32_Premultiplied);
        img.fill(Qt::transparent);
        QPainter p(&img);
        p.setOpacity(0.4);
        p.drawPixmap(0, 0, pm);
        p.end();
        QPixmap out = QPixmap::fromImage(img);
        out.setDevicePixelRatio(pm.devicePixelRatio());
        return out;
    }

    QIconEngine* clone() const override {
        return new FinnThemeIconEngine(path_, tint_);
    }

   private:
    QString path_;
    QColor tint_;
};

}  // namespace

FinnThemeManager& FinnThemeManager::instance() {
    static FinnThemeManager manager;
    return manager;
}

FinnThemeManager::FinnThemeManager(QObject* parent) : QObject(parent) {
    QPixmapCache::setCacheLimit(32 * 1024);
    settings_ = finn::sys::load_merged_settings();
    refreshSchedule(true);
    if (QCoreApplication::instance()) {
        setupWatcher();
    }
}

void FinnThemeManager::setupWatcher() {
    if (watcher_) return;
    auto* clock = new QTimer(this);
    connect(clock, &QTimer::timeout, this, [this] { refreshSchedule(false); });
    clock->start(10000);
    watcher_ = new QFileSystemWatcher(this);
    reload_timer_ = new QTimer(this);
    reload_timer_->setSingleShot(true);
    reload_timer_->setInterval(50);
    connect(reload_timer_, &QTimer::timeout, this, &FinnThemeManager::reload);

    auto add_watch = [this](const QString& path) {
        if (QFileInfo::exists(path) && !watcher_->files().contains(path) &&
            !watcher_->directories().contains(path)) {
            watcher_->addPath(path);
        }
    };

    const QString sys_settings = QString::fromUtf8(kSettingsPath);
    add_watch(sys_settings);
    add_watch(QFileInfo(sys_settings).absolutePath());

    const QString cfg_base =
        QStandardPaths::writableLocation(QStandardPaths::ConfigLocation);
    if (!cfg_base.isEmpty()) {
        const QString user_dir = cfg_base + QStringLiteral("/finn");
        QDir().mkpath(user_dir);
        add_watch(user_dir);
        add_watch(user_dir + QStringLiteral("/settings"));
    }

    watchPrimarySettings();

    connect(watcher_, &QFileSystemWatcher::fileChanged, this,
            [add_watch, this](const QString& path) {
                add_watch(path);
                reload_timer_->start();
            });
    connect(watcher_, &QFileSystemWatcher::directoryChanged, this,
            [add_watch, this](const QString& dir) {
                add_watch(dir + QStringLiteral("/settings"));
                reload_timer_->start();
            });
}

void FinnThemeManager::watchPrimarySettings() {
    if (!watcher_ || ::geteuid() != 0) return;
    const QString path = QString::fromStdString(finn::sys::primary_user_settings_path());
    if (path != primary_settings_path_) {
        const QString old_dir = QFileInfo(primary_settings_path_).absolutePath();
        if (watcher_->files().contains(primary_settings_path_)) watcher_->removePath(primary_settings_path_);
        if (watcher_->directories().contains(old_dir)) watcher_->removePath(old_dir);
        primary_settings_path_ = path;
    }
    if (path.isEmpty()) return;
    const QString dir = QFileInfo(path).absolutePath();
    if (QDir(dir).exists() && !watcher_->directories().contains(dir)) watcher_->addPath(dir);
    if (QFileInfo::exists(path) && !watcher_->files().contains(path)) watcher_->addPath(path);
}

void FinnThemeManager::reload() {
    if (QCoreApplication::instance() && !watcher_) {
        setupWatcher();
    }
    watchPrimarySettings();
    const auto next_settings = finn::sys::load_merged_settings();
    const bool same =
        next_settings.dark == settings_.dark &&
        next_settings.reduced_motion == settings_.reduced_motion &&
        next_settings.high_contrast == settings_.high_contrast &&
        next_settings.color_filter == settings_.color_filter &&
        next_settings.screen_reader == settings_.screen_reader &&
        next_settings.screen_zoom_enabled == settings_.screen_zoom_enabled &&
        next_settings.sticky_keys == settings_.sticky_keys &&
        next_settings.filter_keys == settings_.filter_keys &&
        next_settings.cursor_size == settings_.cursor_size &&
        std::abs(next_settings.text_scale - settings_.text_scale) < 1e-3 &&
        std::abs(next_settings.pointer_speed - settings_.pointer_speed) < 1e-3 &&
        std::abs(next_settings.finger_speed - settings_.finger_speed) < 1e-3 &&
        std::abs(next_settings.trackpad_speed - settings_.trackpad_speed) < 1e-3 &&
        std::abs(next_settings.scroll_speed - settings_.scroll_speed) < 1e-3 &&
        next_settings.tap_to_click == settings_.tap_to_click &&
        next_settings.eye_care == settings_.eye_care &&
        next_settings.eye_schedule == settings_.eye_schedule &&
        next_settings.eye_start == settings_.eye_start &&
        next_settings.eye_end == settings_.eye_end &&
        next_settings.dark_schedule == settings_.dark_schedule &&
        next_settings.dark_start == settings_.dark_start &&
        next_settings.dark_end == settings_.dark_end &&
        next_settings.natural_scroll == settings_.natural_scroll &&
        next_settings.auto_lock_minutes == settings_.auto_lock_minutes &&
        next_settings.lock_on_sleep == settings_.lock_on_sleep &&
        next_settings.accent == settings_.accent &&
        next_settings.avatar_color == settings_.avatar_color &&
        next_settings.wallpaper == settings_.wallpaper &&
        next_settings.dim_wallpaper_in_dark_mode == settings_.dim_wallpaper_in_dark_mode &&
        next_settings.lock_wallpaper == settings_.lock_wallpaper &&
        next_settings.form_factor == settings_.form_factor &&
        next_settings.kb_layout == settings_.kb_layout &&
        next_settings.kb_variant == settings_.kb_variant &&
        std::abs(next_settings.scale - settings_.scale) < 1e-3 &&
        next_settings.resolution == settings_.resolution &&
        next_settings.refresh_rate_hz == settings_.refresh_rate_hz &&
        next_settings.dock_pins == settings_.dock_pins;
    if (same) return;

    settings_ = next_settings;
    refreshSchedule(true);
}

QStringList FinnThemeManager::dockPins() const {
    QStringList out;
    for (const auto& id : settings_.dock_pins) {
        out << QString::fromStdString(id);
    }
    return out;
}

bool FinnThemeManager::saveUpdated(const finn::sys::SettingsData& next) {
    if (!finn::sys::save_settings(next)) return false;
    settings_ = next;
    refreshSchedule(true);
    return true;
}

void FinnThemeManager::refreshSchedule(bool force) {
    const auto now = QTime::currentTime();
    const int minute = now.hour() * 60 + now.minute();
    const auto& s = settings_;
    const bool dark = s.dark_schedule ? sys::in_daily_window(minute, s.dark_start, s.dark_end) : s.dark;
    const bool eye = s.eye_schedule ? sys::in_daily_window(minute, s.eye_start, s.eye_end) : s.eye_care;
    if (!force && dark == tokens_.dark && eye == eye_active_) return;
    auto effective = s;
    effective.dark = dark;
    eye_active_ = eye;
    const auto previous = tokens_;
    tokens_ = tokens_from_settings(effective);
    set_active_text_scale(tokens_.text_scale);
    set_reduced_motion_override(tokens_.reduced_motion);
    if (previous.dark != tokens_.dark || previous.high_contrast != tokens_.high_contrast ||
        previous.accent != tokens_.accent)
        QPixmapCache::clear();
    emit themeChanged(tokens_);
}

bool FinnThemeManager::setTapToClick(bool enabled) {
    auto next = settings_;
    next.tap_to_click = enabled;
    return saveUpdated(next);
}

bool FinnThemeManager::setDisplaySchedule(bool eye, bool manual, bool scheduled, int start, int end) {
    if (start < 0 || start >= 1440 || end < 0 || end >= 1440 || (scheduled && start == end))
        return false;
    auto next = settings_;
    if (eye) {
        next.eye_care = manual;
        next.eye_schedule = scheduled;
        next.eye_start = start;
        next.eye_end = end;
    } else {
        next.dark = manual;
        next.dark_schedule = scheduled;
        next.dark_start = start;
        next.dark_end = end;
    }
    return saveUpdated(next);
}

bool FinnThemeManager::setDark(bool dark) {
    auto next = settings_;
    next.dark_schedule = false;
    next.dark = dark;
    return saveUpdated(next);
}

bool FinnThemeManager::setReducedMotion(bool reduced) {
    auto next = settings_;
    next.reduced_motion = reduced;
    return saveUpdated(next);
}

bool FinnThemeManager::setHighContrast(bool high_contrast) {
    auto next = settings_;
    next.high_contrast = high_contrast;
    return saveUpdated(next);
}

bool FinnThemeManager::setColorFilter(const QString& filter) {
    auto next = settings_;
    next.color_filter = filter.trimmed().toStdString();
    return saveUpdated(next);
}

bool FinnThemeManager::setScreenReader(bool enabled) {
    auto next = settings_;
    next.screen_reader = enabled;
    return saveUpdated(next);
}

bool FinnThemeManager::setScreenZoomEnabled(bool enabled) {
    if (settings_.screen_zoom_enabled == enabled) return true;
    auto next = settings_;
    next.screen_zoom_enabled = enabled;
    return saveUpdated(next);
}

bool FinnThemeManager::setStickyKeys(bool enabled) {
    auto next = settings_;
    next.sticky_keys = enabled;
    return saveUpdated(next);
}

bool FinnThemeManager::setFilterKeys(bool enabled) {
    auto next = settings_;
    next.filter_keys = enabled;
    return saveUpdated(next);
}

bool FinnThemeManager::setCursorSize(int size_px) {
    auto next = settings_;
    next.cursor_size = std::clamp(size_px, 16, 96);
    return saveUpdated(next);
}

bool FinnThemeManager::setTextScale(double text_scale) {
    auto next = settings_;
    next.text_scale = std::clamp(text_scale, 0.75, 2.5);
    return saveUpdated(next);
}

bool FinnThemeManager::setPointerSpeed(double speed) {
    auto next = settings_;
    next.pointer_speed = finn::input::clamp_pointer_speed(speed);
    return saveUpdated(next);
}

bool FinnThemeManager::setFingerSpeed(double speed) {
    auto next = settings_;
    next.finger_speed = finn::input::clamp_pointer_speed(speed);
    return saveUpdated(next);
}

bool FinnThemeManager::setTrackpadSpeed(double speed) {
    auto next = settings_;
    next.trackpad_speed = finn::input::clamp_pointer_speed(speed);
    return saveUpdated(next);
}

bool FinnThemeManager::setScrollSpeed(double speed) {
    auto next = settings_;
    next.scroll_speed = finn::input::clamp_scroll_speed(speed);
    return saveUpdated(next);
}

bool FinnThemeManager::setNaturalScroll(bool enabled) {
    auto next = settings_;
    next.natural_scroll = enabled;
    return saveUpdated(next);
}

bool FinnThemeManager::setAutoLockMinutes(int minutes) {
    auto next = settings_;
    next.auto_lock_minutes = std::clamp(minutes, 0, 120);
    return saveUpdated(next);
}

bool FinnThemeManager::setLockOnSleep(bool enabled) {
    auto next = settings_;
    next.lock_on_sleep = enabled;
    return saveUpdated(next);
}

bool FinnThemeManager::setAccent(const QString& hex_or_empty) {
    auto next = settings_;
    next.accent = hex_or_empty.trimmed().toStdString();
    if (next.accent.empty()) {
        next.accent = "#007BFF";
    }
    return saveUpdated(next);
}

bool FinnThemeManager::setAvatarColor(const QString& color_id) {
    auto next = settings_;
    const QString cleaned = color_id.trimmed().toLower();
    next.avatar_color = cleaned.isEmpty() ? "blue" : cleaned.toStdString();
    return saveUpdated(next);
}

bool FinnThemeManager::setDimWallpaperInDarkMode(bool enabled) {
    if (dimWallpaperInDarkMode() == enabled) return true;
    auto next = settings_;
    next.dim_wallpaper_in_dark_mode = enabled;
    return saveUpdated(next);
}

bool FinnThemeManager::setWallpaper(const QString& path) {
    auto next = settings_;
    next.wallpaper = path.toStdString();
    return saveUpdated(next);
}

bool FinnThemeManager::setLockWallpaper(const QString& path) {
    auto next = settings_;
    next.lock_wallpaper = path.toStdString();
    return saveUpdated(next);
}

bool FinnThemeManager::setFormFactor(const QString& form_factor) {
    auto next = settings_;
    const QString cleaned = form_factor.trimmed().toLower();
    if (cleaned == QLatin1String("auto") || cleaned == QLatin1String("desktop") ||
        cleaned == QLatin1String("tablet") || cleaned == QLatin1String("mobile") ||
        cleaned == QLatin1String("tv")) {
        next.form_factor = cleaned.toStdString();
    } else if (cleaned == QLatin1String("phone")) {
        next.form_factor = "mobile";
    } else {
        next.form_factor = "auto";
    }
    return saveUpdated(next);
}

bool FinnThemeManager::setKeyboardLayout(const QString& layout, const QString& variant) {
    auto next = settings_;
    const QString clean_layout = layout.trimmed().toLower();
    next.kb_layout = clean_layout.isEmpty() ? "us" : clean_layout.toStdString();
    next.kb_variant = variant.trimmed().toStdString();
    return saveUpdated(next);
}

bool FinnThemeManager::setAlertSound(const QString& name) {
    auto next = settings_;
    const QString cleaned = name.trimmed();
    next.alert_sound = cleaned.isEmpty() ? "Default" : cleaned.toStdString();
    return saveUpdated(next);
}

bool FinnThemeManager::setAlertVolume(int volume_percent) {
    auto next = settings_;
    next.alert_volume = std::clamp(volume_percent, 0, 100);
    return saveUpdated(next);
}

bool FinnThemeManager::setStartupSound(bool enabled) {
    auto next = settings_;
    next.startup_sound = enabled;
    return saveUpdated(next);
}

bool FinnThemeManager::setUiSounds(bool enabled) {
    auto next = settings_;
    next.ui_sounds = enabled;
    return saveUpdated(next);
}

bool FinnThemeManager::setVolumeFeedback(bool enabled) {
    auto next = settings_;
    next.volume_feedback = enabled;
    return saveUpdated(next);
}

bool FinnThemeManager::setDockPins(const QStringList& pins) {
    auto next = settings_;
    next.dock_pins.clear();
    for (const auto& pin : pins) {
        if (!pin.trimmed().isEmpty()) {
            next.dock_pins.push_back(pin.trimmed().toStdString());
        }
    }
    return saveUpdated(next);
}

bool FinnThemeManager::setScale(double scale) {
    auto next = settings_;
    next.scale = std::clamp(scale, 0.75, 3.0);
    return saveUpdated(next);
}

const QVector<AvatarPreset>& FinnThemeManager::avatarPresets() {
    static const QVector<AvatarPreset> kPresets = {
        {QStringLiteral("blue"), QStringLiteral("Blue"), QColor(0x62, 0xA6, 0xFF), QColor(0x00, 0x6F, 0xFF)},
        {QStringLiteral("indigo"), QStringLiteral("Indigo"), QColor(0xA7, 0x8B, 0xFA), QColor(0x6D, 0x28, 0xD9)},
        {QStringLiteral("mint"), QStringLiteral("Mint"), QColor(0x34, 0xD3, 0x99), QColor(0x05, 0x96, 0x69)},
        {QStringLiteral("amber"), QStringLiteral("Amber"), QColor(0xFB, 0xBF, 0x24), QColor(0xD9, 0x77, 0x06)},
        {QStringLiteral("coral"), QStringLiteral("Coral"), QColor(0xFB, 0x71, 0x85), QColor(0xE1, 0x1D, 0x48)},
        {QStringLiteral("pink"), QStringLiteral("Pink"), QColor(0xF4, 0x72, 0xB6), QColor(0xDB, 0x27, 0x77)},
        {QStringLiteral("teal"), QStringLiteral("Teal"), QColor(0x2D, 0xD4, 0xBF), QColor(0x0D, 0x94, 0x88)},
        {QStringLiteral("slate"), QStringLiteral("Slate"), QColor(0x94, 0xA3, 0xB8), QColor(0x47, 0x55, 0x69)},
    };
    return kPresets;
}

QPixmap FinnThemeManager::avatarPixmap(const QSize& logical_size, qreal dpr,
                                       const QString& color_override) const {
    if (logical_size.isEmpty()) return {};

    const QString requested =
        color_override.isEmpty() ? avatarColor() : color_override.trimmed().toLower();
    const auto& presets = avatarPresets();
    const AvatarPreset* chosen = &presets.front();
    for (const auto& preset : presets) {
        if (preset.id == requested) {
            chosen = &preset;
            break;
        }
    }

    const qreal effective_dpr = std::max<qreal>(1.0, dpr);
    const int pw = std::max(1, qRound(logical_size.width() * effective_dpr));
    const int ph = std::max(1, qRound(logical_size.height() * effective_dpr));

    const QString cache_key = QStringLiteral("finn_pfp|%1|%2x%3|%4")
                                  .arg(chosen->id)
                                  .arg(pw)
                                  .arg(ph)
                                  .arg(QString::number(effective_dpr, 'f', 2));
    QPixmap cached;
    if (QPixmapCache::find(cache_key, &cached)) {
        return cached;
    }

    // Exact Figma 50:2 pfp silhouette geometry.
    // QSvgRenderer implements SVG Tiny 1.2 and ignores <clipPath>, which previously
    // allowed the shoulders path (y up to 33 in the 30x30 viewBox) to protrude past
    // the bottom of the circle. Draw the circular gradient background directly with
    // QPainter and composite the white silhouette using CompositionMode_SourceAtop so
    // it is strictly clipped to the antialiased circle with zero alpha fringe.
    static constexpr const char* kPfpSilhouetteSvg =
        "<svg width=\"30\" height=\"30\" viewBox=\"0 0 30 30\" fill=\"none\" xmlns=\"http://www.w3.org/2000/svg\">"
        "<path d=\"M15.0002 21.8125C18.6835 21.8125 21.6746 22.7332 23.762 24.1562C25.8446 25.5763 27.0627 27.5287 27.0627 29.5625C27.0627 31.461 25.5237 32.9999 23.6252 33H6.37524C4.47677 33 2.93774 31.461 2.93774 29.5625C2.93776 27.5287 4.15582 25.5763 6.23853 24.1562C8.32595 22.7332 11.3169 21.8125 15.0002 21.8125ZM15.0002 6C18.4864 6.00016 21.3127 8.8263 21.3127 12.3125C21.3127 15.7987 18.4864 18.6248 15.0002 18.625C11.5139 18.625 8.68774 15.7988 8.68774 12.3125C8.68774 8.8262 11.5139 6 15.0002 6Z\" fill=\"url(#paint1_linear_50_2)\"/>"
        "<defs>"
        "<linearGradient id=\"paint1_linear_50_2\" x1=\"15.0002\" y1=\"6\" x2=\"15.0002\" y2=\"33\" gradientUnits=\"userSpaceOnUse\">"
        "<stop stop-color=\"white\"/>"
        "<stop offset=\"1\" stop-color=\"white\" stop-opacity=\"0.84\"/>"
        "</linearGradient>"
        "</defs>"
        "</svg>";

    QImage img(pw, ph, QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::transparent);
    QPainter p(&img);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setRenderHint(QPainter::SmoothPixmapTransform, true);

    const QRectF bounds(0.0, 0.0, pw, ph);
    QLinearGradient bg_grad(0.0, 0.0, 0.0, ph);
    bg_grad.setColorAt(0.0, chosen->top_color);
    bg_grad.setColorAt(1.0, chosen->bottom_color);
    p.setPen(Qt::NoPen);
    p.setBrush(bg_grad);
    p.drawEllipse(bounds);

    p.setCompositionMode(QPainter::CompositionMode_SourceAtop);
    QSvgRenderer svg(QByteArray::fromRawData(kPfpSilhouetteSvg,
                                             static_cast<qsizetype>(std::strlen(kPfpSilhouetteSvg))));
    svg.render(&p, bounds);
    p.end();

    QPixmap pm = QPixmap::fromImage(img);
    pm.setDevicePixelRatio(effective_dpr);
    QPixmapCache::insert(cache_key, pm);
    return pm;
}

QPixmap FinnThemeManager::iconPixmap(const QString& name_or_path,
                                     const QSize& logical_size,
                                     const QColor& tint, qreal dpr) const {
    if (name_or_path.isEmpty() || logical_size.isEmpty()) return {};

    const qreal effective_dpr = std::max<qreal>(1.0, dpr);
    const int pw = std::max(1, qRound(logical_size.width() * effective_dpr));
    const int ph = std::max(1, qRound(logical_size.height() * effective_dpr));
    static QSet<QString> s_missing_icons;
    QString path = resolve_icon_path(name_or_path);
    if (path.isEmpty() && !s_missing_icons.contains(name_or_path)) {
        // Search freedesktop hicolor/Adwaita/pixmaps/Flatpak icon themes for third-party Linux apps.
        const QString base = name_or_path.endsWith(QStringLiteral(".svg"), Qt::CaseInsensitive) ||
                                     name_or_path.endsWith(QStringLiteral(".png"), Qt::CaseInsensitive)
                                 ? name_or_path.left(name_or_path.lastIndexOf(QLatin1Char('.')))
                                 : name_or_path;
        const QString home = QDir::homePath();
        const QStringList search_dirs = {
            home + QStringLiteral("/.local/share/icons/hicolor/scalable/apps"),
            home + QStringLiteral("/.local/share/icons/hicolor/256x256/apps"),
            home + QStringLiteral("/.local/share/icons/hicolor/128x128/apps"),
            home + QStringLiteral("/.local/share/icons/hicolor/64x64/apps"),
            home + QStringLiteral("/.local/share/icons/hicolor/48x48/apps"),
            home + QStringLiteral("/.local/share/icons/hicolor/32x32/apps"),
            home + QStringLiteral("/.local/share/pixmaps"),
            home + QStringLiteral("/.local/share/finn/icons/win"),
            QStringLiteral("/home/linuxbrew/.linuxbrew/share/icons/hicolor/scalable/apps"),
            QStringLiteral("/home/linuxbrew/.linuxbrew/share/icons/hicolor/256x256/apps"),
            QStringLiteral("/home/linuxbrew/.linuxbrew/share/icons/hicolor/128x128/apps"),
            QStringLiteral("/home/linuxbrew/.linuxbrew/share/icons/hicolor/64x64/apps"),
            QStringLiteral("/home/linuxbrew/.linuxbrew/share/icons/hicolor/48x48/apps"),
            QStringLiteral("/home/linuxbrew/.linuxbrew/share/pixmaps"),
            QStringLiteral("/usr/share/icons/hicolor/scalable/apps"),
            QStringLiteral("/usr/share/icons/hicolor/512x512/apps"),
            QStringLiteral("/usr/share/icons/hicolor/256x256/apps"),
            QStringLiteral("/usr/share/icons/hicolor/128x128/apps"),
            QStringLiteral("/usr/share/icons/hicolor/64x64/apps"),
            QStringLiteral("/usr/share/icons/hicolor/48x48/apps"),
            QStringLiteral("/usr/share/icons/hicolor/32x32/apps"),
            QStringLiteral("/usr/share/icons/Adwaita/scalable/apps"),
            QStringLiteral("/usr/share/icons/breeze/apps/48"),
            QStringLiteral("/usr/share/icons/Papirus/64x64/apps"),
            QStringLiteral("/usr/share/icons/Papirus/48x48/apps"),
            QStringLiteral("/usr/share/pixmaps"),
            home + QStringLiteral("/.local/share/flatpak/exports/share/icons/hicolor/scalable/apps"),
            home + QStringLiteral("/.local/share/flatpak/exports/share/icons/hicolor/256x256/apps"),
            home + QStringLiteral("/.local/share/flatpak/exports/share/icons/hicolor/128x128/apps"),
            QStringLiteral("/var/lib/flatpak/exports/share/icons/hicolor/scalable/apps"),
            QStringLiteral("/var/lib/flatpak/exports/share/icons/hicolor/256x256/apps"),
            QStringLiteral("/var/lib/flatpak/exports/share/icons/hicolor/128x128/apps"),
        };
        const QStringList exts = {QStringLiteral(".svg"), QStringLiteral(".png"),
                                  QStringLiteral(".webp"), QStringLiteral(".ico")};
        const QStringList names = {base, base.toLower()};
        for (const QString& dir : search_dirs) {
            for (const QString& nm : names) {
                for (const QString& ext : exts) {
                    const QString cand = dir + QLatin1Char('/') + nm + ext;
                    if (QFileInfo::exists(cand)) {
                        path = cand;
                        break;
                    }
                }
                if (!path.isEmpty()) break;
            }
            if (!path.isEmpty()) break;
        }
    }
    if (path.isEmpty()) {
        const QIcon themed = QIcon::fromTheme(name_or_path);
        if (!themed.isNull()) {
            return themed.pixmap(logical_size, effective_dpr);
        }
        if (s_missing_icons.size() < 512) {
            s_missing_icons.insert(name_or_path);
        }
        return {};
    }

    // A multi-colour SVG without currentColor is never flattened, even when a
    // tint is passed; monochrome glyphs and two-tone currentColor shell icons
    // adapt dynamically to Light/Dark tokens_.ink or explicit tint.
    const bool is_svg = path.endsWith(QStringLiteral(".svg"), Qt::CaseInsensitive);
    const bool mono = is_svg && svg_is_monochrome(path);
    const bool has_current_color = is_svg && svg_uses_current_color(path);
    const bool explicit_tint = tint.isValid() && tint.alpha() > 0;
    QColor resolved_tint;
    if (mono || has_current_color) {
        resolved_tint = explicit_tint ? tint : tokens_.ink;
    } else if (!is_svg && explicit_tint) {
        resolved_tint = tint;
    }

    const QString cache_key = QStringLiteral("finn_ico|%1|%2x%3|%4|%5|%6")
                                  .arg(path)
                                  .arg(pw)
                                  .arg(ph)
                                  .arg(tokens_.dark ? 1 : 0)
                                  .arg(resolved_tint.isValid()
                                           ? QString::number(resolved_tint.rgba(), 16)
                                           : QStringLiteral("raw"))
                                  .arg(QString::number(effective_dpr, 'f', 2));
    QPixmap cached;
    if (QPixmapCache::find(cache_key, &cached)) {
        return cached;
    }

    QImage img(pw, ph, QImage::Format_ARGB32_Premultiplied);
    img.fill(Qt::transparent);

    QPainter p(&img);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setRenderHint(QPainter::SmoothPixmapTransform, true);
    if (is_svg) {
        if (has_current_color && resolved_tint.isValid()) {
            QFile f(path);
            if (f.open(QIODevice::ReadOnly)) {
                QString svg_text = QString::fromUtf8(f.readAll());
                svg_text.replace(QStringLiteral("currentColor"),
                                 resolved_tint.name(QColor::HexRgb),
                                 Qt::CaseInsensitive);
                QSvgRenderer svg(svg_text.toUtf8());
                svg.render(&p, QRectF(0, 0, pw, ph));
            }
        } else {
            QSvgRenderer svg(path);
            svg.render(&p, QRectF(0, 0, pw, ph));
        }
    } else {
        QImage raw(path);
        if (!raw.isNull()) {
            const QImage scaled =
                raw.scaled(pw, ph, Qt::KeepAspectRatio, Qt::SmoothTransformation);
            const QPointF offset((pw - scaled.width()) / 2.0,
                                 (ph - scaled.height()) / 2.0);
            p.drawImage(offset, scaled);
        }
    }
    if (resolved_tint.isValid()) {
        if (!is_svg || mono) {
            p.setCompositionMode(QPainter::CompositionMode_SourceIn);
            p.fillRect(img.rect(), resolved_tint);
        } else if (has_current_color && resolved_tint.alpha() < 255) {
            p.setCompositionMode(QPainter::CompositionMode_DestinationIn);
            p.fillRect(img.rect(), QColor(0, 0, 0, resolved_tint.alpha()));
        }
    }
    p.end();

    QPixmap pm = QPixmap::fromImage(img);
    pm.setDevicePixelRatio(effective_dpr);
    QPixmapCache::insert(cache_key, pm);
    return pm;
}

QPixmap FinnThemeManager::pointerPixmap(const QString& name, int size, qreal dpr) const {
    const QString path = resolve_pointer_path(name);
    if (path.isEmpty()) return {};
    return iconPixmap(path, QSize(size, size), QColor(), dpr);
}

QIcon FinnThemeManager::icon(const QString& name_or_path, const QColor& tint) const {
    const QString path = resolve_icon_path(name_or_path);
    if (path.isEmpty()) {
        return QIcon::fromTheme(name_or_path);
    }
    return QIcon(new FinnThemeIconEngine(path, tint));
}

void FinnThemeManager::paintIcon(QPainter* painter, const QRectF& rect,
                                 const QString& name_or_path,
                                 const QColor& tint) const {
    if (!painter || rect.isEmpty()) return;
    const qreal dpr =
        painter->device() ? painter->device()->devicePixelRatioF() : 1.0;
    const QSize logical_sz(std::max(1, qRound(rect.width())),
                           std::max(1, qRound(rect.height())));
    QPixmap pm = iconPixmap(name_or_path, logical_sz, tint, dpr);
    if (pm.isNull()) {
        const QIcon fallback = QIcon::fromTheme(name_or_path);
        if (!fallback.isNull()) {
            fallback.paint(painter, rect.toRect());
        }
        return;
    }
    painter->drawPixmap(rect.toRect(), pm);
}

}  // namespace finn::ui
