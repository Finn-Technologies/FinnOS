#include "shell/core/notification_service.hpp"

#include <QCoreApplication>
#include <QDBusError>
#include <QDebug>
#include <QRegularExpression>

namespace finn::shell {

namespace {

constexpr int kUrgencyCritical = 2;
constexpr int kMaxIconNameChars = 64;

bool isThemeIconName(const QString& name) {
    static const QRegularExpression kName(QStringLiteral("^[A-Za-z0-9][A-Za-z0-9._-]*$"));
    return name.size() <= kMaxIconNameChars && kName.match(name).hasMatch();
}

QString trimmedTo(QString text, int max_chars) {
    text = text.trimmed();
    if (text.size() > max_chars) {
        text.truncate(max_chars - 1);
        text += QChar(0x2026);
    }
    return text;
}

}  // namespace

QString plainNotificationText(const QString& text, int max_chars) {
    static const QRegularExpression kLineBreak(
        QStringLiteral("<br\\s*/?>"), QRegularExpression::CaseInsensitiveOption);
    static const QRegularExpression kMarkup(
        QStringLiteral("</?(?:b|i|u|a|img)(?:\\s[^>]*)?/?>"),
        QRegularExpression::CaseInsensitiveOption);

    QString out = text;
    out.replace(kLineBreak, QStringLiteral("\n"));
    out.replace(kMarkup, QString());
    // &amp; last, so "&amp;lt;" decodes to the literal text "&lt;", not "<".
    out.replace(QStringLiteral("&lt;"), QStringLiteral("<"));
    out.replace(QStringLiteral("&gt;"), QStringLiteral(">"));
    out.replace(QStringLiteral("&quot;"), QStringLiteral("\""));
    out.replace(QStringLiteral("&apos;"), QStringLiteral("'"));
    out.replace(QStringLiteral("&amp;"), QStringLiteral("&"));
    return trimmedTo(out, max_chars);
}

QString notificationIconName(const QString& app_icon, const QVariantMap& hints) {
    if (isThemeIconName(app_icon)) return app_icon;
    QString entry = hints.value(QStringLiteral("desktop-entry")).toString();
    if (entry.endsWith(QLatin1String(".desktop"))) entry.chop(8);
    if (isThemeIconName(entry)) return entry;
    return QStringLiteral("info");
}

NotificationService::NotificationService(NotificationListModel* model, QObject* parent)
    : QObject(parent), model_(model) {
    connect(model_, &NotificationListModel::closed, this, &NotificationService::notificationClosed);
}

bool NotificationService::registerOn(const QDBusConnection& bus, const QString& service) {
    if (!bus.isConnected()) {
        qWarning("Notifications: no D-Bus session bus; desktop notifications from applications are unavailable");
        return false;
    }
    // Object first, name second: no call can arrive before it can be answered.
    // QDBusConnection methods are non-const, hence the local copy.
    QDBusConnection conn = bus;
    new NotificationsAdaptor(this);
    if (!conn.registerObject(QString::fromLatin1(kNotificationsPath), this,
                             QDBusConnection::ExportAdaptors)) {
        qWarning("Notifications: could not export %s", kNotificationsPath);
        return false;
    }
    if (!conn.registerService(service)) {
        qWarning().noquote() << "Notifications: could not own" << service
                             << "(another notification daemon is running?):"
                             << conn.lastError().message();
        conn.unregisterObject(QString::fromLatin1(kNotificationsPath));
        return false;
    }
    return true;
}

QStringList NotificationService::getCapabilities() const {
    return {QStringLiteral("body")};
}

quint32 NotificationService::notify(const QString& app_name, quint32 replaces_id,
                                    const QString& app_icon, const QString& summary,
                                    const QString& body, const QStringList& /*actions*/,
                                    const QVariantMap& hints, int expire_timeout) {
    // -1 asks for the server default; critical notifications must not vanish
    // before the user has seen them.
    int timeout_ms = expire_timeout;
    if (timeout_ms < 0) {
        timeout_ms = hints.value(QStringLiteral("urgency")).toInt() == kUrgencyCritical
            ? 0
            : kDefaultNotificationTimeoutMs;
    }
    return model_->push(trimmedTo(app_name, kMaxNotificationAppNameChars), replaces_id,
                        notificationIconName(app_icon, hints),
                        plainNotificationText(summary, kMaxNotificationSummaryChars),
                        plainNotificationText(body, kMaxNotificationBodyChars), timeout_ms);
}

void NotificationService::closeNotification(quint32 id) {
    // An unknown id is not an error in the spec; the client may be late.
    model_->close(id, NotificationCloseReason::Closed);
}

NotificationsAdaptor::NotificationsAdaptor(NotificationService* service)
    : QDBusAbstractAdaptor(service), service_(service) {
    connect(service_, &NotificationService::notificationClosed, this,
            &NotificationsAdaptor::NotificationClosed);
}

QStringList NotificationsAdaptor::GetCapabilities() {
    return service_->getCapabilities();
}

uint NotificationsAdaptor::Notify(const QString& app_name, uint replaces_id,
                                  const QString& app_icon, const QString& summary,
                                  const QString& body, const QStringList& actions,
                                  const QVariantMap& hints, int expire_timeout) {
    return service_->notify(app_name, replaces_id, app_icon, summary, body, actions, hints,
                            expire_timeout);
}

void NotificationsAdaptor::CloseNotification(uint id) {
    service_->closeNotification(id);
}

QString NotificationsAdaptor::GetServerInformation(QString& vendor, QString& version,
                                                   QString& spec_version) {
    vendor = QStringLiteral("FinnOS");
    version = QCoreApplication::applicationVersion();
    spec_version = QString::fromLatin1(kNotificationsSpecVersion);
    return QStringLiteral("finn-shell");
}

}  // namespace finn::shell
