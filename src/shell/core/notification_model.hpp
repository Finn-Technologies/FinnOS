// The shell's live notification list: the single model behind the top-right
// stack and the Notification Center. Internal producers (OTA, launch errors)
// and the org.freedesktop.Notifications service both feed it through push().

#ifndef FINN_SHELL_CORE_NOTIFICATION_MODEL_HPP
#define FINN_SHELL_CORE_NOTIFICATION_MODEL_HPP

#include <QAbstractListModel>
#include <QString>
#include <QTimer>
#include <cstdint>
#include <vector>

namespace finn::shell {

// Values match the NotificationClosed reasons of the freedesktop spec.
enum class NotificationCloseReason : std::uint32_t {
    Expired = 1,
    Dismissed = 2,
    Closed = 3,
    Undefined = 4,
};

inline constexpr int kDefaultNotificationTimeoutMs = 5000;
inline constexpr std::size_t kMaxNotifications = 6;
inline constexpr int kNotificationAgeRefreshMs = 30'000;

// "now", "5m", "3h", "2d": how long ago a notification arrived.
QString notificationAgeLabel(qint64 age_seconds);

struct NotificationItem {
    std::uint32_t id = 0;
    QString app_name;
    QString icon_name;
    QString summary;
    QString body;
    qint64 created_ms = 0;
    // Bumped on every post so an earlier post's expiry timer cannot close a
    // notification that has since been replaced.
    std::uint64_t generation = 0;
};

class NotificationListModel final : public QAbstractListModel {
    Q_OBJECT
    Q_PROPERTY(int count READ count NOTIFY countChanged)

public:
    enum Role {
        IdRole = Qt::UserRole + 1,
        AppNameRole,
        IconRole,
        SummaryRole,
        BodyRole,
        TimeRole,
    };

    explicit NotificationListModel(QObject* parent = nullptr);

    int rowCount(const QModelIndex& parent = QModelIndex()) const override;
    QVariant data(const QModelIndex& index, int role) const override;
    QHash<int, QByteArray> roleNames() const override;

    int count() const { return static_cast<int>(items_.size()); }
    bool contains(quint32 id) const;

    // timeoutMs: 0 never expires, negative uses the default. replacesId is
    // honoured only for a live notification; any other value gets a fresh id,
    // so a client can never pick an id that a later notification will collide with.
    Q_INVOKABLE quint32 push(const QString& appName, quint32 replacesId,
                             const QString& iconName, const QString& summary,
                             const QString& body, int timeoutMs = kDefaultNotificationTimeoutMs);
    // User-initiated removal (the stack and center buttons).
    Q_INVOKABLE void dismiss(quint32 id);
    Q_INVOKABLE void clearAll();

    bool close(quint32 id, NotificationCloseReason reason);

signals:
    void countChanged();
    // Emitted once per removed notification, after the row is gone.
    void closed(quint32 id, quint32 reason);

private:
    quint32 allocateId();
    void refreshAgeLabels();

    std::vector<NotificationItem> items_;
    std::uint32_t next_id_ = 1;
    std::uint64_t next_generation_ = 1;
    QTimer age_timer_;
};

}  // namespace finn::shell

#endif
