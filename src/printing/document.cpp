#include "document.hpp"

#include <QAbstractTextDocumentLayout>
#include <QCoreApplication>
#include <QFileInfo>
#include <QImageReader>
#include <QPainter>
#include <QPdfDocument>
#include <QPdfWriter>
#include <QProcess>
#include <QRegularExpression>
#include <QSaveFile>
#include <QSvgRenderer>
#include <QTemporaryFile>
#include <QTextDocument>
#include <qpdf/QPDF.hh>
#include <qpdf/QPDFPageDocumentHelper.hh>
#include <qpdf/QPDFWriter.hh>

namespace finn::printing {
namespace {

QString tr(const char* text) {
    return QCoreApplication::translate("FinnOS", text);
}

const QStringList images{"jpg", "jpeg", "png", "gif", "webp", "bmp", "svg"};
const QStringList texts{"txt", "md", "markdown"};

// Notes can contain untrusted Markdown. Printing must never fetch linked
// resources from the network or include unrelated files from the user's disk.
class NoteDocument final : public QTextDocument {
    QVariant loadResource(int, const QUrl&) override { return {}; }
};

bool writeNote(const QString& output, const QString& text, bool markdown, bool code) {
    if (text.trimmed().isEmpty()) return false;
    QPdfWriter writer(output);
    writer.setResolution(72);
    writer.setPageSize(QPageSize(QPageSize::A4));
    writer.setPageMargins(QMarginsF(36, 36, 36, 36), QPageLayout::Point);
    NoteDocument note;
    note.documentLayout()->setPaintDevice(&writer);
    if (code) note.setDefaultFont(QFont("monospace", 10));
    else note.setDefaultFont(QFont("Fixel Display", 12));
    if (markdown) {
        note.setMarkdown(text, QTextDocument::MarkdownFeatures(QTextDocument::MarkdownDialectGitHub) |
                              QTextDocument::MarkdownNoHTML);
    } else {
        note.setPlainText(text);
    }
    note.setPageSize(writer.pageLayout().paintRectPoints().size());
    note.print(&writer);
    return true;
}

bool writeImage(const QString& output, const Source& source, bool vector) {
    QSvgRenderer svg;
    QImage image;
    if (vector) {
        if (!svg.load(source.path)) return false;
    } else {
        QImageReader reader(source.path);
        image = reader.read();
        if (image.isNull()) return false;
    }
    const QSize pixels = vector ? svg.defaultSize() : image.size();
    if (pixels.isEmpty()) return false;
    // Use the image's native physical size for Actual Size, independently
    // of the screen DPI, zoom and gallery viewport.
    const double dpiX = image.dotsPerMeterX() > 0 ? image.dotsPerMeterX() * 0.0254 : 96;
    const double dpiY = image.dotsPerMeterY() > 0 ? image.dotsPerMeterY() * 0.0254 : 96;
    const QSizeF points(pixels.width() * 72 / dpiX, pixels.height() * 72 / dpiY);
    const QSizeF rotated = source.rotation % 180 ? points.transposed() : points;
    QPdfWriter writer(output);
    writer.setResolution(300);
    if (!writer.setPageSize(QPageSize(rotated, QPageSize::Point, {}, QPageSize::ExactMatch)))
        return false;
    writer.setPageMargins({}, QPageLayout::Point);
    QPainter painter(&writer);
    if (!painter.isActive()) return false;
    painter.setRenderHint(QPainter::LosslessImageRendering);
    painter.translate(writer.width() / 2.0, writer.height() / 2.0);
    painter.rotate(source.rotation);
    painter.scale(source.flipH ? -1 : 1, source.flipV ? -1 : 1);
    const QSizeF bounds = points * (writer.resolution() / 72.0);
    const QRectF area(-bounds.width() / 2, -bounds.height() / 2, bounds.width(), bounds.height());
    if (vector) svg.render(&painter, area);
    else painter.drawImage(area, image);
    return painter.end();
}

bool snapshot(const Source& source, const QString& output) {
    if (source.kind == Source::Note)
        return writeNote(output, source.text, source.markdown, source.code);
    if (source.kind == Source::Web) {
        QFile file(output);
        return !source.data.isEmpty() && file.open(QIODevice::WriteOnly) &&
               file.write(source.data) == source.data.size() && file.flush();
    }
    const QFileInfo info(source.path);
    if (!info.isFile() || !info.isReadable()) return false;
    const auto suffix = info.suffix().toLower();
    if (suffix == "pdf") return QFile::copy(source.path, output);
    if (images.contains(suffix)) return writeImage(output, source, suffix == "svg");
    if (texts.contains(suffix)) {
        QFile file(source.path);
        if (!file.open(QIODevice::ReadOnly)) return false;
        const auto data = file.read(8 * 1024 * 1024 + 1);
        if (file.error() != QFileDevice::NoError || !file.atEnd() || data.size() > 8 * 1024 * 1024 ||
            data.contains('\0') || !data.isValidUtf8()) return false;
        return writeNote(output, QString::fromUtf8(data), suffix != "txt", false);
    }
    return false;
}

}  // namespace

bool canOpen(const QString& path) {
    const QString suffix = QFileInfo(path).suffix().toLower();
    return suffix == "pdf" || images.contains(suffix) || texts.contains(suffix);
}

DocumentPtr prepare(const Source& source) {
    auto doc = std::make_shared<Document>();
    doc->original = source.path;
    doc->path = doc->dir.filePath("source.pdf");
    if (!doc->dir.isValid() || !snapshot(source, doc->path)) {
        doc->error = tr("Could not prepare this document for printing.");
        return doc;
    }
    try {
        QPDF pdf;
        pdf.setSuppressWarnings(true);
        pdf.processFile(QFile::encodeName(doc->path).constData());
        if (pdf.isEncrypted()) {
            doc->error = tr("Printing protected PDFs is unavailable.");
            return doc;
        }
        QPdfDocument reader;
        if (reader.load(doc->path) != QPdfDocument::Error::None || reader.pageCount() < 1 ||
            reader.pageCount() != static_cast<int>(pdf.getAllPages().size())) {
            doc->error = tr("Could not read the PDF pages.");
            return doc;
        }
        doc->pages = reader.pageCount();
        const auto first = reader.pagePointSize(0);
        doc->landscape = first.width() > first.height();
    } catch (const QPDFExc& ex) {
        doc->error = ex.getErrorCode() == qpdf_e_password
            ? tr("Printing protected PDFs is unavailable.") : tr("Could not read the PDF pages.");
    } catch (const std::exception&) {
        doc->error = tr("Could not read the PDF pages.");
    }
    return doc;
}

QList<Paper> pdfPapers() {
    QList<Paper> result;
    for (auto id : {QPageSize::A4, QPageSize::A3, QPageSize::A5, QPageSize::Letter,
                    QPageSize::Legal, QPageSize::Tabloid}) {
        const QPageSize page(id);
        result.append({page.key(), page.name(), page.size(QPageSize::Point), {}});
    }
    return result;
}

QSizeF Layout::size() const {
    return landscape ? paper.points.transposed() : paper.points;
}

QRectF Layout::printable() const {
    const auto& m = paper.margins;
    const auto margins = landscape ? QMarginsF(m.bottom(), m.left(), m.top(), m.right()) : m;
    return QRectF(QPointF(), size()).marginsRemoved(margins);
}

QList<int> pageNumbers(const QString& range, int count) {
    if (count < 1 || range.size() > 1024) return {};
    static const QRegularExpression span(R"(^\s*([0-9]+)(?:\s*[-–]\s*([0-9]+))?\s*$)");
    QList<int> pages;
    for (const auto& part : range.split(',')) {
        const auto match = span.match(part);
        if (!match.hasMatch()) return {};
        const int first = match.captured(1).toInt();
        const int last = match.hasCaptured(2) ? match.captured(2).toInt() : first;
        if (first < 1 || last < first || last > count ||
            (!pages.isEmpty() && first <= pages.last())) return {};
        for (int i = first - 1; i < last; ++i) pages.append(i + 1);
    }
    return pages;
}

QString compose(const Document& doc, const Layout& layout, const QList<int>& pages,
                const QString& output) {
    const auto area = layout.printable();
    const auto size = layout.size();
    const auto error = tr("Could not lay out the selected pages.");
    if (pages.isEmpty() || area.isEmpty() || !doc.error.isEmpty()) return error;
    try {
        // Copy only the selected page artwork into a new PDF. This keeps
        // newspaper text, vectors and fonts at print resolution and excludes
        // other pages, document-level attachments and interactive actions.
        QPDF input, result;
        input.setSuppressWarnings(true);
        input.processFile(QFile::encodeName(doc.path).constData());
        if (input.isEncrypted()) return tr("Printing protected PDFs is unavailable.");
        QPDFPageDocumentHelper original(input);
        original.flattenAnnotations(an_print);
        auto source = original.getAllPages();
        result.emptyPDF();
        QPDFPageDocumentHelper dest(result);
        using Object = QPDFObjectHandle;
        const Object::Rectangle box(0, 0, size.width(), size.height());
        const Object::Rectangle rect(area.left(), size.height() - area.bottom(),
                                     area.right(), size.height() - area.top());
        for (const int number : pages) {
            if (number < 1 || number > static_cast<int>(source.size())) return error;
            auto& page = source[number - 1];
            // Viewer shows the crop box. A print-production trim box can be
            // smaller and would silently cut off visible marks and margins.
            page.getObjectHandle().replaceKey("/TrimBox", page.getCropBox());
            auto art = result.copyForeignObject(page.getFormXObjectForPage());
            auto sheet = result.makeIndirectObject(Object::parse(
                "<< /Type /Page /Resources << /XObject << >> >> >>"));
            sheet.replaceKey("/MediaBox", Object::newArray(box));
            sheet.getKey("/Resources").getKey("/XObject").replaceKey("/Art", art);
            QPDFPageObjectHelper target(sheet);
            const auto content = target.placeFormXObject(art, "/Art", rect, false, layout.fit, layout.fit);
            if (content.empty()) return error;
            const auto clip = QStringLiteral("q %1 %2 %3 %4 re W n\n")
                .arg(rect.llx).arg(rect.lly).arg(area.width()).arg(area.height());
            target.addPageContents(result.newStream(clip.toStdString() + content + "\nQ\n"), false);
            dest.addPage(target, false);
        }
        QPDFWriter writer(result, QFile::encodeName(output).constData());
        writer.setMinimumPDFVersion(input.getPDFVersion());
        writer.write();
        if (input.anyWarnings() || result.anyWarnings()) return error;
    } catch (const std::exception&) {
        return error;
    }
    return {};
}

QImage preview(const Document& doc, const Layout& layout, int page, bool monochrome) {
    QTemporaryFile proof(doc.dir.filePath("preview-XXXXXX.pdf"));
    if (!proof.open()) return {};
    proof.close();
    if (!compose(doc, layout, {page}, proof.fileName()).isEmpty()) return {};
    QPdfDocument reader;
    if (reader.load(proof.fileName()) != QPdfDocument::Error::None) return {};
    QPdfDocumentRenderOptions options;
    if (monochrome) options.setRenderFlags(QPdfDocumentRenderOptions::RenderFlag::Grayscale);
    const auto size = layout.size().scaled({1200, 1200}, Qt::KeepAspectRatio).toSize();
    return reader.render(0, size, options);
}

QString exportPdf(const Document& doc, const QString& proof, const QString& target,
                  bool monochrome) {
    const QFileInfo file(target);
    if (!file.isAbsolute() || file.suffix().compare("pdf", Qt::CaseInsensitive) != 0)
        return tr("Choose a PDF file.");
    const QFileInfo original(doc.original);
    if (!doc.original.isEmpty() && (file.absoluteFilePath() == original.absoluteFilePath() ||
        (file.exists() && file.canonicalFilePath() == original.canonicalFilePath())))
        return tr("Choose a different name to keep the original file.");
    QFile input(proof);
    if (monochrome) {
        // A physical queue applies print-color-mode. For PDF output, use
        // pdfwrite on the imposed pages so text and paths stay scalable.
        QProcess gs;
        gs.setWorkingDirectory(doc.dir.path());
        gs.start("gs", {"-q", "-dSAFER", "-dNOPAUSE", "-dBATCH", "-dPDFSTOPONERROR",
                        "-sDEVICE=pdfwrite", "-dAutoRotatePages=/None",
                        "-sColorConversionStrategy=Gray", "-sOutputFile=gray.pdf", "-f", proof});
        if (!gs.waitForStarted()) return tr("Ghostscript is required to save a black and white PDF.");
        if (!gs.waitForFinished(120000)) {
            gs.kill();
            gs.waitForFinished();
        }
        if (gs.exitStatus() != QProcess::NormalExit || gs.exitCode() != 0)
            return tr("Could not save a black and white PDF.");
        input.setFileName(doc.dir.filePath("gray.pdf"));
    }
    QSaveFile output(target);
    if (!input.open(QIODevice::ReadOnly) || !output.open(QIODevice::WriteOnly))
        return tr("Could not save the PDF.");
    QByteArray buffer(65536, Qt::Uninitialized);
    while (true) {
        const auto n = input.read(buffer.data(), buffer.size());
        if (n < 0 || output.write(buffer.constData(), n) != n) return tr("Could not save the PDF.");
        if (!n) break;
    }
    return output.commit() ? QString() : tr("Could not save the PDF.");
}

}  // namespace finn::printing
