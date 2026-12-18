// finn-flourish: Zen-inspired Chromium web browser built with Qt 6 WebEngineQuick + FinnUI.

#include "flourish_controller.hpp"
#include "ui/qml/finn_qml_app.hpp"
#include "printing/print_controller.hpp"

#include <QString>
#include <QUrl>
#include <QtWebEngineQuick/qtwebenginequickglobal.h>
#include <cstdio>
#include <cstring>

int main(int argc, char** argv) {
    QString initial_url;
    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--version") == 0) {
            std::puts("finn-flourish 1.0.0");
            return 0;
        }
        if (std::strcmp(argv[i], "--screenshot") == 0 ||
            std::strcmp(argv[i], "--screenshot-delay") == 0 ||
            std::strcmp(argv[i], "--width") == 0 || std::strcmp(argv[i], "--height") == 0 ||
            std::strcmp(argv[i], "--form-factor") == 0 || std::strcmp(argv[i], "-f") == 0 ||
            std::strcmp(argv[i], "--open") == 0) {
            ++i;
            continue;
        }
        if (argv[i][0] != '-' && initial_url.isEmpty()) {
            initial_url = QString::fromLocal8Bit(argv[i]);
        }
    }

    // Smooth scrolling + reliable software compositing on software-rendered VMs
    if (!qEnvironmentVariableIsSet("QTWEBENGINE_CHROMIUM_FLAGS")) {
        if (qEnvironmentVariable("QT_QUICK_BACKEND")
                .compare(QStringLiteral("software"), Qt::CaseInsensitive) == 0) {
            qputenv("QTWEBENGINE_CHROMIUM_FLAGS",
                    "--enable-smooth-scrolling --disable-gpu --disable-gpu-compositing --disable-dev-shm-usage "
                    "--disable-accelerated-video-decode --disable-accelerated-video-encode");
        } else {
            qputenv("QTWEBENGINE_CHROMIUM_FLAGS",
                    "--enable-smooth-scrolling --enable-features=OverlayScrollbar");
        }
    }

    QtWebEngineQuick::initialize();

    finn::ui::qml::FinnQmlApp app(argc, argv,
                                  QStringLiteral("finn-flourish"),
                                  QStringLiteral("Flourish"),
                                  QStringLiteral("1.0.0"));

    auto* ctrl = new finn::apps::FlourishController(&app.engine());
    app.setContextProperty(QStringLiteral("FlourishInitialUrl"), initial_url);
    app.setContextProperty(QStringLiteral("FlourishCtrl"), ctrl);

    finn::printing::install(app.engine());
    if (!app.load(QUrl(QStringLiteral("qrc:/qt/qml/FinnFlourish/FlourishApp.qml")))) {
        std::fprintf(stderr, "finn-flourish: failed to load FlourishApp.qml\n");
        return 1;
    }

    return app.exec();
}
