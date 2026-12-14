#include "agent.hpp"
#include <QtTest>
#include <QTcpServer>
#include <QTcpSocket>

class Test : public QObject {
    Q_OBJECT
    QTemporaryDir home;
private slots:
    void initTestCase() {
        QVERIFY(home.isValid());
        QSettings::setDefaultFormat(QSettings::IniFormat);
        QSettings::setPath(QSettings::IniFormat, QSettings::UserScope, home.path());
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
        a.send("Open notes");
        QTRY_VERIFY(server.hasPendingConnections());
        auto socket = server.nextPendingConnection();
        QTRY_VERIFY(socket->bytesAvailable());
        auto data = socket->readAll();
        QVERIFY(data.contains("POST /v1/chat/completions"));
        QVERIFY(data.contains("Bearer secret"));
        socket->write("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n"
                      R"({"choices":[{"message":{"content":"Sure\nOPEN:notes"}}]})");
        socket->disconnectFromHost();
        QTRY_VERIFY(!a.property("busy").toBool());
        QCOMPARE(a.property("messages").toList().last().toMap()["action"].toString(), "notes");
        a.send("Next");
        a.stop();
        QVERIFY(!a.property("busy").toBool());
        a.setEndpoint("");
        QVERIFY(a.property("apiKey").toString().isEmpty());
        QVERIFY(a.property("messages").toList().isEmpty());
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
