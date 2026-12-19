#ifndef FINN_RECOVERY_WORLD_KEYBOARDS_HPP
#define FINN_RECOVERY_WORLD_KEYBOARDS_HPP

#include <QCoreApplication>
#include <QEvent>
#include <QFile>
#include <QKeyEvent>
#include <QObject>
#include <QString>
#include <QTextStream>
#include <algorithm>
#include <cstdint>
#include <string>
#include <vector>

#ifdef __linux__
#include <linux/input-event-codes.h>
#include <memory>
#include <xkbcommon/xkbcommon.h>
#endif

namespace finn::recovery {

struct WorldKeyboardLayout {
    QString xkb_layout;     // e.g. "us", "it", "de", "ara", "jp"
    QString xkb_variant;    // optional, e.g. "dvorak", "colemak", ""
    QString loadkeys_name;  // console keymap for loadkeys (e.g. "us", "it", "de-latin1")
    QString code_badge;     // short right-column badge (e.g. "US", "IT", "DE")
    QString display_name;   // e.g. "Italian", "German", "Arabic"
};

inline QString console_keymap_for_xkb(const QString& xkb) {
    if (xkb == QLatin1String("gb")) return QStringLiteral("uk");
    if (xkb == QLatin1String("de")) return QStringLiteral("de-latin1");
    if (xkb == QLatin1String("fr")) return QStringLiteral("fr-latin9");
    if (xkb == QLatin1String("pt")) return QStringLiteral("pt-latin1");
    if (xkb == QLatin1String("se")) return QStringLiteral("sv-latin1");
    if (xkb == QLatin1String("ch")) return QStringLiteral("sg");
    if (xkb == QLatin1String("jp")) return QStringLiteral("jp106");
    if (xkb == QLatin1String("br")) return QStringLiteral("br-abnt2");
    if (xkb == QLatin1String("latam")) return QStringLiteral("la-latin1");
    if (xkb == QLatin1String("dk")) return QStringLiteral("dk-latin1");
    if (xkb == QLatin1String("no")) return QStringLiteral("no-latin1");
    if (xkb == QLatin1String("fi")) return QStringLiteral("fi-latin1");
    if (xkb == QLatin1String("tr")) return QStringLiteral("trq");
    if (xkb == QLatin1String("pl")) return QStringLiteral("pl2");
    if (xkb == QLatin1String("cz")) return QStringLiteral("cz-lat2");
    if (xkb == QLatin1String("sk")) return QStringLiteral("sk-qwerty");
    return xkb;
}

inline std::vector<WorldKeyboardLayout> load_world_keyboard_layouts() {
    std::vector<WorldKeyboardLayout> out;

    // 1. On Linux, read every XKB layout from /usr/share/X11/xkb/rules/base.lst
    //    (covers all ~100+ world keyboard layouts shipped by xkeyboard-config).
    for (const char* path : {"/usr/share/X11/xkb/rules/base.lst",
                             "/usr/share/X11/xkb/rules/evdev.lst"}) {
        QFile f(QString::fromLatin1(path));
        if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) continue;
        QTextStream in(&f);
        bool in_layouts = false;
        while (!in.atEnd()) {
            const QString line = in.readLine();
            const QString trimmed = line.trimmed();
            if (trimmed.startsWith(QLatin1Char('!'))) {
                in_layouts = (trimmed == QLatin1String("! layout"));
                continue;
            }
            if (!in_layouts || trimmed.isEmpty()) continue;
            const int sp = trimmed.indexOf(QLatin1Char(' '));
            if (sp <= 0) continue;
            const QString code = trimmed.left(sp).trimmed();
            const QString desc = trimmed.mid(sp + 1).trimmed();
            if (code.isEmpty() || desc.isEmpty() || code == QLatin1String("custom")) continue;
            out.push_back(WorldKeyboardLayout{
                code,
                {},
                console_keymap_for_xkb(code),
                code.toUpper(),
                code == QLatin1String("tr") ? QStringLiteral("Turkish Q (Türkçe)") : desc,
            });
        }
        if (!out.empty()) break;
    }

