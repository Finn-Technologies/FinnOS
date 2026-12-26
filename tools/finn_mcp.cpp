// One stdio process per local or SSH client. Only the desktop connection
// persists between calls, so discovery also works before graphical login.
#include "common/paths.hpp"
#include "session/client.hpp"
#include "mcp_keymap.hpp"
#include "finn-desktop-v1.h"

#include <QBuffer>
#include <QElapsedTimer>
#include <poll.h>
#include <QCoreApplication>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QImage>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSaveFile>
#include <QThread>
#include <algorithm>
#include <cmath>
#include <optional>
#include <wayland-client.h>
#include <unistd.h>
#include <climits>
#include <cstring>
#include <stdexcept>

namespace {
using Object = QJsonObject;
using Array = QJsonArray;
using Error = std::runtime_error;

QString compact(const auto& doc) {
    return QString::fromUtf8(QJsonDocument(doc).toJson(QJsonDocument::Compact));
}

Object text(const QString& value) { return {{"type", "text"}, {"text", value}}; }

struct Desktop {
    wl_display* display = nullptr;
    finn_desktop_v1* desktop = nullptr;
    QString error;
    std::string layout, variant;
    finn::mcp::Keymap keymap;
    QSize size;
    Array windows;
    int workspace = -1;
    QImage image;
    bool replied = false;
    bool changed = false;
    std::optional<Object> previous;
    int cursor = 0;

    void reset() {
        if (desktop) finn_desktop_v1_destroy(desktop);
        if (display) wl_display_disconnect(display);
        previous.reset();
        desktop = nullptr;
        display = nullptr;
    }
    ~Desktop() { reset(); }

    void connect() {
        display = wl_display_connect(finn::kWaylandPath);
        if (!display) throw Error("Cannot connect to FinnOS display");
        static const wl_registry_listener registryListener = {
            [](void* data, wl_registry* reg, uint32_t id, const char* name, uint32_t version) {
                if (version && !strcmp(name, finn_desktop_v1_interface.name))
                    static_cast<Desktop*>(data)->desktop = static_cast<finn_desktop_v1*>(
                        wl_registry_bind(reg, id, &finn_desktop_v1_interface, std::min(version, 2u)));
            },
            [](void*, wl_registry*, uint32_t) {}};
        auto* registry = wl_display_get_registry(display);
        wl_registry_add_listener(registry, &registryListener, this);
        const int status = wl_display_roundtrip(display);
        wl_registry_destroy(registry);
        if (status < 0 || !desktop) {
            reset();
            throw Error("Desktop protocol unavailable on this compositor");
        }
        static const finn_desktop_v1_listener listener = {
            [](void* data, finn_desktop_v1*, int fd, int w, int h) {
                QImage pixels(w, h, QImage::Format_RGB32);
                if (!pixels.isNull() &&
                    pread(fd, pixels.bits(), pixels.sizeInBytes(), 0) == pixels.sizeInBytes())
                    static_cast<Desktop*>(data)->image = std::move(pixels);
                close(fd);
            },
            [](void* data, finn_desktop_v1*, uint32_t id, const char* app, const char* title, int x, int y,
               int w, int h, int index, uint32_t focused, uint32_t minimized, uint32_t maximized) {
                static_cast<Desktop*>(data)->windows.append(Object{{"id", int(id)},
                                                                   {"app", QString::fromUtf8(app)},
                                                                   {"title", QString::fromUtf8(title)},
                                                                   {"x", x},
                                                                   {"y", y},
                                                                   {"width", w},
                                                                   {"height", h},
                                                                   {"desktop", index},
                                                                   {"focused", bool(focused)},
                                                                   {"minimized", bool(minimized)},
                                                                   {"maximized", bool(maximized)}});
            },
            [](void* data, finn_desktop_v1*, const char* layout, const char* variant) {
                auto* self = static_cast<Desktop*>(data);
                self->layout = layout;
                self->variant = variant;
            },
            [](void* data, finn_desktop_v1*, const char* message, int w, int h, int index) {
                auto* self = static_cast<Desktop*>(data);
                self->workspace = index;
                self->size = QSize(w, h);
                self->error = QString::fromUtf8(message);
                self->replied = true;
            },
            [](void* data, finn_desktop_v1*) { static_cast<Desktop*>(data)->changed = true; }};
        finn_desktop_v1_add_listener(desktop, &listener, this);
    }

