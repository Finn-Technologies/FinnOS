#pragma once

#include "printers.hpp"

#include <QObject>
#include <QUrl>
#include <QWindow>
#include <functional>

class QQmlEngine;

namespace finn::printing {

class PreviewProvider;
void install(QQmlEngine& engine);

class PrintController final : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString title READ title NOTIFY documentChanged)
    Q_PROPERTY(int pageCount READ pageCount NOTIFY documentChanged)
    Q_PROPERTY(int currentPage READ currentPage NOTIFY documentChanged)
    Q_PROPERTY(int selectedCount READ selectedCount NOTIFY layoutChanged)
    Q_PROPERTY(int previewIndex READ previewIndex WRITE setPreviewIndex NOTIFY layoutChanged)
    Q_PROPERTY(int previewPage READ previewPage NOTIFY layoutChanged)
    Q_PROPERTY(QUrl previewUrl READ previewUrl NOTIFY previewChanged)
    Q_PROPERTY(QUrl suggestedFile READ suggestedFile NOTIFY documentChanged)
    Q_PROPERTY(bool landscape MEMBER landscape_ NOTIFY layoutChanged)
    Q_PROPERTY(bool fit MEMBER fit_ NOTIFY layoutChanged)
    Q_PROPERTY(int paperIndex MEMBER paper_ NOTIFY layoutChanged)
    Q_PROPERTY(int colorIndex MEMBER color_ NOTIFY layoutChanged)
    Q_PROPERTY(QStringList papers READ papers NOTIFY deviceChanged)
    Q_PROPERTY(QStringList colors READ colors NOTIFY deviceChanged)
    Q_PROPERTY(QStringList sides READ sides NOTIFY deviceChanged)
    Q_PROPERTY(int maxCopies READ maxCopies NOTIFY deviceChanged)
    Q_PROPERTY(bool canPrint READ canPrint NOTIFY deviceChanged)
    Q_PROPERTY(QVariantList printers READ printers NOTIFY printersChanged)
    Q_PROPERTY(QVariantList jobs READ jobs NOTIFY jobsChanged)
    Q_PROPERTY(QString queueStatus READ queueStatus NOTIFY jobsChanged)
    Q_PROPERTY(bool managing READ managing NOTIFY managementChanged)
    Q_PROPERTY(QString managementError READ managementError NOTIFY managementChanged)
    Q_PROPERTY(int printerIndex READ printerIndex NOTIFY deviceChanged)
    Q_PROPERTY(QString printerError READ printerError NOTIFY deviceChanged)
    Q_PROPERTY(QString error READ error NOTIFY stateChanged)
    Q_PROPERTY(bool preparing READ preparing NOTIFY stateChanged)
    Q_PROPERTY(bool refreshing READ refreshing NOTIFY deviceChanged)
    Q_PROPERTY(bool submitting READ submitting NOTIFY stateChanged)

public:
    explicit PrintController(QQmlEngine& engine);

    QString title() const { return title_; }
    int pageCount() const { return doc_ ? doc_->pages : 0; }
    int currentPage() const { return current_; }
    int selectedCount() const { return pages_.size(); }
    int previewIndex() const { return index_; }
    int previewPage() const { return pages_.value(index_); }
    QUrl previewUrl() const { return preview_; }
    QUrl suggestedFile() const;
    QStringList papers() const;
    QStringList colors() const { return caps_.colors; }
    QStringList sides() const { return caps_.sides; }
    int maxCopies() const { return caps_.maxCopies; }
    bool canPrint() const;
    QVariantList printers() const;
    QVariantList jobs() const { return jobs_; }
    QString queueStatus() const { return queueStatus_; }
    bool managing() const { return managing_; }
    QString managementError() const { return managementError_; }
    int printerIndex() const { return printer_; }
    QString printerError() const { return deviceError_; }
    QString error() const { return error_; }
    bool preparing() const { return preparing_; }
    bool refreshing() const { return refreshing_; }
    bool submitting() const { return submitting_; }
    void setPreviewIndex(int index);

    Q_INVOKABLE bool supports(const QString& path) const;
    Q_INVOKABLE void openFile(const QString& path, int current, int rotation, bool flipH, bool flipV);
    Q_INVOKABLE void openNote(const QString& title, const QString& text, bool markdown, bool code);
    Q_INVOKABLE void openWeb(const QString& title, const QByteArray& data);
    Q_INVOKABLE void clear();
    Q_INVOKABLE void setRange(const QString& range);
    Q_INVOKABLE void refresh(bool keepPdfOnly = false);
    Q_INVOKABLE void scanNearby();
    Q_INVOKABLE void stopScan();
    Q_INVOKABLE void refreshJobs();
    Q_INVOKABLE void clearManagementError();
    Q_INVOKABLE void selectPrinter(int index);
    Q_INVOKABLE void setDefaultPrinter();
    Q_INVOKABLE void forget();
    Q_INVOKABLE void cancel(int id);
    Q_INVOKABLE void connectByAddress(const QString& name, const QString& address);
    Q_INVOKABLE void print(int copies, int sidesIndex);
    Q_INVOKABLE void choosePdf(QWindow* parent);
    void save(const QUrl& file);

signals:
    void documentChanged();
    void printersChanged();
    void jobsChanged();
    void managementChanged();
    void printerConnected();
    void deviceChanged();
    void stateChanged();
    void layoutChanged();
    void previewChanged();
    void finished(const QString& message);

private:
    void start(Source source, int current);
    void updatePreview();
    void send(const QString& target, int copies, int sidesIndex);
    void findPrinters(const QString& preferred, bool keepPdfOnly);
    void manage(std::function<QString()> operation, std::function<void()> success);
    Layout layout() const;

    PreviewProvider* provider_;
    DocumentPtr doc_;
    QString title_;
    int current_ = 1;
    QList<int> pages_;
    int index_ = 0;
    QUrl preview_;
    bool landscape_ = false;
    bool fit_ = true;
    int paper_ = 0;
    int color_ = 0;
    Directory directory_;
    Capabilities caps_;
    int printer_ = -1;
    QVariantList jobs_;
    QString queueStatus_;
    QString managementError_;
    QString deviceError_;
    QString error_;
    bool preparing_ = false;
    bool refreshing_ = false;
    bool scanning_ = false;
    bool managing_ = false;
    bool checkingJobs_ = false;
    bool submitting_ = false;
    int generation_ = 0;
    int discovery_ = 0;
};

}  // namespace finn::printing
