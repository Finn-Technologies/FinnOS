#pragma once

#include <QImage>
#include <QMarginsF>
#include <QTemporaryDir>
#include <memory>

namespace finn::printing {

struct Paper {
    QString key;
    QString label;
    QSizeF points;
    QMarginsF margins;
};

struct Layout {
    Paper paper;
    bool landscape = false;
    bool fit = true;
    QSizeF size() const;
    QRectF printable() const;
};

struct Source {
    enum Kind { File, Note, Web } kind = File;
    QString path;
    QString title;
    QString text;
    QByteArray data;
    bool markdown = false;
    bool code = false;
    int rotation = 0;
    bool flipH = false;
    bool flipV = false;
};

// A print operation holds its own private snapshot. Navigation, edits and
// replacing a file on disk must never change the pages after preview.
struct Document {
    QTemporaryDir dir;
    QString path;
    QString original;
    int pages = 0;
    bool landscape = false;
    QString error;
};

using DocumentPtr = std::shared_ptr<const Document>;

bool canOpen(const QString& path);
DocumentPtr prepare(const Source& source);
QList<Paper> pdfPapers();
QList<int> pageNumbers(const QString& range, int count);
QString compose(const Document& document, const Layout& layout,
                const QList<int>& pages, const QString& output);
QImage preview(const Document& document, const Layout& layout, int page, bool monochrome);
QString exportPdf(const Document& document, const QString& proof, const QString& target,
                  bool monochrome = false);

}  // namespace finn::printing
