#include "../../apps/files/files_controller.hpp"

#include <QClipboard>
#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QGuiApplication>
#include <QTemporaryDir>
#include <cassert>

int main(int argc, char** argv) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
    QGuiApplication app(argc, argv);
    QTemporaryDir tmp;
    assert(tmp.isValid());
    QDir root(tmp.path());
    assert(root.mkdir("source") && root.mkdir("target"));
    QFile file(root.filePath("source/a #1.txt"));
    assert(file.open(QIODevice::WriteOnly));
    assert(file.write("original") == 8);
    file.close();

    finn::apps::FilesController source, target;
    source.navigateTo(root.filePath("source"));
    target.navigateTo(root.filePath("target"));
    source.setSelectedIndex(0);
    source.copySelected();
    assert(target.hasClipboard() && !target.clipboardIsCut());
    auto paste = [&] {
        target.pasteHere();
        assert(target.property("transferring").toBool());
        assert(!target.hasClipboard());
        QElapsedTimer clock;
        clock.start();
        while (target.property("transferring").toBool() && clock.elapsed() < 5000)
            app.processEvents();
        assert(!target.property("transferring").toBool());
    };
    paste();
    QFile copied(root.filePath("target/a #1.txt"));
    assert(copied.open(QIODevice::ReadOnly) && copied.readAll() == "original");
    assert(file.exists());
    app.clipboard()->setText(file.fileName());
    assert(!target.hasClipboard());
    source.cutSelected();
    assert(target.clipboardIsCut());
    paste();
    assert(!file.exists() && !target.hasClipboard());
    assert(root.exists("target/a #1 (copy).txt"));

    source.navigateTo(tmp.path());
    source.setSelectedIndex(0);
    source.copySelected();
    target.navigateTo(root.filePath("source"));
    target.pasteHere();
    assert(!target.property("transferring").toBool());
    target.navigateTo(root.filePath("target"));
    paste();
    assert(root.exists("target/source"));
    paste();
    assert(root.exists("target/source (copy)"));
    bool failed = false;
    QObject::connect(&target, &finn::apps::FilesController::toastRequested,
                     [&](const QString&, const QString& severity) { failed = severity == "error"; });
    target.pasteHere();
    assert(failed && !root.exists("target/source (copy)/source"));
}
