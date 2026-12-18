// Shared FinnOS Qt6 design tokens, font loader, palette builder, and icon lookup.
// Reads canonical colors from src/ui/generated_tokens.hpp (ui/_tokens.fui) and
// merges system + user settings via src/system/sys_files.hpp.

#ifndef FINN_UI_FINN_TOKENS_HPP
#define FINN_UI_FINN_TOKENS_HPP

#include <QColor>
#include <QCoreApplication>
#include <QDir>
#include <QFileInfo>
#include <QFont>
#include <QFontDatabase>
#include <QPalette>
#include <QString>
#include <QStringList>
#include <QVector>
#include <QTime>

#include <algorithm>
#include <atomic>
#include <cstdlib>
#include <mutex>

#include "common/paths.hpp"
#include "system/sys_files.hpp"
#include "ui/generated_tokens.hpp"

namespace finn::ui {

inline constexpr double kRadiusSm = 4.0;
inline constexpr double kRadiusMd = 6.0;
inline constexpr double kRadiusLg = 8.0;
inline constexpr double kRadiusXl = 12.0;

struct FinnTokens {
    bool dark = false;
    bool reduced_motion = false;
    bool high_contrast = false;
    QString color_filter = QStringLiteral("none");
    int cursor_size = 28;
    double text_scale = 1.0;
    double scale = 1.0;

    QColor bone;
    QColor tile;
    QColor surface_canvas;
    QColor surface_elevated;
    QColor surface_input;
    QColor surface_hover;
    QColor surface_pressed;
    QColor tile_on;
    QColor nav_sel;
    QColor hero_tint;
    QColor hair;
    QColor ink;
    QColor mute;
    QColor dim;
    QColor accent;
    QColor track;
    QColor knob;
    QColor on;
    QColor fill;
    QColor glass;
    QColor dock_pill;

