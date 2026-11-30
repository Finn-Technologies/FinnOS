#include "shell/core/shell_corona.hpp"

#include "common/paths.hpp"
#include "session/client.hpp"
#include "shell/oobe_capability_probe.hpp"
#include "ui/finn/theme.hpp"

#include <QCoreApplication>
#include <QDateTime>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMetaObject>
#include <QPointer>
#include <QQuickWindow>
#include <QRegion>
#include <QStandardPaths>
#include <algorithm>
#include <cmath>
#include <csignal>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fcntl.h>
#include <poll.h>
#include <pwd.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <termios.h>
#include <thread>
#include <unistd.h>

#ifdef FINN_HAVE_QT_DBUS
#include <QDBusConnection>
#include <QDBusInterface>
#include <QDBusReply>
#endif

namespace finn::shell {
namespace {

QString resolve_catalogue_path() {
    if (QFileInfo::exists(QString::fromLatin1(finn::kCataloguePath))) {
        return QString::fromLatin1(finn::kCataloguePath);
    }
    const QStringList local = {
        QDir::currentPath() + QStringLiteral("/assets/apps.registry"),
        QCoreApplication::applicationDirPath() + QStringLiteral("/../../assets/apps.registry"),
        QCoreApplication::applicationDirPath() + QStringLiteral("/../../../assets/apps.registry"),
    };
    for (const QString& p : local) {
        if (QFileInfo::exists(p)) return p;
    }
    return QString::fromLatin1(finn::kCataloguePath);
}

QString category_for_app(const finn::App& app) {
    if (!app.category.empty()) {
        const QString cat = QString::fromStdString(app.category).trimmed();
        if (cat.compare(QStringLiteral("Developer"), Qt::CaseInsensitive) == 0) {
            return QStringLiteral("Development");
        }
        return cat;
    }
    const QString id = QString::fromStdString(app.id).toLower();
    if (id == QLatin1String("settings") || id == QLatin1String("monitor") ||
        id == QLatin1String("files") || id == QLatin1String("archive")) {
        return QStringLiteral("System");
    }
    if (id == QLatin1String("terminal")) return QStringLiteral("Development");
    if (id == QLatin1String("notes") || id == QLatin1String("calculator")) return QStringLiteral("Productivity");
    if (id == QLatin1String("viewer") || id == QLatin1String("capture")) return QStringLiteral("Media");
    if (id == QLatin1String("store") || id == QLatin1String("flourish")) return QStringLiteral("Internet");
    return QStringLiteral("Other");
}

}  // namespace

// ---- AppCatalogModel ----

AppCatalogModel::AppCatalogModel(QObject* parent) : QAbstractListModel(parent) {
    reload();
}

int AppCatalogModel::rowCount(const QModelIndex& parent) const {
    if (parent.isValid()) return 0;
    return static_cast<int>(apps_.size());
}

QVariant AppCatalogModel::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 ||
        static_cast<std::size_t>(index.row()) >= apps_.size()) {
        return {};
    }
    const auto& app = apps_[static_cast<std::size_t>(index.row())];
    const QString id = QString::fromStdString(app.id);
    switch (role) {
        case IdRole:        return id;
        case NameRole:      return QString::fromStdString(app.name);
        case IconRole:      return QString::fromStdString(app.icon);
        case CategoryRole:  return category_for_app(app);
        case NoteRole:      return QString::fromStdString(app.note);
        case SourceRole:    return QString::fromLatin1(finn::app_source_name(app.source));
        case InstalledRole: return app.installed;
        case PinnedRole:    return pinned_ids_.contains(id);
        case RunningRole:   return running_ids_.contains(id);
        default:            return {};
    }
}

QHash<int, QByteArray> AppCatalogModel::roleNames() const {
    return {
        {IdRole, "appId"},
        {NameRole, "name"},
        {IconRole, "icon"},
        {CategoryRole, "category"},
        {NoteRole, "note"},
        {SourceRole, "source"},
        {InstalledRole, "installed"},
        {PinnedRole, "pinned"},
        {RunningRole, "running"},
    };
}

void AppCatalogModel::reload() {
    beginResetModel();
    const QString cat = resolve_catalogue_path();
    auto reg = finn::AppRegistry::load_all(cat.toStdString(), finn::kInstalledPath);
    apps_ = reg.apps();
    // On uninstalled dev hosts where /var/lib/finn/installed is absent, treat
    // built-in first-party catalogue entries as installed so the shell renders them.
    if (!QFileInfo::exists(QString::fromLatin1(finn::kInstalledPath))) {
        for (auto& a : apps_) {
            if (a.source == finn::AppSource::kNative) a.installed = true;
        }
    }
    const auto settings = finn::sys::load_merged_settings();
    pinned_ids_.clear();
    for (const auto& pin : settings.dock_pins) {
        pinned_ids_.append(QString::fromStdString(pin));
    }
    if (pinned_ids_.isEmpty()) {
        pinned_ids_ = {QStringLiteral("files"), QStringLiteral("terminal"),
                       QStringLiteral("notes"), QStringLiteral("store"),
                       QStringLiteral("viewer"), QStringLiteral("settings")};
    }
    endResetModel();
}

void AppCatalogModel::setPinnedIds(const QStringList& pins) {
    pinned_ids_ = pins;
    if (!apps_.empty()) {
        emit dataChanged(index(0), index(static_cast<int>(apps_.size()) - 1), {PinnedRole});
    }
}

void AppCatalogModel::setRunningAppIds(const QStringList& running) {
    running_ids_ = running;
    if (!apps_.empty()) {
        emit dataChanged(index(0), index(static_cast<int>(apps_.size()) - 1), {RunningRole});
    }
}

QVariantMap AppCatalogModel::toMap(const finn::App& app) const {
    const QString id = QString::fromStdString(app.id);
    QVariantMap m;
    m.insert(QStringLiteral("appId"), id);
    m.insert(QStringLiteral("name"), QString::fromStdString(app.name));
    m.insert(QStringLiteral("icon"), QString::fromStdString(app.icon));
    m.insert(QStringLiteral("category"), category_for_app(app));
    m.insert(QStringLiteral("note"), QString::fromStdString(app.note));
    m.insert(QStringLiteral("installed"), app.installed);
    m.insert(QStringLiteral("running"), running_ids_.contains(id));
    return m;
}

QVariantList AppCatalogModel::pinnedApps() const {
    QVariantList out;
    for (const QString& pin : pinned_ids_) {
        for (const auto& a : apps_) {
            if (QString::fromStdString(a.id) == pin) {
                out.append(toMap(a));
                break;
            }
        }
    }
    // Ensure 6 pinned slots match Figma 4:58 dock layout (254x44, 6x 32x32 tiles)
    if (out.size() < 6) {
        const QStringList fallback_order = {
            QStringLiteral("files"), QStringLiteral("flourish"),
            QStringLiteral("terminal"), QStringLiteral("notes"),
            QStringLiteral("store"), QStringLiteral("settings")
        };
        for (const QString& fid : fallback_order) {
            bool already = false;
            for (const QVariant& v : out) {
                if (v.toMap().value(QStringLiteral("appId")).toString() == fid) {
                    already = true;
                    break;
                }
            }
            if (already) continue;
            for (const auto& a : apps_) {
                if (QString::fromStdString(a.id) == fid) {
                    out.append(toMap(a));
                    break;
                }
            }
            if (out.size() >= 6) break;
        }
    }
    return out;
}

QVariantList AppCatalogModel::favoriteApps(int limit) const {
    QVariantList out;
    for (const auto& a : apps_) {
        if (!a.installed) continue;
        out.append(toMap(a));
        if (out.size() >= limit) break;
    }
    return out;
}

QVariantList AppCatalogModel::categoryFolders() const {
    static const QStringList kOrder = {
        QStringLiteral("Productivity"), QStringLiteral("System"),
        QStringLiteral("Development"), QStringLiteral("Media"),
        QStringLiteral("Internet"), QStringLiteral("Other"),
    };
    QVariantList out;
    for (const QString& cat : kOrder) {
        QVariantList icons;
        int count = 0;
        for (const auto& a : apps_) {
            if (!a.installed) continue;
            if (category_for_app(a) == cat) {
                ++count;
                if (icons.size() < 7) icons.append(QString::fromStdString(a.icon));
            }
        }
        QVariantMap folder;
        folder.insert(QStringLiteral("name"), cat);
        folder.insert(QStringLiteral("count"), count);
        folder.insert(QStringLiteral("icons"), icons);
        out.append(folder);
    }
    return out;
}

