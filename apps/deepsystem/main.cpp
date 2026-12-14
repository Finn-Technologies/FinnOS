// finn-deepsystem: Native Qt 6 / FinnUI Adaptive DeepSystem Workspace.

#include "agent.hpp"
#include "ui/qml/finn_qml_app.hpp"

#include <QApplication>
#include <QUrl>
#include <QFile>
#include <cstdio>
#include <cstring>

int main(int argc, char** argv) {
    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--version") == 0) {
            std::puts("finn-deepsystem 1.0.0");
            return 0;
        }
    }

    // FinnQmlApp constructs a QApplication (needed for QFileDialog in Agent::chooseModel),
    // registers FinnUI 1.0 / FinnTheme / fonts / icons, and configures adaptive launch options.
    finn::ui::qml::FinnQmlApp app(argc, argv,
                                  QStringLiteral("finn-deepsystem"),
                                  QStringLiteral("DeepSystem"),
                                  QStringLiteral("1.0.0"));

    QString draft;
    if (QCoreApplication::arguments().contains("--draft-stdin")) {
        QFile input;
        if (input.open(stdin, QIODevice::ReadOnly)) draft = QString::fromUtf8(input.read(32768)).left(7600);
    }
    app.setContextProperty("InitialDraft", draft);
    Agent agent;
    app.setContextProperty(QStringLiteral("agent"), &agent);

    if (!app.load(QUrl(QStringLiteral("qrc:/qt/qml/FinnDeepSystem/DeepSystemApp.qml")))) {
        std::fprintf(stderr, "finn-deepsystem: failed to load DeepSystemApp.qml\n");
        return 1;
    }

    const int rc = app.exec();

    // Tear down QML root objects while the stack-allocated Agent context property is still alive.
    const auto roots = app.engine().rootObjects();
    for (QObject* root : roots) {
        delete root;
    }

    return rc;
}
