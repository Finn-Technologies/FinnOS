#include "print_controller.hpp"

#include <QPainter>
#include <QPdfDocument>
#include <QPdfWriter>
#include <QQmlEngine>
#include <QQuickImageProvider>
#include <QSettings>
#include <QSignalSpy>
#include <QStandardPaths>
#include <QTest>
#include <QThreadPool>
#include <qpdf/QPDF.hh>
#include <qpdf/QPDFWriter.hh>

using namespace finn::printing;

namespace {

QByteArray contents(const QString& path) {
    QFile file(path);
    if (!file.open(QIODevice::ReadOnly)) return {};
    return file.readAll();
}

bool write(const QString& path, const QByteArray& data) {
    QFile file(path);
    return file.open(QIODevice::WriteOnly) && file.write(data) == data.size();
}

Source local(const QString& path) {
    Source s;
    s.path = path;
    return s;
}

bool newspaper(const QString& path) {
    QPdfWriter writer(path);
    writer.setResolution(72);
    writer.setPageSize(QPageSize(QPageSize::A4));
    writer.setPageMargins({}, QPageLayout::Point);
    QPainter p(&writer);
    const QStringList names{"Front", "Sports", "Science"};
    for (int i = 0; i < names.size(); ++i) {
        if (i && !writer.newPage()) return false;
        p.fillRect(0, 0, 300, 425, Qt::red);
        p.fillRect(300, 425, 295, 417, Qt::blue);
        p.drawText(36, 60, names[i]);
    }
    return p.end();
}

QColor sample(const QImage& image, double x, double y) {
    return image.pixelColor(int(image.width() * x), int(image.height() * y));
}

}  // namespace

class TestPrinting final : public QObject {
    Q_OBJECT
    QTemporaryDir config_;

private slots:
    void initTestCase() {
        QVERIFY(config_.isValid());
        QSettings::setPath(QSettings::NativeFormat, QSettings::UserScope, config_.path());
        qputenv("CUPS_SERVER", QFile::encodeName(config_.filePath("missing.sock")));
    }

    void ranges() {
        QCOMPARE(pageNumbers(" 1, 3 – 5,7-8 ", 8), QList<int>({1, 3, 4, 5, 7, 8}));
        QCOMPARE(pageNumbers("1", 1), QList<int>({1}));
        for (const auto* invalid : {"", "0", "-1", "2-", "3-1", "1-2,2-4", "4,3", "1,",
                                    "1,1", "2, 7", "2:3", "5.0", "1000000000000000000"})
            QVERIFY2(pageNumbers(invalid, 6).isEmpty(), invalid);
        QVERIFY(pageNumbers("1", 0).isEmpty());
    }

    void snapshotAndSelectedPages() {
        QTemporaryDir files;
        auto src = local(files.filePath("School #1.PDF"));
        QVERIFY(newspaper(src.path));
        auto doc = prepare(src);
        QVERIFY2(doc->error.isEmpty(), qPrintable(doc->error));
        QCOMPARE(doc->pages, 3);
        QVERIFY(write(src.path, "new content"));
        const Layout paper{pdfPapers().first()};
        const QString proof = files.filePath("print.pdf");
        QVERIFY(!compose(*doc, paper, {}, proof).isEmpty());
        QVERIFY(!compose(*doc, paper, {4}, proof).isEmpty());
        QVERIFY(compose(*doc, paper, {1, 3}, proof).isEmpty());
        QPdfDocument pdf;
        QCOMPARE(pdf.load(proof), QPdfDocument::Error::None);
        QCOMPARE(pdf.pageCount(), 2);
        QCOMPARE(pdf.pagePointSize(0), paper.size());
        QVERIFY(pdf.getAllText(0).text().contains("Front"));
        QVERIFY(pdf.getAllText(1).text().contains("Science"));
        QVERIFY(!contents(proof).contains("/JavaScript"));

        const auto alias = files.filePath("alias.pdf");
        QVERIFY(QFile::link(src.path, alias));
        QVERIFY(!exportPdf(*doc, proof, alias).isEmpty());
        QVERIFY(!exportPdf(*doc, proof, src.path).isEmpty());
        QVERIFY(!exportPdf(*doc, proof, files.filePath("mistake.txt")).isEmpty());
        QCOMPARE(contents(src.path), QByteArray("new content"));
        auto target = files.filePath("output.pdf");
        QVERIFY(exportPdf(*doc, proof, target).isEmpty());
        QCOMPARE(contents(target), contents(proof));
        QVERIFY(!exportPdf(*doc, files.filePath("missing"), target).isEmpty());
        QCOMPARE(contents(target), contents(proof));
        Source web;
        web.kind = Source::Web;
        web.data = contents(proof);
        QCOMPARE(prepare(web)->pages, 2);
    }

