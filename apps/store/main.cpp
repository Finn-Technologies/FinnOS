// finn-store: macOS App Store-inspired Native Qt 6 / FinnUI Software Center.
// Supports --install <path> for seamless cross-OS package sideloading,
// --tab <discover|native|flatpak|android|windows|updates>, and --screenshot <png>.
// Local Windows installers (.exe/.msi) are the one exception: they open
// directly in finn-win / Wine and never load the Store UI (see below).

#include "store_controller.hpp"
#include "ui/qml/finn_qml_app.hpp"

#include <QFileInfo>
#include <QImage>
#include <QProcess>
#include <QQuickWindow>
#include <QStandardPaths>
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

    // A local .exe/.msi passed to --install opens directly in its own
    // Windows installer (finn-win / Wine, interactive) and this process
    // exits without ever loading the Store UI. Legacy callers that still
    // hand Windows files to finn-store therefore behave exactly like
    // double-clicking the file in Files.
    if (!install_path.isEmpty()) {
        const QString lower = install_path.toLower();
        const bool is_msi = lower.endsWith(QStringLiteral(".msi"));
        if (is_msi || lower.endsWith(QStringLiteral(".exe"))) {
            const QString abs = QFileInfo(install_path).absoluteFilePath();
            QString win_bin = QStandardPaths::findExecutable(QStringLiteral("finn-win"));
            if (win_bin.isEmpty()) win_bin = QStringLiteral("/usr/local/bin/finn-win");
            if (QProcess::startDetached(win_bin, {abs})) return 0;
            const QString wine_bin = QStandardPaths::findExecutable(QStringLiteral("wine"));
            if (!wine_bin.isEmpty()) {
                const QStringList args = is_msi
                    ? QStringList{QStringLiteral("msiexec"), QStringLiteral("/i"), abs}
                    : QStringList{abs};
                if (QProcess::startDetached(wine_bin, args)) return 0;
            }
            std::fprintf(stderr,
                         "finn-store: Windows installer runtime (finn-win / Wine) "
                         "not available for %s\n",
                         qPrintable(abs));
            return 1;
        }
    }

    finn::ui::qml::FinnQmlApp app(argc, argv,
                                  QStringLiteral("finn-store"),
                                  QStringLiteral("Store"),
                                  QStringLiteral("2.0.0"));

    auto* ctrl = new finn::apps::StoreController(&app.engine());
    if (!initial_tab.isEmpty()) ctrl->setActiveTab(initial_tab);
    if (!initial_search.isEmpty()) ctrl->setSearchQuery(initial_search);
    if (!install_path.isEmpty()) ctrl->inspectLocalPackage(install_path);
    QObject::connect(&app.engine(), &QQmlEngine::uiLanguageChanged,
                     ctrl, &finn::apps::StoreController::refreshLanguage);
    app.setContextProperty(QStringLiteral("StoreCtrl"), ctrl);

    if (!app.load(QUrl(QStringLiteral("qrc:/qt/qml/FinnStore/StoreApp.qml")))) {
        std::fprintf(stderr, "finn-store: failed to load StoreApp.qml\n");
        return 1;
    }

    return app.exec();
}
