// finn-comp entry point: FinnOS Qt 6 + Wayland Compositor.

#include "comp/server.hpp"
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
#include "comp/keyboard_lifetime.hpp"
#endif
#include "system/display_modes.hpp"
#include "ui/qml/finn_qml_app.hpp"

#include <QCursor>
#include <QScreen>
#include <QFile>
#include <QFileInfo>
#include <QFileSystemWatcher>
#include <QGuiApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QTemporaryFile>
#include <QQuickWindow>
#include <QString>
#include <QUrl>
#include <functional>
#include <cstdio>
#include <cstring>

int main(int argc, char** argv) {
    // Avoid the fallback QPA idle delay on software outputs. KMS still paces swaps.
    if (qEnvironmentVariableIsEmpty("QT_QPA_UPDATE_IDLE_TIME"))
        qputenv("QT_QPA_UPDATE_IDLE_TIME", "1");
    // Let explicit or persisted choices win. With no choice, bind EGLFS
    // to a connected Apple display controller, independent of card order.
    QTemporaryFile apple_config(QStringLiteral("/run/finn-apple-kms.XXXXXX"));
    if (qEnvironmentVariable("QT_QPA_PLATFORM") == QStringLiteral("eglfs") &&
        qEnvironmentVariableIsEmpty("QT_QPA_EGLFS_KMS_CONFIG") &&
        qEnvironmentVariableIsEmpty("QT_QPA_KMS_CONFIG") &&
        QFileInfo::exists(QString::fromLatin1(finn::kDeviceTreeCompatible)) &&
        !QFileInfo::exists(QString::fromLatin1(finn::kDisplayConfigPath))) {
        const auto display = finn::sys::probe_display_modes();
        if (display.apple_display && apple_config.open()) {
            const QJsonObject output{
                {"name", QString::fromStdString(finn::sys::qt_connector_name(display.connector))},
                {"primary", true}, {"mode", "preferred"}};
            const QJsonObject config{{"device", QString::fromStdString(display.device)},
                                     {"hwcursor", false}, {"outputs", QJsonArray{output}}};
            const auto json = QJsonDocument(config).toJson();
            if (apple_config.write(json) == json.size() && apple_config.flush()) {
                qputenv("QT_QPA_EGLFS_KMS_CONFIG", apple_config.fileName().toUtf8());
            }
        }
    }
    // Some EGLFS backends watch this file. A rejected live modeset can
    // resize Qt's screen while DRM still scans out the old framebuffer.
    // Keep the startup copy alive until the application shuts down.
    QTemporaryFile startup_config;
    QFile persisted(QString::fromLatin1(finn::kDisplayConfigPath));
    const auto connector = finn::sys::probe_display_modes().connector;
    const bool virtual_output = connector.starts_with("Virtual-") &&
        qEnvironmentVariable("QT_QPA_PLATFORM") == QStringLiteral("eglfs");
    std::function<void()> sync_virtual_mode;
    if (virtual_output && startup_config.open()) {
        // Qt watches the inode. Mirror atomic saves into one stable private file.
        auto sync_mode = [&persisted, &startup_config]() {
            if (!persisted.open(QIODevice::ReadOnly)) return;
            const auto bytes = persisted.readAll();
            persisted.close();
            if (!QJsonDocument::fromJson(bytes).isObject()) return;
            startup_config.seek(0);
            if (startup_config.readAll() == bytes) return;
            startup_config.seek(0);
            if (startup_config.write(bytes) == bytes.size()) {
                startup_config.resize(bytes.size());
                startup_config.flush();
            }
        };
        startup_config.write("{}");
        startup_config.flush();
        sync_mode();
        sync_virtual_mode = sync_mode;
        qputenv("QT_QPA_EGLFS_KMS_CONFIG", QFile::encodeName(startup_config.fileName()));
        qputenv("QT_QPA_EGLFS_ALWAYS_SET_MODE", "1");
        qputenv("QT_QPA_EGLFS_HOTPLUG_ENABLED", "1");
    } else if (persisted.exists()) {
        QByteArray path;
        if (persisted.open(QIODevice::ReadOnly)) {
            const auto contents = persisted.readAll();
            if (persisted.error() == QFileDevice::NoError && !contents.isEmpty() &&
                startup_config.open() && startup_config.write(contents) == contents.size() &&
                startup_config.flush()) {
                path = QFile::encodeName(startup_config.fileName());
            }
            persisted.close();
        }
        if (path.isEmpty()) {
            std::fputs("finn-comp: could not load saved display configuration\n", stderr);
        }
        for (const char* key : {"QT_QPA_EGLFS_KMS_CONFIG", "QT_QPA_KMS_CONFIG"}) {
            const auto override_path = qgetenv(key);
            if (!override_path.isEmpty() && override_path != finn::kDisplayConfigPath) continue;
            if (path.isEmpty()) qunsetenv(key);
            else qputenv(key, path);
        }
        if (!path.isEmpty() && qEnvironmentVariableIsEmpty("QT_QPA_EGLFS_ALWAYS_SET_MODE")) {
            qputenv("QT_QPA_EGLFS_ALWAYS_SET_MODE", "1");
        }
    }
    // Always disable Qt's built-in QPA cursor (both eglfs and linuxfb) so the
    // compositor-rendered Figma morphing pointer is the single cursor on screen.
    qputenv("QT_QPA_EGLFS_HIDECURSOR", "1");
    qputenv("QT_QPA_FB_HIDECURSOR", "1");
    bool preview_mode = false;
    QString socket_override;
    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--version") == 0) {
            std::puts("finn-comp 1.0.0 (Qt 6 Wayland)");
            return 0;
        }
        if (std::strcmp(argv[i], "--help") == 0) {
            std::puts("Usage: finn-comp [--socket <path>] [--preview] [--form-factor desktop|tablet|mobile|tv] [--screenshot <png>] [--version]");
            return 0;
        }
        if (std::strcmp(argv[i], "--preview") == 0) {
            preview_mode = true;
        } else if (std::strcmp(argv[i], "--socket") == 0 && i + 1 < argc) {
            socket_override = QString::fromLocal8Bit(argv[++i]);
        }
    }

