#include "shell/core/notification_model.hpp"

#include <QCoreApplication>
#include <QDateTime>
#include <algorithm>

namespace finn::shell {

namespace {

auto findById(std::vector<NotificationItem>& items, quint32 id) {
    return std::find_if(items.begin(), items.end(),
                        [id](const NotificationItem& n) { return n.id == id; });
}

}  // namespace

QString notificationAgeLabel(qint64 age_seconds) {
    const qint64 minutes = std::max<qint64>(0, age_seconds) / 60;
    if (minutes < 1) return QCoreApplication::translate("FinnOS", "now");
    if (minutes < 60) return QStringLiteral("%1m").arg(minutes);
    if (minutes < 60 * 24) return QStringLiteral("%1h").arg(minutes / 60);
    return QStringLiteral("%1d").arg(minutes / (60 * 24));
}

NotificationListModel::NotificationListModel(QObject* parent)
    : QAbstractListModel(parent) {
    age_timer_.setInterval(kNotificationAgeRefreshMs);
    connect(&age_timer_, &QTimer::timeout, this, &NotificationListModel::refreshAgeLabels);
}

int NotificationListModel::rowCount(const QModelIndex& parent) const {
    if (parent.isValid()) return 0;
    return static_cast<int>(items_.size());
}

QVariant NotificationListModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 ||
        static_cast<std::size_t>(index.row()) >= items_.size()) {
        return {};
    }
    const auto& n = items_[static_cast<std::size_t>(index.row())];
    switch (role) {
        case IdRole:      return static_cast<quint32>(n.id);
        case AppNameRole: return n.app_name;
        case IconRole:    return n.icon_name;
        case SummaryRole: return n.summary;
        case BodyRole:    return n.body;
        case TimeRole:
            return notificationAgeLabel((QDateTime::currentMSecsSinceEpoch() - n.created_ms) / 1000);
        default:          return {};
    }
}

QHash<int, QByteArray> NotificationListModel::roleNames() const {
    return {
        {IdRole, "notifId"},
        {AppNameRole, "appName"},
        {IconRole, "icon"},
        {SummaryRole, "summary"},
        {BodyRole, "body"},
        {TimeRole, "timeLabel"},
    };
}

bool NotificationListModel::contains(quint32 id) const {
    return std::any_of(items_.begin(), items_.end(),
                       [id](const NotificationItem& n) { return n.id == id; });
}

quint32 NotificationListModel::allocateId() {
    std::uint32_t id;
    do {
        id = next_id_++;
        if (next_id_ == 0) next_id_ = 1;  // 0 means "no id" on the wire
    } while (id == 0 || contains(id));
    return id;
}

quint32 NotificationListModel::push(const QString& appName, quint32 replacesId,
                                    const QString& iconName, const QString& summary,
                                    const QString& body, int timeoutMs) {
    if (timeoutMs < 0) timeoutMs = kDefaultNotificationTimeoutMs;

    NotificationItem item;
    item.app_name = appName.isEmpty() ? QStringLiteral("FinnOS") : appName;
    item.icon_name = iconName.isEmpty() ? QStringLiteral("info") : iconName;
    item.summary = summary;
    item.body = body;
    item.created_ms = QDateTime::currentMSecsSinceEpoch();
    item.generation = next_generation_++;

    auto it = replacesId != 0 ? findById(items_, replacesId) : items_.end();
    if (it != items_.end()) {
        item.id = it->id;
        *it = item;
        const int row = static_cast<int>(std::distance(items_.begin(), it));
        emit dataChanged(index(row), index(row));
    } else {
        item.id = allocateId();
        beginInsertRows(QModelIndex(), 0, 0);
        items_.insert(items_.begin(), item);
        endInsertRows();
        emit countChanged();
        while (items_.size() > kMaxNotifications) {
            // The oldest sits last; it is closed, not silently forgotten.
            close(items_.back().id, NotificationCloseReason::Undefined);
        }
        if (!age_timer_.isActive()) age_timer_.start();
    }

    if (timeoutMs > 0) {
        const quint32 id = item.id;
        const std::uint64_t generation = item.generation;
        QTimer::singleShot(timeoutMs, this, [this, id, generation]() {
            auto live = findById(items_, id);
            if (live != items_.end() && live->generation == generation) {
                close(id, NotificationCloseReason::Expired);
            }
        });
    }
    return item.id;
}

bool NotificationListModel::close(quint32 id, NotificationCloseReason reason) {
    auto it = findById(items_, id);
    if (it == items_.end()) return false;
    const int row = static_cast<int>(std::distance(items_.begin(), it));
    beginRemoveRows(QModelIndex(), row, row);
    items_.erase(it);
    endRemoveRows();
    if (items_.empty()) age_timer_.stop();
    emit countChanged();
    emit closed(id, static_cast<quint32>(reason));
    return true;
}

void NotificationListModel::dismiss(quint32 id) {
    close(id, NotificationCloseReason::Dismissed);
}

void NotificationListModel::clearAll() {
    if (items_.empty()) return;
    std::vector<std::uint32_t> ids;
    ids.reserve(items_.size());
    for (const auto& n : items_) ids.push_back(n.id);
    beginResetModel();
    items_.clear();
    endResetModel();
    age_timer_.stop();
    emit countChanged();
    for (const auto id : ids) {
        emit closed(id, static_cast<quint32>(NotificationCloseReason::Dismissed));
    }
}

void NotificationListModel::refreshAgeLabels() {
    if (items_.empty()) return;
    emit dataChanged(index(0), index(static_cast<int>(items_.size()) - 1), {TimeRole});
}

}  // namespace finn::shell