QVariantList AppCatalogModel::appsInCategory(const QString& category) const {
    QVariantList out;
    for (const auto& a : apps_) {
        if (!a.installed) continue;
        if (category.isEmpty() || category_for_app(a) == category) {
            out.append(toMap(a));
        }
    }
    return out;
}

QVariantList AppCatalogModel::recentApps(int limit) const {
    QVariantList out;
    const auto recents = finn::sys::load_recent_apps();
    for (const auto& rid : recents) {
        for (const auto& a : apps_) {
            if (a.id == rid) {
                out.append(toMap(a));
                break;
            }
        }
        if (out.size() >= limit) break;
    }
    QVariantList installed_list;
    for (const auto& a : apps_) {
        if (a.installed) installed_list.append(toMap(a));
    }
    int idx = 0;
    while (out.size() < limit && !installed_list.isEmpty()) {
        out.append(installed_list[idx % installed_list.size()]);
        ++idx;
    }
    return out;
}

QVariantList AppCatalogModel::searchQuery(const QString& query) const {
    QVariantList out;
    const QString q = query.trimmed();
    if (q.isEmpty()) return out;

    // Inline calculator evaluation
    const std::string math = finn::sys::evaluate_math_expression(q.toStdString());
    if (!math.empty()) {
        QVariantMap calc;
        calc.insert(QStringLiteral("kind"), QStringLiteral("math"));
        calc.insert(QStringLiteral("title"), QString::fromStdString(math));
        calc.insert(QStringLiteral("subtitle"), QStringLiteral("= %1").arg(q));
        calc.insert(QStringLiteral("icon"), QStringLiteral("search-01"));
        calc.insert(QStringLiteral("action"), QString());
        out.append(calc);
    }

    // Search registered apps using the shared pure-C++ matcher
    std::vector<finn::SessionApp> session_apps;
    session_apps.reserve(apps_.size());
    for (const auto& a : apps_) {
        finn::SessionApp sa;
        sa.id = a.id;
        sa.name = a.name;
        sa.icon = a.icon;
        sa.installed = a.installed;
        sa.note = a.note;
        session_apps.push_back(std::move(sa));
    }
    const auto matches = finn::search_apps(session_apps, q.toStdString());
    for (const auto& sa : matches) {
        QVariantMap row;
        row.insert(QStringLiteral("kind"), QStringLiteral("app"));
        row.insert(QStringLiteral("appId"), QString::fromStdString(sa.id));
        row.insert(QStringLiteral("title"), QString::fromStdString(sa.name));
        row.insert(QStringLiteral("subtitle"), QString::fromStdString(sa.note));
        row.insert(QStringLiteral("icon"), QString::fromStdString(sa.icon));
        out.append(row);
        if (out.size() >= 8) break;
    }

    // Quick theme toggle actions
    const QString ql = q.toLower();
    if (ql.contains(QLatin1String("dark")) || ql.contains(QLatin1String("light")) ||
        ql.contains(QLatin1String("theme"))) {
        QVariantMap act;
        act.insert(QStringLiteral("kind"), QStringLiteral("toggle_theme"));
        act.insert(QStringLiteral("title"), QStringLiteral("Toggle Dark / Light Appearance"));
        act.insert(QStringLiteral("subtitle"), QStringLiteral("System Appearance"));
        act.insert(QStringLiteral("icon"), QStringLiteral("swatch-book"));
        out.append(act);
    }
    return out;
}

// ---- NotificationListModel ----

NotificationListModel::NotificationListModel(QObject* parent)
    : QAbstractListModel(parent) {}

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
        case TimeRole:    return n.time_label;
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

quint32 NotificationListModel::push(const QString& appName, quint32 replacesId,
                                    const QString& iconName, const QString& summary,
                                    const QString& body, int timeoutMs) {
    const std::uint32_t id = replacesId != 0 ? replacesId : next_id_++;
    NotificationItem item;
    item.id = id;
    item.app_name = appName.isEmpty() ? QStringLiteral("FinnOS") : appName;
    item.icon_name = iconName.isEmpty() ? QStringLiteral("info") : iconName;
    item.summary = summary;
    item.body = body;
    item.time_label = QStringLiteral("now");
    item.timeout_ms = timeoutMs;

    auto it = std::find_if(items_.begin(), items_.end(),
                           [id](const NotificationItem& n) { return n.id == id; });
    if (it != items_.end()) {
        *it = item;
        const int row = static_cast<int>(std::distance(items_.begin(), it));
        emit dataChanged(index(row), index(row));
    } else {
        beginInsertRows(QModelIndex(), 0, 0);
        items_.insert(items_.begin(), item);
        endInsertRows();
        while (items_.size() > 6) {
            const int last = static_cast<int>(items_.size()) - 1;
            beginRemoveRows(QModelIndex(), last, last);
            items_.pop_back();
            endRemoveRows();
        }
        emit countChanged();
    }

    if (timeoutMs > 0) {
        QTimer::singleShot(timeoutMs, this, [this, id]() { dismiss(id); });
    }
    return id;
}

void NotificationListModel::dismiss(quint32 id) {
    auto it = std::find_if(items_.begin(), items_.end(),
                           [id](const NotificationItem& n) { return n.id == id; });
    if (it == items_.end()) return;
    const int row = static_cast<int>(std::distance(items_.begin(), it));
    beginRemoveRows(QModelIndex(), row, row);
    items_.erase(it);
    endRemoveRows();
    emit countChanged();
}

void NotificationListModel::clearAll() {
    if (items_.empty()) return;
    beginResetModel();
    items_.clear();
    endResetModel();
    emit countChanged();
}

// ---- ShellCorona ----

ShellCorona::ShellCorona(QObject* parent)
    : QObject(parent),
      app_model_(new AppCatalogModel(this)),
      notif_model_(new NotificationListModel(this)),
      services_(this) {
    loadUsers();
    updateClock();
    connect(&services_, &finn::sys::FinnDesktopServices::stateUpdated, this,
            &ShellCorona::syncFromDesktopServices);
    syncFromDesktopServices();

    clock_timer_.setInterval(1000);
    connect(&clock_timer_, &QTimer::timeout, this, &ShellCorona::updateClock);
    clock_timer_.start();

    status_timer_.setInterval(12000);
    connect(&status_timer_, &QTimer::timeout, this, &ShellCorona::refreshHardwareStatus);
    status_timer_.start();

    // Instant updates come from QFileSystemWatcher on /run/finn/state; keep
    // this timer as a low-overhead fallback.
    windows_timer_.setInterval(250);
    connect(&windows_timer_, &QTimer::timeout, this, &ShellCorona::pollOpenWindows);
    windows_timer_.start();
    pollOpenWindows();

    connect(this, &ShellCorona::panelChanged, this, &ShellCorona::updateInputRegion);
    connect(this, &ShellCorona::lockStateChanged, this, &ShellCorona::updateInputRegion);
    connect(this, &ShellCorona::oobeActiveChanged, this, &ShellCorona::updateInputRegion);
    connect(this, &ShellCorona::windowsChanged, this, &ShellCorona::updateInputRegion);
    connect(this, &ShellCorona::dockDockedChanged, this, &ShellCorona::updateInputRegion);
    connect(notif_model_, &NotificationListModel::countChanged, this,
            &ShellCorona::updateInputRegion);
}

bool ShellCorona::waylandSession() const {
    return QGuiApplication::platformName().contains(QStringLiteral("wayland"),
                                                    Qt::CaseInsensitive);
}

void ShellCorona::attachWindow(QQuickWindow* window) {
    shell_window_ = window;
    if (!shell_window_) return;
    connect(shell_window_, &QWindow::widthChanged, this,
            [this](int) { emit dockDockedChanged(); updateInputRegion(); });
    connect(shell_window_, &QWindow::heightChanged, this,
            [this](int) { emit dockDockedChanged(); updateInputRegion(); });
    updateInputRegion();
}

