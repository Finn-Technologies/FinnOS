#include "agent.hpp"
#include "session/client.hpp"
#include "system/sys_files.hpp"
#include <QFileDialog>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QNetworkReply>
#include <QNetworkProxy>
#include <QSettings>

static const QStringList apps{"settings", "files", "notes", "calculator", "monitor", "store", "archive", "viewer", "capture", "flourish", "terminal"};

static const QStringList preferences{"theme dark", "theme light", "motion reduced", "motion full"};

QStringList Agent::recommendations() const {
    return {"Da7em/Golden-Inkling-2-Mini-8GB-GGUF", "Da7em/Golden-Qwen4-35B-A3B-8GB-GGUF",
            "LiquidAI/LFM3-Omni-2B"};
}

Agent::Agent(QString mcp) : desktop(std::move(mcp)) {
    QSettings s("FinnOS", "DeepSystem");
    name = s.value("name", "DeepSystem").toString();
    personality = s.value("personality", "Thoughtful, practical and concise.").toString();
    avatar = s.value("avatar", "").toString();
    model = s.value("model", recommendations().first()).toString();
    modelPath = s.value("modelPath").toString();
    base = s.value("endpoint").toString();
    connect(&desktop, &Desktop::failed, this, &Agent::finish);
    connect(&desktop, &Desktop::activated, this, [this] { finish({}); });
    connect(&desktop, &Desktop::captured, this, [this](const QString& data) {
        const auto state = QJsonDocument::fromJson(data.toUtf8()).object();
        if (!state["windows"].isArray() || !state["apps"].isArray())
            return finish(tr("Invalid desktop snapshot"));
        QStringList lines{tr("Workspace %1 · %2 × %3").arg(state["desktop"].toInt()+1)
            .arg(state["width"].toInt()).arg(state["height"].toInt())};
        QVariantList windows;
        windowIds.clear();
        for (const auto& item : state["windows"].toArray()) {
            const auto window = item.toObject();
            const int id = window["id"].toInt();
            if (id <= 0 || windows.size() >= 32) continue;
            const QString app = window["app"].toString().simplified().left(60);
            const QString title = window["title"].toString().simplified().left(90);
            const QString label = title.isEmpty() ? app : title;
            const QString suffix = window["focused"].toBool() ? tr(" (active)")
                : window["minimized"].toBool() ? tr(" (minimized)") : QString();
            lines << app + " · " + label + suffix;
            windowIds << id;
            windows << QVariantMap{{"id", id}, {"label", label}};
        }
        QStringList names;
        for (const auto& app : state["apps"].toArray()) {
            if (names.size() == 24) break;
            names << app.toObject()["name"].toString().simplified().left(40);
        }
        lines << tr("Apps (%1): %2").arg(state["apps"].toArray().size()).arg(names.join(", "));
        messages.append(QVariantMap{{"role","assistant"}, {"snapshot",true}, {"content",lines.join("\n")},
                                    {"offline",true},{"windows",windows}});
        finish({});
    });
    repaint.setSingleShot(true);
    connect(&repaint, &QTimer::timeout, this, [this] {
        if (!partial) {
            messages.append(QVariantMap{});
            partial = true;
        }
        messages.last() = QVariantMap{{"role", "assistant"}, {"content", streamed}};
        emit changed();
    });
    deadline.setSingleShot(true);
    connect(&deadline, &QTimer::timeout, this, [this] {
        stop();
        finish(tr("Request timed out."));
    });
    connect(&core, &CoreAI::ready, this, &Agent::submit);
    connect(&core, &CoreAI::failed, this, [this](QString reason) {
        if (busy) {
            stop();
            finish(reason);
        }
    });
}

void Agent::save() {
    QSettings s("FinnOS", "DeepSystem");
    s.setValue("name", name);
    s.setValue("personality", personality);
    s.setValue("avatar", avatar);
    s.setValue("endpoint", base);
    s.setValue("model", model);
    s.setValue("modelPath", modelPath);
    s.sync();
    status = s.status() == QSettings::NoError ? QString{} : tr("Cannot save preferences");
    emit changed();
}

void Agent::setEndpoint(QString value) {
    value = value.trimmed();
    if (value == base) return;
    clear();
    apiKey.clear();
    base = value;
    emit profileChanged();
}

void Agent::chooseModel() {
    QString file = QFileDialog::getOpenFileName(nullptr, tr("Choose local model"), {}, "GGUF (*.gguf)");
    if (file.isEmpty()) return;
    clear();
    modelPath = file;
    setEndpoint({});
    emit profileChanged();
}

