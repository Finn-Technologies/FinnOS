#pragma once
#include <QNetworkAccessManager>
#include <QPointer>
#include <QTimer>
#include <QVariant>
#include "coreai.hpp"
#include "desktop.hpp"

class Agent : public QObject {
    Q_OBJECT
    Q_PROPERTY(QString name MEMBER name NOTIFY profileChanged)
    Q_PROPERTY(QString personality MEMBER personality NOTIFY profileChanged)
    Q_PROPERTY(QString avatar MEMBER avatar NOTIFY profileChanged)
    Q_PROPERTY(QString endpoint READ endpoint WRITE setEndpoint NOTIFY profileChanged)
    Q_PROPERTY(QString model MEMBER model NOTIFY profileChanged)
    Q_PROPERTY(QString apiKey MEMBER apiKey NOTIFY profileChanged)
    Q_PROPERTY(QString modelPath MEMBER modelPath NOTIFY profileChanged)
    Q_PROPERTY(QString status MEMBER status NOTIFY changed)
    Q_PROPERTY(bool busy MEMBER busy NOTIFY changed)
    Q_PROPERTY(QVariantList messages MEMBER messages NOTIFY changed)
    Q_PROPERTY(QStringList recommendations READ recommendations CONSTANT)
public:
    explicit Agent(QString mcp = QString::fromLatin1(finn::kMcpBinary));
    Q_INVOKABLE void send(QString text);
    Q_INVOKABLE void act(const QString& action, const QString& text);
    Q_INVOKABLE void change(const QString& instruction, const QString& text);
    Q_INVOKABLE void stop();
    Q_INVOKABLE void clear();
    Q_INVOKABLE void save();
    Q_INVOKABLE void chooseModel();
    Q_INVOKABLE void snapshot();
    Q_INVOKABLE void focusWindow(int id);
    Q_INVOKABLE void launch(QString id);
    QStringList recommendations() const;
    QString endpoint() const { return base; }
    void setEndpoint(QString value);
signals:
    void profileChanged();
    void changed();
private:
    void submit(QUrl url, QString key);
    void finish(QString message);
    QString name, personality, avatar, base, model, apiKey, modelPath, status;
    QString conversationSource;
    QString actionInstruction;
    bool busy = false;
    QVariantList messages;
    void consumeStream(QNetworkReply* reply);
    QByteArray payload;
    QString streamed;
    QTimer repaint;
    bool partial = false;
    bool complete = false;
    qint64 received = 0;
    Desktop desktop;
    QList<int> windowIds;
    CoreAI core;
    QNetworkAccessManager network;
    QPointer<QNetworkReply> pending;
    QTimer deadline;
};