    // 2. Fallback table covering major world keyboard layouts when XKB rules
    //    are not installed (e.g. macOS offscreen test host).
    if (out.empty()) {
        struct Entry { const char* xkb; const char* variant; const char* name; };
        static constexpr Entry kFallback[] = {
            {"us", "", "English (US)"},
            {"us", "intl", "English (US, International)"},
            {"us", "dvorak", "English (US, Dvorak)"},
            {"us", "colemak", "English (US, Colemak)"},
            {"gb", "", "English (UK)"},
            {"it", "", "Italian (Italiano)"},
            {"de", "", "German (Deutsch)"},
            {"fr", "", "French (Français)"},
            {"es", "", "Spanish (Español)"},
            {"latam", "", "Spanish (Latin American)"},
            {"pt", "", "Portuguese (Português)"},
            {"br", "", "Portuguese (Brazil)"},
            {"nl", "", "Dutch (Nederlands)"},
            {"be", "", "Belgian"},
            {"ch", "", "Swiss (Schweiz / Suisse)"},
            {"at", "", "Austrian"},
            {"se", "", "Swedish (Svenska)"},
            {"no", "", "Norwegian (Norsk)"},
            {"dk", "", "Danish (Dansk)"},
            {"fi", "", "Finnish (Suomi)"},
            {"is", "", "Icelandic (Íslenska)"},
            {"ie", "", "Irish"},
            {"ca", "", "Canadian"},
            {"pl", "", "Polish (Polski)"},
            {"cz", "", "Czech (Čeština)"},
            {"sk", "", "Slovak (Slovenčina)"},
            {"hu", "", "Hungarian (Magyar)"},
            {"ro", "", "Romanian (Română)"},
            {"bg", "", "Bulgarian (Български)"},
            {"hr", "", "Croatian (Hrvatski)"},
            {"si", "", "Slovenian (Slovenščina)"},
            {"rs", "", "Serbian (Српски)"},
            {"ba", "", "Bosnian"},
            {"al", "", "Albanian (Shqip)"},
            {"mk", "", "Macedonian"},
            {"gr", "", "Greek (Ελληνικά)"},
            {"tr", "", "Turkish Q (Türkçe)"},
            {"ru", "", "Russian (Русский)"},
            {"ua", "", "Ukrainian (Українська)"},
            {"by", "", "Belarusian"},
            {"kz", "", "Kazakh"},
            {"ee", "", "Estonian (Eesti)"},
            {"lv", "", "Latvian (Latviešu)"},
            {"lt", "", "Lithuanian (Lietuvių)"},
            {"ge", "", "Georgian (ქართული)"},
            {"am", "", "Armenian (Հայերեն)"},
            {"az", "", "Azerbaijani"},
            {"il", "", "Hebrew (עברית)"},
            {"ara", "", "Arabic (العربية)"},
            {"ir", "", "Persian (فارسی)"},
            {"in", "", "Indian (हिन्दी / Multilingual)"},
            {"pk", "", "Urdu (Pakistan)"},
            {"bd", "", "Bangla (বাংলা)"},
            {"np", "", "Nepali"},
            {"lk", "", "Sinhala"},
            {"th", "", "Thai (ไทย)"},
            {"vn", "", "Vietnamese (Tiếng Việt)"},
            {"id", "", "Indonesian"},
            {"my", "", "Malay"},
            {"ph", "", "Filipino"},
            {"jp", "", "Japanese (日本語)"},
            {"kr", "", "Korean (한국어)"},
            {"cn", "", "Chinese (中文)"},
            {"tw", "", "Chinese (Taiwan)"},
            {"za", "", "South African"},
            {"ng", "", "Nigerian"},
            {"et", "", "Amharic (Ethiopia)"},
            {"ma", "", "Arabic (Morocco)"},
            {"eg", "", "Arabic (Egypt)"},
        };
        for (const auto& e : kFallback) {
            const QString code = QString::fromLatin1(e.xkb);
            const QString var = QString::fromLatin1(e.variant);
            out.push_back(WorldKeyboardLayout{
                code,
                var,
                console_keymap_for_xkb(code),
                var.isEmpty() ? code.toUpper() : (code.toUpper() + QLatin1Char('-') + var.toUpper()),
                QString::fromUtf8(e.name),
            });
        }
    } else {
        // Put English (US) at the very top, then sort the rest alphabetically.
        std::stable_sort(out.begin(), out.end(), [](const WorldKeyboardLayout& a, const WorldKeyboardLayout& b) {
            const bool a_us = a.xkb_layout == QLatin1String("us") && a.xkb_variant.isEmpty();
            const bool b_us = b.xkb_layout == QLatin1String("us") && b.xkb_variant.isEmpty();
            if (a_us != b_us) return a_us;
            return a.display_name.compare(b.display_name, Qt::CaseInsensitive) < 0;
        });
        // Add popular US variants right after US.
        auto insert_pos = out.empty() ? out.begin() : out.begin() + 1;
        out.insert(insert_pos, {
            WorldKeyboardLayout{QStringLiteral("us"), QStringLiteral("intl"), QStringLiteral("us-acentos"), QStringLiteral("US-INTL"), QStringLiteral("English (US, International)")},
            WorldKeyboardLayout{QStringLiteral("us"), QStringLiteral("dvorak"), QStringLiteral("dvorak"), QStringLiteral("US-DVORAK"), QStringLiteral("English (US, Dvorak)")},
            WorldKeyboardLayout{QStringLiteral("us"), QStringLiteral("colemak"), QStringLiteral("colemak"), QStringLiteral("US-COLEMAK"), QStringLiteral("English (US, Colemak)")},
        });
    }

