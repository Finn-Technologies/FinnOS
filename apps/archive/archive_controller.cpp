// C++20 Ark-grade Archive Manager implementation for finn-archive.

#include "archive_controller.hpp"

#include <QDir>
#include <QCoreApplication>
#include <QFileInfo>
#include <QProcess>
#include <QStandardPaths>
#include <QVariantMap>

namespace finn::apps {

ArchiveController::ArchiveController(QObject* parent) : QObject(parent) {
    if (!QCoreApplication::arguments().contains("--screenshot")) scanLocalArchives();
}

QString ArchiveController::archiveName() const {
    return archive_path_.isEmpty() ? QStringLiteral("No Archive Open")
                                   : QFileInfo(archive_path_).fileName();
}

void ArchiveController::scanLocalArchives() {
    recent_archives_.clear();
    const QStringList dirs = {
        QStandardPaths::writableLocation(QStandardPaths::DownloadLocation),
        QDir::homePath(),
        QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation),
    };
    const QStringList globs = {
        QStringLiteral("*.zip"), QStringLiteral("*.tar.gz"), QStringLiteral("*.tgz"),
        QStringLiteral("*.tar.xz"), QStringLiteral("*.tar.zst"), QStringLiteral("*.tar"),
    };
    QStringList seen;
    for (const QString& d : dirs) {
        if (d.isEmpty() || !QDir(d).exists()) continue;
        for (const QFileInfo& fi : QDir(d).entryInfoList(globs, QDir::Files, QDir::Time)) {
            if (seen.contains(fi.absoluteFilePath())) continue;
            seen.append(fi.absoluteFilePath());
            QVariantMap m;
            m.insert(QStringLiteral("name"), fi.fileName());
            m.insert(QStringLiteral("path"), fi.absoluteFilePath());
            m.insert(QStringLiteral("sizeText"),
                     QStringLiteral("%1 KB").arg(std::max<qint64>(1, fi.size() / 1024)));
            recent_archives_.append(m);
        }
    }
    emit recentChanged();
}

// All archive subprocess work runs through here, off the UI thread. The
// previous implementation used QProcess::execute / waitForFinished, which
// froze the window for the entire extract/create (and up to 5 s merely
// listing a slow archive). `busy` gates the QML actions so a second job
// cannot be started into the same output directory.
bool ArchiveController::startJob(const QString& program, const QStringList& args,
                                JobKind kind, const QString& target) {
    if (busy_) {
        emit toastRequested(QStringLiteral("Another archive operation is still running"),
                            QStringLiteral("warning"));
        return false;
    }
    busy_ = true;
    emit busyChanged();

    auto finish = [this](JobKind k, const QString& t, bool ok, const QByteArray& output) {
        if (job_) {
            job_->disconnect();
            job_->deleteLater();
            job_ = nullptr;
        }
        busy_ = false;
        emit busyChanged();
        switch (k) {
            case JobKind::Open:
                if (ok) {
                    const QStringList lines =
                        QString::fromUtf8(output).split(QLatin1Char('\n'), Qt::SkipEmptyParts);
                    for (const QString& line : lines) {
                        QVariantMap m;
                        m.insert(QStringLiteral("name"), line);
                        m.insert(QStringLiteral("isDir"), line.endsWith(QLatin1Char('/')));
                        entries_.append(m);
                    }
                }
                emit archiveChanged();
                break;
            case JobKind::Extract:
                emit toastRequested(ok ? QStringLiteral("Extracted to %1").arg(t)
                                       : QStringLiteral("Extraction failed"),
                                    ok ? QStringLiteral("success") : QStringLiteral("error"));
                break;
            case JobKind::Create:
                if (ok) {
                    scanLocalArchives();
                    openArchive(t);
                    emit toastRequested(QStringLiteral("Created %1").arg(QFileInfo(t).fileName()),
                                        QStringLiteral("success"));
                } else {
                    emit toastRequested(QStringLiteral("Could not create archive"),
                                        QStringLiteral("error"));
                }
                break;
        }
    };

    job_ = new QProcess(this);
    connect(job_, &QProcess::finished, this,
            [this, kind, target, finish](int exit_code, QProcess::ExitStatus status) {
                const bool ok = status == QProcess::NormalExit && exit_code == 0;
                const QByteArray out = job_ ? job_->readAllStandardOutput() : QByteArray();
                finish(kind, target, ok, out);
            });
    connect(job_, &QProcess::errorOccurred, this,
            [kind, target, finish](QProcess::ProcessError error) {
                if (error == QProcess::FailedToStart) finish(kind, target, false, {});
            });
    job_->start(program, args);
    return true;
}

void ArchiveController::openArchive(const QString& path) {
    QFileInfo fi(path);
    if (!fi.exists()) {
        emit toastRequested(QStringLiteral("Archive not found"), QStringLiteral("warning"));
        return;
    }
    archive_path_ = fi.absoluteFilePath();
    entries_.clear();
    emit archiveChanged();

    if (archive_path_.endsWith(QStringLiteral(".zip"), Qt::CaseInsensitive)) {
        startJob(QStringLiteral("unzip"), {QStringLiteral("-Z1"), archive_path_},
                 JobKind::Open, archive_path_);
    } else {
        startJob(QStringLiteral("tar"), {QStringLiteral("-tf"), archive_path_},
                 JobKind::Open, archive_path_);
    }
}

void ArchiveController::extractToDownloads() {
    if (archive_path_.isEmpty()) return;
    const QFileInfo fi(archive_path_);
    QString base = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
    if (base.isEmpty()) base = QDir::homePath();
    const QString out_dir = QDir(base).filePath(fi.completeBaseName());
    QDir().mkpath(out_dir);

    if (archive_path_.endsWith(QStringLiteral(".zip"), Qt::CaseInsensitive)) {
        startJob(QStringLiteral("unzip"),
                 {QStringLiteral("-o"), archive_path_, QStringLiteral("-d"), out_dir},
                 JobKind::Extract, out_dir);
    } else {
        startJob(QStringLiteral("tar"),
                 {QStringLiteral("-xf"), archive_path_, QStringLiteral("-C"), out_dir},
                 JobKind::Extract, out_dir);
    }
}

void ArchiveController::createArchiveFromHome(const QString& name) {
    const QString clean = name.trimmed().isEmpty() ? QStringLiteral("Documents-backup") : name.trimmed();
    QString base = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
    if (base.isEmpty()) base = QDir::homePath();
    QDir().mkpath(base);
    const QString docs = QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation);
    const QString src = (!docs.isEmpty() && QDir(docs).exists()) ? docs : QDir::homePath();
    const QFileInfo sfi(src);

    // zstd at level 3 with all threads compresses several times faster than
    // single-threaded gzip and decompresses faster still on the next open;
    // fall back to gzip only where zstd is absent.
    const bool has_zstd = !QStandardPaths::findExecutable(QStringLiteral("zstd")).isEmpty();
    const QString out_path = QDir(base).filePath(clean + (has_zstd ? QStringLiteral(".tar.zst")
                                                                    : QStringLiteral(".tar.gz")));
    const QStringList args = has_zstd
        ? QStringList{QStringLiteral("-I"), QStringLiteral("zstd -T0 -3"),
                      QStringLiteral("-cf"), out_path,
                      QStringLiteral("-C"), sfi.absolutePath(), sfi.fileName()}
        : QStringList{QStringLiteral("-czf"), out_path,
                      QStringLiteral("-C"), sfi.absolutePath(), sfi.fileName()};
    startJob(QStringLiteral("tar"), args, JobKind::Create, out_path);
}

}  // namespace finn::apps