#ifndef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    // On non-Wayland development hosts (macOS), run the compositor scene in preview mode.
    preview_mode = true;
#endif

    finn::ui::qml::FinnQmlApp app(argc, argv,
                                  QStringLiteral("finn-comp"),
                                  QStringLiteral("FinnOS Compositor"),
                                  QStringLiteral("1.0.0"));
    QFileSystemWatcher mode_watcher;
    if (sync_virtual_mode) {
        mode_watcher.addPath(QFileInfo(persisted).absolutePath());
        QObject::connect(&mode_watcher, &QFileSystemWatcher::directoryChanged, sync_virtual_mode);
        sync_virtual_mode();
    }
    QGuiApplication::setOverrideCursor(Qt::BlankCursor);

    auto* server = new finn::comp::CompositorServer(&app.engine());
    if (!server->start(&app.engine(), socket_override, preview_mode)) {
        std::fprintf(stderr, "finn-comp: failed to start compositor server\n");
        return 1;
    }

#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    if (auto* compositor = server->findChild<QWaylandQuickCompositor*>())
        finn::comp::watchKeyboardLifetime(compositor);
#endif

    const QUrl scene_url = preview_mode
        ? QUrl(QStringLiteral("qrc:/qt/qml/FinnComp/CompositorScene.qml"))
        : QUrl(QStringLiteral("qrc:/qt/qml/FinnComp/WaylandCompositorScene.qml"));
    if (!app.load(scene_url)) {
        std::fprintf(stderr, "finn-comp: failed to load compositor scene\n");
        return 1;
    }

    if (!app.engine().rootObjects().isEmpty()) {
        if (auto* win = qobject_cast<QQuickWindow*>(app.engine().rootObjects().first())) {
            if (sync_virtual_mode && win->screen()) {
                // GBM buffers retain their allocation size across a logical Qt resize.
                // Recreate only the native output surface, keeping Wayland clients alive.
                QObject::connect(win->screen(), &QScreen::geometryChanged, win,
                    [win](const QRect& geometry) {
                        if (!geometry.isValid()) return;
                        win->destroy();
                        win->resize(geometry.size());
                        win->showFullScreen();
                        win->requestUpdate();
                    }, Qt::QueuedConnection);
            }
            server->attachOutputWindow(win);
        }
    }

    return app.exec();
}