void ShellCorona::updateInputRegion() {
    if (!shell_window_ || !waylandSession()) return;
    const int w = std::max(1, shell_window_->width());
    const int h = std::max(1, shell_window_->height());

    // Compute exact Dock pill rects for both Wayland input mask & real-time compositor blur
    const QVariantList items = dockItems();
    const int n_items = static_cast<int>(items.size());
    bool has_sep = false;
    for (const QVariant& iv : items) {
        if (iv.toMap().value(QStringLiteral("separatorBefore")).toBool()) {
            has_sep = true;
            break;
        }
    }
    const int apps_pill_w = std::max(60, 12 + n_items * 32 + std::max(0, n_items - 1) * 10 + (has_sep ? 11 : 0));
    constexpr int kHomeW = 130;
    const int kHwW = battery_available_ ? 164 : 130;
    constexpr int kTimeW = 154;
    constexpr int kGap = 15;
    constexpr int kDockH = kDockHeightPx;
    const int dock_total_w = apps_pill_w + kGap + kHomeW + kGap + kHwW + kGap + kTimeW;
    const int dock_x = std::max(0, (w - dock_total_w) / 2);
    const bool docked = dockDocked();
    // Docked: one full-width bar flush on the bottom edge, with the pill row
    // tucked inside it. Resting: the four pills keep their 15 px bottom margin.
    const int dock_surface_h = dock_surface_height(docked);
    const int dock_bar_y = std::max(0, dock_bar_top(h, docked));
    const int dock_y = std::max(0, dock_items_top(h, docked));

    // Publish exact frosted-glass rects matching DesktopShell.qml / popover QML geometry
    // so finn-comp blurs windows + wallpaper behind every glass surface in real time.
    {
        QByteArray out;
        const qreal dpr = std::max(1.0, shell_window_->devicePixelRatio());
        auto addRect = [&out, dpr](int rx, int ry, int rw, int rh, int rr) {
            if (rw <= 0 || rh <= 0) return;
            const int px = static_cast<int>(std::lround(rx * dpr));
            const int py = static_cast<int>(std::lround(ry * dpr));
            const int pw = static_cast<int>(std::lround(rw * dpr));
            const int ph = static_cast<int>(std::lround(rh * dpr));
            const int pr = static_cast<int>(std::lround(rr * dpr));
            out += QByteArray::number(px) + '\t' + QByteArray::number(py) + '\t' +
                   QByteArray::number(pw) + '\t' + QByteArray::number(ph) + '\t' +
                   QByteArray::number(pr) + '\n';
        };
        if (!locked_ && !oobe_active_) {
            // 1. Desktop taskbar. Docked: one unified glass surface, edge to
            // edge, flush with the bottom of the display. Resting: the four
            // frosted glass pills (radiusLg = 12).
            if (docked) {
                addRect(0, dock_bar_y, w, dock_surface_h, 0);
            } else {
                addRect(dock_x, dock_y, apps_pill_w, kDockH, 12);
                addRect(dock_x + apps_pill_w + kGap, dock_y, kHomeW, kDockH, 12);
                addRect(dock_x + apps_pill_w + kGap + kHomeW + kGap, dock_y, kHwW, kDockH, 12);
                addRect(dock_x + apps_pill_w + kGap + kHomeW + kGap + kHwW + kGap, dock_y, kTimeW, kDockH, 12);
            }

            // 2. Active desktop popover (exact QML positions, sizes, and radii)
            if (active_panel_ == QLatin1String("home")) {
                // HomeMenuPopover.qml: 585x460, centered, 15px above dock, r=12
                addRect((w - 585) / 2, std::max(0, dock_y - 15 - 460), 585, 460, 12);
            } else if (active_panel_ == QLatin1String("search")) {
                // SpotlightPopover.qml: centered at y=max(96, round(h*0.28)), spacing=14
                // Top search pill (300x44, r=22) + recommendations/results card (350x228, r=12)
                const int spot_y = std::max(96, static_cast<int>(std::lround(h * 0.28)));
                addRect((w - 300) / 2, spot_y, 300, 44, 22);
                addRect((w - 350) / 2, spot_y + 44 + 14, 350, 228, 12);
            } else if (active_panel_ == QLatin1String("control")) {
                // ControlCenterPopover.qml: 444x256, aligned to dock right edge, 15px above dock, r=12
                const int cc_x = std::min(w - 444 - 16, std::max(16, dock_x + dock_total_w - 444));
                addRect(cc_x, std::max(0, dock_y - 15 - 256), 444, 256, 12);
            } else if (active_panel_ == QLatin1String("notifications")) {
                // NotificationCenterPopover.qml: 380x440, aligned to dock right edge, 15px above dock, r=12
                const int nc_x = std::min(w - 380 - 16, std::max(16, dock_x + dock_total_w - 380));
                addRect(nc_x, std::max(0, dock_y - 15 - 440), 380, 440, 12);
            } else if (active_panel_ == QLatin1String("windows")) {
                // OverviewPopover.qml: 532x312 with shadow=true (6px inset -> 520x300 glass body),
                // centered, 12px above dock (body bottom is 18px above dock), r=12
                addRect((w - 520) / 2, std::max(0, dock_y - 18 - 300), 520, 300, 12);
            }

            // 3. NotificationStack.qml: top-right (18px inset), 340x80 cards with shadow=true
            // (6px inset -> 328x68 glass body), r=20, receding 3-card stack
            if (notif_model_ && notif_model_->count() > 0) {
                const int count = notif_model_->count();
                addRect(std::max(0, w - 18 - 340 + 6), 18 + 6, 328, 68, 20);
                if (count >= 2) {
                    addRect(std::max(0, w - 18 - 170 - 148), 18 + 15 + 6, 295, 61, 18);
                }
                if (count >= 3) {
                    addRect(std::max(0, w - 18 - 170 - 133), 18 + 29 + 6, 266, 55, 16);
                }
            }

            // 4. Dock hover app-name bubble (only when no popover is open)
            if (active_panel_.isEmpty() && hover_blur_rect_.width() > 1.0 && hover_blur_rect_.height() > 1.0) {
                addRect(static_cast<int>(std::lround(hover_blur_rect_.x())),
                        static_cast<int>(std::lround(hover_blur_rect_.y())),
                        static_cast<int>(std::lround(hover_blur_rect_.width())),
                        static_cast<int>(std::lround(hover_blur_rect_.height())),
                        static_cast<int>(std::lround(hover_blur_radius_)));
            }
        }
        const QString dir = QString::fromLatin1(finn::kCompositorStateDir);
        const QString tmp = dir + QStringLiteral("/blur-rects.tsv.tmp");
        const QString dst = dir + QStringLiteral("/blur-rects.tsv");
        QFile f(tmp);
        if (f.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
            f.write(out);
            f.close();
            ::chmod(tmp.toUtf8().constData(), 0644);
            ::rename(tmp.toUtf8().constData(), dst.toUtf8().constData());
        }
    }

    if (locked_ || !active_panel_.isEmpty()) {
        shell_window_->setMask(QRegion());
        return;
    }
    QRegion reg;
    if (docked) {
        reg |= QRect(0, std::max(0, dock_bar_y - 8), w, dock_surface_h + 8);
    } else {
        reg |= QRect(std::max(0, dock_x - 8), std::max(0, dock_y - 8),
                     dock_total_w + 16, kDockH + 16);
    }
    if (notif_model_ && notif_model_->count() > 0) {
        reg |= QRect(std::max(0, w - 364), 12, 352, 160);
    }
    shell_window_->setMask(reg);
}

ShellCorona::~ShellCorona() {
    if (auth_proc_ && auth_proc_->state() != QProcess::NotRunning) {
        auth_proc_->kill();
        auth_proc_->waitForFinished(500);
    }
}

void ShellCorona::startSystemIntegration() {
    setupLockWatchers();
    setupCatalogWatchers();
    maybeLaunchFirstBootOobe();
    QTimer::singleShot(4000, this, &ShellCorona::pollOtaStatus);
}