    void paperAndPreview() {
        QTemporaryDir files;
        auto src = local(files.filePath("sample.pdf"));
        QVERIFY(newspaper(src.path));
        auto doc = prepare(src);
        Layout l{{"test", "Test", {360, 540}, {30, 40, 50, 60}}};
        QCOMPARE(l.printable(), QRectF(30, 40, 280, 440));
        auto proof = preview(*doc, l, 1, false);
        QVERIFY(!proof.isNull());
        QVERIFY(sample(proof, .02, .1).alpha() == 0);
        QCOMPARE(sample(proof, .3, .3), QColor(Qt::red));
        QCOMPARE(sample(proof, .7, .7), QColor(Qt::blue));
        auto mono = preview(*doc, l, 1, true);
        QCOMPARE(sample(mono, .3, .3).red(), sample(mono, .3, .3).green());
        l.landscape = true;
        QCOMPARE(l.size(), QSizeF(540, 360));
        QCOMPARE(l.printable(), QRectF(60, 30, 440, 280));
        proof = preview(*doc, l, 1, false);
        QVERIFY(proof.width() > proof.height());
        QCOMPARE(sample(proof, .2, .2).alpha(), 0);
        l.fit = false;
        proof = preview(*doc, l, 1, false);
        QCOMPARE(sample(proof, .2, .2), QColor(Qt::red));
        QVERIFY(preview(*doc, l, 4, false).isNull());
    }

    void rotatedProductionPdf() {
        QTemporaryDir files;
        const auto raw = files.filePath("original.pdf");
        const auto src = local(files.filePath("press.pdf"));
        QVERIFY(newspaper(raw));
        {
            QPDF pdf;
            pdf.processFile(QFile::encodeName(raw).constData());
            auto page = pdf.getAllPages().front();
            page.replaceKey("/Rotate", QPDFObjectHandle::newInteger(90));
            page.replaceKey("/CropBox", QPDFObjectHandle::parse("[10 10 585 832]"));
            page.replaceKey("/TrimBox", QPDFObjectHandle::parse("[200 200 395 642]"));
            QPDFWriter writer(pdf, QFile::encodeName(src.path).constData());
            writer.write();
        }
        const auto doc = prepare(src);
        QVERIFY2(doc->error.isEmpty(), qPrintable(doc->error));
        QVERIFY(doc->landscape);
        const Layout layout{pdfPapers().first(), true, false};
        const auto page = preview(*doc, layout, 1, false);
        QVERIFY(!page.isNull());
        QCOMPARE(sample(page, .9, .1), QColor(Qt::red));
        QCOMPARE(sample(page, .1, .9), QColor(Qt::blue));
        QCOMPARE(sample(page, .995, .1).alpha(), 0);
    }

    void notes() {
        Source source;
        source.kind = Source::Note;
        QVERIFY(!prepare(source)->error.isEmpty());
        source.markdown = true;
        source.text = "# Öğrenci\n\n**Issue**\n\n" + QString("School paper\n\n").repeated(155);
        auto doc = prepare(source);
        QVERIFY(doc->pages > 1);
        QPdfDocument pdf;
        QCOMPARE(pdf.load(doc->path), QPdfDocument::Error::None);
        auto text = pdf.getAllText(0).text();
        QVERIFY(text.contains("Öğrenci"));
        QVERIFY(text.contains("Issue"));
        QVERIFY(!text.contains("**"));
        source.markdown = false;
        source.code = true;
        source.text = "<b>Raw</b>";
        doc = prepare(source);
        pdf.close();
        QCOMPARE(pdf.load(doc->path), QPdfDocument::Error::None);
        QVERIFY(pdf.getAllText(0).text().contains(source.text));
    }

    void imageEdits() {
        QTemporaryDir files;
        QImage image(480, 240, QImage::Format_RGB32);
        image.fill(Qt::red);
        QPainter p(&image);
        p.fillRect(240, 0, 240, 240, Qt::blue);
        p.end();
        auto src = local(files.filePath("test.png"));
        QVERIFY(image.save(src.path));
        auto doc = prepare(src);
        QVERIFY(doc->landscape);
        src.flipH = true;
        src.rotation = 90;
        doc = prepare(src);
        QVERIFY(!doc->landscape);
        const Layout layout{pdfPapers().first()};
        const auto rotated = preview(*doc, layout, 1, false);
        QVERIFY(!rotated.isNull());
        QCOMPARE(sample(rotated, .5, .2), QColor(Qt::blue));
        QCOMPARE(sample(rotated, .5, .8), QColor(Qt::red));
        src = local(files.filePath("test.svg"));
        QVERIFY(write(src.path, "<svg xmlns='http://www.w3.org/2000/svg' width='120' height='180'>"
                                "<rect width='120' height='180' fill='red'/></svg>"));
        doc = prepare(src);
        QCOMPARE(doc->pages, 1);
        QCOMPARE(sample(preview(*doc, layout, 1, false), .5, .5), QColor(Qt::red));
    }