    void perform(uint32_t op, int x = 0, int y = 0, int button = 0, int scroll = 0) {
        if (!desktop) connect();
        windows = {};
        if (op == FINN_DESKTOP_V1_OPERATION_CHECK) layout.clear();
        replied = false;
        image = {};
        finn_desktop_v1_perform(desktop, op, x, y, button, scroll);
        if (wl_display_roundtrip(display) < 0 || !replied) {
            reset();
            throw Error("Display disconnected. Check state before retrying");
        }
        if (!error.isEmpty()) throw Error(error.toStdString());
    }

    Object events(int wait, int since) {
        QElapsedTimer clock;
        clock.start();
        if (!desktop) connect();
        if (finn_desktop_v1_get_version(desktop) < 2)
            throw Error("Desktop events require compositor protocol v2");
        if (since != 0 && (!previous || since != cursor)) throw Error("Invalid cursor. Start without since");
        for (;;) {
            changed = false;
            perform(FINN_DESKTOP_V1_OPERATION_WATCH);
            const Object next{{"width", size.width()}, {"height", size.height()},
                              {"desktop", workspace}, {"windows", windows}};
            Array changes;
            if (since == 0) {
                changes.append(Object{{"kind", "initial"}, {"state", next}});
            } else {
                QMap<int, Object> old;
                for (auto v : previous->value("windows").toArray())
                    old.insert(v.toObject()["id"].toInt(), v.toObject());
                for (auto v : windows) {
                    const auto window = v.toObject();
                    const auto before = old.take(window["id"].toInt());
                    if (window != before)
                        changes.append(Object{{"kind", before.isEmpty() ? "opened" : "updated"}, {"window", window}});
                }
                for (auto id : old.keys()) changes.append(Object{{"kind", "closed"}, {"id", id}});
                if (previous->value("desktop") != workspace || previous->value("width") != size.width() ||
                    previous->value("height") != size.height())
                    changes.append(Object{{"kind", "workspace"}, {"desktop", workspace},
                                          {"width", size.width()}, {"height", size.height()}});
            }
            const auto left = wait - clock.elapsed();
            if (!changes.isEmpty() || left <= 0) {
                if (!changes.isEmpty()) cursor = cursor == INT_MAX ? 1 : cursor + 1;
                previous = next;
                return {{"cursor", cursor}, {"events", changes}, {"timedOut", changes.isEmpty()}};
            }
            // Only a payload-free invalidation crosses the idle connection. Recheck
            // authorization even after a timeout, before returning any result.
            pollfd fd{wl_display_get_fd(display), POLLIN, 0};
            if (!changed && poll(&fd, 1, int(left)) < 0 && errno != EINTR) {
                reset();
                throw Error("Event wait failed");
            }
        }
    }