void ShellCorona::setupCatalogWatchers() {
    catalog_reload_timer_.setSingleShot(true);
    catalog_reload_timer_.setInterval(200);
    connect(&catalog_reload_timer_, &QTimer::timeout, this, [this]() {
        app_model_->reload();
        emit windowsChanged();
    });

    auto addWatchPath = [this](const QString& p) {
        if (QFileInfo::exists(p) && !catalog_watcher_.files().contains(p) &&
            !catalog_watcher_.directories().contains(p)) {
            catalog_watcher_.addPath(p);
        }
    };

    const QString home = QDir::homePath();
    const QStringList dirs = {
        QStringLiteral("/var/lib/finn"),
        QStringLiteral("/var/lib/flatpak/exports/share/applications"),
        home + QStringLiteral("/.local/share/finn"),
        home + QStringLiteral("/.local/share/finn/apps"),
        home + QStringLiteral("/.local/share/finn/macos"),
        home + QStringLiteral("/.local/share/finn/macos/Applications"),
        home + QStringLiteral("/.local/share/finn/ohos"),
        home + QStringLiteral("/.local/share/finn/android"),
        home + QStringLiteral("/.local/share/finn/appimages"),
        home + QStringLiteral("/.local/share/finn/wine"),
        home + QStringLiteral("/.local/share/applications"),
        home + QStringLiteral("/.local/share/applications/wine"),
        home + QStringLiteral("/.local/share/flatpak/exports/share/applications"),
        home + QStringLiteral("/Applications"),
    };
    for (const QString& d : dirs) {
        QDir().mkpath(d.startsWith(home + QStringLiteral("/.local/share/finn")) ? d : QString());
        addWatchPath(d);
    }
    const QStringList files = {
        QString::fromLatin1(finn::kInstalledPath),
        home + QLatin1Char('/') + QString::fromLatin1(finn::kUserWindowsConfRel),
        home + QLatin1Char('/') + QString::fromLatin1(finn::kUserOhosRegistryRel),
        home + QLatin1Char('/') + QString::fromLatin1(finn::kUserAndroidRegistryRel),
        home + QLatin1Char('/') + QString::fromLatin1(finn::kWinePrefixRel) + QStringLiteral("/system.reg"),
        home + QLatin1Char('/') + QString::fromLatin1(finn::kWinePrefixRel) + QStringLiteral("/user.reg"),
    };
    for (const QString& f : files) addWatchPath(f);

    connect(&catalog_watcher_, &QFileSystemWatcher::directoryChanged, this,
            [this, addWatchPath](const QString& dir) {
                addWatchPath(dir);
                catalog_reload_timer_.start();
            });
    connect(&catalog_watcher_, &QFileSystemWatcher::fileChanged, this,
            [this, addWatchPath](const QString& file) {
                addWatchPath(file);
                catalog_reload_timer_.start();
            });
}

void ShellCorona::maybeLaunchFirstBootOobe() {
    QString cmdline;
    {
        QFile cf(QStringLiteral("/proc/cmdline"));
        if (cf.open(QIODevice::ReadOnly | QIODevice::Text)) {
            cmdline = QString::fromUtf8(cf.readAll());
        }
    }
    const bool live_marker =
        QFileInfo::exists(QStringLiteral("/run/archiso")) ||
        QFileInfo::exists(QString::fromLatin1(finn::kRecoverySessionMarkerPath));
    const bool installed_marker =
        QFileInfo::exists(QString::fromLatin1(finn::kInstalledPath));
    const bool sys_complete =
        QFileInfo::exists(QString::fromLatin1(finn::kSystemOobeCompletePath));
    const QString user_complete_path =
        QDir::homePath() + QLatin1Char('/') + QString::fromLatin1(finn::kOobeCompleteRel);
    const bool user_complete = QFileInfo::exists(user_complete_path);

    if (!finn::should_run_oobe_on_boot(cmdline.toStdString(),
                                       live_marker,
                                       installed_marker,
                                       sys_complete,
                                       user_complete,
                                       std::getenv("FINN_OOBE_FORCE"))) {
        return;
    }

    // Write measured preflight capability snapshot before spawning finn-oobe.
    const QString preflight_path =
        QDir::homePath() + QLatin1Char('/') +
        QString::fromLatin1(finn::shell::oobe::probe::kOobeCapabilitiesRel);
    QDir().mkpath(QFileInfo(preflight_path).absolutePath());
    finn::shell::oobe::probe::write_preflight(
        preflight_path, finn::shell::oobe::probe::capabilities());

    QString oobe_exe = QStandardPaths::findExecutable(QStringLiteral("finn-oobe"));
    if (oobe_exe.isEmpty() && QFileInfo::exists(QString::fromLatin1(finn::kOobeBinPath))) {
        oobe_exe = QString::fromLatin1(finn::kOobeBinPath);
    }
    if (oobe_exe.isEmpty()) {
        const QString sibling =
            QCoreApplication::applicationDirPath() + QStringLiteral("/../../apps/oobe/finn-oobe");
        if (QFileInfo::exists(sibling)) oobe_exe = sibling;
    }
    if (oobe_exe.isEmpty()) return;

    oobe_active_ = true;
    emit oobeActiveChanged();

    oobe_proc_ = new QProcess(this);
    connect(oobe_proc_, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this](int, QProcess::ExitStatus) {
                oobe_active_ = false;
                emit oobeActiveChanged();
                loadUsers();
                finn::ui::FinnThemeManager::instance().reload();
                app_model_->reload();
                emit windowsChanged();
            });
    oobe_proc_->start(oobe_exe, {QStringLiteral("--capabilities"), preflight_path});
}

void ShellCorona::updateClock() {
    const QDateTime now = QDateTime::currentDateTime();
    const QString dd = now.toString(QStringLiteral("ddd d MMM"));
    const QString dt = now.toString(QStringLiteral("HH:mm"));
    const QString ld = now.toString(QStringLiteral("dddd, d MMMM"));
    if (dd != dock_date_text_ || dt != dock_time_text_ || ld != lock_date_text_) {
        dock_date_text_ = dd;
        dock_time_text_ = dt;
        lock_date_text_ = ld;
        lock_time_text_ = dt;
        emit clockChanged();
    }
}

QString ShellCorona::networkIcon() const {
    if (wifi_available_ && wifi_enabled_ && !wifi_ssid_.isEmpty() &&
        wifi_ssid_ != QLatin1String("Off") && wifi_ssid_ != QLatin1String("Not connected") &&
        wifi_ssid_ != QLatin1String("Unavailable")) {
        return QStringLiteral("wifi");
    }
    if (wired_connected_) {
        return QStringLiteral("ethernet");
    }
    if (wifi_available_ && wifi_enabled_) {
        return QStringLiteral("wifi");
    }
    return QStringLiteral("wifi-off");
}

QString ShellCorona::networkTitle() const {
    if (wifi_available_) {
        const bool wifi_connected = wifi_enabled_ && !wifi_ssid_.isEmpty() &&
                                    wifi_ssid_ != QLatin1String("Off") &&
                                    wifi_ssid_ != QLatin1String("Not connected") &&
                                    wifi_ssid_ != QLatin1String("Unavailable");
        if (wifi_connected || !wired_connected_) {
            return QStringLiteral("Wi-Fi");
        }
        return QStringLiteral("Ethernet");
    }
    if (wired_connected_) {
        return QStringLiteral("Ethernet");
    }
    return QStringLiteral("Network");
}

QString ShellCorona::networkSubtitle() const {
    if (wifi_available_) {
        const bool wifi_connected = wifi_enabled_ && !wifi_ssid_.isEmpty() &&
                                    wifi_ssid_ != QLatin1String("Off") &&
                                    wifi_ssid_ != QLatin1String("Not connected") &&
                                    wifi_ssid_ != QLatin1String("Unavailable");
        if (wifi_connected) return wifi_ssid_;
        if (wired_connected_) return QStringLiteral("Connected");
        return wifi_enabled_ ? QStringLiteral("Not connected") : QStringLiteral("Off");
    }
    if (wired_connected_) {
        return wired_label_.isEmpty() ? QStringLiteral("Connected") : QStringLiteral("Connected");
    }
    return QStringLiteral("Not connected");
}

bool ShellCorona::networkActive() const {
    return (wifi_available_ && wifi_enabled_) || wired_connected_;
}

QString ShellCorona::volumeIcon() const {
    if (!audio_available_ || audio_muted_ || volume_level_ <= 0.005) {
        return QStringLiteral("volume-mute");
    }
    if (volume_level_ < 0.34) {
        return QStringLiteral("volume-min");
    }
    if (volume_level_ < 0.67) {
        return QStringLiteral("volume-02");
    }
    return QStringLiteral("volume-max");
}

QString ShellCorona::batteryIcon() const {
    if (!battery_available_) {
        return QStringLiteral("plug");
    }
    if (battery_charging_) {
        return QStringLiteral("battery-charging");
    }
    if (battery_percent_ <= 15) {
        return QStringLiteral("battery-empty");
    }
    if (battery_percent_ <= 35) {
        return QStringLiteral("battery-low");
    }
    if (battery_percent_ <= 75) {
        return QStringLiteral("battery-medium");
    }
    return QStringLiteral("battery-full");
}