    void unsupportedFiles() {
        QTemporaryDir files;
        QVERIFY(!canOpen("script.sh"));
        for (const auto* name : {"bad.pdf", "bad.jpg", "bad.txt", "bad.svg"}) {
            auto src = local(files.filePath(name));
            QVERIFY(canOpen(name));
            QVERIFY(write(src.path, QByteArray(64, '\0')));
            const auto doc = prepare(src);
            QCOMPARE(doc->pages, 0);
            QVERIFY(!doc->error.isEmpty());
        }
        auto binary = local(files.filePath("binary.md"));
        QVERIFY(write(binary.path, QByteArray::fromHex("fffeff")));
        QVERIFY(!prepare(binary)->error.isEmpty());
        auto src = local(files.filePath("unlocked.pdf"));
        QVERIFY(newspaper(src.path));
        auto protectedFile = local(files.filePath("locked.pdf"));
        {
            QPDF pdf;
            pdf.processFile(QFile::encodeName(src.path).constData());
            QPDFWriter writer(pdf, QFile::encodeName(protectedFile.path).constData());
            writer.setR6EncryptionParameters("", "test-owner", false, false, false,
                                            false, false, false, qpdf_r3p_none, true);
            writer.write();
        }
        QVERIFY(!prepare(protectedFile)->error.isEmpty());
    }

    void invalidAddress() {
        for (const auto* invalid : {"http://host", "ipp:/print", "ipps://user:secret@host/",
                                    "ipp://host:0", "ipp://host/?a", "ipp://host/#b", "ipp://host/%00"})
            QVERIFY2(!connectPrinter("Test", invalid).isEmpty(), invalid);
        for (const auto* name : {"", "invalid name", "-h", "name/", "name\n"})
            QVERIFY2(!connectPrinter(name, "ipp://localhost/ipp/print").isEmpty(), name);
    }

    void savedPrintersWithoutService() {
        QSettings saved("FinnOS", "Printers");
        saved.setValue("School", QByteArray("ipp://127.0.0.1:18863/ipp/print"));
        saved.setValue("Invalid", QByteArray("file:///tmp/invalid"));
        saved.sync();
        const auto dir = discover();
        QVERIFY(!dir.error.isEmpty());
        QCOMPARE(dir.printers.size(), 1);
        const auto& p = dir.printers.constFirst();
        QCOMPARE(p.name, QStringLiteral("School"));
        QCOMPARE(p.address, QStringLiteral("ipp://127.0.0.1:18863/ipp/print"));
        QVERIFY(!p.accepting);
        QVERIFY(!p.configured);
        QVERIFY(!forgetPrinter({}).isEmpty());
        QVERIFY(forgetPrinter(p.name).isEmpty());
        QVERIFY(discover().printers.isEmpty());
        QVERIFY(saved.contains("Invalid"));
    }

    void nearbyUpdatesPreserveTheProof() {
        QQmlEngine engine;
        PrintController c(engine);
        c.openNote("Newspaper", "School news", false, false);
        QTRY_VERIFY_WITH_TIMEOUT(!c.preparing() && !c.refreshing(), 10000);
        QVERIFY(c.printers().isEmpty());
        c.setRange("1");
        QVERIFY(c.setProperty("landscape", true));
        const auto preview = c.previewUrl();
        QVERIFY(!preview.isEmpty());

        QSettings saved("FinnOS", "Printers");
        saved.setValue("Office", QByteArray("ipp://127.0.0.1:18863/ipp/print"));
        saved.sync();
        c.scanNearby();
        c.stopScan();
        QVERIFY(QThreadPool::globalInstance()->waitForDone(10000));
        QCoreApplication::processEvents();
        QVERIFY(c.printers().isEmpty());
        c.scanNearby();
        QVERIFY(!c.refreshing());
        QTRY_COMPARE_WITH_TIMEOUT(c.printers().size(), 1, 10000);
        QCOMPARE(c.printerIndex(), -1);
        QCOMPARE(c.previewUrl(), preview);
        QCOMPARE(c.selectedCount(), 1);
        QVERIFY(forgetPrinter("Office").isEmpty());
        c.scanNearby();
        QTRY_VERIFY_WITH_TIMEOUT(c.printers().isEmpty(), 10000);
        QCOMPARE(c.previewUrl(), preview);
    }

