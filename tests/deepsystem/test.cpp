#include "agent.hpp"
#include <QtTest>
#include <QTcpServer>
#include <QTcpSocket>

class Test : public QObject {
    Q_OBJECT
    QTemporaryDir home;

    static void exchange(Agent& agent, QTcpServer& server, const QString& prompt,
                         const QString& answer, QJsonArray& messages,
                         const QString& action = {}, QString* system = nullptr) {
        const auto key = agent.property("apiKey").toByteArray();
        if (action.isEmpty()) agent.send(prompt);
        else QVERIFY(QMetaObject::invokeMethod(&agent, "act", Q_ARG(QString, action), Q_ARG(QString, prompt)));
        QTRY_VERIFY(server.hasPendingConnections());
        auto socket = server.nextPendingConnection();
        QTRY_VERIFY(socket->canReadLine());
        QVERIFY(socket->readLine().startsWith("POST /v1/chat/completions "));
        int length = 0;
        QByteArray authorization;
        while (true) {
            QTRY_VERIFY(socket->canReadLine());
            const auto line = socket->readLine().trimmed();
            if (line.isEmpty()) break;
            const auto separator = line.indexOf(':');
            const auto header = line.left(separator).toLower();
            const auto value = line.mid(separator + 1).trimmed();
            if (header == "content-length") length = value.toInt();
            if (header == "authorization") authorization = value;
        }
        QCOMPARE(authorization, key.isEmpty() ? QByteArray{} : "Bearer " + key);
        QVERIFY(length > 0);
        QTRY_VERIFY(socket->bytesAvailable() >= length);
        const auto body = QJsonDocument::fromJson(socket->read(length)).object();
        messages = body["messages"].toArray();
        QCOMPARE(messages.at(0).toObject()["role"].toString(), "system");
        if (system) *system = messages.at(0).toObject()["content"].toString();
        messages.removeFirst();
        const QJsonObject message{{"content", answer}};
        const QJsonObject reply{{"choices", QJsonArray{QJsonObject{{"message", message}}}}};
        socket->write("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
        socket->write(QJsonDocument(reply).toJson(QJsonDocument::Compact));
        socket->disconnectFromHost();
        QTRY_VERIFY(!agent.property("busy").toBool());
    }

private slots:
    void initTestCase() {
        QVERIFY(home.isValid());
        QSettings::setDefaultFormat(QSettings::IniFormat);
        QSettings::setPath(QSettings::IniFormat, QSettings::UserScope, home.path());
        QSettings::setPath(QSettings::NativeFormat, QSettings::UserScope, home.path());
    }
    void validation() {
        Agent a;
        QCOMPARE(a.recommendations().size(), 3);
        QCOMPARE(a.property("model").toString(), a.recommendations().first());
        a.send("hello");
        QVERIFY(!a.property("busy").toBool());
        QVERIFY(!a.property("status").toString().isEmpty());
        a.setEndpoint("http://example.org/v1");
        a.send("hello");
        QVERIFY(a.property("messages").toList().isEmpty());
    }
    void offline() {
        Agent a;
        a.send("/calc 24*7");
        QCOMPARE(a.property("messages").toList().last().toMap()["content"].toString(), "168");
        a.send("/open notes");
        QCOMPARE(a.property("messages").toList().last().toMap()["action"].toString(), "notes");
        a.send("/open notes extra");
        QCOMPARE(a.property("messages").toList().size(), 4);
        a.send("/theme dark");
        QCOMPARE(a.property("messages").toList().last().toMap()["preference"].toString(), "theme dark");
        a.send("/motion invalid");
        QCOMPARE(a.property("messages").toList().size(), 6);
    }
    void workspace() {
        Agent a(QFINDTESTDATA("mock-mcp.py"));
        a.snapshot();
        QTRY_VERIFY(!a.property("busy").toBool());
        const auto rows = a.property("messages").toList();
        QCOMPARE(rows.size(), 1);
        const auto snapshot = rows.first().toMap();
        QVERIFY(snapshot["offline"].toBool());
        QVERIFY(snapshot["content"].toString().contains("Weekly plan"));
        QVERIFY(snapshot["content"].toString().contains("Workspace 2"));
        a.focusWindow(42);
        QVERIFY(!a.property("busy").toBool());
        a.focusWindow(12);
        QVERIFY(a.property("busy").toBool());
        QTRY_VERIFY(!a.property("busy").toBool());
        QVERIFY(a.property("status").toString().isEmpty());
        a.clear();
        a.focusWindow(12);
        QVERIFY(!a.property("busy").toBool());
    }
    void endpoint() {
        QTcpServer server;
        QVERIFY(server.listen(QHostAddress::LocalHost));
        Agent a;
        a.setEndpoint("http://127.0.0.1:" + QString::number(server.serverPort()) + "/v1");
        a.setProperty("apiKey", "secret");
        QJsonArray messages;
        exchange(a, server, "Open notes", "Sure\nOPEN:notes", messages);
        QCOMPARE(a.property("messages").toList().last().toMap()["action"].toString(), "notes");
        a.send("Next");
        a.stop();
        QVERIFY(!a.property("busy").toBool());
        a.setEndpoint("");
        QVERIFY(a.property("apiKey").toString().isEmpty());
        QVERIFY(a.property("messages").toList().isEmpty());
    }
    void historyAcrossOfflineActions() {
        QTcpServer server;
        QVERIFY(server.listen(QHostAddress::LocalHost));
        Agent a(QFINDTESTDATA("mock-mcp.py"));
        a.setEndpoint("http://127.0.0.1:" + QString::number(server.serverPort()) + "/v1");
        QJsonArray messages;
        exchange(a, server, "Remember Orion", "Got it.\nOPEN:notes", messages);
        a.send("/calc 24*7");
        a.send("/open files");
        a.send("/theme dark");
        a.send("/snapshot");
        QTRY_VERIFY(!a.property("busy").toBool());
        QVERIFY(a.property("messages").toList().last().toMap()["snapshot"].toBool());
        exchange(a, server, "What was my word?", "Orion", messages);
        const QJsonArray expected{
            QJsonObject{{"role", "user"}, {"content", "Remember Orion"}},
            QJsonObject{{"role", "assistant"}, {"content", "Got it."}},
            QJsonObject{{"role", "user"}, {"content", "What was my word?"}}};
        QCOMPARE(messages, expected);
    }
    void offlineFirst() {
        QTcpServer server;
        QVERIFY(server.listen(QHostAddress::LocalHost));
        Agent a;
        a.setEndpoint("http://127.0.0.1:" + QString::number(server.serverPort()) + "/v1");
        a.send("/calc 24*7");
        QJsonArray messages;
        exchange(a, server, "Hello", "Welcome", messages);
        const QJsonArray expected{QJsonObject{{"role", "user"}, {"content", "Hello"}}};
        QCOMPARE(messages, expected);
        QCOMPARE(a.property("messages").toList().size(), 4);
    }
    void historyBoundaries() {
        QTcpServer server;
        QVERIFY(server.listen(QHostAddress::LocalHost));
        Agent a;
        a.setEndpoint("http://127.0.0.1:" + QString::number(server.serverPort()) + "/v1");
        QJsonArray messages;
        exchange(a, server, "Old", "Turn", messages);
        const QString recent(1998, 'r');
        exchange(a, server, recent, "OK", messages);
        a.send("/motion reduced");
        exchange(a, server, "No reply", "", messages);
        QVERIFY(!a.property("status").toString().isEmpty());
        const QString current(8000, 'c');
        exchange(a, server, current, "Done", messages);
        const QJsonArray expected{
            QJsonObject{{"role", "user"}, {"content", recent}},
            QJsonObject{{"role", "assistant"}, {"content", "OK"}},
            QJsonObject{{"role", "user"}, {"content", current}}};
        QCOMPARE(messages, expected);

        a.setProperty("model", "another-model");
        exchange(a, server, "New model", "Hello", messages);
        QCOMPARE(messages.size(), 1);
        QCOMPARE(a.property("messages").toList().size(), 2);
    }
    void writingAction() {
        QTcpServer server;
        QVERIFY(server.listen(QHostAddress::LocalHost));
        Agent a;
        a.setEndpoint("http://127.0.0.1:" + QString::number(server.serverPort()) + "/v1");
        QJsonArray messages;
        QString system;
        exchange(a, server, "/open notes", "Notes", messages, "rewrite", &system);
        QVERIFY(system.contains("Rewrite the text"));
        QCOMPARE(messages.size(), 1);
        QCOMPARE(messages.at(0).toObject()["content"].toString(), "/open notes");
        const auto transcript = a.property("messages").toList();
        QCOMPARE(transcript.size(), 2);
        QCOMPARE(transcript.at(0).toMap()["role"].toString(), "user");
        QCOMPARE(transcript.at(1).toMap()["content"].toString(), "Notes");
        exchange(a, server, "Shorter", "Short", messages);
        QCOMPARE(messages.size(), 3);
        QCOMPARE(messages.at(2).toObject()["content"].toString(), "Shorter");
        exchange(a, server, "Whole note", "Friendlier note", messages, "friendly", &system);
        QVERIFY(system.contains("warm, friendly tone"));
        QCOMPARE(messages.last().toObject()["content"].toString(), "Whole note");
        exchange(a, server, "Whole note", "|- a\n|- b", messages, "keypoints", &system);
        QVERIFY(system.contains("bulleted list"));
        exchange(a, server, "Whole note", "| a | b |", messages, "table", &system);
        QVERIFY(system.contains("Markdown table"));
        exchange(a, server, "Guten Morgen", "Good morning", messages, "translate", &system);
        QVERIFY(system.contains("Translate the text"));
        exchange(a, server, "Whole note", "Kurz", messages, "concise", &system);
        QVERIFY(system.contains("as concise as possible"));
    }
    void inference() {
        if (!qEnvironmentVariableIsSet("FINN_TEST_GGUF")) QSKIP("Set FINN_TEST_GGUF");
        Agent a;
        a.setProperty("modelPath", qEnvironmentVariable("FINN_TEST_GGUF"));
        for (int i = 0; i < 2; ++i) {
            QElapsedTimer timer;
            timer.start();
            a.send("Tell a short story.");
            QTRY_VERIFY_WITH_TIMEOUT(!a.property("busy").toBool(), 60000);
            qInfo() << timer.elapsed() << "ms" << a.property("status");
            QCOMPARE(a.property("messages").toList().size(), 2*(i+1));
        }
    }
};
QTEST_GUILESS_MAIN(Test)
#include "test.moc"
