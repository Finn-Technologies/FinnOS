#include "print_controller.hpp"

#include <QCoreApplication>
#include <QFileDialog>
#include <QFileInfo>
#include <QFutureWatcher>
#include <QMutex>
#include <QQmlContext>
#include <QQmlEngine>
#include <QQuickImageProvider>
#include <QRegularExpression>
#include <QStandardPaths>
#include <QtConcurrentRun>
#include <algorithm>

namespace finn::printing {
namespace {

QString message(const char* text) {
    return QCoreApplication::translate("FinnOS", text);
}

template<class Work, class Done>
void run(QObject* owner, Work work, Done done) {
    using Result = std::invoke_result_t<Work>;
    auto* watcher = new QFutureWatcher<Result>(owner);
    QObject::connect(watcher, &QFutureWatcher<Result>::finished, owner, [watcher, done]() {
        watcher->deleteLater();
        done(watcher->result());
    });
    watcher->setFuture(QtConcurrent::run(std::move(work)));
}

}  // namespace

// Qt Quick may request a page after another document has been opened. The
// serial prevents an old request from ever receiving the new document.
class PreviewProvider final : public QQuickImageProvider {
public:
    PreviewProvider() : QQuickImageProvider(Image, ForceAsynchronousImageLoading) {}

    QUrl set(DocumentPtr doc, Layout layout, int page, bool monochrome) {
        QMutexLocker lock(&mutex_);
        doc_ = std::move(doc);
        layout_ = std::move(layout);
        page_ = page;
        mono_ = monochrome;
        ++serial_;
        return doc_ ? QUrl(QStringLiteral("image://printpreview/%1").arg(serial_)) : QUrl();
    }

    QImage requestImage(const QString& id, QSize* size, const QSize&) override {
        QMutexLocker lock(&mutex_);
        if (!doc_ || id.toULongLong() != serial_) return {};
        const auto doc = doc_;
        const auto layout = layout_;
        const int page = page_;
        const bool mono = mono_;
        lock.unlock();
        auto image = preview(*doc, layout, page, mono);
        if (size) *size = image.size();
        return image;
    }

private:
    QMutex mutex_;
    quint64 serial_ = 0;
    DocumentPtr doc_;
    Layout layout_;
    int page_ = 0;
    bool mono_ = false;
};

void install(QQmlEngine& engine) {
    engine.rootContext()->setContextProperty("PrintCtrl", new PrintController(engine));
}

PrintController::PrintController(QQmlEngine& engine)
    : QObject(&engine), provider_(new PreviewProvider) {
    engine.addImageProvider("printpreview", provider_);
    connect(this, &PrintController::layoutChanged, this, &PrintController::updatePreview);
}

bool PrintController::supports(const QString& path) const {
    return canOpen(path);
}

void PrintController::openFile(const QString& path, int current, int rotation, bool flipH, bool flipV) {
    Source source;
    source.path = path.startsWith("file:") ? QUrl(path).toLocalFile() : path;
    source.title = QFileInfo(source.path).fileName();
    source.rotation = rotation;
    source.flipH = flipH;
    source.flipV = flipV;
    start(std::move(source), current);
}

void PrintController::openNote(const QString& title, const QString& text, bool markdown, bool code) {
    Source source;
    source.kind = Source::Note;
    source.title = title;
    source.text = text;
    source.markdown = markdown;
    source.code = code;
    start(std::move(source), 1);
}

void PrintController::openWeb(const QString& title, const QByteArray& data) {
    Source source;
    source.kind = Source::Web;
    source.title = title;
    source.data = data;
    start(std::move(source), 1);
}

void PrintController::clear() {
    if (submitting_) return;
    ++generation_;
    stopScan();
    preparing_ = refreshing_ = managing_ = checkingJobs_ = false;
    jobs_.clear();
    queueStatus_.clear();
    managementError_.clear();
    doc_.reset();
    title_.clear();
    error_.clear();
    pages_.clear();
    current_ = 1;
    index_ = 0;
    printer_ = -1;
    paper_ = color_ = 0;
    fit_ = true;
    landscape_ = false;
    caps_ = {};
    caps_.papers = pdfPapers();
    deviceError_.clear();
    directory_ = {};
    emit printersChanged();
    emit jobsChanged();
    emit managementChanged();
    emit deviceChanged();
    emit documentChanged();
    emit layoutChanged();
    emit stateChanged();
}

void PrintController::start(Source source, int current) {
    if (submitting_) return;
    clear();
    title_ = source.title.simplified().left(160);
    if (title_.isEmpty()) title_ = message("Document");
    preparing_ = true;
    emit documentChanged();
    emit stateChanged();
    run(this, [source = std::move(source)] { return prepare(source); },
        [this, current, generation = generation_](DocumentPtr doc) {
            if (generation != generation_) return;
            doc_ = std::move(doc);
            preparing_ = false;
            error_ = doc_->error;
            current_ = std::clamp(current, 1, std::max(1, doc_->pages));
            landscape_ = doc_->landscape;
            emit documentChanged();
            setRange({});
            emit stateChanged();
        });
    refresh();
}

QUrl PrintController::suggestedFile() const {
    QString name = title_;
    if (doc_ && !doc_->original.isEmpty()) {
        const QFileInfo source(doc_->original);
        name = source.completeBaseName();
        if (source.suffix().compare("pdf", Qt::CaseInsensitive) == 0) name += "-print";
    }
    name.replace(QRegularExpression(R"([/\\:\x00-\x1f])"), "_");
    if (name.isEmpty() || name.startsWith('.')) name = message("Document");
    while (name.toUtf8().size() > 240) name.chop(1);
    auto docs = QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation);
    if (!QDir(docs).exists()) docs = QDir::homePath();
    return QUrl::fromLocalFile(QDir(docs).filePath(name + ".pdf"));
}