    void optionsAreScopedToTheOpenSheet() {
        QQmlEngine engine;
        PrintController c(engine);
        c.connectByAddress("Bad name", "invalid");
        QVERIFY(c.managing());
        c.refreshJobs();
        c.clear();
        QVERIFY(!c.managing());
        c.openNote("Next document", "Test", false, false);
        QTRY_VERIFY_WITH_TIMEOUT(!c.preparing() && !c.refreshing(), 10000);
        QVERIFY(c.managementError().isEmpty());
        const auto preview = c.previewUrl();
        const auto deviceError = c.printerError();
        c.refreshJobs();
        QTRY_VERIFY_WITH_TIMEOUT(!c.queueStatus().isEmpty(), 10000);
        QCOMPARE(c.queueStatus(), QStringLiteral("Could not read the print queue."));
        c.connectByAddress("Bad name", "invalid");
        QTRY_VERIFY(!c.managing());
        QVERIFY(!c.managementError().isEmpty());
        QCOMPARE(c.printerError(), deviceError);
        QCOMPARE(c.previewUrl(), preview);
        QVERIFY(c.error().isEmpty());
        c.clear();
        QVERIFY(c.managementError().isEmpty());
        QVERIFY(c.queueStatus().isEmpty());
        QVERIFY(c.jobs().isEmpty());
    }

    void controllerWithoutService() {
        QTemporaryDir files;
        const auto original = files.filePath("Preview #1.pdf");
        QVERIFY(newspaper(original));
        QQmlEngine engine;
        PrintController c(engine);
        QSignalSpy completed(&c, &PrintController::finished);
        c.openNote("Old", "Old text", false, false);
        c.clear();
        c.openFile(QUrl::fromLocalFile(original).toString(), 2, 0, false, false);
        QTRY_VERIFY_WITH_TIMEOUT(!c.preparing() && !c.refreshing(), 10000);
        QCOMPARE(c.pageCount(), 3);
        QCOMPARE(c.currentPage(), 2);
        QCOMPARE(c.previewPage(), 2);
        QVERIFY(!c.canPrint());
        QVERIFY(!c.printerError().isEmpty());
        QVERIFY(c.suggestedFile().fileName() != QFileInfo(original).fileName());
        auto provider = static_cast<QQuickImageProvider*>(engine.imageProvider("printpreview"));
        QVERIFY(provider);
        const auto old = c.previewUrl().fileName();
        c.setRange("1,3");
        c.setPreviewIndex(1);
        QCOMPARE(c.previewPage(), 3);
        QVERIFY(provider->requestImage(old, nullptr, {}).isNull());
        QVERIFY(!provider->requestImage(c.previewUrl().fileName(), nullptr, {}).isNull());
        c.print(1, 0);
        QVERIFY(!c.submitting());
        c.setRange("0");
        c.save(QUrl::fromLocalFile(original));
        QVERIFY(!c.submitting());
        c.setRange("1,3");
        const auto target = files.filePath("proof");
        c.save(QUrl::fromLocalFile(target));
        QTRY_COMPARE(completed.size(), 1);
        QCOMPARE(prepare(local(target + ".pdf"))->pages, 2);
        c.save(QUrl::fromLocalFile(target));
        QVERIFY(!c.submitting());
        QVERIFY(!c.error().isEmpty());
        c.clear();
        QVERIFY(c.previewUrl().isEmpty());
        QCOMPARE(c.selectedCount(), 0);
    }

    void monochromePdf() {
        if (QStandardPaths::findExecutable("gs").isEmpty()) QSKIP("Ghostscript unavailable");
        QTemporaryDir files;
        auto src = local(files.filePath("color.pdf"));
        QVERIFY(newspaper(src.path));
        const auto doc = prepare(src);
        auto gray = local(files.filePath("gray.pdf"));
        QVERIFY(exportPdf(*doc, doc->path, gray.path, true).isEmpty());
        QPdfDocument pdf;
        QCOMPARE(pdf.load(gray.path), QPdfDocument::Error::None);
        QCOMPARE(pdf.pageCount(), 3);
        QVERIFY(pdf.getAllText(0).text().contains("Front"));
        const auto pixel = sample(pdf.render(0, QSize(595, 842)), .3, .3);
        QCOMPARE(pixel.alpha(), 255);
        QCOMPARE(pixel.red(), pixel.green());
        QCOMPARE(pixel.green(), pixel.blue());
    }
};

QTEST_MAIN(TestPrinting)
#include "test.moc"
