// FlourishController — C++ backend for Flourish browser:
// persistent downloads manager, Chrome Web Store / .crx / .zip / unpacked
// extension installer & lifecycle via Qt 6.10+ QWebEngineExtensionManager.

#ifndef FINN_APPS_FLOURISH_CONTROLLER_HPP
#define FINN_APPS_FLOURISH_CONTROLLER_HPP

#include <QElapsedTimer>
#include <QHash>
#include <QNetworkAccessManager>
#include <QObject>
#include <QPointer>
#include <QString>
#include <QUrl>
#include <QVariantList>
#include <QVariantMap>

#include <QtWebEngineCore/QWebEngineDownloadRequest>
#include <QtWebEngineCore/qtwebenginecoreglobal.h>
#include <QtWebEngineQuick/QQuickWebEngineProfile>

#if QT_CONFIG(webengine_extensions)
#include <QtWebEngineCore/QWebEngineExtensionInfo>
#include <QtWebEngineCore/QWebEngineExtensionManager>
#endif

namespace finn::apps {

class FlourishController final : public QObject {
    Q_OBJECT

    Q_PROPERTY(QVariantList downloads READ downloads NOTIFY downloadsChanged)
    Q_PROPERTY(int activeDownloadCount READ activeDownloadCount NOTIFY downloadsChanged)
    Q_PROPERTY(QVariantList extensions READ extensions NOTIFY extensionsChanged)
    Q_PROPERTY(bool extensionsSupported READ extensionsSupported CONSTANT)
    Q_PROPERTY(bool extensionBusy READ extensionBusy NOTIFY extensionBusyChanged)
    Q_PROPERTY(QString extensionStatus READ extensionStatus NOTIFY extensionBusyChanged)

public:
    explicit FlourishController(QObject* parent = nullptr);

    Q_INVOKABLE void attachProfile(QQuickWebEngineProfile* profile);

    QVariantList downloads() const { return downloads_list_; }
    int activeDownloadCount() const { return active_download_count_; }
    QVariantList extensions() const { return extensions_list_; }
    bool extensionsSupported() const;
    bool extensionBusy() const { return ext_busy_; }
    QString extensionStatus() const { return ext_status_; }

    // Download actions
    Q_INVOKABLE void openDownload(int id);
    Q_INVOKABLE void showDownloadInFiles(int id);
    Q_INVOKABLE void cancelDownload(int id);
    Q_INVOKABLE void pauseDownload(int id);
    Q_INVOKABLE void resumeDownload(int id);
    Q_INVOKABLE void clearCompletedDownloads();

    // Chrome extension actions
    Q_INVOKABLE void refreshExtensions();
    Q_INVOKABLE void installExtensionFromStore(const QString& urlOrId);
    Q_INVOKABLE void installExtensionFromFile();
    Q_INVOKABLE void loadUnpackedExtension();
    Q_INVOKABLE void setExtensionEnabled(const QString& id, bool enabled);
    Q_INVOKABLE void uninstallExtension(const QString& id);

signals:
    void downloadsChanged();
    void extensionsChanged();
    void extensionBusyChanged();
    void toastRequested(const QString& message, const QString& severity);

private:
    struct DownloadEntry {
        int id = 0;
        QPointer<QWebEngineDownloadRequest> req;
        QString file_name;
        QString full_path;
        QString url;
        qint64 received_bytes = 0;
        qint64 total_bytes = -1;
        QString state = QStringLiteral("downloading");
        QString speed_text;
        QElapsedTimer clock;
        qint64 last_bytes = 0;
        qint64 last_ms = 0;
    };

    void handleDownloadRequested(QWebEngineDownloadRequest* req);
    void rebuildDownloadsList();
    void installExtensionPackagePath(const QString& path, const QString& label);
    bool extractCrxOrZipToDir(const QString& archivePath, const QString& destDir, QString* errorOut);
    void setExtBusy(bool busy, const QString& status = {});

    QPointer<QQuickWebEngineProfile> profile_;
    QNetworkAccessManager* nam_ = nullptr;
    QList<DownloadEntry> downloads_;
    QVariantList downloads_list_;
    int active_download_count_ = 0;
    int next_download_id_ = 1;

    QVariantList extensions_list_;
    bool ext_busy_ = false;
    QString ext_status_;
};

}  // namespace finn::apps

#endif  // FINN_APPS_FLOURISH_CONTROLLER_HPP
