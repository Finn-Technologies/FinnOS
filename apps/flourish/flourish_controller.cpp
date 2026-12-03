#include "flourish_controller.hpp"

#include <QDir>
#include <QFile>
#include <QFileDialog>
#include <QFileInfo>
#include <QNetworkReply>
#include <QNetworkRequest>
#include <QProcess>
#include <QRegularExpression>
#include <QStandardPaths>
#include <QtEndian>
#include <algorithm>

namespace finn::apps {
namespace {

QString format_bytes(qint64 bytes) {
    if (bytes < 0) return QStringLiteral("Unknown size");
    const double b = static_cast<double>(bytes);
    if (b < 1024.0) return QStringLiteral("%1 B").arg(bytes);
    if (b < 1024.0 * 1024.0) return QStringLiteral("%1 KB").arg(b / 1024.0, 0, 'f', 1);
    if (b < 1024.0 * 1024.0 * 1024.0) return QStringLiteral("%1 MB").arg(b / (1024.0 * 1024.0), 0, 'f', 1);
    return QStringLiteral("%1 GB").arg(b / (1024.0 * 1024.0 * 1024.0), 0, 'f', 2);
}

QString extract_chrome_extension_id(const QString& input) {
    const QString s = input.trimmed();
    static const QRegularExpression bareRe(QStringLiteral("^[a-p]{32}$"));
    if (bareRe.match(s).hasMatch()) return s;
    static const QRegularExpression urlRe(QStringLiteral("/([a-p]{32})(?:[/?#]|$)"));
    const auto m = urlRe.match(s);
    if (m.hasMatch()) return m.captured(1);
    return {};
}

QString unique_download_path(const QString& dirPath, const QString& fileName) {
    QDir().mkpath(dirPath);
    const QFileInfo fi(fileName);
    const QString base = fi.completeBaseName().isEmpty() ? QStringLiteral("download") : fi.completeBaseName();
    const QString ext = fi.suffix();
    QString candidate = dirPath + QLatin1Char('/') + fileName;
    if (!QFileInfo::exists(candidate)) return candidate;
    for (int i = 1; i < 1000; ++i) {
        const QString numbered = ext.isEmpty()
            ? QStringLiteral("%1 (%2)").arg(base).arg(i)
            : QStringLiteral("%1 (%2).%3").arg(base).arg(i).arg(ext);
        candidate = dirPath + QLatin1Char('/') + numbered;
        if (!QFileInfo::exists(candidate)) return candidate;
    }
    return candidate;
}

}  // namespace

FlourishController::FlourishController(QObject* parent)
    : QObject(parent), nam_(new QNetworkAccessManager(this)) {}

bool FlourishController::extensionsSupported() const {
#if QT_CONFIG(webengine_extensions)
    return true;
#else
    return false;
#endif
}

void FlourishController::attachProfile(QQuickWebEngineProfile* profile) {
    if (!profile || profile_ == profile) return;
    profile_ = profile;

    connect(profile_, &QQuickWebEngineProfile::downloadRequested, this,
            [this](QQuickWebEngineDownloadRequest* req) {
                handleDownloadRequested(reinterpret_cast<QWebEngineDownloadRequest*>(req));
            });

#if QT_CONFIG(webengine_extensions)
    if (auto* mgr = profile_->extensionManager()) {
        auto onExtEvent = [this](const QWebEngineExtensionInfo& info) {
            setExtBusy(false);
            if (!info.error().isEmpty()) {
                emit toastRequested(QStringLiteral("Extension error: %1").arg(info.error()),
                                    QStringLiteral("error"));
            } else if (!info.name().isEmpty()) {
                emit toastRequested(QStringLiteral("Extension ready: %1").arg(info.name()),
                                    QStringLiteral("success"));
            }
            refreshExtensions();
        };
        connect(mgr, &QWebEngineExtensionManager::loadFinished, this, onExtEvent);
        connect(mgr, &QWebEngineExtensionManager::installFinished, this, onExtEvent);
        connect(mgr, &QWebEngineExtensionManager::unloadFinished, this,
                [this](const QWebEngineExtensionInfo&) { refreshExtensions(); });
        connect(mgr, &QWebEngineExtensionManager::uninstallFinished, this,
                [this](const QWebEngineExtensionInfo& info) {
                    if (!info.name().isEmpty()) {
                        emit toastRequested(QStringLiteral("Removed %1").arg(info.name()),
                                            QStringLiteral("info"));
                    }
                    refreshExtensions();
                });
        refreshExtensions();
    }
#endif
}

void FlourishController::handleDownloadRequested(QWebEngineDownloadRequest* req) {
    if (!req) return;
    QString dl_dir = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
    if (dl_dir.isEmpty()) dl_dir = QDir::homePath() + QStringLiteral("/Downloads");
    QString suggested = req->downloadFileName();
    if (suggested.isEmpty()) suggested = QStringLiteral("download");
    const QString full_path = unique_download_path(dl_dir, suggested);
    const QFileInfo fi(full_path);

    req->setDownloadDirectory(fi.absolutePath());
    req->setDownloadFileName(fi.fileName());
    req->accept();

    DownloadEntry entry;
    entry.id = next_download_id_++;
    entry.req = req;
    entry.file_name = fi.fileName();
    entry.full_path = full_path;
    entry.url = req->url().toString();
    entry.total_bytes = req->totalBytes();
    entry.state = QStringLiteral("downloading");
    entry.clock.start();
    downloads_.prepend(entry);
    const int id = entry.id;

    connect(req, &QWebEngineDownloadRequest::receivedBytesChanged, this, [this, id, req]() {
        for (auto& d : downloads_) {
            if (d.id != id) continue;
            d.received_bytes = req->receivedBytes();
            d.total_bytes = req->totalBytes();
            const qint64 now = d.clock.elapsed();
            const qint64 dt = now - d.last_ms;
            if (dt >= 350) {
                const qint64 db = d.received_bytes - d.last_bytes;
                const double bps = (dt > 0 && db >= 0) ? (static_cast<double>(db) * 1000.0 / dt) : 0.0;
                d.speed_text = bps > 1.0 ? (format_bytes(static_cast<qint64>(bps)) + QStringLiteral("/s")) : QString();
                d.last_bytes = d.received_bytes;
                d.last_ms = now;
            }
            break;
        }
        rebuildDownloadsList();
    });

    connect(req, &QWebEngineDownloadRequest::stateChanged, this,
            [this, id, req](QWebEngineDownloadRequest::DownloadState st) {
                QString fname;
                for (auto& d : downloads_) {
                    if (d.id != id) continue;
                    fname = d.file_name;
                    d.received_bytes = req->receivedBytes();
                    d.total_bytes = req->totalBytes();
                    switch (st) {
                        case QWebEngineDownloadRequest::DownloadInProgress:
                            d.state = req->isPaused() ? QStringLiteral("paused") : QStringLiteral("downloading");
                            break;
                        case QWebEngineDownloadRequest::DownloadCompleted:
                            d.state = QStringLiteral("completed");
                            d.speed_text.clear();
                            break;
                        case QWebEngineDownloadRequest::DownloadCancelled:
                            d.state = QStringLiteral("cancelled");
                            d.speed_text.clear();
                            break;
                        case QWebEngineDownloadRequest::DownloadInterrupted:
                            d.state = QStringLiteral("interrupted");
                            d.speed_text.clear();
                            break;
                        default:
                            break;
                    }
                    break;
                }
                rebuildDownloadsList();
                if (st == QWebEngineDownloadRequest::DownloadCompleted) {
                    emit toastRequested(QStringLiteral("Downloaded %1").arg(fname),
                                        QStringLiteral("success"));
                } else if (st == QWebEngineDownloadRequest::DownloadInterrupted) {
                    emit toastRequested(QStringLiteral("Download failed: %1").arg(fname),
                                        QStringLiteral("error"));
                }
            });

    connect(req, &QWebEngineDownloadRequest::isPausedChanged, this, [this, id, req]() {
        for (auto& d : downloads_) {
            if (d.id != id) continue;
            if (d.state == QLatin1String("downloading") || d.state == QLatin1String("paused")) {
                d.state = req->isPaused() ? QStringLiteral("paused") : QStringLiteral("downloading");
            }
            break;
        }
        rebuildDownloadsList();
    });

    rebuildDownloadsList();
    emit toastRequested(QStringLiteral("Downloading %1").arg(fi.fileName()),
                        QStringLiteral("info"));
}

void FlourishController::rebuildDownloadsList() {
    QVariantList list;
    int active = 0;
    for (const auto& d : downloads_) {
        if (d.state == QLatin1String("downloading") || d.state == QLatin1String("paused")) {
            ++active;
        }
        double prog = -1.0;
        if (d.state == QLatin1String("completed")) {
            prog = 1.0;
        } else if (d.total_bytes > 0) {
            prog = std::clamp(static_cast<double>(d.received_bytes) / static_cast<double>(d.total_bytes), 0.0, 1.0);
        }
        QString size_text;
        if (d.state == QLatin1String("completed")) {
            size_text = format_bytes(d.total_bytes > 0 ? d.total_bytes : d.received_bytes);
        } else if (d.total_bytes > 0) {
            size_text = QStringLiteral("%1 / %2").arg(format_bytes(d.received_bytes), format_bytes(d.total_bytes));
        } else {
            size_text = format_bytes(d.received_bytes);
        }
        if (!d.speed_text.isEmpty() && d.state == QLatin1String("downloading")) {
            size_text += QStringLiteral(" · ") + d.speed_text;
        }

        QVariantMap m;
        m.insert(QStringLiteral("id"), d.id);
        m.insert(QStringLiteral("fileName"), d.file_name);
        m.insert(QStringLiteral("fullPath"), d.full_path);
        m.insert(QStringLiteral("url"), d.url);
        m.insert(QStringLiteral("state"), d.state);
        m.insert(QStringLiteral("progress"), prog);
        m.insert(QStringLiteral("sizeText"), size_text);
        list.append(m);
    }
    downloads_list_ = std::move(list);
    active_download_count_ = active;
    emit downloadsChanged();
}

void FlourishController::openDownload(int id) {
    for (const auto& d : downloads_) {
        if (d.id == id && !d.full_path.isEmpty()) {
            if (!QProcess::startDetached(QStringLiteral("finn-open"), {d.full_path})) {
                QProcess::startDetached(QStringLiteral("/usr/local/bin/finn-open"), {d.full_path});
            }
            return;
        }
    }
}

void FlourishController::showDownloadInFiles(int id) {
    for (const auto& d : downloads_) {
        if (d.id == id && !d.full_path.isEmpty()) {
            const QString dir = QFileInfo(d.full_path).absolutePath();
            if (!QProcess::startDetached(QStringLiteral("finn-files"), {dir})) {
                QProcess::startDetached(QStringLiteral("/usr/local/bin/finn-files"), {dir});
            }
            return;
        }
    }
}

void FlourishController::cancelDownload(int id) {
    for (auto& d : downloads_) {
        if (d.id == id && d.req) {
            d.req->cancel();
            return;
        }
    }
}

void FlourishController::pauseDownload(int id) {
    for (auto& d : downloads_) {
        if (d.id == id && d.req) {
            d.req->pause();
            return;
        }
    }
}

void FlourishController::resumeDownload(int id) {
    for (auto& d : downloads_) {
        if (d.id == id && d.req) {
            d.req->resume();
            return;
        }
    }
}

void FlourishController::clearCompletedDownloads() {
    for (int i = downloads_.size() - 1; i >= 0; --i) {
        const QString& st = downloads_[i].state;
        if (st == QLatin1String("completed") || st == QLatin1String("cancelled") ||
            st == QLatin1String("interrupted")) {
            downloads_.removeAt(i);
        }
    }
    rebuildDownloadsList();
}

void FlourishController::setExtBusy(bool busy, const QString& status) {
    ext_busy_ = busy;
    ext_status_ = status;
    emit extensionBusyChanged();
}

void FlourishController::refreshExtensions() {
    QVariantList list;
#if QT_CONFIG(webengine_extensions)
    if (profile_) {
        if (auto* mgr = profile_->extensionManager()) {
            const auto exts = mgr->extensions();
            for (const auto& ext : exts) {
                QVariantMap m;
                m.insert(QStringLiteral("id"), ext.id());
                m.insert(QStringLiteral("name"), ext.name().isEmpty() ? ext.id() : ext.name());
                m.insert(QStringLiteral("description"), ext.description());
                m.insert(QStringLiteral("path"), ext.path());
                m.insert(QStringLiteral("error"), ext.error());
                m.insert(QStringLiteral("popupUrl"), ext.actionPopupUrl().toString());
                m.insert(QStringLiteral("enabled"), ext.isEnabled());
                m.insert(QStringLiteral("loaded"), ext.isLoaded());
                m.insert(QStringLiteral("installed"), ext.isInstalled());
                list.append(m);
            }
        }
    }
#endif
    extensions_list_ = std::move(list);
    emit extensionsChanged();
}

bool FlourishController::extractCrxOrZipToDir(const QString& archivePath, const QString& destDir,
                                              QString* errorOut) {
    QFile f(archivePath);
    if (!f.open(QIODevice::ReadOnly)) {
        if (errorOut) *errorOut = QStringLiteral("Cannot open extension archive");
        return false;
    }
    const QByteArray raw = f.readAll();
    f.close();
    if (raw.size() < 16) {
        if (errorOut) *errorOut = QStringLiteral("Extension file is too small or corrupt");
        return false;
    }

    QString zip_path = archivePath;
    QString temp_zip;
    // Strip CRX3 ("Cr24" + version 3 + header_len) or CRX2 header to obtain the embedded ZIP
    auto read_le32 = [&](qsizetype off) -> quint32 {
        if (off < 0 || off + 4 > raw.size()) return 0;
        const auto b0 = static_cast<quint32>(static_cast<unsigned char>(raw[off]));
        const auto b1 = static_cast<quint32>(static_cast<unsigned char>(raw[off + 1]));
        const auto b2 = static_cast<quint32>(static_cast<unsigned char>(raw[off + 2]));
        const auto b3 = static_cast<quint32>(static_cast<unsigned char>(raw[off + 3]));
        return b0 | (b1 << 8) | (b2 << 16) | (b3 << 24);
    };
    if (raw.startsWith("Cr24")) {
        const quint32 version = read_le32(4);
        qsizetype zip_offset = -1;
        if (version == 3 && raw.size() >= 12) {
            const quint32 hdr_len = read_le32(8);
            zip_offset = 12 + static_cast<qsizetype>(hdr_len);
        } else if (version == 2 && raw.size() >= 16) {
            const quint32 pk_len = read_le32(8);
            const quint32 sig_len = read_le32(12);
            zip_offset = 16 + static_cast<qsizetype>(pk_len) + static_cast<qsizetype>(sig_len);
        }
        if (zip_offset < 0 || zip_offset >= raw.size()) {
            const qsizetype pk_pos = raw.indexOf("PK\x03\x04");
            if (pk_pos >= 0) zip_offset = pk_pos;
        }
        if (zip_offset < 0 || zip_offset >= raw.size()) {
            if (errorOut) *errorOut = QStringLiteral("Invalid CRX header");
            return false;
        }
        temp_zip = destDir + QStringLiteral(".zip");
        QDir().mkpath(QFileInfo(temp_zip).absolutePath());
        QFile zf(temp_zip);
        if (!zf.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
            if (errorOut) *errorOut = QStringLiteral("Could not write temporary ZIP");
            return false;
        }
        zf.write(raw.constData() + zip_offset, raw.size() - zip_offset);
        zf.close();
        zip_path = temp_zip;
    }

    QDir(destDir).removeRecursively();
    QDir().mkpath(destDir);

    QProcess unzip;
    unzip.start(QStringLiteral("bsdtar"), {QStringLiteral("-xf"), zip_path, QStringLiteral("-C"), destDir});
    bool ok = unzip.waitForFinished(15000) && unzip.exitCode() == 0;
    if (!ok) {
        QProcess unzip2;
        unzip2.start(QStringLiteral("unzip"), {QStringLiteral("-oq"), zip_path, QStringLiteral("-d"), destDir});
        ok = unzip2.waitForFinished(15000) && unzip2.exitCode() == 0;
    }
    if (!temp_zip.isEmpty()) QFile::remove(temp_zip);
    if (!ok || !QFileInfo::exists(destDir + QStringLiteral("/manifest.json"))) {
        if (errorOut) *errorOut = QStringLiteral("Archive does not contain a valid Chrome extension manifest.json");
        return false;
    }
    return true;
}

void FlourishController::installExtensionPackagePath(const QString& path, const QString& label) {
#if QT_CONFIG(webengine_extensions)
    if (!profile_ || !profile_->extensionManager()) {
        emit toastRequested(QStringLiteral("Extension manager not initialized"), QStringLiteral("error"));
        return;
    }
    const QFileInfo fi(path);
    if (fi.isDir()) {
        setExtBusy(true, QStringLiteral("Loading %1...").arg(label));
        profile_->extensionManager()->installExtension(fi.absoluteFilePath());
        return;
    }

    const QString staging_root =
        QStandardPaths::writableLocation(QStandardPaths::AppDataLocation) + QStringLiteral("/ext-staging");
    const QString stage_dir = staging_root + QLatin1Char('/') +
                              (fi.completeBaseName().isEmpty() ? QStringLiteral("extension") : fi.completeBaseName());
    QString err;
    if (!extractCrxOrZipToDir(fi.absoluteFilePath(), stage_dir, &err)) {
        setExtBusy(false);
        emit toastRequested(err, QStringLiteral("error"));
        return;
    }
    setExtBusy(true, QStringLiteral("Installing %1...").arg(label));
    profile_->extensionManager()->installExtension(stage_dir);
#else
    Q_UNUSED(path);
    Q_UNUSED(label);
    emit toastRequested(QStringLiteral("Chrome extensions require Qt WebEngine 6.10+"), QStringLiteral("warning"));
#endif
}

void FlourishController::installExtensionFromStore(const QString& urlOrId) {
#if QT_CONFIG(webengine_extensions)
    const QString ext_id = extract_chrome_extension_id(urlOrId);
    if (ext_id.isEmpty()) {
        emit toastRequested(QStringLiteral("Paste a Chrome Web Store URL or 32-letter extension ID"),
                            QStringLiteral("warning"));
        return;
    }
    setExtBusy(true, QStringLiteral("Downloading extension %1...").arg(ext_id.left(8)));

    const QUrl crx_url(QStringLiteral(
        "https://clients2.google.com/service/update2/crx?response=redirect"
        "&prodversion=140.0&acceptformat=crx2,crx3&x=id%3D%1%26uc").arg(ext_id));
    QNetworkRequest req(crx_url);
    req.setAttribute(QNetworkRequest::RedirectPolicyAttribute, QNetworkRequest::NoLessSafeRedirectPolicy);
    req.setRawHeader("User-Agent", "Mozilla/5.0 (X11; Linux aarch64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36");

    QNetworkReply* reply = nam_->get(req);
    connect(reply, &QNetworkReply::finished, this, [this, reply, ext_id]() {
        reply->deleteLater();
        if (reply->error() != QNetworkReply::NoError) {
            setExtBusy(false);
            emit toastRequested(QStringLiteral("Download failed: %1").arg(reply->errorString()),
                                QStringLiteral("error"));
            return;
        }
        const QByteArray data = reply->readAll();
        if (data.size() < 64) {
            setExtBusy(false);
            emit toastRequested(QStringLiteral("Chrome Web Store returned an empty package"),
                                QStringLiteral("error"));
            return;
        }
        const QString tmp_dir = QStandardPaths::writableLocation(QStandardPaths::TempLocation);
        const QString crx_path = tmp_dir + QStringLiteral("/finn-ext-%1.crx").arg(ext_id);
        QFile out(crx_path);
        if (!out.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
            setExtBusy(false);
            emit toastRequested(QStringLiteral("Could not save downloaded extension"),
                                QStringLiteral("error"));
            return;
        }
        out.write(data);
        out.close();
        installExtensionPackagePath(crx_path, ext_id);
        QFile::remove(crx_path);
    });
#else
    Q_UNUSED(urlOrId);
    emit toastRequested(QStringLiteral("Chrome extensions require Qt WebEngine 6.10+"), QStringLiteral("warning"));
#endif
}

void FlourishController::installExtensionFromFile() {
    const QString path = QFileDialog::getOpenFileName(
        nullptr,
        QStringLiteral("Install Chrome Extension"),
        QStandardPaths::writableLocation(QStandardPaths::DownloadLocation),
        QStringLiteral("Chrome Extensions (*.crx *.zip);;All Files (*)"));
    if (path.isEmpty()) return;
    installExtensionPackagePath(path, QFileInfo(path).fileName());
}

void FlourishController::loadUnpackedExtension() {
    const QString dir = QFileDialog::getExistingDirectory(
        nullptr,
        QStringLiteral("Load Unpacked Chrome Extension Folder"),
        QStandardPaths::writableLocation(QStandardPaths::DownloadLocation));
    if (dir.isEmpty()) return;
    installExtensionPackagePath(dir, QFileInfo(dir).fileName());
}

void FlourishController::setExtensionEnabled(const QString& id, bool enabled) {
#if QT_CONFIG(webengine_extensions)
    if (!profile_ || !profile_->extensionManager()) return;
    auto* mgr = profile_->extensionManager();
    for (const auto& ext : mgr->extensions()) {
        if (ext.id() == id) {
            mgr->setExtensionEnabled(ext, enabled);
            refreshExtensions();
            return;
        }
    }
#else
    Q_UNUSED(id);
    Q_UNUSED(enabled);
#endif
}

void FlourishController::uninstallExtension(const QString& id) {
#if QT_CONFIG(webengine_extensions)
    if (!profile_ || !profile_->extensionManager()) return;
    auto* mgr = profile_->extensionManager();
    for (const auto& ext : mgr->extensions()) {
        if (ext.id() == id) {
            mgr->uninstallExtension(ext);
            return;
        }
    }
#else
    Q_UNUSED(id);
#endif
}

}  // namespace finn::apps