    return out;
}

// loadkeys changes virtual consoles. Qt keeps its original keymap on linuxfb
// and eglfs, so Recovery must translate physical key presses in the same process.
class LiveXkbKeymapFilter final : public QObject {
public:
    using QObject::QObject;

    bool setLayout(const QString& layout, const QString& variant) {
#ifdef __linux__
        if (!context_) return false;
        const auto code = layout.toUtf8();
        const auto option = variant.toUtf8();
        const xkb_rule_names names{nullptr, nullptr, code.constData(), option.constData(), ""};
        std::unique_ptr<xkb_keymap, decltype(&xkb_keymap_unref)> keymap(
            xkb_keymap_new_from_names(context_.get(), &names, XKB_KEYMAP_COMPILE_NO_FLAGS),
            xkb_keymap_unref);
        if (!keymap) return false;
        auto* next = xkb_state_new(keymap.get());
        if (!next) return false;
        state_.reset(next);
        shift_ = modifierMask(keymap.get(), XKB_MOD_NAME_SHIFT);
        caps_ = modifierMask(keymap.get(), XKB_MOD_NAME_CAPS);
        altgr_ = modifierMask(keymap.get(), "Mod5");
        return true;
#else
        return layout == QLatin1String("us") && variant.isEmpty();
#endif
    }

protected:
    bool eventFilter(QObject* obj, QEvent* event) override {
#ifdef __linux__
        // Key events visit both the window and its widget. Translate once.
        if (!obj->isWidgetType() ||
            (event->type() != QEvent::KeyPress && event->type() != QEvent::KeyRelease)) return false;
        auto* key = static_cast<QKeyEvent*>(event);
        const auto scan = key->nativeScanCode();
        if (!scan) return false;
        const bool down = event->type() == QEvent::KeyPress;
        // On an initially US keyboard Qt calls the right Alt key ordinary Alt.
        if (scan == KEY_RIGHTALT + 8) {
            right_alt_ = down;
            return false;
        }
        if (key->key() == Qt::Key_CapsLock) {
            if (!key->isAutoRepeat()) {
                if (down && !caps_down_) caps_locked_ = !caps_locked_;
                caps_down_ = down;
            }
            return false;
        }
        if (!state_ || !down) return false;
        auto mods = key->modifiers();
        if (mods & (Qt::ControlModifier | Qt::MetaModifier | Qt::KeypadModifier)) return false;
        const bool group = right_alt_ || mods.testFlag(Qt::GroupSwitchModifier);
        if (mods.testFlag(Qt::AltModifier) && !group) return false;
        const auto depressed = (mods.testFlag(Qt::ShiftModifier) ? shift_ : 0u) |
                               (group ? altgr_ : 0u);
        xkb_state_update_mask(state_.get(), depressed, 0, caps_locked_ ? caps_ : 0u, 0, 0, 0);

        // Both Qt input backends already added the evdev-to-XKB offset.
        char utf8[32]{};
        const int n = xkb_state_key_get_utf8(state_.get(), scan, utf8, sizeof(utf8));
        if (n <= 0 || n >= static_cast<int>(sizeof(utf8))) return false;
        const auto text = QString::fromUtf8(utf8, n);
        if (text.isEmpty() || !text.front().isPrint()) return false;
        if (group) mods &= ~(Qt::AltModifier | Qt::GroupSwitchModifier);
        if (text == key->text() && mods == key->modifiers()) return false;
        QKeyEvent mapped(QEvent::KeyPress, text.front().toUpper().unicode(), mods, text,
                         key->isAutoRepeat(), static_cast<ushort>(key->count()));
        QCoreApplication::sendEvent(obj, &mapped);
        return true;
#else
        return QObject::eventFilter(obj, event);
#endif
    }

private:
#ifdef __linux__
    static xkb_mod_mask_t modifierMask(xkb_keymap* keymap, const char* name) {
        const auto index = xkb_keymap_mod_get_index(keymap, name);
        return index < 32 ? 1u << index : 0;
    }

    std::unique_ptr<xkb_context, decltype(&xkb_context_unref)> context_{
        xkb_context_new(XKB_CONTEXT_NO_FLAGS), xkb_context_unref};
    std::unique_ptr<xkb_state, decltype(&xkb_state_unref)> state_{nullptr, xkb_state_unref};
    xkb_mod_mask_t shift_ = 0, caps_ = 0, altgr_ = 0;
    bool right_alt_ = false;
    bool caps_down_ = false;
    bool caps_locked_ = false;
#endif
};

}  // namespace finn::recovery

#endif