void ShellCorona::refreshHardwareStatus() {
    services_.refreshAll();
}

void ShellCorona::syncFromDesktopServices() {
    const auto& net = services_.network();
    const auto& bt = services_.bluetooth();
    const auto& aud = services_.audio();
    const auto& bl = services_.backlight();
    const auto& bat = services_.battery();
    const auto& med = services_.media();

    const bool prev_bat_avail = battery_available_;

    const bool next_wifi_avail = net.wifi_hardware;
    const bool next_wifi_en = net.wifi_hardware && net.wifi_enabled;
    QString next_wifi_ssid;
    if (!net.wifi_hardware) {
        next_wifi_ssid = QStringLiteral("Unavailable");
    } else if (!net.wifi_enabled) {
        next_wifi_ssid = QStringLiteral("Off");
    } else if (!net.active_wifi_ssid.isEmpty()) {
        next_wifi_ssid = net.active_wifi_ssid;
    } else {
        next_wifi_ssid = QStringLiteral("Not connected");
    }

    const bool next_wired = net.wired_connected;
    const QString next_wired_label = net.wired_label;

    const bool next_bt_avail = bt.available;
    const bool next_bt_en = bt.available && bt.powered;
    QString next_bt_sub;
    if (!bt.available) {
        next_bt_sub = QStringLiteral("Unavailable");
    } else if (!bt.powered) {
        next_bt_sub = QStringLiteral("Off");
    } else {
        int connected_count = 0;
        QString connected_name;
        for (const auto& d : bt.devices) {
            if (d.connected) {
                ++connected_count;
                if (connected_name.isEmpty()) connected_name = d.name;
            }
        }
        if (connected_count == 1 && !connected_name.isEmpty()) {
            next_bt_sub = connected_name;
        } else if (connected_count > 1) {
            next_bt_sub = QStringLiteral("%1 connected").arg(connected_count);
        } else {
            next_bt_sub = QStringLiteral("On");
        }
    }

    const bool next_aud_avail = aud.available;
    const double next_vol = aud.available ? std::clamp(aud.volume_percent / 100.0, 0.0, 1.0) : 0.0;
    const bool next_muted = aud.available ? aud.muted : false;
    const QString next_aud_dev = aud.sink_name;

    const bool next_bl_avail = bl.available;
    const double next_bl = bl.available ? std::clamp(bl.percent / 100.0, 0.0, 1.0) : 0.0;

    const bool next_bat_avail = bat.available;
    const int next_bat_pct = bat.available ? bat.capacity_percent : 0;
    const bool next_bat_chg = bat.charging;
    const bool next_bat_dis = bat.discharging;
    const bool next_ac = bat.ac_online;
    const QString next_bat_txt = QString::fromStdString(bat.status_text);

    const bool next_med_avail = med.active;
    const bool next_med_play = med.playing;
    const QString next_med_title = med.active && !med.title.isEmpty()
        ? med.title : QStringLiteral("No media playing");
    const QString next_med_artist = med.active ? med.artist : QString();
    const double next_med_prog = med.active ? med.progress : 0.0;

    const bool dirty =
        wifi_available_ != next_wifi_avail ||
        wifi_enabled_ != next_wifi_en ||
        wifi_ssid_ != next_wifi_ssid ||
        wired_connected_ != next_wired ||
        wired_label_ != next_wired_label ||
        bt_available_ != next_bt_avail ||
        bt_enabled_ != next_bt_en ||
        bt_subtitle_ != next_bt_sub ||
        audio_available_ != next_aud_avail ||
        !qFuzzyCompare(volume_level_ + 1.0, next_vol + 1.0) ||
        audio_muted_ != next_muted ||
        audio_device_name_ != next_aud_dev ||
        brightness_available_ != next_bl_avail ||
        !qFuzzyCompare(brightness_level_ + 1.0, next_bl + 1.0) ||
        battery_available_ != next_bat_avail ||
        battery_percent_ != next_bat_pct ||
        battery_charging_ != next_bat_chg ||
        battery_discharging_ != next_bat_dis ||
        ac_online_ != next_ac ||
        battery_text_ != next_bat_txt ||
        media_available_ != next_med_avail ||
        media_playing_ != next_med_play ||
        media_title_ != next_med_title ||
        media_artist_ != next_med_artist ||
        !qFuzzyCompare(media_progress_ + 1.0, next_med_prog + 1.0);

    wifi_available_ = next_wifi_avail;
    wifi_enabled_ = next_wifi_en;
    wifi_ssid_ = next_wifi_ssid;
    wired_connected_ = next_wired;
    wired_label_ = next_wired_label;
    bt_available_ = next_bt_avail;
    bt_enabled_ = next_bt_en;
    bt_subtitle_ = next_bt_sub;
    audio_available_ = next_aud_avail;
    volume_level_ = next_vol;
    audio_muted_ = next_muted;
    audio_device_name_ = next_aud_dev;
    brightness_available_ = next_bl_avail;
    brightness_level_ = next_bl;
    battery_available_ = next_bat_avail;
    battery_percent_ = next_bat_pct;
    battery_charging_ = next_bat_chg;
    battery_discharging_ = next_bat_dis;
    ac_online_ = next_ac;
    battery_text_ = next_bat_txt;
    media_available_ = next_med_avail;
    media_playing_ = next_med_play;
    media_title_ = next_med_title;
    media_artist_ = next_med_artist;
    media_progress_ = next_med_prog;

    if (dirty) {
        emit statusChanged();
        if (prev_bat_avail != battery_available_) {
            updateInputRegion();
        }
    }
}

void ShellCorona::loadUsers() {
    user_accounts_.clear();
    const struct passwd* cur = ::getpwuid(::getuid());
    QString current_name = (cur && cur->pw_name)
        ? QString::fromLocal8Bit(cur->pw_name)
        : QStringLiteral("finn");

    // If OOBE provisioned a primary user (and we are still running inside the
    // bootstrap `finn` session before handoff), prefer the provisioned account
    // so the Lock Screen authenticates against the real user and password.
    QString preferred_user = current_name;
    if (current_name == QLatin1String("finn")) {
        QFile pf(QString::fromLatin1(finn::kPrimaryUserPath));
        if (pf.open(QIODevice::ReadOnly)) {
            const QString provisioned = QString::fromUtf8(pf.readAll()).trimmed();
            if (!provisioned.isEmpty() && ::getpwnam(provisioned.toLocal8Bit().constData()) != nullptr) {
                preferred_user = provisioned;
            }
        }
    }

    auto append_user = [this](const struct passwd* pw) -> QVariantMap {
        QString uname = QString::fromLocal8Bit(pw->pw_name);
        QString gecos = pw->pw_gecos
            ? QString::fromLocal8Bit(pw->pw_gecos).section(QLatin1Char(','), 0, 0).trimmed()
            : QString();
        if (gecos.isEmpty()) {
            gecos = uname;
            if (!gecos.isEmpty()) gecos[0] = gecos[0].toUpper();
        }
        QVariantMap u;
        u.insert(QStringLiteral("username"), uname);
        u.insert(QStringLiteral("displayName"), gecos);
        u.insert(QStringLiteral("uid"), static_cast<int>(pw->pw_uid));
        user_accounts_.append(u);
        return u;
    };

    const struct passwd* chosen = ::getpwnam(preferred_user.toLocal8Bit().constData());
    if (!chosen) chosen = cur;
    QStringList seen_users;
    if (chosen && chosen->pw_name) {
        const QVariantMap m = append_user(chosen);
        selected_user_ = m.value(QStringLiteral("username")).toString();
        selected_display_name_ = m.value(QStringLiteral("displayName")).toString();
        seen_users.append(selected_user_);
    } else {
        selected_user_ = QStringLiteral("finn");
        selected_display_name_ = QStringLiteral("Finn");
    }

    // Also include all other interactive human accounts on the system so users
    // created in Settings appear on the Lock Screen immediately.
    ::setpwent();
    while (const struct passwd* pw = ::getpwent()) {
        if (!pw->pw_name || !pw->pw_shell) continue;
        if (pw->pw_uid < 500 || pw->pw_uid >= 65534) continue;
        const QString uname = QString::fromLocal8Bit(pw->pw_name);
        if (seen_users.contains(uname)) continue;
        if (uname == QLatin1String("finn") && selected_user_ != QLatin1String("finn")) continue;
        const QString sh = QString::fromLocal8Bit(pw->pw_shell);
        if (sh.isEmpty() || sh.endsWith(QLatin1String("/nologin")) ||
            sh.endsWith(QLatin1String("/false")) || sh.endsWith(QLatin1String("/sync"))) {
            continue;
        }
        append_user(pw);
        seen_users.append(uname);
    }
    ::endpwent();
    emit userChanged();
}

