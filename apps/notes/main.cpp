// finn-notes: Native Qt 6 / FinnUI Adaptive Notes & Markdown Editor.

#include "notes_controller.hpp"
#include "notes_core.hpp"
#include "ui/qml/finn_qml_app.hpp"
#include "printing/print_controller.hpp"

#include <QUrl>
#include <QTemporaryDir>
#include <cstdio>
#include <memory>
#include <cstring>

int main(int argc, char** argv) {
    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--") == 0) break;
        if (std::strcmp(argv[i], "--version") == 0) {
            std::puts("finn-notes 1.0.0");
            return 0;
        }
    }

    const std::string parsed_target = finn::apps::parse_cli_open_target(argc, argv);
    const QString open_target = QString::fromUtf8(
        parsed_target.data(), static_cast<qsizetype>(parsed_target.size()));

    finn::ui::qml::FinnQmlApp app(argc, argv,
                                  QStringLiteral("finn-notes"),
                                  QStringLiteral("Notes"),
                                  QStringLiteral("1.0.0"));

    // A render must never create a welcome note in the real Documents folder.
    std::unique_ptr<QTemporaryDir> preview;
    if (!app.options().screenshot_path.isEmpty()) {
        preview = std::make_unique<QTemporaryDir>();
        if (!preview->isValid()) return 1;
    }
    auto* ctrl = new finn::apps::NotesController(&app.engine(), preview ? preview->path() : QString{});
    if (!open_target.isEmpty()) {
        ctrl->openExternalFile(open_target);
    }
    app.setContextProperty(QStringLiteral("NotesCtrl"), ctrl);

    finn::printing::install(app.engine());
    if (!app.load(QUrl(QStringLiteral("qrc:/qt/qml/FinnNotes/NotesApp.qml")))) {
        std::fprintf(stderr, "finn-notes: failed to load NotesApp.qml\n");
        return 1;
    }

    return app.exec();
}