void Agent::finish(QString message) {
    repaint.stop();
    if (partial) messages.removeLast();
    partial = complete = false;
    received = 0;
    streamed.clear();
    deadline.stop();
    busy = false;
    payload.clear();
    status = message;
    emit changed();
}

void Agent::stop() {
    desktop.cancel();
    if (pending) {
        auto reply = pending.data();
        pending.clear();
        reply->abort();
    }
    core.shutdown();
    if (busy) finish(tr("Stopped"));
}

void Agent::clear() {
    stop();
    messages.clear();
    windowIds.clear();
    conversationSource.clear();
    finish({});
}

void Agent::send(QString text) {
    text = text.trimmed();
    if (busy || text.isEmpty()) return;
    if (text.size() > 8000) return finish(tr("Please shorten your message to 8,000 characters."));
    if (text == "/snapshot") return snapshot();
    if (text.startsWith("/theme ") || text.startsWith("/motion ")) {
        const auto choice = text.mid(1).toLower();
        if (!preferences.contains(choice)) return finish(tr("Use /theme dark, /theme light, /motion reduced or /motion full"));
        messages.append(QVariantMap{{"role", "user"}, {"content", text}});
        messages.append(QVariantMap{{"role","assistant"}, {"offline",true}, {"preference",choice}});
        return finish({});
    }
    if (text.startsWith("/open ") || text.startsWith("/calc ")) {
        const auto argument = text.mid(6).trimmed();
        QVariantMap row{{"role", "assistant"}, {"offline", true}};
        if (text == "/snapshot") return snapshot();
    if (text.startsWith("/theme ") || text.startsWith("/motion ")) {
        const auto choice = text.mid(1).toLower();
        if (!preferences.contains(choice)) return finish(tr("Use /theme dark, /theme light, /motion reduced or /motion full"));
        messages.append(QVariantMap{{"role", "user"}, {"content", text}});
        messages.append(QVariantMap{{"role","assistant"}, {"offline",true}, {"preference",choice}});
        return finish({});
    }
    if (text.startsWith("/open ")) {
            if (!apps.contains(argument.toLower())) return finish(tr("Available apps: ") + apps.join(", "));
            row["action"] = argument.toLower();
            row["content"] = QString{};
        } else {
            auto result = argument.size() <= 256
                ? finn::sys::evaluate_math_expression(argument.toStdString()) : std::string{};
            if (result.empty()) return finish(tr("Enter a short expression such as /calc 24*7"));
            row["content"] = QString::fromStdString(result);
        }
        messages.append(QVariantMap{{"role", "user"}, {"content", text}});
        messages.append(row);
        return finish({});
    }
    QUrl url(base, QUrl::StrictMode);
    if (!base.isEmpty()) {
        bool local = url.host() == "127.0.0.1" || url.host() == "::1";
        if (!url.isValid() || url.host().isEmpty() || !url.userInfo().isEmpty() ||
            url.hasQuery() || url.hasFragment() || model.trimmed().isEmpty() ||
            !(url.scheme() == "https" || (local && url.scheme() == "http")))
            return finish(tr("Enter an HTTPS API base and model ID. HTTP requires a loopback IP."));
        if (apiKey.contains('\n') || apiKey.contains('\r')) return finish(tr("Invalid API key."));
        url = url.adjusted(QUrl::StripTrailingSlash);
        url.setPath(url.path() + "/chat/completions");
    }
    QString source = base.isEmpty() ? modelPath : base + "\n" + model;
    if (source != conversationSource) messages.clear();
    conversationSource = source;
    QJsonArray history;
    history.append(QJsonObject{{"role", "system"}, {"content", "You are " + name + ". " + personality +
        "\nYou can suggest opening one FinnOS app by ending with a separate line OPEN:ID. "
        "Available IDs: " + apps.join(", ") + ". You can also propose one preference with SET: followed by one of "
        + preferences.join(", ") + ". Never claim it happened. The user must confirm."}});
    int remaining = 10000 - text.size();
    qsizetype start = messages.size();
    while (start >= 2 && !messages[start-1].toMap().contains("offline") && messages[start-1].toMap()["role"] == "assistant" &&
           messages[start-2].toMap()["role"] == "user") {
        remaining -= messages[start-1].toMap()["content"].toString().size() +
                     messages[start-2].toMap()["content"].toString().size();
        if (remaining < 0) break;
        start -= 2;
    }
    messages.append(QVariantMap{{"role", "user"}, {"content", text}});
    for (; start < messages.size(); ++start) {
        auto row = messages[start].toMap();
        row.remove("action");
        row.remove("preference");
        history.append(QJsonObject::fromVariantMap(row));
    }
    payload = QJsonDocument(QJsonObject{{"messages", history}, {"model", base.isEmpty() ? "local" : model},
                                        {"max_tokens", 512}, {"stream", true}}).toJson(QJsonDocument::Compact);
    status = base.isEmpty() ? tr("Preparing CoreAI…") : tr("Contacting %1…").arg(url.host());
    busy = true;
    deadline.start(180000);
    emit changed();
    if (base.isEmpty()) core.start(modelPath);
    else submit(url, apiKey.trimmed());
}