void ShellCorona::setupLockWatchers() {
    const QString state_dir = QString::fromLatin1(finn::kCompositorStateDir);
    if (QDir(state_dir).exists()) {
        lock_watcher_.addPath(state_dir);
        consumeLockRequest();
    }
    connect(&lock_watcher_, &QFileSystemWatcher::directoryChanged, this,
            [this](const QString&) {
                consumeLockRequest();
                pollOpenWindows();
            });

#ifdef FINN_HAVE_QT_DBUS
    if (finn::sys::load_merged_settings().lock_on_sleep) {
        QDBusConnection::systemBus().connect(
            QStringLiteral("org.freedesktop.login1"),
            QStringLiteral("/org/freedesktop/login1"),
            QStringLiteral("org.freedesktop.login1.Manager"),
            QStringLiteral("PrepareForSuspend"),
            this, SLOT(lockNow()));
    }
#endif
}

void ShellCorona::consumeLockRequest() {
    const QString req = QString::fromLatin1(finn::kLockRequestPath);
    if (!QFile::exists(req)) return;
    QFile::remove(req);
    lockNow();
}

void ShellCorona::pollOtaStatus() {
    QString exe = QStandardPaths::findExecutable(QStringLiteral("finn-update"));
    if (exe.isEmpty() && QFileInfo::exists(QString::fromLatin1(finn::kFinnUpdateBin))) {
        exe = QString::fromLatin1(finn::kFinnUpdateBin);
    }
    if (exe.isEmpty()) return;

    auto* proc = new QProcess(this);
    connect(proc, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this, proc](int code, QProcess::ExitStatus st) {
                const QByteArray raw = proc->readAllStandardOutput();
                proc->deleteLater();
                if (st != QProcess::NormalExit || code != 0) return;
                const auto doc = QJsonDocument::fromJson(raw);
                if (!doc.isObject()) return;
                const auto obj = doc.object();
                const QString pending = obj.value(QStringLiteral("pending_slot")).toString().trimmed();
                if (!pending.isEmpty()) {
                    notif_model_->push(
                        QStringLiteral("System Update"), 0, QStringLiteral("settings-app"),
                        QStringLiteral("Restart Required"),
                        QStringLiteral("FinnOS update is staged and ready on reboot."), 7000);
                }
            });
    proc->start(exe, {QStringLiteral("status"), QStringLiteral("--json")});
}

QVariantList ShellCorona::openWindows() const {
    QVariantList out;
    for (const auto& w : open_windows_) {
        QVariantMap m;
        m.insert(QStringLiteral("id"), w.id);
        m.insert(QStringLiteral("title"), w.title);
        m.insert(QStringLiteral("appId"), w.app_id);
        m.insert(QStringLiteral("activated"), w.activated);
        m.insert(QStringLiteral("minimized"), w.minimized);
        m.insert(QStringLiteral("x"), w.x);
        m.insert(QStringLiteral("y"), w.y);
        m.insert(QStringLiteral("width"), w.width);
        m.insert(QStringLiteral("height"), w.height);
        out.append(m);
    }
    return out;
}

bool ShellCorona::dockDocked() const {
    if (!shell_window_) return false;
    std::vector<DockWindowRect> rects;
    rects.reserve(open_windows_.size());
    for (const auto& w : open_windows_) {
        rects.push_back(DockWindowRect{w.y, w.height, w.minimized});
    }
    return taskbar_docked(rects, shell_window_->height());
}

void ShellCorona::pollOpenWindows() {
    // Consume compositor-triggered shell actions (e.g. 4-finger trackpad swipe up -> home)
    const QString action_path =
        QString::fromLatin1(finn::kCompositorStateDir) + QStringLiteral("/shell-action");
    if (QFile::exists(action_path)) {
        QFile af(action_path);
        QString act;
        if (af.open(QIODevice::ReadOnly | QIODevice::Text)) {
            act = QString::fromUtf8(af.readAll()).trimmed();
            af.close();
        }
        QFile::remove(action_path);
        if (!act.isEmpty() && !locked_) {
            togglePanel(act);
        }
    }

    const QString path =
        QString::fromLatin1(finn::kCompositorStateDir) + QStringLiteral("/windows.tsv");
    QFile f(path);
    std::vector<TrackedWindowItem> next;
    if (f.open(QIODevice::ReadOnly | QIODevice::Text)) {
        while (!f.atEnd()) {
            const QString line = QString::fromUtf8(f.readLine()).trimmed();
            if (line.isEmpty() || line.startsWith(QLatin1Char('#'))) continue;
            const QStringList cols = line.split(QLatin1Char('\t'));
            if (cols.size() < 10) continue;
            TrackedWindowItem item;
            item.id = cols[0];
            item.app_id = cols[1];
            item.title = cols[2];
            item.activated = (cols[7] == QLatin1String("1"));
            item.minimized = (cols[8] == QLatin1String("1"));
            item.x = cols[3].toInt();
            item.y = cols[4].toInt();
            item.width = cols[5].toInt();
            item.height = cols[6].toInt();
            next.push_back(std::move(item));
        }
    }
    bool same = (next.size() == open_windows_.size());
    for (std::size_t i = 0; same && i < next.size(); ++i) {
        const auto& a = next[i];
        const auto& b = open_windows_[i];
        if (a.id != b.id || a.app_id != b.app_id || a.title != b.title ||
            a.activated != b.activated || a.minimized != b.minimized ||
            a.x != b.x || a.y != b.y || a.width != b.width || a.height != b.height) {
            same = false;
        }
    }
    if (!same) {
        const bool was_docked = dockDocked();
        open_windows_ = std::move(next);
        emit windowsChanged();
        if (dockDocked() != was_docked) emit dockDockedChanged();
    }
}

void ShellCorona::sendWindowCommand(const QString& verb, const QString& windowId) {
    if (windowId.isEmpty()) return;
    const QString cmd_path =
        QString::fromLatin1(finn::kCompositorStateDir) + QStringLiteral("/window-cmd");
    QFile f(cmd_path);
    if (f.open(QIODevice::WriteOnly | QIODevice::Truncate | QIODevice::Text)) {
        f.write((verb + QLatin1Char(' ') + windowId + QLatin1Char('\n')).toUtf8());
        f.close();
    }
}

