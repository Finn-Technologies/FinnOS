#pragma once
#include <QProcess>
#include <QTemporaryDir>
#include <QTimer>
#include <QUrl>

class CoreAI : public QObject {
    Q_OBJECT
public:
    CoreAI();
    ~CoreAI() override;
    void start(const QString& path);
    void idle();
    void shutdown();
signals:
    void ready(QUrl url, QString token);
    void failed(QString reason);
private:
    QTemporaryDir runtime;
    QProcess worker;
    QTimer unload;
    QString loaded, token;
    QUrl address;
    QByteArray log;
    bool listening = false;
};