// Only a complete reply may produce a launch suggestion. Batch token updates
// so QML need not recreate its message delegates on every generated token.
void Agent::consumeStream(QNetworkReply* reply) {
    if (!reply->header(QNetworkRequest::ContentTypeHeader).toString()
            .startsWith("text/event-stream", Qt::CaseInsensitive)) return;
    while (reply->canReadLine()) {
        auto line = reply->readLine();
        received += line.size();
        if (received > 2097152) return;
        if (!line.startsWith("data:")) continue;
        auto event = line.mid(5).trimmed();
        if (event == "[DONE]") {
            complete = true;
            return;
        }
        auto choice = QJsonDocument::fromJson(event).object()["choices"].toArray().at(0).toObject();
        QString delta = choice["delta"].toObject()["content"].toString();
        if (!delta.isEmpty()) {
            streamed += delta;
            if (!repaint.isActive()) repaint.start(80);
        }
    }
}

void Agent::submit(QUrl url, QString key) {
    QNetworkRequest request(url);
    request.setAttribute(QNetworkRequest::RedirectPolicyAttribute, QNetworkRequest::ManualRedirectPolicy);
    request.setHeader(QNetworkRequest::ContentTypeHeader, "application/json");
    if (!key.isEmpty()) request.setRawHeader("Authorization", "Bearer " + key.toUtf8());
    network.setProxy(base.isEmpty() ? QNetworkProxy::NoProxy : QNetworkProxy::DefaultProxy);
    auto reply = network.post(request, payload);
    pending = reply;
    connect(reply, &QNetworkReply::readyRead, this, [this, reply] {
        if (reply != pending) return;
        consumeStream(reply);
        if (received + reply->bytesAvailable() > 2097152) reply->abort();
    });
    connect(reply, &QNetworkReply::finished, this, [this, reply] {
        reply->deleteLater();
        if (pending != reply) return;
        pending.clear();
        if (base.isEmpty()) core.idle();
        int code = reply->attribute(QNetworkRequest::HttpStatusCodeAttribute).toInt();
        if (reply->error() || code != 200)
            return finish(code ? tr("Request failed (HTTP %1)").arg(code) : tr("Could not reach the model."));
        consumeStream(reply);
        if (!streamed.isEmpty() && !complete) return finish(tr("Reply interrupted."));
        QString answer = complete ? streamed.trimmed() : QJsonDocument::fromJson(reply->readAll()).object()["choices"]
            .toArray().at(0).toObject()["message"].toObject()["content"].toString().trimmed();
        if (answer.isEmpty()) return finish(tr("The model returned no text."));
        QVariantMap row{{"role", "assistant"}};
        QString line = answer.section('\n', -1);
        if (line.startsWith("OPEN:") && apps.contains(line.mid(5))) {
            row["action"] = line.mid(5);
            answer.chop(line.size());
            if (answer.trimmed().isEmpty()) row["offline"] = true;
        }
        if (line.startsWith("SET:") && preferences.contains(line.mid(4))) {
            row["preference"] = line.mid(4);
            answer.chop(line.size());
            if (answer.trimmed().isEmpty()) row["offline"] = true;
        }
        row["content"] = answer.trimmed();
        if (partial) messages.removeLast();
        partial = false;
        messages.append(row);
        finish({});
    });
}

void Agent::launch(QString id) {
    if (!apps.contains(id)) return;
    finn::SessionClient session;
    std::string error;
    status = session.connect(&error) && session.launch(id.toStdString(), &error)
        ? tr("Launch requested") : QString::fromStdString(error);
    emit changed();
}

void Agent::snapshot() {
    if (busy) return;
    busy = true;
    status = tr("Reading workspace…");
    emit changed();
    desktop.request();
}

void Agent::focusWindow(int id) {
    if (busy || id <= 0 || !windowIds.contains(id)) return;
    busy = true;
    status = tr("Switching windows…");
    emit changed();
    desktop.request(id);
}
