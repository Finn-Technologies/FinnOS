// finn-store: macOS App Store-inspired Native Qt 6 / FinnUI Software Center.
// Supports --install <path> for seamless cross-OS package sideloading,
// --tab <discover|native|flatpak|android|windows|updates>, and --screenshot <png>.
// A local Windows installer (.exe/.msi) opens a standalone suggestion dialog:
// native/alternative/finn/web/skip, plus "Run Windows version anyway".

#include "store_controller.hpp"
#include "ui/qml/finn_qml_app.hpp"

#include <QImage>
#include <QQuickWindow>
#include <QTimer>
#include <QUrl>

#include <cstdio>
#include <cstring>

int main(int argc, char** argv) {
    QString install_path;
    QString initial_tab;
    QString initial_search;

    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--version") == 0) {
            std::puts("finn-store 2.0.0");
            return 0;
        }
        if (std::strcmp(argv[i], "--install") == 0 && i + 1 < argc) {
            install_path = QString::fromLocal8Bit(argv[++i]);
        } else if (std::strcmp(argv[i], "--tab") == 0 && i + 1 < argc) {
            initial_tab = QString::fromLocal8Bit(argv[++i]);
        } else if (std::strcmp(argv[i], "--search") == 0 && i + 1 < argc) {
            initial_search = QString::fromLocal8Bit(argv[++i]);
        }
    }

    finn::ui::qml::FinnQmlApp app(argc, argv,
                                  QStringLiteral("finn-store"),
                                  QStringLiteral("Store"),
                                  QStringLiteral("2.0.0"));

    auto* ctrl = new finn::apps::StoreController(&app.engine());
    if (!initial_tab.isEmpty()) ctrl->setActiveTab(initial_tab);
    if (!initial_search.isEmpty()) ctrl->setSearchQuery(initial_search);

    QString qml_path = QStringLiteral("qrc:/qt/qml/FinnStore/StoreApp.qml");
    if (!install_path.isEmpty()) {
        const QString lower = install_path.toLower();
        if (lower.endsWith(QStringLiteral(".exe")) || lower.endsWith(QStringLiteral(".msi"))) {
            // A known installer gets a standalone centred dialog. An unknown
            // one was already handed to finn-win/Wine, so nothing is shown.
            const int suggestion = ctrl->showWindowsInstaller(install_path);
            if (suggestion < 0) {
                std::fprintf(stderr,
                             "finn-store: no Windows runtime (finn-win / Wine) for %s\n",
                             qPrintable(install_path));
                return 1;
            }
            if (suggestion == 0) return 0;
            qml_path = QStringLiteral("qrc:/qt/qml/FinnStore/WindowsInstaller.qml");
        } else {
            ctrl->inspectLocalPackage(install_path);
        }
    }

    QObject::connect(&app.engine(), &QQmlEngine::uiLanguageChanged,
                     ctrl, &finn::apps::StoreController::refreshLanguage);
    app.setContextProperty(QStringLiteral("StoreCtrl"), ctrl);

    if (!app.load(QUrl(qml_path))) {
        std::fprintf(stderr, "finn-store: failed to load %s\n", qPrintable(qml_path));
        return 1;
    }

    return app.exec();
}
