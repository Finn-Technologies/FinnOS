// C++20 Notes backend for finn-notes (real Markdown/UTF-8 files on disk).

#ifndef FINN_APPS_NOTES_CONTROLLER_HPP
#define FINN_APPS_NOTES_CONTROLLER_HPP

#include "notes_core.hpp"

#include <QObject>
#include <QString>
#include <QVariantList>

namespace finn::apps {

class NotesController : public QObject {
    Q_OBJECT

    Q_PROPERTY(QVariantList notesList READ notesList NOTIFY listChanged)
    Q_PROPERTY(QString activeId READ activeId NOTIFY activeChanged)
    Q_PROPERTY(QString activeFilePath READ activeFilePath NOTIFY activeChanged)
    Q_PROPERTY(bool isExternal READ isExternal NOTIFY activeChanged)
    Q_PROPERTY(QString activeTitle READ activeTitle WRITE setActiveTitle NOTIFY activeChanged)
    Q_PROPERTY(QString activeContent READ activeContent WRITE setActiveContent NOTIFY activeChanged)
    Q_PROPERTY(bool dirty READ dirty NOTIFY activeChanged)
    Q_PROPERTY(int wordCount READ wordCount NOTIFY activeChanged)
    Q_PROPERTY(int lineCount READ lineCount NOTIFY activeChanged)
    Q_PROPERTY(QString storageDir READ storageDir CONSTANT)

public:
    explicit NotesController(QObject* parent = nullptr, const QString& storage_dir = {});

    QVariantList notesList() const { return notes_; }
    QString activeId() const;
    QString activeFilePath() const;
    bool isExternal() const { return store_.is_external(); }
    QString activeTitle() const;
    void setActiveTitle(const QString& title);
    QString activeContent() const;
    void setActiveContent(const QString& content);
    bool dirty() const { return store_.dirty(); }
    int wordCount() const { return store_.word_count(); }
    int lineCount() const { return store_.line_count(); }
    QString storageDir() const;

    Q_INVOKABLE void refreshList();
    Q_INVOKABLE bool openNote(const QString& id);
    Q_INVOKABLE bool openExternalFile(const QString& path);
    Q_INVOKABLE bool createNote();
    Q_INVOKABLE bool saveActive();
    Q_INVOKABLE bool deleteActive();
    Q_INVOKABLE int countMatches(const QString& query, bool matchCase = false) const;
    Q_INVOKABLE int replaceAll(const QString& query,
                               const QString& replacement,
                               bool matchCase = false);

signals:
    void listChanged();
    void activeChanged();
    void toastRequested(const QString& message, const QString& severity);

private:
    void syncNotesList();
    void emitResultToast(const NotesResult& res);

    NotesStore store_;
    QVariantList notes_;
};

}  // namespace finn::apps

#endif  // FINN_APPS_NOTES_CONTROLLER_HPP
