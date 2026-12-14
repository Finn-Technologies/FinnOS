#pragma once
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QProcess>
#include <QTimer>
#include "common/paths.hpp"

// One short-lived local MCP session per explicit request. No image or
// coordinate-based tools are exposed to the language model.
class Desktop : public QObject {
    Q_OBJECT
public:
    explicit Desktop(QString executable = QString::fromLatin1(finn::kMcpBinary))
        : program(std::move(executable)) {
        timeout.setSingleShot(true);
        connect(&timeout, &QTimer::timeout, this, [this] { process.kill(); });
        connect(&process, &QProcess::errorOccurred, this, [this](QProcess::ProcessError e) {
            if (e == QProcess::FailedToStart) {
                timeout.stop();
                emit failed(tr("FinnOS desktop unavailable"));
            }
        });
        connect(&process, &QProcess::readyReadStandardOutput, this, [this] {
            buffer += process.readAllStandardOutput();
            if (buffer.size() > 2097152) process.kill();
        });
        connect(&process, &QProcess::finished, this, [this](int code, QProcess::ExitStatus exit) {
            timeout.stop();
            if (cancelled) return;
            buffer += process.readAllStandardOutput();
            const auto response = parse(buffer);
            if (code || exit != QProcess::NormalExit || response.isEmpty()) {
                emit failed(tr("Desktop unavailable. Check your FinnOS session."));
                return;
            }
            if (snapshot) emit captured(response);
            else emit activated();
        });
    }
    static QString parse(const QByteArray& bytes) {
        bool initialized = false;
        for (const auto& line : bytes.split('\n')) {
            auto msg = QJsonDocument::fromJson(line).object();
            auto result = msg.value("result").toObject();
            if (msg.value("jsonrpc") != "2.0" || msg.contains("error") || result.value("isError").toBool()) return {};
            if (msg.value("id").toInt() == 1) initialized = result.contains("protocolVersion");
            if (initialized && msg.value("id").toInt() == 2) {
                const auto part = result.value("content").toArray().at(0).toObject();
                if (part.value("type") == "text") return part.value("text").toString();
            }
        }
        return {};
    }
    void cancel() {
        cancelled = true;
        timeout.stop();
        if (process.state() != QProcess::NotRunning) {
            process.kill();
            process.waitForFinished(500);
        }
    }
    void request(int focusId = 0) {
        cancel();
        cancelled = false;
        snapshot = focusId == 0;
        buffer.clear();
        process.start(program, QStringList{});
        timeout.start(5000);
        process.write(R"({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"DeepSystem","version":"1"}}})" "\n");
        process.write(R"({"jsonrpc":"2.0","method":"notifications/initialized"})" "\n");
        QJsonObject args;
        if (!snapshot) args["steps"] = QJsonArray{QJsonObject{{"action", "focus"}, {"id", focusId}}};
        QJsonObject params{{"name", snapshot ? "system_snapshot" : "desktop_actions"}, {"arguments", args}};
        process.write(QJsonDocument(QJsonObject{{"jsonrpc","2.0"},{"method","tools/call"},
                                              {"id",2},{"params",params}}).toJson(QJsonDocument::Compact) + '\n');
        process.closeWriteChannel();
    }
    ~Desktop() override { cancel(); }
signals:
    void captured(QString text);
    void activated();
    void failed(QString reason);
private:
    QString program;
    QProcess process;
    QTimer timeout;
    QByteArray buffer;
    bool cancelled = false;
    bool snapshot = false;
};