void PrintController::setRange(const QString& range) {
    if (submitting_) return;
    pages_ = pageNumbers(range.isEmpty() ? QStringLiteral("1-%1").arg(pageCount()) : range,
                         pageCount());
    index_ = range.isEmpty() && current_ <= pageCount() ? current_ - 1 : 0;
    emit layoutChanged();
}

void PrintController::setPreviewIndex(int index) {
    if (index < 0 || index >= pages_.size() || index == index_) return;
    index_ = index;
    emit layoutChanged();
}

Layout PrintController::layout() const {
    return {caps_.papers.value(paper_), landscape_, fit_};
}

void PrintController::updatePreview() {
    const auto sheet = layout();
    const bool valid = previewPage() && !sheet.printable().isEmpty();
    preview_ = provider_->set(valid ? doc_ : nullptr, sheet, previewPage(),
                              caps_.colors.value(color_) == "monochrome");
    emit previewChanged();
}

QStringList PrintController::papers() const {
    QStringList result;
    for (const auto& paper : caps_.papers) result.append(paper.label);
    return result;
}

QVariantList PrintController::printers() const {
    QVariantList list;
    for (const auto& printer : directory_.printers) {
        list.append(QVariantMap{{"name", printer.name}, {"label", printer.label},
            {"location", printer.location}, {"state", printer.state},
            {"saved", !printer.address.isEmpty()},
            {"isDefault", printer.isDefault}, {"configured", printer.configured}});
    }
    return list;
}

bool PrintController::canPrint() const {
    return !refreshing_ && printer_ >= 0 && caps_.printer.accepting &&
           !caps_.papers.isEmpty() && deviceError_.isEmpty();
}

void PrintController::refresh(bool keepPdfOnly) {
    findPrinters(directory_.printers.value(printer_).name, keepPdfOnly);
}

