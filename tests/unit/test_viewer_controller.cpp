#include "../../apps/viewer/viewer_controller.hpp"

#include <QClipboard>
#include <QGuiApplication>
#include <QFile>
#include <QImage>
#include <QTemporaryDir>
#include <QUrl>
#include <cassert>

int main(int argc, char** argv) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
    QGuiApplication app(argc, argv);
    QTemporaryDir dir;
    assert(dir.isValid());
    finn::apps::ViewerController viewer;
    const QString pdf = dir.filePath("Field notes #1.PDF");
    viewer.openPath(pdf);
    assert(viewer.isPdf() && !viewer.pdfError().isEmpty() && viewer.currentUrl().isEmpty());

    QFile file(pdf);
    assert(file.open(QIODevice::WriteOnly));
    file.close();
    viewer.openPath(pdf);
    assert(viewer.isPdf() && !viewer.pdfError().isEmpty());
    assert(file.open(QIODevice::WriteOnly));
    assert(file.write("%PDF-1.7\n") == 9);
    file.close();
    viewer.openPath(QUrl::fromLocalFile(pdf).toString(QUrl::FullyEncoded));
    assert(viewer.currentName() == "Field notes #1.PDF" && viewer.pdfError().isEmpty());
    assert(QUrl(viewer.currentUrl()).toLocalFile() == pdf && !viewer.largePdf());
    assert(viewer.gallery().isEmpty());
    viewer.copyPdfSelection("Selected page text");
    assert(QGuiApplication::clipboard()->text() == "Selected page text");
    viewer.copyPdfSelection({});
    assert(QGuiApplication::clipboard()->text() == "Selected page text");
    assert(file.resize(128LL * 1024 * 1024));
    viewer.openPath(pdf);
    assert(viewer.largePdf());

    QImage image(10, 20, QImage::Format_RGB32);
    image.fill(Qt::green);
    assert(image.save(dir.filePath("sample.png")));
    viewer.openPath(dir.path());
    assert(!viewer.isPdf() && !viewer.largePdf() && viewer.pdfError().isEmpty());
    assert(viewer.gallery().size() == 1 && viewer.currentName() == "sample.png");
    assert(viewer.dimensionsText() == "10 x 20");
}
