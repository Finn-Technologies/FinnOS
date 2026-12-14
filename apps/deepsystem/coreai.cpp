#include "coreai.hpp"
#include <QFile>
#include <QTcpServer>
#include <QUuid>

CoreAI::CoreAI() {
    unload.setSingleShot(true);
    connect(&unload, &QTimer::timeout, this, &CoreAI::shutdown);
    worker.setProcessChannelMode(QProcess::MergedChannels);
    connect(&worker, &QProcess::readyRead, this, [this] {
        log = (log + worker.readAll()).right(8192);
        // Wait for this child's bind confirmation before sending private text.
        if (!loaded.isEmpty() && !listening && log.contains("listening on http://127.0.0.1:" + QByteArray::number(address.port()))) {
            listening = true;
            emit ready(address, token);
        }
    });
    connect(&worker, &QProcess::errorOccurred, this, [this](QProcess::ProcessError e) {
        if (e == QProcess::FailedToStart) {
            loaded.clear();
            emit failed(tr("Install llama-server to run a local GGUF."));
        }
    });
    connect(&worker, &QProcess::finished, this, [this] {
        if (loaded.isEmpty()) return;
        loaded.clear();
        emit failed(tr("CoreAI stopped. Check model compatibility and available memory."));
    });
}

CoreAI::~CoreAI() { shutdown(); }
void CoreAI::idle() { unload.start(120000); }

void CoreAI::shutdown() {
    unload.stop();
    loaded.clear();
    listening = false;
    if (worker.state() != QProcess::NotRunning) {
        worker.kill();
        worker.waitForFinished(1000);
    }
}

void CoreAI::start(const QString& path) {
    unload.stop();
    if (listening && loaded == path && worker.state() == QProcess::Running) {
        emit ready(address, token);
        return;
    }
    shutdown();
    QFile model(path);
    if (path.isEmpty() || !model.open(QIODevice::ReadOnly) || model.read(4) != "GGUF") {
        emit failed(tr("Choose a readable GGUF model first."));
        return;
    }
    QTcpServer port;
    QFile secret(runtime.filePath("key"));
    if (!runtime.isValid() || !port.listen(QHostAddress::LocalHost, 0) ||
        !secret.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
        emit failed(tr("Cannot create a private local session."));
        return;
    }
    token = QUuid::createUuid().toString(QUuid::WithoutBraces);
    if (secret.write(token.toUtf8()) != token.size() || !secret.flush()) {
        emit failed(tr("Cannot save the local session key."));
        return;
    }
    secret.close();
    QString number = QString::number(port.serverPort());
    address = QUrl("http://127.0.0.1:" + number + "/v1/chat/completions");
    loaded = path;
    log.clear();
    port.close();
    // A shell's llama-server defaults must not enable tools or change bind settings.
    auto env = QProcessEnvironment::systemEnvironment();
    for (const auto& name : env.keys()) {
        if (name.startsWith("LLAMA_ARG_")) env.remove(name);
    }
    worker.setProcessEnvironment(env);
    worker.start("llama-server", {"--model", path, "--host", "127.0.0.1", "--port", number,
        "--api-key-file", secret.fileName(), "--parallel", "1", "--ctx-size", "4096",
        "--poll", "0", "--no-webui", "--no-warmup"});
}