QVariantList ShellCorona::dockItems() const {
    auto matchWindowForApp = [this](const QString& app_id, const QString& app_name) -> const TrackedWindowItem* {
        const QString id_l = app_id.toLower();
        const QString name_l = app_name.toLower();
        for (const auto& w : open_windows_) {
            const QString wa = w.app_id.toLower();
            const QString wt = w.title.toLower();
            if ((!wa.isEmpty() && (wa == id_l || wa == QLatin1String("finn-") + id_l || wa.contains(id_l))) ||
                (!wt.isEmpty() && (wt == name_l || wt.startsWith(name_l) || wt.contains(id_l)))) {
                return &w;
            }
        }
        return nullptr;
    };

    QVariantList out;
    QStringList matched_window_ids;
    const QVariantList pinned = app_model_->pinnedApps();
    for (const QVariant& v : pinned) {
        QVariantMap m = v.toMap();
        const QString app_id = m.value(QStringLiteral("appId")).toString();
        const QString app_name = m.value(QStringLiteral("name")).toString();
        m.insert(QStringLiteral("pinned"), true);
        m.insert(QStringLiteral("separatorBefore"), false);
        if (const auto* w = matchWindowForApp(app_id, app_name)) {
            matched_window_ids.append(w->id);
            m.insert(QStringLiteral("running"), true);
            m.insert(QStringLiteral("active"), w->activated && !w->minimized);
            m.insert(QStringLiteral("minimized"), w->minimized);
            m.insert(QStringLiteral("windowId"), w->id);
        } else {
            m.insert(QStringLiteral("running"), false);
            m.insert(QStringLiteral("active"), false);
            m.insert(QStringLiteral("minimized"), false);
            m.insert(QStringLiteral("windowId"), QString());
        }
        out.append(m);
    }

    // Append any open windows whose app is NOT pinned on the dock (e.g. Finn Monitor, 3rd-party apps)
    const QVariantList all_apps = app_model_->appsInCategory(QString());
    bool added_unpinned = false;
    for (const auto& w : open_windows_) {
        if (matched_window_ids.contains(w.id)) continue;
        QString resolved_id = w.app_id;
        QString resolved_name = w.title.isEmpty() ? w.app_id : w.title;
        QString resolved_icon = QStringLiteral("native-apps");
        const QString wa = w.app_id.toLower();
        const QString wt = w.title.toLower();
        for (const QVariant& av : all_apps) {
            const QVariantMap am = av.toMap();
            const QString aid = am.value(QStringLiteral("appId")).toString().toLower();
            const QString aname = am.value(QStringLiteral("name")).toString().toLower();
            if ((!wa.isEmpty() && (wa == aid || wa == QLatin1String("finn-") + aid || wa.contains(aid))) ||
                (!wt.isEmpty() && (wt == aname || wt.startsWith(aname) || wt.contains(aid)))) {
                resolved_id = am.value(QStringLiteral("appId")).toString();
                resolved_name = am.value(QStringLiteral("name")).toString();
                resolved_icon = am.value(QStringLiteral("icon")).toString();
                break;
            }
        }
        QVariantMap item;
        item.insert(QStringLiteral("appId"), resolved_id);
        item.insert(QStringLiteral("name"), resolved_name);
        item.insert(QStringLiteral("icon"), resolved_icon);
        item.insert(QStringLiteral("pinned"), false);
        item.insert(QStringLiteral("separatorBefore"), !added_unpinned);
        item.insert(QStringLiteral("running"), true);
        item.insert(QStringLiteral("active"), w.activated && !w.minimized);
        item.insert(QStringLiteral("minimized"), w.minimized);
        item.insert(QStringLiteral("windowId"), w.id);
        added_unpinned = true;
        out.append(item);
    }
    return out;
}

void ShellCorona::handleDockAppClick(const QString& appId, const QString& windowId) {
    if (!windowId.isEmpty()) {
        closePanels();
        sendWindowCommand(QStringLiteral("toggle"), windowId);
        return;
    }
    launchApp(appId);
}

void ShellCorona::togglePanel(const QString& panelName) {
    const QString cleaned = panelName.trimmed().toLower();
    if (active_panel_ == cleaned) {
        active_panel_.clear();
    } else {
        active_panel_ = cleaned;
    }
    emit panelChanged();
}

void ShellCorona::openPanel(const QString& panelName) {
    active_panel_ = panelName.trimmed().toLower();
    emit panelChanged();
}

void ShellCorona::closePanels() {
    if (active_panel_.isEmpty()) return;
    active_panel_.clear();
    emit panelChanged();
}

void ShellCorona::setHoverBlurRect(double x, double y, double w, double h, double radius) {
    const QRectF next(x, y, w, h);
    if (hover_blur_rect_ == next && qFuzzyCompare(hover_blur_radius_ + 1.0, radius + 1.0)) {
        return;
    }
    hover_blur_rect_ = next;
    hover_blur_radius_ = radius;
    updateInputRegion();
}

void ShellCorona::clearHoverBlurRect() {
    if (hover_blur_rect_.isEmpty()) return;
    hover_blur_rect_ = QRectF();
    hover_blur_radius_ = 0.0;
    updateInputRegion();
}

void ShellCorona::launchApp(const QString& appId) {
    closePanels();
    finn::SessionClient client;
    std::string err;
    if (client.launch(appId.toStdString(), &err)) {
        finn::sys::record_recent_app(appId.toStdString());
        return;
    }
    // Development host fallback: try sibling executable next to finn-shell
    const QString sibling = QCoreApplication::applicationDirPath() +
                            QStringLiteral("/../../apps/") + appId +
                            QStringLiteral("/finn-") + appId;
    if (QFileInfo::exists(sibling)) {
        QProcess::startDetached(sibling, {});
        finn::sys::record_recent_app(appId.toStdString());
        return;
    }
    notif_model_->push(QStringLiteral("FinnOS"), 0, QStringLiteral("info"),
                       QStringLiteral("Could not launch %1").arg(appId),
                       QString::fromStdString(err.empty() ? "Session broker unavailable" : err),
                       4500);
}

void ShellCorona::openTarget(const QString& target) {
    closePanels();
    finn::SessionClient client;
    std::string err;
    if (!client.open_target(target.toStdString(), &err)) {
        notif_model_->push(QStringLiteral("FinnOS"), 0, QStringLiteral("info"),
                           QStringLiteral("Could not open target"),
                           QString::fromStdString(err), 4500);
    }
}

void ShellCorona::openSettings(const QString& pageId) {
    const QString cleaned = pageId.trimmed().toLower();
    if (cleaned.isEmpty()) {
        launchApp(QStringLiteral("settings"));
        return;
    }
    closePanels();
    QString settings_bin = QStandardPaths::findExecutable(QStringLiteral("finn-settings"));
    if (settings_bin.isEmpty()) {
        const QString sibling = QCoreApplication::applicationDirPath() +
                                QStringLiteral("/../../apps/settings/finn-settings");
        if (QFileInfo::exists(sibling)) settings_bin = sibling;
    }
    if (!settings_bin.isEmpty()) {
        QProcess::startDetached(settings_bin, {QStringLiteral("--page"), cleaned});
        finn::sys::record_recent_app("settings");
        return;
    }
    launchApp(QStringLiteral("settings"));
}

void ShellCorona::activateWindow(const QString& windowId) {
    closePanels();
    sendWindowCommand(QStringLiteral("focus"), windowId);
}

void ShellCorona::closeWindow(const QString& windowId) {
    sendWindowCommand(QStringLiteral("close"), windowId);
}

void ShellCorona::toggleWifi() {
    if (!wifi_available_) return;
    services_.setWifiEnabled(!wifi_enabled_);
}

void ShellCorona::handleNetworkTileClick() {
    if (wifi_available_) {
        services_.setWifiEnabled(!wifi_enabled_);
    } else {
        openSettings(QStringLiteral("network"));
    }
}

void ShellCorona::toggleBluetooth() {
    if (!bt_available_) return;
    services_.setBluetoothPowered(!bt_enabled_);
}

void ShellCorona::setVolume(double level01) {
    if (!audio_available_) return;
    const double clamped = std::clamp(level01, 0.0, 1.0);
    volume_level_ = clamped;
    services_.setVolumePercent(static_cast<int>(std::lround(clamped * 100.0)));
}

void ShellCorona::toggleMute() {
    if (!audio_available_) return;
    services_.toggleMute();
}

void ShellCorona::setBrightness(double level01) {
    if (!brightness_available_) return;
    const double clamped = std::clamp(level01, 0.01, 1.0);
    brightness_level_ = clamped;
    services_.setBrightnessPercent(static_cast<int>(std::lround(clamped * 100.0)));
}

void ShellCorona::mediaPrev() {
    if (!media_available_) return;
    services_.mediaPrevious();
}

void ShellCorona::mediaPlayPause() {
    if (!media_available_) return;
    services_.mediaPlayPause();
}

void ShellCorona::mediaNext() {
    if (!media_available_) return;
    services_.mediaNext();
}

void ShellCorona::lockNow() {
    loadUsers();
    closePanels();
    locked_ = true;
    unlock_error_.clear();
    emit lockStateChanged();
}

void ShellCorona::selectUser(const QString& username) {
    for (const QVariant& v : user_accounts_) {
        const auto m = v.toMap();
        if (m.value(QStringLiteral("username")).toString() == username) {
            selected_user_ = username;
            selected_display_name_ = m.value(QStringLiteral("displayName")).toString();
            emit userChanged();
            return;
        }
    }
}

