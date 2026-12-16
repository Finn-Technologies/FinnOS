// org.freedesktop.Notifications 1.2 on the *session* bus, served by finn-shell.
//
// finn-shell already runs as the signed-in user and owns the notification
// model, so no new daemon or authority is introduced: the session bus only
// admits the same UID, and nothing here touches the system bus, a socket of
// our own, or root. The service is deliberately thin; ids, replacement and
// expiry live in NotificationListModel.

#ifndef FINN_SHELL_CORE_NOTIFICATION_SERVICE_HPP
#define FINN_SHELL_CORE_NOTIFICATION_SERVICE_HPP

#include "shell/core/notification_model.hpp"

#include <QDBusAbstractAdaptor>
#include <QDBusConnection>
#include <QObject>
#include <QString>
#include <QStringList>
#include <QVariantMap>

namespace finn::shell {

inline constexpr const char* kNotificationsService = "org.freedesktop.Notifications";
inline constexpr const char* kNotificationsPath = "/org/freedesktop/Notifications";
inline constexpr const char* kNotificationsSpecVersion = "1.2";

// Bounds on what an application may put on screen.
inline constexpr int kMaxNotificationSummaryChars = 160;
inline constexpr int kMaxNotificationBodyChars = 600;
inline constexpr int kMaxNotificationAppNameChars = 64;

// The shell renders plain text only. Strips the markup subset the spec allows
// (<b> <i> <u> <a> <img> <br>), decodes its entities and truncates.
QString plainNotificationText(const QString& text, int max_chars);

// Icons are theme names. Paths, URLs and anything FinnIcon would treat as a
// remote or file source are refused rather than forwarded from an untrusted
// client; the result falls back to the desktop-entry hint, then to "info".
QString notificationIconName(const QString& app_icon, const QVariantMap& hints);

class NotificationService final : public QObject {
    Q_OBJECT

public:
    explicit NotificationService(NotificationListModel* model, QObject* parent = nullptr);

    // Claims `service` and exports the object on `bus`. False (with a warning
    // logged) when another notification daemon already owns the name; the
    // shell then keeps serving its own notifications but not the bus ones.
    bool registerOn(const QDBusConnection& bus, const QString& service = QString::fromLatin1(kNotificationsService));

    // Only what the shell really renders: there is no action UI, no markup,
    // no sound and no image-data path.
    QStringList getCapabilities() const;
    quint32 notify(const QString& app_name, quint32 replaces_id, const QString& app_icon,
                   const QString& summary, const QString& body, const QStringList& actions,
                   const QVariantMap& hints, int expire_timeout);
    void closeNotification(quint32 id);

signals:
    void notificationClosed(quint32 id, quint32 reason);

private:
    NotificationListModel* model_;
};

class NotificationsAdaptor final : public QDBusAbstractAdaptor {
    Q_OBJECT
    Q_CLASSINFO("D-Bus Interface", "org.freedesktop.Notifications")

public:
    explicit NotificationsAdaptor(NotificationService* service);

public slots:
    QStringList GetCapabilities();
    uint Notify(const QString& app_name, uint replaces_id, const QString& app_icon,
                const QString& summary, const QString& body, const QStringList& actions,
                const QVariantMap& hints, int expire_timeout);
    void CloseNotification(uint id);
    QString GetServerInformation(QString& vendor, QString& version, QString& spec_version);

signals:
    void NotificationClosed(uint id, uint reason);
    void ActionInvoked(uint id, const QString& action_key);

private:
    NotificationService* service_;
};

}  // namespace finn::shell

#endif