    Array screenshot(int width) {
        perform(FINN_DESKTOP_V1_OPERATION_CAPTURE);
        if (image.isNull()) throw Error("Missing frame");
        if (image.width() > width) image = image.scaledToWidth(width, Qt::FastTransformation);
        QBuffer bytes;
        bytes.open(QIODevice::WriteOnly);
        if (!image.save(&bytes, "JPEG", 82)) throw Error("JPEG encoder unavailable");
        Object info{{"width", size.width()},
                    {"height", size.height()},
                    {"imageWidth", image.width()},
                    {"imageHeight", image.height()}};
        image = {};
        return {text(compact(info)), Object{{"type", "image"},
                                            {"mimeType", "image/jpeg"},
                                            {"data", QString::fromLatin1(bytes.data().toBase64())}}};
    }
};

Object schema(Object properties, Array required = {}) {
    return {{"type", "object"},
            {"properties", properties},
            {"required", required},
            {"additionalProperties", false}};
}

Object number(int low, int high) { return {{"type", "integer"}, {"minimum", low}, {"maximum", high}}; }

Object tool(QString name, QString description, Object input, bool readOnly = true) {
    return {{"name", name},
            {"description", description},
            {"inputSchema", input},
            {"annotations", Object{{"readOnlyHint", readOnly}}}};
}

const Object widthSchema = number(320, 8192);
const Object coordinate = number(0, 32767);
const Object stringSchema{{"type", "string"}, {"minLength", 1}, {"maxLength", 512}};
const Object actions{{"pointer", schema({{"x", coordinate},
                                         {"y", coordinate},
                                         {"button", Object{{"enum", Array{"left", "right", "middle"}}}},
                                         {"scroll", number(-50, 50)}},
                                        {"x", "y"})},
                     {"focus", schema({{"id", number(1, INT_MAX)}}, {"id"})},
                     {"key", schema({{"chord", stringSchema}}, {"chord"})},
                     {"type", schema({{"text", stringSchema}}, {"text"})},
                     {"wait", schema({{"ms", number(1, 2000)}}, {"ms"})}};

// --- FinnOS Terminal configuration (same file format as the Rust finn-mcp) ---

[[noreturn]] void fail(const QString& reason) { throw Error(reason.toStdString()); }

QString terminalConfPath() {
    QString home = qEnvironmentVariable("XDG_CONFIG_HOME");
    if (home.trimmed().isEmpty()) {
        const QString user = qEnvironmentVariable("HOME");
        home = user.trimmed().isEmpty() ? QStringLiteral("/tmp/.config")
                                        : QDir(user).filePath(".config");
    }
    return QDir(home).filePath("finn/finn-terminal.conf");
}

QString stripConfComment(const QString& value) {
    bool previousSpace = false;
    for (int i = 0; i < value.size(); ++i) {
        const QChar ch = value.at(i);
        if ((ch == '#' || ch == ';') && i > 0 && previousSpace) return value.left(i).trimmed();
        previousSpace = ch.isSpace();
    }
    return value.trimmed();
}

QString trimQuote(QString value, QChar quote) {
    while (value.startsWith(quote)) value.remove(0, 1);
    while (value.endsWith(quote)) value.chop(1);
    return value;
}

bool isControl(QChar ch) { return ch.category() == QChar::Other_Control; }

QJsonValue scalarValue(const QString& raw) {
    const QString lower = raw.toLower();
    if (lower == "true") return true;
    if (lower == "false") return false;
    bool ok = false;
    const qlonglong integer = raw.toLongLong(&ok);
    if (ok) return static_cast<double>(integer);
    const double number = raw.toDouble(&ok);
    if (ok && std::isfinite(number)) return number;
    return raw;
}

Object parseConfValues(const QString& text) {
    Object values;
    for (const QString& raw : text.split('\n')) {
        const QString line = raw.trimmed();
        if (line.isEmpty() || line.startsWith('#') || line.startsWith(';') || line.startsWith('[')) continue;
        const int separator = line.indexOf('=');
        if (separator < 0) continue;
        QString value = stripConfComment(line.mid(separator + 1).trimmed()).trimmed();
        value = trimQuote(trimQuote(value, '"'), '\'');
        values.insert(line.left(separator).trimmed(), scalarValue(value));
    }
    return values;
}

std::optional<bool> boolValue(const QJsonValue& value) {
    if (value.isBool()) return value.toBool();
    if (value.isString()) {
        const QString text = value.toString().toLower();
        if (text == "true" || text == "1" || text == "yes" || text == "on") return true;
        if (text == "false" || text == "0" || text == "no" || text == "off") return false;
    }
    return std::nullopt;
}

std::optional<qlonglong> intValue(const QJsonValue& value) {
    if (value.isDouble()) {
        const double number = value.toDouble();
        if (std::isfinite(number) && std::floor(number) == number) return qlonglong(number);
        return std::nullopt;
    }
    if (value.isString()) {
        bool ok = false;
        const qlonglong number = value.toString().trimmed().toLongLong(&ok);
        if (ok) return number;
    }
    return std::nullopt;
}

std::optional<double> numberValue(const QJsonValue& value) {
    if (value.isDouble()) return value.toDouble();
    if (value.isString()) {
        bool ok = false;
        const double number = value.toString().trimmed().toDouble(&ok);
        if (ok) return number;
    }
    return std::nullopt;
}

bool validHex(const QString& text) {
    if (text.size() != 7 || !text.startsWith('#')) return false;
    for (const QChar ch : text.mid(1))
        if (!ch.isDigit() && !(ch.toLower() >= 'a' && ch.toLower() <= 'f')) return false;
    return true;
}

QString bounded(const QJsonValue& value, const QString& key, double low, double high, int digits) {
    const auto number = numberValue(value);
    if (!number || !std::isfinite(*number) || *number < low || *number > high)
        fail("'" + key + "' must be between " + QString::number(low) + " and " + QString::number(high));
    return QString::number(*number, 'f', digits);
}

QString validateTerminalChange(const QString& key, const QJsonValue& value) {
    static const QStringList boolKeys{
        "cursorBlink", "copyOnSelect", "pasteGuard", "smartPredictions", "blurBackground",
        "tabShowIcons", "showStatusBar", "statusCpu", "statusRam", "statusDisk", "statusGpu",
        "statusClock", "statusLoad", "statusCmd", "closeConfirm", "fetchBanner", "fetchExtended",
        "hackerRain", "hackerScanlines", "hackerVignette", "hackerWanderband", "hackerGlitch",
        "hackerCursorGlow", "searchCaseSensitive", "broadcast", "showScrollbar",
        "fetchSysinfoAlways", "contrastGuard", "rainAllThemes", "effectsAllThemes", "customTheme"};
    static const QStringList icons{
        "terminal", "code", "rocket", "server", "database", "globe", "folder", "git-branch",
        "package", "settings", "star", "sparkles", "shield", "cloud", "cpu", "activity",
        "wrench", "play", "layers", "zap", "bookmark", "search", "key-round", "file-text", "none"};
    if (boolKeys.contains(key)) {
        const auto flag = boolValue(value);
        if (!flag) fail("'" + key + "' expects true or false");
        return *flag ? "true" : "false";
    }
    const auto integer = [&](long long low, long long high) {
        const auto number = intValue(value);
        if (!number) fail("'" + key + "' expects an integer");
        if (*number < low || *number > high)
            fail("'" + key + "' must be between " + QString::number(low) + " and " + QString::number(high));
        return QString::number(*number);
    };
    const auto choice = [&](const QStringList& allowed, const QString& expected) {
        const QString text = value.isString() ? value.toString().toLower() : QString();
        if (!allowed.contains(text)) fail("'" + key + "' must be " + expected);
        return text;
    };
    if (key == "colorScheme") return integer(0, 255);
    if (key == "fontSize") return integer(10, 28);
    if (key == "scrollbackLimit") return integer(500, 50000);
    if (key == "fetchRain") return integer(0, 2);
    if (key == "rainDensity") return integer(1, 12);
    if (key == "glitchInterval") return integer(5, 200);
    if (key == "fontFamily") {
        const QString text = value.isString() ? value.toString().trimmed() : QString();
        if (text.isEmpty() || text.size() > 80 || text.contains('"') || text.contains('\'') ||
            std::any_of(text.begin(), text.end(), isControl))
            fail("'fontFamily' must be a non-empty font name without quotes or control characters");
        return text;
    }
    if (key == "background") return choice({"blurred", "black"}, "'blurred' or 'black'");
    if (key == "tabPosition") return choice({"horizontal", "vertical"}, "'horizontal' or 'vertical'");
    if (key == "cursorStyle") return choice({"block", "underline", "bar"}, "block, underline or bar");
    if (key == "tabIcon") {
        const QString text = value.isString() ? value.toString().toLower() : QString();
        if (!icons.contains(text)) fail("Unknown tab icon '" + text + "'");
        return text;
    }
    if (key == "rainFont") {
        if (!value.isString()) fail("'rainFont' expects a string");
        const QString text = value.toString().trimmed();
        if (text.size() > 80 || text.contains('\n') || std::any_of(text.begin(), text.end(), isControl))
            fail("'rainFont' expects a string");
        return text;
    }
    if (key == "rainGlyphs") {
        if (!value.isString()) fail("'rainGlyphs' expects a string");
        const QString text = value.toString();
        if (text.size() > 256 || text.contains('\n') || text.contains('\r') || text.contains(QChar::Null))
            fail("'rainGlyphs' expects a string");
        return text;
    }
    static const QStringList hexKeys{"cursorColor", "selectionColor", "rainColor", "rainHeadColor",
                                      "customBg", "customPanel", "customLine", "customInk", "customDim",
                                      "customAccent"};
    if (hexKeys.contains(key)) {
        if (!value.isString()) fail("'" + key + "' must be #rrggbb or empty");
        const QString text = value.toString().trimmed();
        if (!text.isEmpty() && !validHex(text)) fail("'" + key + "' must be #rrggbb or empty");
        return text;
    }
    static const QStringList paletteKeys{"customNormal", "customBright", "customPalette", "customSwatch"};
    if (paletteKeys.contains(key)) {
        if (!value.isString()) fail("'" + key + "' expects comma-separated #rrggbb colours");
        const QString text = value.toString().trimmed();
        if (text.isEmpty()) return text;
        const QStringList parts = text.split(',');
        const int expected = key == "customSwatch" ? 4 : 8;
        bool valid = parts.size() == expected;
        QStringList clean;
        for (const QString& part : parts) {
            valid = valid && validHex(part.trimmed());
            clean.append(part.trimmed());
        }
        if (!valid)
            fail("'" + key + "' must contain " + QString::number(expected) + " comma-separated #rrggbb colours");
        return clean.join(',');
    }
    if (key == "transparency") {
        QString text = bounded(value, key, 0.0, 100.0, 1);
        while (text.endsWith('0')) text.chop(1);
        if (text.endsWith('.')) text.chop(1);
        return text;
    }
    struct Range {
        const char* key;
        double low, high;
        int digits;
    };
    static const Range ranges[] = {
        {"paddingX", 0.0, 80.0, 0}, {"lineHeight", 1.0, 2.4, 2}, {"dimOpacity", 0.2, 1.0, 2},
        {"cursorOpacity", 0.1, 1.0, 2}, {"selectionOpacity", 0.05, 1.0, 2},
        {"scrollSpeed", 0.2, 4.0, 2}, {"splitRatio", 0.15, 0.85, 2},
        {"rainFontSize", 6.0, 32.0, 1}, {"rainSpeed", 0.1, 6.0, 2}, {"rainOpacity", 0.05, 1.0, 2},
        {"scanlineSpacing", 2.0, 24.0, 1}, {"scanlineOpacity", 0.0, 0.4, 3},
        {"vignetteStrength", 0.0, 1.0, 2}, {"wanderbandSpeed", 0.1, 4.0, 2},
        {"wanderbandOpacity", 0.0, 0.35, 3}, {"cursorGlowRadius", 4.0, 60.0, 1},
        {"cursorGlowOpacity", 0.0, 1.0, 2}};
    for (const auto& range : ranges)
        if (key == range.key) return bounded(value, key, range.low, range.high, range.digits);
    fail("Unknown terminal config key '" + key + "'");
}

QString updateConfText(const QString& existing, const QMap<QString, QString>& changes) {
    QStringList lines;
    if (existing.trimmed().isEmpty()) {
        lines = {"# FinnOS Terminal configuration",
                 "# Updated by finn-mcp. Comments and unknown keys are preserved.", ""};
    } else {
        lines = existing.split('\n');
        if (!lines.isEmpty() && lines.last().isEmpty()) lines.removeLast();
    }
    for (auto it = changes.begin(); it != changes.end(); ++it) {
        bool replaced = false;
        for (auto& line : lines) {
            const QString trimmed = line.trimmed();
            if (trimmed.isEmpty() || trimmed.startsWith('#') || trimmed.startsWith(';') || trimmed.startsWith('['))
                continue;
            const int separator = trimmed.indexOf('=');
            if (separator < 0 || trimmed.left(separator).trimmed() != it.key()) continue;
            int indent = 0;
            while (indent < line.size() && line.at(indent).isSpace()) ++indent;
            line = line.left(indent) + it.key() + '=' + it.value();
            replaced = true;
            break;
        }
        if (!replaced) {
            if (!lines.isEmpty() && !lines.last().trimmed().isEmpty()) lines.append(QString());
            lines.append(it.key() + '=' + it.value());
        }
    }
    QString text = lines.join('\n');
    if (!text.endsWith('\n')) text += '\n';
    return text;
}

Object terminalConfigRead() {
    const QString path = terminalConfPath();
    QFile file(path);
    const bool exists = file.exists();
    QString text;
    if (exists && file.open(QIODevice::ReadOnly)) text = QString::fromUtf8(file.readAll());
    return Object{{"path", path}, {"exists", exists}, {"config", parseConfValues(text)}, {"text", text}};
}

Object terminalConfigUpdate(const Object& changes) {
    if (changes.isEmpty()) fail("Missing changes object");
    QMap<QString, QString> normalized;
    for (auto it = changes.begin(); it != changes.end(); ++it)
        normalized.insert(it.key(), validateTerminalChange(it.key(), it.value()));
    const QString path = terminalConfPath();
    if (!QDir().mkpath(QFileInfo(path).absolutePath())) fail("Cannot create config directory");
    QString existing;
    QFile file(path);
    if (file.exists()) {
        if (!file.open(QIODevice::ReadOnly)) fail("Cannot read config");
        existing = QString::fromUtf8(file.readAll());
        file.close();
    }
    const QString updated = updateConfText(existing, normalized);
    const QByteArray bytes = updated.toUtf8();
    QSaveFile output(path);
    if (!output.open(QIODevice::WriteOnly) || output.write(bytes) != bytes.size() || !output.commit())
        fail("Cannot write config");
    Object applied;
    for (auto it = normalized.begin(); it != normalized.end(); ++it) applied.insert(it.key(), it.value());
    return Object{{"path", path},
                  {"updated", applied},
                  {"config", parseConfValues(updated)},
                  {"note", "The running FinnOS Terminal reloads this file automatically."}};
}

Array tools() {
    Array choices;
    for (auto it = actions.begin(); it != actions.end(); ++it) {
        auto spec = it.value().toObject();
        auto props = spec["properties"].toObject();
        props["action"] = Object{{"const", it.key()}};
        auto required = spec["required"].toArray();
        required.append("action");
        choices.append(schema(props, required));
    }
    Object steps{{"type", "array"}, {"minItems", 1}, {"maxItems", 64}, {"items", Object{{"oneOf", choices}}}};
    return {
        tool("desktop_events", "First call returns window state. Pass its cursor as since to wait for compact window and workspace changes on this connection. No pixels.",
             schema({{"since", number(1, INT_MAX)}, {"timeoutMs", number(0, 5000)}})),
        tool("system_snapshot", "Text-only workspace, window state, installed applications and available actions.",
             schema({})),
        tool("desktop_state", "Output dimensions and non-fullscreen windows with focus and bounds.",
             schema({})),
        tool("screenshot",
             "JPEG, maxWidth defaults to 1280. Scale image coordinates to output width and height before "
             "acting.",
             schema({{"maxWidth", widthSchema}})),
        tool("list_apps", "List installed app IDs and names.", schema({})),
        tool("launch_app", "Launch an installed app by ID. Startup is asynchronous.",
             schema({{"id", stringSchema}}, {"id"}), false),
        tool(
            "desktop_actions",
            "Run ordered actions using output coordinates. Pointer moves, optionally clicks or scrolls (+ up "
            "before system preferences). Key examples Ctrl+A, Enter, Left, F5. Type uses the desktop "
            "layout for direct characters, tab and newline. Wait up to 5000 ms total. Set screenshot true "
            "to see the result.",
            schema({{"steps", steps}, {"screenshot", Object{{"type", "boolean"}}}, {"maxWidth", widthSchema}},
                   {"steps"}),
            false),
        tool("terminal_config_read",
             "Read the user's FinnOS Terminal config (~/.config/finn/finn-terminal.conf): path, typed config "
             "values and raw commented text.",
             schema({})),
        tool("terminal_config_update",
             "Update keys in ~/.config/finn/finn-terminal.conf in place, preserving comments. The running FinnOS "
             "Terminal reloads automatically.",
             schema({{"changes", Object{{"type", "object"}, {"minProperties", 1}, {"additionalProperties", true}}}},
                    {"changes"}),
             false)};
}

// Validate the entire batch before delivering any input.
void validate(const QJsonValue& value, const Object& spec) {
    if (spec.contains("enum") && spec["enum"].toArray().contains(value)) return;
    const auto type = spec["type"].toString();
    if (type == "object" && value.isObject()) {
        auto obj = value.toObject();
        const auto props = spec["properties"].toObject();
        if (spec.contains("minProperties") && obj.size() < spec["minProperties"].toInt())
            throw Error("Invalid argument type, value or range");
        if (props.isEmpty() && spec["additionalProperties"].toBool()) return;
        for (const auto& k : spec["required"].toArray())
            if (!obj.contains(k.toString())) throw Error("Missing " + k.toString().toStdString());
        for (auto it = obj.begin(); it != obj.end(); ++it) {
            if (!props.contains(it.key())) throw Error("Unexpected argument " + it.key().toStdString());
            validate(it.value(), props[it.key()].toObject());
        }
        return;
    }
    if (type == "array" && value.isArray()) {
        auto items = value.toArray();
        if (items.isEmpty() || items.size() > spec["maxItems"].toInt()) throw Error("Invalid batch size");
        for (auto item : items) {
            const auto action = item.toObject()["action"].toString();
            if (!actions.contains(action)) throw Error("Unknown action");
            auto fields = item.toObject();
            fields.remove("action");
            validate(fields, actions[action].toObject());
        }
        return;
    }
    if (type == "integer" && value.toInt(INT_MIN) >= spec["minimum"].toInt() &&
        value.toInt() <= spec["maximum"].toInt())
        return;
    if (type == "boolean" && value.isBool()) return;
    if (type == "string" && !value.toString().isEmpty() &&
        value.toString().size() <= spec["maxLength"].toInt())
        return;
    throw Error("Invalid argument type, value or range");
}

struct Step {
    int op, x, y = 0, button = 0, scroll = 0;
};

constexpr int characterOp = -2;

Step character(QChar c, int mods = 0) {
    if ((!c.isPrint() && c != '\n' && c != '\t') || c.isSurrogate())
        throw Error("Unsupported character");
    return {characterOp, c.unicode(), mods};
}

Step chord(const QString& name) {
    auto keys = name.toLower().split('+');
    const auto key = keys.takeLast();
    int mods = 0;
    for (const auto& mod : keys) {
        if (mod == "shift")
            mods |= 1;
        else if (mod == "ctrl")
            mods |= 2;
        else if (mod == "alt")
            mods |= 4;
        else if (mod == "meta")
            mods |= 8;
        else
            throw Error("Unknown modifier");
    }
    if (key.size() == 1) return character(key[0], mods);
    static const QHash<QString, int> codes{
        {"escape", 1}, {"esc", 1},        {"backspace", 14}, {"tab", 15},     {"enter", 28},  {"space", 57},
        {"home", 102}, {"up", 103},       {"pageup", 104},   {"left", 105},   {"right", 106}, {"end", 107},
        {"down", 108}, {"pagedown", 109}, {"insert", 110},   {"delete", 111}, {"f1", 59},     {"f2", 60},
        {"f3", 61},    {"f4", 62},        {"f5", 63},        {"f6", 64},      {"f7", 65},     {"f8", 66},
        {"f9", 67},    {"f10", 68},       {"f11", 87},       {"f12", 88}};
    if (!codes.contains(key)) throw Error("Unknown key");
    return {FINN_DESKTOP_V1_OPERATION_KEY, codes[key], mods};
}

QList<Step> plan(const Array& steps) {
    QList<Step> result;
    int wait = 0;
    for (auto item : steps) {
        const auto step = item.toObject();
        auto action = step["action"].toString();
        if (action == "pointer") {
            int x = step["x"].toInt(), y = step["y"].toInt();
            const auto button = step["button"].toString();
            result.append({FINN_DESKTOP_V1_OPERATION_POINTER, x, y,
                           button.isEmpty()    ? 0
                           : button == "left"  ? 1
                           : button == "right" ? 2
                                               : 4,
                           step["scroll"].toInt()});
        } else if (action == "key")
            result.append(chord(step["chord"].toString()));
        else if (action == "type") {
            for (auto c : step["text"].toString()) result.append(character(c));
        } else if (action == "focus")
            result.append({FINN_DESKTOP_V1_OPERATION_FOCUS, step["id"].toInt()});
        else if (action == "wait") {
            wait += step["ms"].toInt();
            result.append({-1, step["ms"].toInt()});
        }
        if (wait > 5000 || result.size() > 1024) throw Error("Batch exceeds 5 seconds wait or 1024 actions");
    }
    return result;
}

Array call(Desktop& desktop, QString name, Object args) {
    if (name == "terminal_config_read") return {text(compact(terminalConfigRead()))};
    if (name == "terminal_config_update")
        return {text(compact(terminalConfigUpdate(args["changes"].toObject())))};
    int width = args["maxWidth"].toInt(1280);
    if (name == "screenshot") return desktop.screenshot(width);
    if (name == "desktop_events")
        return {text(compact(desktop.events(args["timeoutMs"].toInt(1000), args["since"].toInt())))};
    if (name == "desktop_state") {
        desktop.perform(FINN_DESKTOP_V1_OPERATION_STATE);
        return {text(compact(Object{{"width", desktop.size.width()},
                                    {"height", desktop.size.height()},
                                    {"desktop", desktop.workspace},
                                    {"windows", desktop.windows}}))};
    }
    if (name == "desktop_actions") {
        auto batch = plan(args["steps"].toArray());
        desktop.perform(FINN_DESKTOP_V1_OPERATION_CHECK);
        for (auto& step : batch) {
            if (step.op == characterOp) {
                desktop.keymap.load(desktop.layout, desktop.variant);
                auto stroke = desktop.keymap.lookup(step.x);
                step = {FINN_DESKTOP_V1_OPERATION_KEY, stroke.code, step.y | stroke.mask};
            }
            if (step.op == FINN_DESKTOP_V1_OPERATION_POINTER &&
                (step.x >= desktop.size.width() || step.y >= desktop.size.height()))
                throw Error("Pointer outside output");
        }
        int completed = 0;
        try {
            for (const auto& step : batch) {
                // Qt clients may defer pointer delivery until the next frame
                // while processing keyboard events immediately.
                if (completed && batch[completed - 1].button && step.op != -1)
                    QThread::msleep(25);
                if (step.op == -1)
                    QThread::msleep(step.x);
                else
                    desktop.perform(step.op, step.x, step.y, step.button, step.scroll);
                ++completed;
            }
            if (args["screenshot"].toBool()) {
                // Receipt by the compositor precedes the app's next commit.
                if (batch.last().op != -1) QThread::msleep(50);
                return desktop.screenshot(width);
            }
        } catch (const Error& e) {
            throw Error(std::to_string(completed) + " actions (including individual characters) completed. " +
                        e.what());
        }
        return {text("Actions delivered")};
    }
    const auto id = args["id"].toString();
    for (auto c : id)
        if (c.unicode() < 32) throw Error("Invalid app ID");
    desktop.perform(FINN_DESKTOP_V1_OPERATION_CHECK);
    finn::SessionClient session;
    std::string error;
    if (!session.connect(&error)) throw Error(error);
    if (name == "launch_app") {
        if (!session.launch(id.toStdString(), &error)) throw Error(error);
        return {text("Launch accepted")};
    }
    std::vector<finn::SessionApp> apps;
    if (!session.list(&apps, &error)) throw Error(error);
    Array result;
    for (const auto& app : apps)
        if (app.installed)
            result.append(
                Object{{"id", QString::fromStdString(app.id)}, {"name", QString::fromStdString(app.name)}});
    if (name == "system_snapshot") {
        // Recheck the session after reading the catalogue. Never request a frame.
        desktop.perform(FINN_DESKTOP_V1_OPERATION_STATE);
        return {text(compact(Object{{"desktop", desktop.workspace},
                                    {"width", desktop.size.width()}, {"height", desktop.size.height()},
                                    {"windows", desktop.windows}, {"apps", result},
                                    {"actions", Array{"focus", "launch_app"}}}))};
    }
    return {text(compact(result))};
}

struct Server {
    Desktop desktop;
    bool initialized = false;
    const Array catalogue = tools();