    QColor danger;
    QColor danger_hover;
    QColor success;
    QColor eye_tint;
    QColor warning;
};

inline QColor parse_accent_or_default(const std::string& spec, std::uint32_t fallback_argb) {
    if (!spec.empty()) {
        const QColor parsed(QString::fromStdString(spec));
        if (parsed.isValid()) return parsed;
    }
    return QColor::fromRgba(fallback_argb);
}

inline bool env_truthy(const char* name) {
    const char* v = std::getenv(name);
    return v != nullptr && *v != '\0' && *v != '0';
}

inline FinnTokens tokens_from_settings(const finn::sys::SettingsData& s) {
    FinnTokens t;
    t.dark = s.dark;
    t.reduced_motion = s.reduced_motion || env_truthy("FINN_REDUCED_MOTION");
    t.high_contrast = s.high_contrast;
    t.color_filter = QString::fromStdString(s.color_filter.empty() ? "none" : s.color_filter);
    t.cursor_size = (s.cursor_size >= 16 && s.cursor_size <= 96) ? s.cursor_size : 28;
    t.text_scale = (s.text_scale >= 0.75 && s.text_scale <= 2.5) ? s.text_scale : 1.0;
    t.scale = (s.scale >= 0.75 && s.scale <= 3.0) ? s.scale : 1.0;

    if (s.dark) {
        t.bone = QColor::fromRgba(colors::bone_dark);
        t.tile = QColor::fromRgba(colors::tile_dark);
        t.surface_canvas = QColor::fromRgba(colors::surface_canvas_dark);
        t.surface_elevated = QColor::fromRgba(colors::tile_dark);
        t.surface_input = QColor::fromRgba(colors::surface_input_dark);
        t.surface_hover = QColor::fromRgba(colors::surface_hover_dark);
        t.surface_pressed = QColor::fromRgba(colors::surface_pressed_dark);
        t.tile_on = QColor::fromRgba(colors::tile_on_dark);
        t.nav_sel = QColor::fromRgba(colors::nav_sel_dark);
        t.hero_tint = QColor::fromRgba(colors::hero_tint_dark);
        t.hair = QColor::fromRgba(colors::hair_dark);
        t.ink = QColor::fromRgba(colors::ink_dark);
        t.mute = QColor::fromRgba(colors::mute_dark);
        t.dim = QColor::fromRgba(colors::dim_dark);
        t.accent = parse_accent_or_default(s.accent, colors::accent_dark);
        t.track = QColor::fromRgba(colors::track_dark);
        t.knob = QColor::fromRgba(colors::knob_dark);
        t.on = QColor::fromRgba(colors::on_dark);
        t.fill = QColor::fromRgba(colors::fill_dark);
        QColor g = QColor::fromRgba(colors::glass_dark);
        g.setAlpha(s.high_contrast ? 255 : 226);
        t.glass = g;
        t.dock_pill = QColor(g.red(), g.green(), g.blue(), s.high_contrast ? 255 : 228);

        t.danger = QColor::fromRgba(colors::danger_dark);
        t.danger_hover = QColor::fromRgba(colors::danger_hover_dark);
        t.success = QColor::fromRgba(colors::success_dark);
        t.eye_tint = QColor::fromRgba(colors::eye_tint_dark);
        t.warning = QColor::fromRgba(colors::warning_dark);
    } else {
        t.bone = QColor::fromRgba(colors::bone_light);
        t.tile = QColor::fromRgba(colors::tile_light);
        t.surface_canvas = QColor::fromRgba(colors::surface_canvas_light);
        t.surface_elevated = QColor::fromRgba(colors::tile_light);
        t.surface_input = QColor::fromRgba(colors::surface_input_light);
        t.surface_hover = QColor::fromRgba(colors::surface_hover_light);
        t.surface_pressed = QColor::fromRgba(colors::surface_pressed_light);
        t.tile_on = QColor::fromRgba(colors::tile_on_light);
        t.nav_sel = QColor::fromRgba(colors::nav_sel_light);
        t.hero_tint = QColor::fromRgba(colors::hero_tint_light);
        t.hair = QColor::fromRgba(colors::hair_light);
        t.ink = QColor::fromRgba(colors::ink_light);
        t.mute = QColor::fromRgba(colors::mute_light);
        t.dim = QColor::fromRgba(colors::dim_light);
        t.accent = parse_accent_or_default(s.accent, colors::accent_light);
        t.track = QColor::fromRgba(colors::track_light);
        t.knob = QColor::fromRgba(colors::knob_light);
        t.on = QColor::fromRgba(colors::on_light);
        t.fill = QColor::fromRgba(colors::fill_light);
        QColor g = QColor::fromRgba(colors::glass_light);
        g.setAlpha(s.high_contrast ? 255 : 179);  // #FFFFFFB2 (70% white in Figma)
        t.glass = g;
        t.dock_pill = QColor(g.red(), g.green(), g.blue(), s.high_contrast ? 255 : 179);

        t.danger = QColor::fromRgba(colors::danger_light);
        t.danger_hover = QColor::fromRgba(colors::danger_hover_light);
        t.success = QColor::fromRgba(colors::success_light);
        t.eye_tint = QColor::fromRgba(colors::eye_tint_light);
        t.warning = QColor::fromRgba(colors::warning_light);
    }

    if (s.high_contrast) {
        t.bone = s.dark ? QColor(0, 0, 0) : QColor(255, 255, 255);
        t.ink = s.dark ? QColor(255, 255, 255) : QColor(0, 0, 0);
        t.tile = s.dark ? QColor(24, 24, 24) : QColor(242, 242, 242);
        t.surface_input = s.dark ? QColor(18, 18, 18) : QColor(255, 255, 255);
        t.track = s.dark ? QColor(110, 110, 110) : QColor(90, 90, 90);
        t.hair = s.dark ? QColor(255, 255, 255, 255) : QColor(0, 0, 0, 255);
        t.dim = s.dark ? QColor(240, 240, 240) : QColor(15, 15, 15);
        t.mute = s.dark ? QColor(210, 210, 210) : QColor(45, 45, 45);
    }
    return t;
}

inline FinnTokens load_tokens() {
    auto s = finn::sys::load_merged_settings();
    const auto now = QTime::currentTime();
    if (s.dark_schedule)
        s.dark = sys::in_daily_window(now.hour() * 60 + now.minute(), s.dark_start, s.dark_end);
    return tokens_from_settings(s);
}

inline QPalette build_finn_palette(const FinnTokens& t) {
    QPalette pal;
    pal.setColor(QPalette::Window, t.bone);
    pal.setColor(QPalette::WindowText, t.ink);
    pal.setColor(QPalette::Base, t.surface_elevated);
    pal.setColor(QPalette::AlternateBase, t.surface_canvas);
    pal.setColor(QPalette::ToolTipBase, t.tile);
    pal.setColor(QPalette::ToolTipText, t.ink);
    pal.setColor(QPalette::PlaceholderText, t.mute);
    pal.setColor(QPalette::Text, t.ink);
    pal.setColor(QPalette::Button, t.surface_input);
    pal.setColor(QPalette::ButtonText, t.ink);
    pal.setColor(QPalette::BrightText, Qt::white);
    pal.setColor(QPalette::Light, t.tile);
    pal.setColor(QPalette::Midlight, t.surface_canvas);
    pal.setColor(QPalette::Mid, t.hair);
    pal.setColor(QPalette::Dark, t.dim);
    pal.setColor(QPalette::Shadow, QColor(0, 0, 0, t.dark ? 90 : 32));
    pal.setColor(QPalette::Highlight, t.accent);
    pal.setColor(QPalette::HighlightedText, Qt::white);
    pal.setColor(QPalette::Link, t.on);
    pal.setColor(QPalette::LinkVisited, t.accent.darker(115));
    pal.setColor(QPalette::Accent, t.accent);

    pal.setColor(QPalette::Disabled, QPalette::WindowText, t.mute);
    pal.setColor(QPalette::Disabled, QPalette::Text, t.mute);
    pal.setColor(QPalette::Disabled, QPalette::ButtonText, t.mute);
    pal.setColor(QPalette::Disabled, QPalette::Highlight, t.track);
    pal.setColor(QPalette::Disabled, QPalette::HighlightedText, t.dim);
    return pal;
}

inline QString primary_font_family() {
    static std::once_flag once;
    static QString resolved_family = QStringLiteral("Fixel Display");
    std::call_once(once, [] {
        QStringList search_dirs;
        if (const char* env_dir = std::getenv("FINN_FONT_DIR")) {
            search_dirs << QString::fromUtf8(env_dir);
        }
        search_dirs << QString::fromUtf8(kFontDir)
                    << QStringLiteral("/usr/share/fonts/OTF")
                    << QStringLiteral("assets/fonts");

        const QStringList candidates = {
            QStringLiteral("FixelDisplay-Regular.otf"),
            QStringLiteral("FixelDisplay-Medium.otf"),
            QStringLiteral("FixelDisplay-SemiBold.otf"),
            QStringLiteral("FixelDisplay-Bold.otf"),
            QStringLiteral("FixelDisplay-RegularItalic.otf"),
        };
        for (const QString& dir : search_dirs) {
            if (!QFileInfo::exists(dir)) continue;
            bool loaded_any = false;
            for (const QString& file : candidates) {
                const QString full = dir + QLatin1Char('/') + file;
                if (QFileInfo::exists(full)) {
                    const int id = QFontDatabase::addApplicationFont(full);
                    if (id >= 0) {
                        const QStringList families = QFontDatabase::applicationFontFamilies(id);
                        if (!families.isEmpty()) resolved_family = families.first();
                        loaded_any = true;
                    }
                }
            }
            if (loaded_any) break;
        }
        if (QFontDatabase::families().contains(QStringLiteral("Fixel Display"))) {
            resolved_family = QStringLiteral("Fixel Display");
        } else if (!QFontDatabase::families().contains(resolved_family)) {
            resolved_family = QFont().defaultFamily();
        }
        // Ensure non-Latin scripts (Devanagari/Hindi, Arabic, CJK, etc.) fall
        // back to Noto fonts rather than tofu boxes when Fixel Display lacks glyphs.
        const QStringList script_fallbacks = {
            QStringLiteral("Noto Sans"),
            QStringLiteral("Noto Sans Devanagari"),
            QStringLiteral("Noto Sans Arabic"),
            QStringLiteral("Noto Sans CJK SC"),
            QStringLiteral("Noto Sans CJK TC"),
            QStringLiteral("Noto Sans CJK JP"),
            QStringLiteral("Noto Sans CJK KR"),
            QStringLiteral("Noto Color Emoji"),
            QStringLiteral("DejaVu Sans"),
        };
        QFont::insertSubstitutions(QStringLiteral("Fixel Display"), script_fallbacks);
        if (resolved_family != QStringLiteral("Fixel Display")) {
            QFont::insertSubstitutions(resolved_family, script_fallbacks);
        }
    });
    return resolved_family;
}

inline std::atomic<double>& cached_text_scale_storage() {
    static std::atomic<double> scale{[]() {
        const double s = finn::sys::load_merged_settings().text_scale;
        return (s >= 0.75 && s <= 2.5) ? s : 1.0;
    }()};
    return scale;
}

inline double active_text_scale() {
    return cached_text_scale_storage().load(std::memory_order_relaxed);
}

inline void set_active_text_scale(double s) {
    const double clamped = (s >= 0.75 && s <= 2.5) ? s : 1.0;
    cached_text_scale_storage().store(clamped, std::memory_order_relaxed);
}

inline QFont finn_font(double point_size = 10.5, QFont::Weight weight = QFont::Normal) {
    QFont f(primary_font_family());
    f.setPointSizeF(std::max(6.0, point_size * active_text_scale()));
    f.setWeight(weight);
    f.setHintingPreference(QFont::PreferNoHinting);
    return f;
}

// Figma measures type in pixels. Use this where a value is a design-pixel
// size so it does not drift with the platform's point-to-pixel ratio.
inline QFont finn_font_px(int pixel_size, QFont::Weight weight = QFont::Normal) {
    QFont f(primary_font_family());
    f.setPixelSize(std::max(8, qRound(static_cast<double>(pixel_size) * active_text_scale())));
    f.setWeight(weight);
    f.setHintingPreference(QFont::PreferNoHinting);
    return f;
}

struct AccentPreset {
    QString name;
    QColor color;
};

inline QVector<AccentPreset> accent_presets() {
    return {
        {QStringLiteral("Blue"), QColor::fromRgba(colors::accent_light)},
        {QStringLiteral("Violet"), QColor(0x7C, 0x3A, 0xED)},
        {QStringLiteral("Emerald"), QColor::fromRgba(colors::success_light)},
        {QStringLiteral("Amber"), QColor::fromRgba(colors::warning_light)},
        {QStringLiteral("Crimson"), QColor::fromRgba(colors::danger_light)},
    };
}

// One accent for navigation, one neutral for everything else. Colour in the
// sidebars is status, never a category: a folder does not get its own hue.
// The light/dark pair is passed to FinnSidebar::addItem so it follows the live
// theme without a restart.
inline QColor nav_accent_light() { return QColor::fromRgba(colors::on_light); }
inline QColor nav_accent_dark() { return QColor::fromRgba(colors::on_dark); }
inline QColor nav_neutral_light() { return QColor::fromRgba(colors::mute_light); }
inline QColor nav_neutral_dark() { return QColor::fromRgba(colors::mute_dark); }

// The scrollbar is chrome, not content: one hairline thumb from the ink token.
// Apps used to keep a private copy of this string; one copy lives here.
inline QString scrollbar_qss(const FinnTokens& t) {
    const QColor thumb(t.ink.red(), t.ink.green(), t.ink.blue(), t.dark ? 68 : 52);
    const QColor hover(t.ink.red(), t.ink.green(), t.ink.blue(), t.dark ? 112 : 88);
    const auto rgba = [](const QColor& c) {
        return QStringLiteral("rgba(%1, %2, %3, %4)")
            .arg(c.red()).arg(c.green()).arg(c.blue()).arg(c.alpha());
    };
    return QStringLiteral(
               "QScrollBar:vertical { background: transparent; width: 8px; margin: 2px; }"
               "QScrollBar::handle:vertical { background: %1; border-radius: 4px; min-height: 28px; }"
               "QScrollBar::handle:vertical:hover { background: %2; }"
               "QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical { height: 0px; }"
               "QScrollBar::add-page:vertical, QScrollBar::sub-page:vertical { background: transparent; }"
               "QScrollBar:horizontal { background: transparent; height: 8px; margin: 2px; }"
               "QScrollBar::handle:horizontal { background: %1; border-radius: 4px; min-width: 28px; }"
               "QScrollBar::handle:horizontal:hover { background: %2; }"
               "QScrollBar::add-line:horizontal, QScrollBar::sub-line:horizontal { width: 0px; }"
               "QScrollBar::add-page:horizontal, QScrollBar::sub-page:horizontal { background: transparent; }")
        .arg(rgba(thumb), rgba(hover));
}

inline QFont finn_mono_font(double point_size = 10.0, QFont::Weight weight = QFont::Normal) {
    QFont f = QFontDatabase::systemFont(QFontDatabase::FixedFont);
    for (const char* family : {"JetBrains Mono", "DejaVu Sans Mono", "Liberation Mono", "Noto Sans Mono"}) {
        if (QFontDatabase::families().contains(QString::fromUtf8(family))) {
            f.setFamily(QString::fromUtf8(family));
            break;
        }
    }
    f.setStyleHint(QFont::Monospace);
    f.setFixedPitch(true);
    f.setPointSizeF(std::max(6.0, point_size * active_text_scale()));
    f.setWeight(weight);
    return f;
}

inline QString resolve_icon_path(const QString& name_or_path) {
    if (name_or_path.isEmpty()) return {};
    const QFileInfo direct(name_or_path);
    if (name_or_path.contains(QLatin1Char('/')) && direct.isFile()) {
        return direct.absoluteFilePath();
    }

    QString normalized = name_or_path;
    if (normalized.endsWith(QStringLiteral(".svg"))) {
        normalized.chop(4);
    }

    QStringList roots;
    if (const char* env_icons = std::getenv("FINN_ICON_DIR")) {
        roots << QString::fromUtf8(env_icons);
    }
    roots << QString::fromUtf8(kIconDir)
          << QStringLiteral("assets/icons");
    if (QCoreApplication::instance()) {
        roots << QCoreApplication::applicationDirPath() + QStringLiteral("/assets/icons");
    }

    for (const QString& root : roots) {
        const QStringList candidates = {
            root + QStringLiteral("/") + name_or_path,
            // The installed directory is flat; the source tree keeps apps/ and shell/.
            root + QStringLiteral("/") + normalized + QStringLiteral(".svg"),
            root + QStringLiteral("/") + normalized + QStringLiteral(".png"),
            root + QStringLiteral("/apps/") + normalized + QStringLiteral(".svg"),
            root + QStringLiteral("/shell/") + normalized + QStringLiteral(".svg"),
            root + QStringLiteral("/apps/") + normalized + QStringLiteral(".png"),
            root + QStringLiteral("/shell/") + normalized + QStringLiteral(".png"),
        };
        for (const QString& cand : candidates) {
            if (QFileInfo::exists(cand)) return cand;
        }
    }
    return {};
}

inline QString resolve_pointer_path(const QString& name_or_path) {
    if (name_or_path.isEmpty()) return {};
    if (QFileInfo::exists(name_or_path)) return name_or_path;
    QString normalized = name_or_path;
    if (normalized.endsWith(QStringLiteral(".svg"))) normalized.chop(4);
    const QStringList roots = {
        QString::fromUtf8(kPointersDir),
        QStringLiteral("assets/pointers"),
    };
    for (const QString& root : roots) {
        const QString cand = root + QStringLiteral("/") + normalized + QStringLiteral(".svg");
        if (QFileInfo::exists(cand)) return cand;
    }
    return {};
}

}  // namespace finn::ui

#endif
