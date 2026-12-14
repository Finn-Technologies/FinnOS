// C++20 Notes backend implementation for finn-notes.

#include "notes_controller.hpp"

#include <QByteArray>
#include <QDateTime>
#include <QDir>
#include <QStandardPaths>
#include <QVariantMap>

namespace finn::apps {

namespace {

std::filesystem::path resolve_storage_dir(const QString& override_dir) {
    if (!override_dir.isEmpty()) {
        const QByteArray bytes = override_dir.toUtf8();
        return std::filesystem::path(std::string(bytes.constData(), static_cast<std::size_t>(bytes.size())));
    }
    const QString docs = QStandardPaths::writableLocation(QStandardPaths::DocumentsLocation);
    const QString dir = (docs.isEmpty() ? QDir::homePath() : docs) + QStringLiteral("/FinnNotes");
    const QByteArray bytes = dir.toUtf8();
    return std::filesystem::path(std::string(bytes.constData(), static_cast<std::size_t>(bytes.size())));
}

QString to_qstring(std::string_view sv) {
    return QString::fromUtf8(sv.data(), static_cast<qsizetype>(sv.size()));
}

}  // namespace

NotesController::NotesController(QObject* parent, const QString& storage_dir)
    : QObject(parent), store_(resolve_storage_dir(storage_dir)) {
    syncNotesList();
}

QString NotesController::activeId() const {
    return to_qstring(store_.active_id());
}

QString NotesController::activeFilePath() const {
    return to_qstring(store_.active_file_path());
}

QString NotesController::activeTitle() const {
    return to_qstring(store_.active_title());
}

QString NotesController::activeContent() const {
    return to_qstring(store_.active_content());
}

QString NotesController::storageDir() const {
    return to_qstring(store_.storage_dir().string());
}

void NotesController::syncNotesList() {
    notes_.clear();
    notes_.reserve(static_cast<qsizetype>(store_.notes().size()));
    for (const NoteEntry& entry : store_.notes()) {
        QVariantMap m;
        m.insert(QStringLiteral("id"), to_qstring(entry.id));
        m.insert(QStringLiteral("label"), to_qstring(entry.label));
        m.insert(QStringLiteral("icon"), QStringLiteral("file-text"));
        m.insert(QStringLiteral("modified"),
                 QDateTime::fromSecsSinceEpoch(entry.modified_epoch_sec)
                     .toString(QStringLiteral("dd MMM, HH:mm")));
        notes_.append(m);
    }
}

void NotesController::emitResultToast(const NotesResult& res) {
    if (!res.message.empty()) {
        emit toastRequested(to_qstring(res.message),
                            res.severity.empty() ? QStringLiteral("info") : to_qstring(res.severity));
    }
}

void NotesController::refreshList() {
    store_.refresh_list();
    syncNotesList();
    emit listChanged();
}

bool NotesController::openNote(const QString& id) {
    const QByteArray utf8 = id.toUtf8();
    const NotesResult res = store_.open_note(
        std::string_view(utf8.constData(), static_cast<std::size_t>(utf8.size())));
    if (res.ok) {
        emit activeChanged();
    }
    emitResultToast(res);
    return res.ok;
}

bool NotesController::openExternalFile(const QString& path) {
    const QByteArray utf8 = path.toUtf8();
    const NotesResult res = store_.open_external_file(
        std::filesystem::path(std::string(utf8.constData(), static_cast<std::size_t>(utf8.size()))));
    if (res.ok) {
        syncNotesList();
        emit listChanged();
        emit activeChanged();
    }
    emitResultToast(res);
    return res.ok;
}

void NotesController::setActiveTitle(const QString& title) {
    const QByteArray utf8 = title.toUtf8();
    if (store_.set_active_title(std::string_view(utf8.constData(), static_cast<std::size_t>(utf8.size())))) {
        emit activeChanged();
    }
}

void NotesController::setActiveContent(const QString& content) {
    const QByteArray utf8 = content.toUtf8();
    if (store_.set_active_content(std::string_view(utf8.constData(), static_cast<std::size_t>(utf8.size())))) {
        emit activeChanged();
    }
}

bool NotesController::createNote() {
    const NotesResult res = store_.create_note();
    if (res.ok) {
        syncNotesList();
        emit listChanged();
        emit activeChanged();
    }
    emitResultToast(res);
    return res.ok;
}

bool NotesController::saveActive() {
    const NotesResult res = store_.save_active();
    if (res.ok) {
        syncNotesList();
        emit listChanged();
        emit activeChanged();
    }
    emitResultToast(res);
    return res.ok;
}

bool NotesController::deleteActive() {
    const NotesResult res = store_.delete_active();
    if (res.ok) {
        syncNotesList();
        emit listChanged();
        emit activeChanged();
    }
    emitResultToast(res);
    return res.ok;
}

int NotesController::countMatches(const QString& query, bool matchCase) const {
    const QByteArray q = query.toUtf8();
    return store_.count_active_matches(
        std::string_view(q.constData(), static_cast<std::size_t>(q.size())), matchCase);
}

int NotesController::replaceAll(const QString& query,
                                const QString& replacement,
                                bool matchCase) {
    const QByteArray q = query.toUtf8();
    const QByteArray r = replacement.toUtf8();
    const int count = store_.replace_all_in_active(
        std::string_view(q.constData(), static_cast<std::size_t>(q.size())),
        std::string_view(r.constData(), static_cast<std::size_t>(r.size())),
        matchCase);
    if (count > 0) {
        emit activeChanged();
    }
    return count;
}

}  // namespace finn::apps