    Object respond(const Object& request) {
        auto method = request["method"].toString();
        auto params = request["params"].toObject();
        auto id = request["id"];
        auto fail = [&](int code, QString message) -> Object {
            return {{"jsonrpc", "2.0"},
                    {"id", id.isUndefined() ? QJsonValue::Null : id},
                    {"error", Object{{"code", code}, {"message", message}}}};
        };
        if (request["jsonrpc"] != "2.0" || method.isEmpty() ||
            !(id.isUndefined() || id.isString() || id.isDouble()))
            return fail(-32600, "Invalid request");
        if (id.isUndefined()) return {};
        if (request.contains("params") && !request["params"].isObject())
            return fail(-32602, "Expected named parameters");
        Object result;
        if (method == "initialize") {
            if (!params["protocolVersion"].isString()) return fail(-32602, "Missing protocolVersion");
            const QStringList versions{"2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"};
            auto v = params["protocolVersion"].toString();
            result = {{"protocolVersion", versions.contains(v) ? v : versions.first()},
                      {"serverInfo", Object{{"name", "finn-mcp"}, {"version", "1.0.0"}}},
                      {"capabilities", Object{{"tools", Object{}}}}};
            initialized = true;
        } else if (method == "ping") {
            result = {};
        } else if (!initialized)
            return fail(-32002, "Initialize first");
        else if (method == "tools/list")
            result = {{"tools", catalogue}};
        else if (method == "tools/call") {
            auto name = params["name"].toString();
            Object input;
            for (auto t : catalogue)
                if (t.toObject()["name"] == name) input = t.toObject()["inputSchema"].toObject();
            if (input.isEmpty()) return fail(-32602, "Unknown tool");
            QJsonValue args = params.contains("arguments") ? params["arguments"] : QJsonValue(Object{});
            try {
                validate(args, input);
                const auto content = call(desktop, name, args.toObject());
                result = {{"content", content}};
                if (name == "desktop_events")
                    result["structuredContent"] = QJsonDocument::fromJson(content.first().toObject()["text"].toString().toUtf8()).object();
            } catch (const Error& e) {
                result = {{"isError", true}, {"content", Array{text(QString::fromUtf8(e.what()))}}};
            }
        } else
            return fail(-32601, "Method not found");
        return {{"jsonrpc", "2.0"}, {"id", id}, {"result", result}};
    }
};
}  // namespace

int main(int argc, char** argv) {
    QCoreApplication app(argc, argv);
    if (qEnvironmentVariableIsEmpty("XDG_RUNTIME_DIR"))
        qputenv("XDG_RUNTIME_DIR", "/run/user/" + QByteArray::number(getuid()));
    QFile in, out;
    if (!in.open(stdin, QIODevice::ReadOnly)) return 1;
    if (!out.open(stdout, QIODevice::WriteOnly)) return 1;
    Server server;
    while (true) {
        auto line = in.readLine(262144);
        if (line.isEmpty()) break;
        if (!line.endsWith('\n') && line.size() >= 262143) return 1;
        auto doc = QJsonDocument::fromJson(line);
        auto reply = doc.isNull() ? Object{{"jsonrpc", "2.0"},
                                           {"id", QJsonValue::Null},
                                           {"error", Object{{"code", -32700}, {"message", "Parse error"}}}}
                                  : server.respond(doc.object());
        if (!reply.isEmpty()) {
            out.write(QJsonDocument(reply).toJson(QJsonDocument::Compact) + '\n');
            out.flush();
        }
    }
}