void PrintController::findPrinters(const QString& preferred, bool keepPdfOnly) {
    if (refreshing_ || submitting_ || managing_) return;
    stopScan();
    refreshing_ = true;
    deviceError_.clear();
    emit deviceChanged();
    run(this, discover, [this, preferred, keepPdfOnly, generation = generation_](Directory data) {
        if (generation != generation_) return;
        int selected = -1;
        for (int i = 0; !keepPdfOnly && i < data.printers.size(); ++i) {
            const auto& p = data.printers.at(i);
            if (p.name == preferred || (preferred.isEmpty() && (p.isDefault ||
                    (p.configured && data.printers.size() == 1)))) {
                selected = i;
                break;
            }
        }
        directory_ = std::move(data);
        refreshing_ = false;
        emit printersChanged();
        selectPrinter(selected);
    });
}

void PrintController::scanNearby() {
    if (scanning_ || refreshing_ || submitting_ || managing_ || printer_ >= 0) return;
    scanning_ = true;
    // Late announcements must never change the user's destination or page layout.
    run(this, discover, [this, request = discovery_](Directory data) {
        if (request != discovery_) return;
        scanning_ = false;
        if (submitting_ || managing_ || printer_ >= 0) return;
        const bool changed = directory_.printers != data.printers;
        directory_ = std::move(data);
        if (changed) emit printersChanged();
        if (deviceError_ != directory_.error) {
            deviceError_ = directory_.error;
            emit deviceChanged();
        }
    });
}

void PrintController::stopScan() {
    if (!scanning_) return;
    ++discovery_;
    scanning_ = false;
}

void PrintController::refreshJobs() {
    if (checkingJobs_ || managing_) return;
    checkingJobs_ = true;
    run(this, currentJobs, [this, generation = generation_](JobList state) {
        if (generation != generation_) return;
        checkingJobs_ = false;
        const auto status = !state.error.isEmpty() ? state.error
            : state.jobs.isEmpty() ? message("No active jobs") : QString();
        if (jobs_ == state.jobs && queueStatus_ == status) return;
        jobs_ = std::move(state.jobs);
        queueStatus_ = status;
        emit jobsChanged();
    });
}

void PrintController::selectPrinter(int index) {
    if (refreshing_ || submitting_ || managing_) return;
    stopScan();
    clearManagementError();
    printer_ = index >= 0 && index < directory_.printers.size() ? index : -1;
    deviceError_ = directory_.error;
    caps_ = {};
    caps_.papers = pdfPapers();
    caps_.colors = {"color", "monochrome"};
    color_ = paper_ = 0;
    refreshing_ = printer_ >= 0;
    emit deviceChanged();
    emit layoutChanged();
    if (!refreshing_) return;
    const auto selected = directory_.printers.at(printer_);
    run(this, [selected] { return inspect(selected); },
        [this, generation = generation_](Capabilities caps) {
            if (generation != generation_) return;
            refreshing_ = false;
            deviceError_ = caps.error;
            if (deviceError_.isEmpty()) caps_ = std::move(caps);
            color_ = paper_ = 0;
            emit deviceChanged();
            emit layoutChanged();
        });
}

void PrintController::clearManagementError() {
    if (managementError_.isEmpty()) return;
    managementError_.clear();
    emit managementChanged();
}

void PrintController::manage(std::function<QString()> operation, std::function<void()> success) {
    if (refreshing_ || submitting_ || managing_) return;
    managing_ = true;
    managementError_.clear();
    emit managementChanged();
    run(this, std::move(operation), [this, success, generation = generation_](const QString& error) {
        if (generation != generation_) return;
        managing_ = false;
        managementError_ = error;
        emit managementChanged();
        if (error.isEmpty()) success();
    });
}

void PrintController::setDefaultPrinter() {
    const auto printer = directory_.printers.value(printer_);
    if (!printer.configured || printer.isDefault || !printer.address.isEmpty()) return;
    manage([printer] { return setDefault(printer.name); }, [this, printer] {
        for (auto& p : directory_.printers) p.isDefault = p.name == printer.name;
        emit printersChanged();
    });
}

void PrintController::forget() {
    const auto printer = directory_.printers.value(printer_);
    if (!printer.address.isEmpty())
        manage([printer] { return forgetPrinter(printer.name); }, [this] { refresh(true); });
}