void ShellCorona::attemptUnlock(const QString& password) {
    if (verifying_unlock_) return;
    verifying_unlock_ = true;
    unlock_error_.clear();
    emit lockStateChanged();

    const struct passwd* cur = ::getpwuid(::getuid());
    const QString current_name = (cur && cur->pw_name)
        ? QString::fromLocal8Bit(cur->pw_name)
        : QString();

    // Primary path for the current user: Linux-PAM's setuid unix_chkpwd verifies
    // both real passwords and empty passwords (nullok) over stdin with zero TTY needed.
    const QString chkpwd_bin = QFileInfo(QStringLiteral("/usr/bin/unix_chkpwd")).isExecutable()
        ? QStringLiteral("/usr/bin/unix_chkpwd")
        : QStandardPaths::findExecutable(QStringLiteral("unix_chkpwd"));
    if (!chkpwd_bin.isEmpty() && selected_user_ == current_name) {
        auto* p = new QProcess(this);
        auth_proc_ = p;
        const bool empty_pw = password.isEmpty();
        connect(p, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
                [this, p, empty_pw](int code, QProcess::ExitStatus st) {
                    p->deleteLater();
                    if (auth_proc_ == p) auth_proc_ = nullptr;
                    if (st == QProcess::NormalExit && code == 0) {
                        finishUnlockSuccess();
                    } else {
                        finishUnlockFailure(empty_pw
                            ? QStringLiteral("Enter your password")
                            : QStringLiteral("Incorrect password"));
                    }
                });
        p->start(chkpwd_bin, {selected_user_, QStringLiteral("nullok")});
        QByteArray payload = password.toUtf8();
        payload.append('\0');
        p->write(payload);
        p->closeWriteChannel();
        return;
    }

    if (password.isEmpty()) {
        startPasswordlessCheck(selected_user_);
    } else {
        startSuAuth(selected_user_, password);
    }
}

void ShellCorona::startPasswordlessCheck(const QString& user) {
    const QString passwd_bin = QStandardPaths::findExecutable(QStringLiteral("passwd"));
    if (passwd_bin.isEmpty()) {
        finishUnlockFailure(QStringLiteral("Password required"));
        return;
    }
    auto* p = new QProcess(this);
    auth_proc_ = p;
    connect(p, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this, p](int code, QProcess::ExitStatus st) {
                const QString out = QString::fromUtf8(p->readAllStandardOutput()).trimmed();
                p->deleteLater();
                if (auth_proc_ == p) auth_proc_ = nullptr;
                const QStringList parts = out.split(QLatin1Char(' '), Qt::SkipEmptyParts);
                if (st == QProcess::NormalExit && code == 0 && parts.size() >= 2 &&
                    parts[1] == QLatin1String("NP")) {
                    finishUnlockSuccess();
                } else {
                    finishUnlockFailure(QStringLiteral("Enter your password"));
                }
            });
    p->start(passwd_bin, {QStringLiteral("-S"), user});
}

void ShellCorona::startSuAuth(const QString& user, const QString& password) {
    const QString su_bin = QStandardPaths::findExecutable(QStringLiteral("su"));
    if (su_bin.isEmpty()) {
        finishUnlockFailure(QStringLiteral("Authentication service unavailable"));
        return;
    }
    // util-linux `su` reads passwords from /dev/tty via PAM, never from a plain stdin pipe.
    // Allocate a real POSIX PTY so authentication works for any user on the system.
    const std::string su_path = su_bin.toStdString();
    const std::string uname = user.toStdString();
    const std::string pw = password.toStdString();
    QPointer<ShellCorona> self(this);
    std::thread([self, su_path, uname, pw]() {
        bool ok = false;
        int master_fd = ::posix_openpt(O_RDWR | O_NOCTTY);
        if (master_fd >= 0 && ::grantpt(master_fd) == 0 && ::unlockpt(master_fd) == 0) {
            char slave_name[128] = {};
#ifdef __linux__
            const bool got_slave = (::ptsname_r(master_fd, slave_name, sizeof(slave_name)) == 0);
#else
            const char* sn = ::ptsname(master_fd);
            const bool got_slave = (sn != nullptr);
            if (got_slave) std::strncpy(slave_name, sn, sizeof(slave_name) - 1);
#endif
            if (got_slave) {
                const pid_t pid = ::fork();
                if (pid == 0) {
                    ::close(master_fd);
                    ::setsid();
                    const int slave_fd = ::open(slave_name, O_RDWR);
                    if (slave_fd >= 0) {
                        ::ioctl(slave_fd, TIOCSCTTY, 0);
                        struct termios tio{};
                        if (::tcgetattr(slave_fd, &tio) == 0) {
                            tio.c_lflag &= ~static_cast<tcflag_t>(ECHO);
                            ::tcsetattr(slave_fd, TCSANOW, &tio);
                        }
                        ::dup2(slave_fd, STDIN_FILENO);
                        ::dup2(slave_fd, STDOUT_FILENO);
                        ::dup2(slave_fd, STDERR_FILENO);
                        if (slave_fd > 2) ::close(slave_fd);
                    }
                    ::setenv("LC_ALL", "C", 1);
                    ::execl(su_path.c_str(), "su", uname.c_str(), "-c", "true", nullptr);
                    ::_exit(127);
                } else if (pid > 0) {
                    // Wait briefly for PAM's Password prompt on the PTY before writing.
                    struct pollfd pfd{};
                    pfd.fd = master_fd;
                    pfd.events = POLLIN;
                    char buf[256];
                    if (::poll(&pfd, 1, 600) > 0 && (pfd.revents & POLLIN)) {
                        // The prompt is drained for its side effect only.
                        const ssize_t drained = ::read(master_fd, buf, sizeof(buf));
                        (void)drained;
                    }
                    // A short PTY write would truncate the password and fail
                    // an unlock that should have succeeded, so the whole line
                    // goes out, retrying what the kernel did not take.
                    const std::string line = pw + "\n";
                    const char* data = line.data();
                    std::size_t left = line.size();
                    while (left > 0) {
                        const ssize_t n = ::write(master_fd, data, left);
                        if (n <= 0) break;
                        data += n;
                        left -= static_cast<std::size_t>(n);
                    }
                    // Drain PTY until child exits (bounded to 4 seconds).
                    int status = 0;
                    for (int i = 0; i < 40; ++i) {
                        if (::poll(&pfd, 1, 100) > 0 && (pfd.revents & POLLIN)) {
                            if (::read(master_fd, buf, sizeof(buf)) <= 0) break;
                        }
                        const pid_t r = ::waitpid(pid, &status, WNOHANG);
                        if (r == pid) {
                            ok = WIFEXITED(status) && WEXITSTATUS(status) == 0;
                            break;
                        }
                        if (r < 0) break;
                    }
                    if (::waitpid(pid, &status, WNOHANG) == 0) {
                        ::kill(pid, SIGKILL);
                        ::waitpid(pid, &status, 0);
                    } else if (!ok) {
                        ok = WIFEXITED(status) && WEXITSTATUS(status) == 0;
                    }
                }
            }
        }
        if (master_fd >= 0) ::close(master_fd);
        QMetaObject::invokeMethod(self, [self, ok]() {
            if (!self) return;
            if (ok) self->finishUnlockSuccess();
            else self->finishUnlockFailure(QStringLiteral("Incorrect password"));
        }, Qt::QueuedConnection);
    }).detach();
}

void ShellCorona::finishUnlockSuccess() {
    verifying_unlock_ = false;
    locked_ = false;
    unlock_error_.clear();
    emit lockStateChanged();
}

void ShellCorona::finishUnlockFailure(const QString& reason) {
    verifying_unlock_ = false;
    unlock_error_ = reason;
    emit lockStateChanged();
    emit unlockFailedShake();
}

namespace {

bool request_logind_power_action(const QString& method_name) {
#ifdef FINN_HAVE_QT_DBUS
    QDBusInterface logind(QStringLiteral("org.freedesktop.login1"),
                          QStringLiteral("/org/freedesktop/login1"),
                          QStringLiteral("org.freedesktop.login1.Manager"),
                          QDBusConnection::systemBus());
    if (logind.isValid()) {
        QDBusReply<void> reply = logind.call(method_name, false);
        if (reply.isValid()) return true;
        qWarning("finn-shell: logind %s failed: %s",
                 qPrintable(method_name),
                 qPrintable(reply.error().message()));
    }
#else
    Q_UNUSED(method_name);
#endif
    return false;
}

}  // namespace

void ShellCorona::reboot() {
    if (request_logind_power_action(QStringLiteral("Reboot"))) return;
    finn::SessionClient client;
    std::string err;
    if (!client.power_action("reboot", &err)) {
        qWarning("finn-shell: reboot failed: %s", err.c_str());
    }
}

void ShellCorona::powerOff() {
    if (request_logind_power_action(QStringLiteral("PowerOff"))) return;
    finn::SessionClient client;
    std::string err;
    if (!client.power_action("poweroff", &err)) {
        qWarning("finn-shell: powerOff failed: %s", err.c_str());
    }
}

}  // namespace finn::shell