void PrintController::cancel(int id) {
    for (const auto& job : jobs_) {
        if (job.toMap().value("id").toInt() == id) {
            manage([id] { return cancelJob(id); }, [this] { refreshJobs(); });
            return;
        }
    }
}

void PrintController::connectByAddress(const QString& name, const QString& address) {
    const auto key = name.trimmed();
    manage([key, address] { return connectPrinter(key, address.trimmed()); }, [this, key] {
        findPrinters(key, false);
        emit printerConnected();
    });
}

void PrintController::print(int copies, int sidesIndex) {
    if (!canPrint() || copies < 1 || copies > maxCopies() ||
        (!caps_.sides.isEmpty() && (sidesIndex < 0 || sidesIndex >= caps_.sides.size())) ||
        (!caps_.colors.isEmpty() && (color_ < 0 || color_ >= caps_.colors.size()))) return;
    send({}, copies, sidesIndex);
}

void PrintController::choosePdf(QWindow* parent) {
    if (!parent || submitting_ || !doc_ || pages_.isEmpty()) return;
    // Qt Quick's fallback chooser drops the suggested name for a new file.
    // Use the same dialog as other FinnOS apps and keep the sheet modal.
    const auto suggested = suggestedFile();
    auto* dialog = new QFileDialog(nullptr, message("Save as PDF"),
                                   QFileInfo(suggested.toLocalFile()).absolutePath(),
                                   QStringLiteral("PDF (*.pdf)"));
    dialog->setAttribute(Qt::WA_DeleteOnClose);
    dialog->setAcceptMode(QFileDialog::AcceptSave);
    dialog->setDefaultSuffix("pdf");
    dialog->selectFile(suggested.fileName());
    dialog->winId();
    dialog->windowHandle()->setTransientParent(parent);
    connect(this, &QObject::destroyed, dialog, &QFileDialog::deleteLater);
    connect(dialog, &QFileDialog::fileSelected, this, [this, generation = generation_](const QString& path) {
        if (generation == generation_) save(QUrl::fromLocalFile(path));
    });
    dialog->open();
}

void PrintController::save(const QUrl& file) {
    if (submitting_) return;
    auto path = file.toLocalFile();
    if (!file.isLocalFile() || path.isEmpty() || !file.host().isEmpty()) {
        error_ = message("Choose a PDF file.");
        emit stateChanged();
        return;
    }
    if (QFileInfo(path).suffix().isEmpty()) {
        path += ".pdf";
        // The file chooser can only confirm replacing the name it saw.
        if (QFileInfo::exists(path) || QFileInfo(path).isSymLink()) {
            error_ = message("This PDF already exists. Choose a different name.");
            emit stateChanged();
            return;
        }
    }
    send(path, 1, 0);
}

void PrintController::send(const QString& target, int copies, int sidesIndex) {
    if (submitting_ || managing_ || refreshing_ || !doc_ || pages_.isEmpty() ||
        layout().printable().isEmpty()) return;
    submitting_ = true;
    error_.clear();
    emit stateChanged();
    const Ticket ticket{caps_.printer, title_, layout().paper.key, caps_.colors.value(color_),
                        caps_.sides.value(sidesIndex), copies};
    run(this, [doc = doc_, sheet = layout(), pages = pages_, ticket, target] {
        const auto path = doc->dir.filePath("output.pdf");
        const auto error = compose(*doc, sheet, pages, path);
        if (!error.isEmpty()) return Receipt{0, error};
        if (!target.isEmpty()) return Receipt{0, exportPdf(*doc, path, target, ticket.color == "monochrome")};
        return submit(ticket, path);
    }, [this, target, ticket](const Receipt& result) {
        submitting_ = false;
        error_ = result.error;
        emit stateChanged();
        if (error_.isEmpty()) emit finished(target.isEmpty()
            ? message("Job %1 queued on %2").arg(result.job).arg(ticket.printer.label)
            : message("Saved %1").arg(QFileInfo(target).fileName()));
    });
}

}  // namespace finn::printing
