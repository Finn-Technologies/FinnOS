#include "shell/core/shell_corona.hpp"

#include "common/macos_menu_bar.hpp"
#include "common/paths.hpp"
#include "compat/desktop_entry.hpp"
#include "session/client.hpp"
#include "shell/catalog_watch.hpp"
#include "shell/oobe_capability_probe.hpp"
#include "ui/finn/theme.hpp"

#include <QCoreApplication>
#include <QDateTime>
#include <QLocale>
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
        if (cat.compare(QStringLiteral("Productivity"), Qt::CaseInsensitive) == 0) {
            return QStringLiteral("Productivity");
        }
        if (cat.compare(QStringLiteral("System"), Qt::CaseInsensitive) == 0) {
            return QStringLiteral("System");
        }
        if (cat.compare(QStringLiteral("Development"), Qt::CaseInsensitive) == 0 ||
            cat.compare(QStringLiteral("Developer"), Qt::CaseInsensitive) == 0) {
            return QStringLiteral("Development");
        }
        if (cat.compare(QStringLiteral("Media"), Qt::CaseInsensitive) == 0) {
            return QStringLiteral("Media");
        }
        if (cat.compare(QStringLiteral("Internet"), Qt::CaseInsensitive) == 0) {
            return QStringLiteral("Internet");
        }
        // Any app whose category does not fit the predefined Start Menu folders
        // always goes into the "Other" folder so no installed app is hidden.
        return QStringLiteral("Other");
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

QString app_display_name(const finn::App& app) {
    if (app.source == finn::AppSource::kNative) {
        return QCoreApplication::translate("FinnOS", app.name.c_str());
    }
    return QString::fromStdString(app.name);
}

QString app_description(const finn::App& app) {
    return app.source == finn::AppSource::kNative
        ? QCoreApplication::translate("FinnOS", app.note.c_str())
        : QString::fromStdString(app.note);
}

QString search_key(const QString& value) {
    const QString folded = value.normalized(QString::NormalizationForm_D).toCaseFolded();
    QString result;
    result.reserve(folded.size());
    for (const QChar character : folded) {
        if (!character.isMark()) {
            result.append(character == QChar(0x0131) ? QChar(u'i') : character);
        }
    }
    return result;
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
        case NameRole:      return app_display_name(app);
        case IconRole:      return QString::fromStdString(app.icon);
        case CategoryRole:  return category_for_app(app);
        case NoteRole:      return app_description(app);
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
    ++catalog_version_;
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
    emit catalogChanged();
}

void AppCatalogModel::setPinnedIds(const QStringList& pins) {
    pinned_ids_ = pins;
    if (!apps_.empty()) {
        emit dataChanged(index(0), index(static_cast<int>(apps_.size()) - 1), {PinnedRole});
    }
    ++catalog_version_;
    emit catalogChanged();
}

void AppCatalogModel::setRunningAppIds(const QStringList& running) {
    running_ids_ = running;
    if (!apps_.empty()) {
        emit dataChanged(index(0), index(static_cast<int>(apps_.size()) - 1), {RunningRole});
    }
    ++catalog_version_;
    emit catalogChanged();
}

QVariantMap AppCatalogModel::toMap(const finn::App& app) const {
    const QString id = QString::fromStdString(app.id);
    QVariantMap m;
    m.insert(QStringLiteral("appId"), id);
    m.insert(QStringLiteral("name"), app_display_name(app));
    m.insert(QStringLiteral("icon"), QString::fromStdString(app.icon));
    m.insert(QStringLiteral("command"), QString::fromStdString(app.command));
    m.insert(QStringLiteral("category"), category_for_app(app));
    m.insert(QStringLiteral("note"), app_description(app));
    m.insert(QStringLiteral("source"), QString::fromLatin1(finn::app_source_name(app.source)));
    m.insert(QStringLiteral("installed"), app.installed);
    m.insert(QStringLiteral("pinned"), pinned_ids_.contains(id));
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
        const QString name = search_key(app_display_name(a));
        const QString original_name = search_key(QString::fromStdString(a.name));
        sa.name = (name == original_name ? name : name + QLatin1Char(' ') + original_name).toStdString();
        sa.installed = a.installed;
        sa.note = search_key(app_description(a) + QLatin1Char(' ') + QString::fromStdString(a.note)).toStdString();
        session_apps.push_back(std::move(sa));
    }
    const QString key = search_key(q);
    const auto matches = finn::search_apps(session_apps, key.toStdString());
    for (const auto& sa : matches) {
        const auto app = std::find_if(apps_.cbegin(), apps_.cend(), [&](const finn::App& item) {
            return item.id == sa.id;
        });
        if (app == apps_.cend()) continue;
        const QString name = app_display_name(*app);
        const QString description = app_description(*app);
        QVariantMap row;
        row.insert(QStringLiteral("kind"), QStringLiteral("app"));
        row.insert(QStringLiteral("appId"), QString::fromStdString(sa.id));
        row.insert(QStringLiteral("title"), name);
        row.insert(QStringLiteral("subtitle"), description == name ? QString() : description);
        row.insert(QStringLiteral("icon"), QString::fromStdString(app->icon));
        out.append(row);
        if (out.size() >= 8) break;
    }

    // Quick theme toggle actions
    const QString theme_terms = search_key(QCoreApplication::translate("FinnOS", "dark light theme"));
    if (key.contains(QLatin1String("dark")) || key.contains(QLatin1String("light")) ||
        key.contains(QLatin1String("theme")) || theme_terms.split(QLatin1Char(' ')).contains(key)) {
        QVariantMap act;
        act.insert(QStringLiteral("kind"), QStringLiteral("toggle_theme"));
        act.insert(QStringLiteral("title"), QCoreApplication::translate("FinnOS", "Toggle Dark / Light Appearance"));
        act.insert(QStringLiteral("subtitle"), QCoreApplication::translate("FinnOS", "System Appearance"));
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
    connect(this, &ShellCorona::macosMenuChanged, this, &ShellCorona::updateInputRegion);
    connect(this, &ShellCorona::macosStatusChanged, this, &ShellCorona::updateInputRegion);
    connect(this, &ShellCorona::macosPopupChanged, this, &ShellCorona::updateInputRegion);
    connect(this, &ShellCorona::dockDockedChanged, this, &ShellCorona::updateInputRegion);
    connect(&finn::ui::FinnThemeManager::instance(),
            &finn::ui::FinnThemeManager::themeChanged, this,
            [this]() { updateInputRegion(); });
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

void ShellCorona::setDockProgress(double progress) {
    const double clamped = std::clamp(progress, 0.0, 1.0);
    if (std::abs(dock_progress_ - clamped) < 0.0005) return;
    dock_progress_ = clamped;
    publishBlurRects();
}

double ShellCorona::outputScaleRatio() const {
    if (compositor_out_h_ > 0 && shell_window_ && shell_window_->height() > 0) {
        return std::clamp(
            static_cast<double>(compositor_out_h_) / static_cast<double>(shell_window_->height()),
            0.5, 4.0);
    }
    return 1.0;
}

void ShellCorona::publishBlurRects() {
    if (!shell_window_ || !waylandSession()) return;
    const int w = std::max(1, shell_window_->width());
    const int h = std::max(1, shell_window_->height());
    const double sx = (compositor_out_w_ > 0)
                          ? static_cast<double>(compositor_out_w_) / static_cast<double>(w)
                          : 1.0;
    const double sy = (compositor_out_h_ > 0)
                          ? static_cast<double>(compositor_out_h_) / static_cast<double>(h)
                          : 1.0;

    // Compute exact Dock pill rects for real-time compositor blur
    const QVariantList items = dockItems();
    const int n_items = static_cast<int>(items.size());
    bool has_sep = false;
    for (const QVariant& iv : items) {
        if (iv.toMap().value(QStringLiteral("separatorBefore")).toBool()) {
            has_sep = true;
            break;
        }
    }
    // Convert FinnTheme.scale from output pixels into shell-window logical
    // pixels (dividing by sy = compositor_out_h / shell_h) so wp_fractional_scale_v1
    // never double-scales the dock or popovers, even mid-scale-transition.
    const int base_apps_w = dock_apps_pill_width(n_items, has_sep);
    const int base_right_w = 130 + kDockGapPx +
                             (battery_available_ ? 164 : 130) + kDockGapPx + 154;
    const int base_total_w = base_apps_w + kDockGapPx + base_right_w;
    const qreal raw_scale =
        std::clamp(finn::ui::FinnThemeManager::instance().tokens().scale, 0.75, 3.0) / sy;
    const qreal max_dock_scale = std::max<qreal>(
        0.5 / sy, static_cast<qreal>(w - 24.0 / sx) / std::max(1, base_total_w));
    const qreal ui_scale = std::min(raw_scale, max_dock_scale);
    const auto scaled = [ui_scale](int value) {
        return static_cast<int>(std::lround(static_cast<qreal>(value) * ui_scale));
    };
    const int apps_pill_w = scaled(base_apps_w);
    const int kHomeW = scaled(130);
    const int kHwW = scaled(battery_available_ ? 164 : 130);
    const int kTimeW = scaled(154);
    const int kGap = scaled(kDockGapPx);
    const int kDockH = scaled(kDockHeightPx);
    const int right_group_w = kHomeW + kGap + kHwW + kGap + kTimeW;
    const int dock_total_w = apps_pill_w + kGap + right_group_w;
    const int dock_x = dock_layout_x(w, base_apps_w, base_right_w) -
                       static_cast<int>(std::lround(
                           static_cast<double>(dock_total_w - base_total_w) / 2.0));

    const DockAnimatedBar bar = dock_animated_bar(w, h, dock_x, dock_total_w, dock_progress_);
    const double float_margin = std::round(20.0 * ui_scale);
    const double docked_scale = std::min<double>(
        raw_scale, std::max<double>(0.5 / sy, (static_cast<double>(w) - 24.0 / sx) / 713.0));
    const double docked_h = std::max(28.0 / sy, 52.0 * docked_scale);
    const double float_h = 44.0 * ui_scale;
    const double fused_h = float_h + (docked_h - float_h) * bar.expand_t;
    const double fused_bottom = (static_cast<double>(h) - float_margin) + float_margin * bar.expand_t;
    const double fused_y = std::max(0.0, fused_bottom - fused_h);
    const double bar_center_y = fused_bottom - fused_h / 2.0;
    const int dock_y = std::max(0, static_cast<int>(std::lround(bar_center_y - kDockH / 2.0)));

    // Publish exact frosted-glass rects matching DesktopShell.qml / popover QML geometry
    // in compositor output coordinates (logical * sx/sy).
    QByteArray out;
    auto addRect = [&out, sx, sy](double rx, double ry, double rw, double rh, double rr) {
        if (rw <= 0.5 || rh <= 0.5) return;
        const int px = static_cast<int>(std::lround(rx * sx));
        const int py = static_cast<int>(std::lround(ry * sy));
        const int pw = static_cast<int>(std::lround(rw * sx));
        const int ph = static_cast<int>(std::lround(rh * sy));
        const int pr = static_cast<int>(std::lround(rr * sy));
        out += QByteArray::number(px) + '\t' + QByteArray::number(py) + '\t' +
               QByteArray::number(pw) + '\t' + QByteArray::number(ph) + '\t' +
               QByteArray::number(pr) + '\n';
    };
    if (!locked_ && !oobe_active_) {
        // 1. Desktop taskbar: pre-fuse (4 pills stretching across gaps) or
        // fused capsule expanding smoothly to the full-width docked bar.
        if (bar.fused) {
            addRect(bar.x, fused_y, bar.width, fused_h, bar.radius * ui_scale);
        } else {
            const double pill_xs[4] = {
                static_cast<double>(dock_x),
                static_cast<double>(dock_x + apps_pill_w + kGap),
                static_cast<double>(dock_x + apps_pill_w + kGap + kHomeW + kGap),
                static_cast<double>(dock_x + apps_pill_w + kGap + kHomeW + kGap + kHwW + kGap),
            };
            const double pill_ws[4] = {
                static_cast<double>(apps_pill_w),
                static_cast<double>(kHomeW),
                static_cast<double>(kHwW),
                static_cast<double>(kTimeW),
            };
            for (int i = 0; i < 4; ++i) {
                double px = 0.0;
                double pw = 0.0;
                dock_animated_pill_span(i, pill_xs[i], pill_ws[i], bar.merge_t, px, pw);
                addRect(px, dock_y, pw, kDockH, kDockPillRadiusPx * ui_scale);
            }
        }

        // 2. Active desktop popover (exact scaled QML positions, sizes, and radii)
        const qreal pop_scale = std::min({
            raw_scale,
            std::max<qreal>(0.5, static_cast<qreal>(w - 32) / 600.0),
            std::max<qreal>(0.5, (static_cast<qreal>(h) - fused_h - 48.0) / 480.0),
        });
        const double pop_gap = std::round(15.0 * ui_scale);
        const double bar_top = fused_y;
        const double rest_right = static_cast<double>(dock_x + dock_total_w);
        if (active_panel_ == QLatin1String("home")) {
            const double pw = 585.0 * pop_scale;
            const double ph = 460.0 * pop_scale;
            addRect((w - pw) / 2.0, std::max(0.0, bar_top - pop_gap - ph), pw, ph, 12.0 * pop_scale);
        } else if (active_panel_ == QLatin1String("search")) {
            const double spot_y = std::max(48.0, std::round(h * 0.28));
            const double sw1 = 300.0 * pop_scale;
            const double sh1 = 44.0 * pop_scale;
            const double sw2 = 350.0 * pop_scale;
            const double sh2 = 228.0 * pop_scale;
            addRect((w - sw1) / 2.0, spot_y, sw1, sh1, 22.0 * pop_scale);
            addRect((w - sw2) / 2.0, spot_y + (44.0 + 14.0) * pop_scale, sw2, sh2, 12.0 * pop_scale);
        } else if (active_panel_ == QLatin1String("control")) {
            const double pw = 444.0 * pop_scale;
            const double ph = 256.0 * pop_scale;
            const double right_edge = std::min(static_cast<double>(w - 16), std::max(16.0 + pw, rest_right));
            addRect(right_edge - pw, std::max(0.0, bar_top - pop_gap - ph), pw, ph, 12.0 * pop_scale);
        } else if (active_panel_ == QLatin1String("notifications")) {
            const double pw = 380.0 * pop_scale;
            const double ph = 440.0 * pop_scale;
            const double right_edge = std::min(static_cast<double>(w - 16), std::max(16.0 + pw, rest_right));
            addRect(right_edge - pw, std::max(0.0, bar_top - pop_gap - ph), pw, ph, 12.0 * pop_scale);
        } else if (active_panel_ == QLatin1String("windows")) {
            const double pw = 520.0 * pop_scale;
            const double ph = 300.0 * pop_scale;
            const double ov_gap = std::round(12.0 * ui_scale) + 6.0 * pop_scale;
            addRect((w - pw) / 2.0, std::max(0.0, bar_top - ov_gap - ph), pw, ph, 12.0 * pop_scale);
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
            addRect(hover_blur_rect_.x(), hover_blur_rect_.y(),
                    hover_blur_rect_.width(), hover_blur_rect_.height(),
                    hover_blur_radius_);
        }
    }
    const QString dir = QString::fromLatin1(finn::kCompositorStateDir);
    // Compare-before-write, like dock-targets below: publishBlurRects runs
    // per animation frame, and rewriting + renaming the file every frame
    // woke the compositor's state watcher (and this shell's own) 60-240x/s
    // even when the rects had not changed by a single pixel.
    if (out != blur_rects_raw_) {
        blur_rects_raw_ = out;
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

    // Publish each open/minimized window's taskbar icon center in compositor
    // output coordinates so finn-comp animates minimize straight into the icon
    // without ever knowing app IDs.
    const double row_w =
        n_items * static_cast<double>(kDockAppTileWidthPx) +
        std::max(0, n_items - 1) * static_cast<double>(kDockAppTileSpacingPx) +
        (has_sep ? static_cast<double>(kDockAppSepWidthPx) : 0.0);
    double cur_x = static_cast<double>(dock_x) + std::max(0.0, (apps_pill_w - row_w) * 0.5);
    const double icon_cy = (static_cast<double>(dock_y) + 22.0) * sy;

    QByteArray targets;
    for (const QVariant& iv : items) {
        const QVariantMap im = iv.toMap();
        if (im.value(QStringLiteral("separatorBefore")).toBool()) {
            cur_x += static_cast<double>(kDockAppSepWidthPx);
        }
        const double icon_cx = (cur_x + static_cast<double>(kDockAppTileWidthPx) * 0.5) * sx;
        const QVariantList wins = im.value(QStringLiteral("windows")).toList();
        for (const QVariant& wv : wins) {
            const QString wid = wv.toMap().value(QStringLiteral("id")).toString();
            if (!wid.isEmpty()) {
                targets += wid.toUtf8() + '\t' +
                           QByteArray::number(static_cast<int>(std::lround(icon_cx))) + '\t' +
                           QByteArray::number(static_cast<int>(std::lround(icon_cy))) + '\n';
            }
        }
        cur_x += static_cast<double>(kDockAppTileWidthPx + kDockAppTileSpacingPx);
    }
    if (targets != dock_targets_raw_) {
        dock_targets_raw_ = targets;
        const QString t_tmp = dir + QStringLiteral("/dock-targets.tsv.tmp");
        const QString t_dst = dir + QStringLiteral("/dock-targets.tsv");
        QFile tf(t_tmp);
        if (tf.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
            tf.write(targets);
            tf.close();
            ::chmod(t_tmp.toUtf8().constData(), 0644);
            ::rename(t_tmp.toUtf8().constData(), t_dst.toUtf8().constData());
        }
    }
}

void ShellCorona::updateInputRegion() {
    if (!shell_window_ || !waylandSession()) return;
    publishBlurRects();

    const int w = std::max(1, shell_window_->width());
    const int h = std::max(1, shell_window_->height());
    const double sx = (compositor_out_w_ > 0)
                          ? static_cast<double>(compositor_out_w_) / static_cast<double>(w)
                          : 1.0;
    const double sy = (compositor_out_h_ > 0)
                          ? static_cast<double>(compositor_out_h_) / static_cast<double>(h)
                          : 1.0;
    const QVariantList items = dockItems();
    const int n_items = static_cast<int>(items.size());
    bool has_sep = false;
    for (const QVariant& iv : items) {
        if (iv.toMap().value(QStringLiteral("separatorBefore")).toBool()) {
            has_sep = true;
            break;
        }
    }
    // Convert FinnTheme.scale from output pixels into shell-window logical
    // pixels (dividing by sy = compositor_out_h / shell_h) so wp_fractional_scale_v1
    // never double-scales the dock or popovers, even mid-scale-transition.
    const int base_apps_w = dock_apps_pill_width(n_items, has_sep);
    const int base_right_w = 130 + kDockGapPx +
                             (battery_available_ ? 164 : 130) + kDockGapPx + 154;
    const int base_total_w = base_apps_w + kDockGapPx + base_right_w;
    const qreal raw_scale =
        std::clamp(finn::ui::FinnThemeManager::instance().tokens().scale, 0.75, 3.0) / sy;
    const qreal max_dock_scale = std::max<qreal>(
        0.5 / sy, static_cast<qreal>(w - 24.0 / sx) / std::max(1, base_total_w));
    const qreal ui_scale = std::min(raw_scale, max_dock_scale);
    const auto scaled = [ui_scale](int value) {
        return static_cast<int>(std::lround(static_cast<qreal>(value) * ui_scale));
    };
    const int apps_pill_w = scaled(base_apps_w);
    const int kHomeW = scaled(130);
    const int kHwW = scaled(battery_available_ ? 164 : 130);
    const int kTimeW = scaled(154);
    const int kGap = scaled(kDockGapPx);
    const int kDockH = scaled(kDockHeightPx);
    const int right_group_w = kHomeW + kGap + kHwW + kGap + kTimeW;
    const int dock_total_w = apps_pill_w + kGap + right_group_w;
    const int dock_x = dock_layout_x(w, base_apps_w, base_right_w) -
                       static_cast<int>(std::lround(
                           static_cast<double>(dock_total_w - base_total_w) / 2.0));
    const bool docked = dockDocked();
    const int float_margin = scaled(20);
    const int dock_surface_h = scaled(dock_surface_height(docked));
    const int dock_bar_y = std::max(0, h - dock_surface_h);
    const int dock_y = docked ? std::max(0, h - (dock_surface_h + kDockH) / 2)
                              : std::max(0, (h - float_margin) - kDockH);

    if (locked_ || !active_panel_.isEmpty()) {
        shell_window_->setMask(QRegion());
        return;
    }
    // A transient guest popup is modal (as in AppKit): it owns the screen
    // until picked or dismissed, so the mask covers everything and the
    // QML dismiss area can receive the outside click.
    if (macos_popup_visible_) {
        shell_window_->setMask(QRegion(QRect(0, 0, w, h)));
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
    // Include the active dock hover tooltip/window-preview strip (plus a vertical
    // bridge down to the dock) so the pointer can glide smoothly into the preview
    // cards and click to restore or close windows without losing Wayland focus.
    if (hover_blur_rect_.width() > 1.0 && hover_blur_rect_.height() > 1.0) {
        const int hx = std::max(0, static_cast<int>(std::floor(hover_blur_rect_.x())) - 4);
        const int hy = std::max(0, static_cast<int>(std::floor(hover_blur_rect_.y())) - 4);
        const int hw = static_cast<int>(std::ceil(hover_blur_rect_.width())) + 8;
        const int hbottom = std::max(
            static_cast<int>(std::ceil(hover_blur_rect_.bottom())) + 16,
            dock_y + 4);
        reg |= QRect(hx, hy, hw, std::max(1, hbottom - hy));
    }
    // macOS global menu bar strip (and its open dropdown band): without
    // these rects the mask would pass every top-bar click to the app.
    if (macos_menu_visible_ || macos_status_visible_) {
        const int bar_h = scaled(30);
        reg |= QRect(0, 0, w, bar_h);
        if (macos_menu_dropdown_open_) {
            reg |= QRect(0, bar_h, w, scaled(340));
        }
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
    // A fresh shell starts unlocked; clear any stale compositor lock state
    // left by a previous shell instance (e.g. after a crash while locked).
    if (!locked_) {
        const QString state_dir = QString::fromLatin1(finn::kCompositorStateDir);
        QDir().mkpath(state_dir);
        QFile notify(QString::fromLatin1(finn::kUnlockRequestPath));
        if (notify.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
            notify.write("unlock\n");
            notify.close();
        }
    }
    setupLockWatchers();
    setupCatalogWatchers();
    maybeLaunchFirstBootOobe();
    QTimer::singleShot(4000, this, &ShellCorona::pollOtaStatus);
    ota_timer_.setInterval(30 * 60 * 1000);
    connect(&ota_timer_, &QTimer::timeout, this, &ShellCorona::pollOtaStatus);
    ota_timer_.start();
}

void ShellCorona::setupCatalogWatchers() {
    catalog_reload_timer_.setSingleShot(true);
    catalog_reload_timer_.setInterval(200);
    connect(&catalog_reload_timer_, &QTimer::timeout, this, [this]() {
        app_model_->reload();
        emit windowsChanged();
    });

    // Watch a target, or — when an installer has not created it yet — the
    // nearest existing ancestor directory. An app installed into a location
    // that did not exist at login would otherwise never be noticed, because
    // QFileSystemWatcher cannot watch a path that is not there.
    auto addWatchPath = [this](const QString& p) {
        if (p.isEmpty()) return;
        if (!catalog_watch_targets_.contains(p)) catalog_watch_targets_.append(p);
        if (catalog_watcher_.files().contains(p) ||
            catalog_watcher_.directories().contains(p)) {
            return;
        }
        const std::string watched =
            finn::shell::nearest_existing_watch_path(p.toStdString());
        if (watched.empty()) return;
        const QString watch_path = QString::fromStdString(watched);
        if (catalog_watcher_.files().contains(watch_path) ||
            catalog_watcher_.directories().contains(watch_path)) {
            return;
        }
        catalog_watcher_.addPath(watch_path);
    };
    auto rewatchAll = [this, addWatchPath]() {
        const QStringList targets = catalog_watch_targets_;
        for (const QString& t : targets) addWatchPath(t);
    };

    const QString home = QDir::homePath();
    const QStringList dirs = {
        QStringLiteral("/var/lib/finn"),
        QStringLiteral("/var/lib/flatpak/exports/share/applications"),
        QString::fromLatin1(finn::kHomebrewShareDir),
        QString::fromLatin1(finn::kHomebrewDesktopDir),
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
        QStringLiteral("/opt"),
        QStringLiteral("/usr/local/share/applications"),
        QStringLiteral("/usr/share/applications"),
    };
    for (const QString& d : dirs) {
        if (d.startsWith(home + QStringLiteral("/.local/share/finn"))) QDir().mkpath(d);
        addWatchPath(d);
    }
    const QStringList files = {
        QString::fromLatin1(finn::kInstalledPath),
        QString::fromLatin1(finn::kCataloguePath),
        home + QLatin1Char('/') + QString::fromLatin1(finn::kUserWindowsConfRel),
        home + QLatin1Char('/') + QString::fromLatin1(finn::kUserOhosRegistryRel),
        home + QLatin1Char('/') + QString::fromLatin1(finn::kUserAndroidRegistryRel),
        home + QLatin1Char('/') + QString::fromLatin1(finn::kWinePrefixRel) + QStringLiteral("/system.reg"),
        home + QLatin1Char('/') + QString::fromLatin1(finn::kWinePrefixRel) + QStringLiteral("/user.reg"),
    };
    for (const QString& f : files) addWatchPath(f);

    connect(&catalog_watcher_, &QFileSystemWatcher::directoryChanged, this,
            [this, rewatchAll](const QString&) {
                rewatchAll();
                catalog_reload_timer_.start();
            });
    connect(&catalog_watcher_, &QFileSystemWatcher::fileChanged, this,
            [this, rewatchAll](const QString&) {
                // Atomic writes (rename over the file) drop the watch; restore it.
                rewatchAll();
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

void ShellCorona::refreshLanguage() {
    app_model_->reload();
    updateClock();
    refreshHardwareStatus();
    emit statusChanged();
}

void ShellCorona::updateClock() {
    const QDateTime now = QDateTime::currentDateTime();
    const QLocale locale;
    const QString dd = locale.toString(now.date(), QStringLiteral("ddd d MMM"));
    const QString dt = now.toString(QStringLiteral("HH:mm"));
    const QString ld = locale.toString(now.date(), QStringLiteral("dddd, d MMMM"));
    if (dd != dock_date_text_ || dt != dock_time_text_ || ld != lock_date_text_) {
        dock_date_text_ = dd;
        dock_time_text_ = dt;
        lock_date_text_ = ld;
        lock_time_text_ = dt;
        emit clockChanged();
    }
}

QString ShellCorona::networkIcon() const {
    if (wifi_enabled_ && !wifi_ssid_.isEmpty()) {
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
        const bool wifi_connected = wifi_enabled_ && !wifi_ssid_.isEmpty();
        if (wifi_connected || !wired_connected_) {
            return QCoreApplication::translate("FinnOS", "Wi-Fi");
        }
        return QCoreApplication::translate("FinnOS", "Ethernet");
    }
    if (wired_connected_) {
        return QCoreApplication::translate("FinnOS", "Ethernet");
    }
    return QCoreApplication::translate("FinnOS", "Network");
}

QString ShellCorona::networkSubtitle() const {
    if (wifi_available_) {
        const bool wifi_connected = wifi_enabled_ && !wifi_ssid_.isEmpty();
        if (wifi_connected) return wifi_ssid_;
        if (wired_connected_) return QCoreApplication::translate("FinnOS", "Connected");
        return wifi_enabled_ ? QCoreApplication::translate("FinnOS", "Not connected") : QCoreApplication::translate("FinnOS", "Off");
    }
    if (wired_connected_) {
        return QCoreApplication::translate("FinnOS", "Connected");
    }
    return QCoreApplication::translate("FinnOS", "Not connected");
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
    const QString next_wifi_ssid = net.active_wifi_ssid;

    const bool next_wired = net.wired_connected;
    const QString next_wired_label = net.wired_label;

    const bool next_bt_avail = bt.available;
    const bool next_bt_en = bt.available && bt.powered;
    QString next_bt_sub;
    if (!bt.available) {
        next_bt_sub = QCoreApplication::translate("FinnOS", "Unavailable");
    } else if (!bt.powered) {
        next_bt_sub = QCoreApplication::translate("FinnOS", "Off");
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
            next_bt_sub = QCoreApplication::translate("FinnOS", "%1 connected").arg(connected_count);
        } else {
            next_bt_sub = QCoreApplication::translate("FinnOS", "On");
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
    const QString battery_state = QCoreApplication::translate("FinnOS", bat.state.c_str());
    const QString next_bat_txt = bat.available
        ? QCoreApplication::translate("FinnOS", "%1% · %2").arg(next_bat_pct).arg(battery_state)
        : battery_state;

    const bool next_med_avail = med.active;
    const bool next_med_play = med.playing;
    const QString next_med_title = med.active && !med.title.isEmpty()
        ? med.title : QCoreApplication::translate("FinnOS", "No media playing");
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
                    if (!notified_ota_pending_) {
                        notified_ota_pending_ = true;
                        notif_model_->push(
                            QStringLiteral("System Update"), 0, QStringLiteral("settings-app"),
                            QStringLiteral("Restart Required"),
                            QStringLiteral("FinnOS update is staged and ready on reboot"), 7000);
                    }
                    return;
                }
                const auto avail = obj.value(QStringLiteral("available_update")).toObject();
                const bool eligible = avail.value(QStringLiteral("eligible")).toBool(false);
                const QString ver = avail.value(QStringLiteral("version")).toString().trimmed();
                if (eligible && !ver.isEmpty() && ver != notified_ota_version_) {
                    notified_ota_version_ = ver;
                    notif_model_->push(
                        QStringLiteral("System Update"), 0, QStringLiteral("settings-app"),
                        QStringLiteral("FinnOS %1 Available").arg(ver),
                        QStringLiteral("Open Settings, Software Update to install"), 7000);
                }
            });
    proc->start(exe, {QStringLiteral("status"), QStringLiteral("--json")});
}

namespace {

QString strip_app_id_prefix(const QString& id) {
    QString s = id.trimmed().toLower();
    static const QStringList kPrefixes = {
        QStringLiteral("linux:"),   QStringLiteral("flatpak:"),
        QStringLiteral("win:"),     QStringLiteral("win11-"),
        QStringLiteral("macos:"),   QStringLiteral("ohos:"),
        QStringLiteral("android:"), QStringLiteral("finn-"),
    };
    for (const QString& p : kPrefixes) {
        if (s.startsWith(p)) return s.mid(p.size());
    }
    return s;
}

QString strip_exe_suffix(const QString& s) {
    if (s.endsWith(QLatin1String(".exe"), Qt::CaseInsensitive)) {
        return s.left(s.size() - 4);
    }
    return s;
}

bool window_matches_app_entry(const TrackedWindowItem& w,
                              const QString& app_id,
                              const QString& app_name,
                              const QString& app_cmd = QString()) {
    const QString id_l = app_id.trimmed().toLower();
    const QString id_bare = strip_exe_suffix(strip_app_id_prefix(id_l));
    const QString name_l = app_name.trimmed().toLower();
    const QString wa = w.app_id.trimmed().toLower();
    const QString wa_bare = strip_exe_suffix(strip_app_id_prefix(wa));
    const QString wt = w.title.trimmed().toLower();

    if (!wa.isEmpty() && !id_l.isEmpty()) {
        if (wa == id_l || wa == QLatin1String("finn-") + id_l ||
            (!id_bare.isEmpty() && (wa == id_bare || wa_bare == id_bare))) {
            return true;
        }
        // Reverse-DNS matching (e.g. org.mozilla.firefox vs firefox)
        const QString wa_last = wa_bare.contains(QLatin1Char('.'))
                                    ? wa_bare.section(QLatin1Char('.'), -1)
                                    : wa_bare;
        const QString id_last = id_bare.contains(QLatin1Char('.'))
                                    ? id_bare.section(QLatin1Char('.'), -1)
                                    : id_bare;
        if (wa_last.size() >= 3 && id_last.size() >= 3 && wa_last == id_last) {
            return true;
        }
        if (id_bare.size() >= 3 && wa_bare.contains(id_bare)) {
            return true;
        }
    }

    if (!app_cmd.isEmpty() && !wa_bare.isEmpty()) {
        const QString cmd_tok = app_cmd.trimmed().section(QLatin1Char(' '), 0, 0);
        const QString cmd_base = strip_exe_suffix(QFileInfo(cmd_tok).fileName().toLower());
        if (cmd_base.size() >= 3 && (wa_bare == cmd_base || wa == cmd_base)) {
            return true;
        }
    }

    if (!wt.isEmpty()) {
        if (!name_l.isEmpty() && (wt == name_l || wt.startsWith(name_l) ||
                                  wt.endsWith(QLatin1String(" - ") + name_l) ||
                                  wt.endsWith(QLatin1String(" \u2014 ") + name_l))) {
            return true;
        }
        if (id_bare.size() >= 3 && wt.contains(id_bare)) {
            return true;
        }
    }
    return false;
}

QString probe_fallback_window_icon(const TrackedWindowItem& w) {
    if (!w.app_id.isEmpty()) {
        const QString candidates[] = {
            w.app_id,
            w.app_id.toLower(),
            strip_exe_suffix(w.app_id.toLower()),
            w.app_id.contains(QLatin1Char('.')) ? w.app_id.section(QLatin1Char('.'), -1).toLower() : QString(),
        };
        for (const QString& cand : candidates) {
            if (cand.isEmpty()) continue;
            const std::string resolved = finn::compat::resolve_icon_path(cand.toStdString());
            if (!resolved.empty()) return QString::fromStdString(resolved);
        }
        if (w.app_id.endsWith(QLatin1String(".exe"), Qt::CaseInsensitive)) {
            return QStringLiteral("windows.svg");
        }
    }
    return QStringLiteral("native-apps");
}

}  // namespace

QVariantList ShellCorona::openWindows() const {
    QVariantList out;
    const auto& apps = app_model_->apps();
    for (const auto& w : open_windows_) {
        QString icon;
        for (const auto& a : apps) {
            const QString aid = QString::fromStdString(a.id);
            const QString aname = QString::fromStdString(a.name);
            const QString acmd = QString::fromStdString(a.command);
            if (window_matches_app_entry(w, aid, aname, acmd)) {
                icon = QString::fromStdString(a.icon);
                break;
            }
        }
        if (icon.isEmpty()) {
            icon = probe_fallback_window_icon(w);
        }
        QVariantMap m;
        m.insert(QStringLiteral("id"), w.id);
        m.insert(QStringLiteral("title"), w.title);
        m.insert(QStringLiteral("appId"), w.app_id);
        m.insert(QStringLiteral("icon"), icon);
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
    const int shell_w = std::max(1, shell_window_->width());
    const int shell_h = std::max(1, shell_window_->height());
    const qreal dpr = std::max(1.0, shell_window_->devicePixelRatio());
    // windows.tsv carries compositor output coordinates; convert them into
    // shell_window_'s logical coordinate space before comparing against the
    // logical taskbar geometry.
    const qreal sx = (compositor_out_w_ > 0)
                         ? static_cast<qreal>(compositor_out_w_) / shell_w
                         : dpr;
    const qreal sy = (compositor_out_h_ > 0)
                         ? static_cast<qreal>(compositor_out_h_) / shell_h
                         : dpr;

    const QVariantList items = dockItems();
    const int n_items = static_cast<int>(items.size());
    bool has_sep = false;
    for (const QVariant& iv : items) {
        if (iv.toMap().value(QStringLiteral("separatorBefore")).toBool()) {
            has_sep = true;
            break;
        }
    }
    const int apps_pill_w = dock_apps_pill_width(n_items, has_sep);
    constexpr int kHomeW = 130;
    const int kHwW = battery_available_ ? 164 : 130;
    constexpr int kTimeW = 154;
    constexpr int kGap = kDockGapPx;
    const int right_group_w = kHomeW + kGap + kHwW + kGap + kTimeW;
    const int dock_total_w = apps_pill_w + kGap + right_group_w;
    const int dock_x = dock_layout_x(shell_w, apps_pill_w, right_group_w);

    const int out_h = (compositor_out_h_ > 0) ? compositor_out_h_ : shell_h;
    const double cur_scale = std::clamp(
        static_cast<double>(finn::ui::FinnThemeManager::instance().tokens().scale), 0.75, 3.0);
    const int float_dock_top = out_h - static_cast<int>(std::lround(64.0 * cur_scale));
    std::vector<DockWindowRect> rects;
    rects.reserve(open_windows_.size());
    for (const auto& w : open_windows_) {
        if (!w.minimized && (w.y + w.height) >= float_dock_top) return true;
        rects.push_back(DockWindowRect{
            static_cast<int>(std::lround(w.x / sx)),
            static_cast<int>(std::lround(w.y / sy)),
            static_cast<int>(std::lround(w.width / sx)),
            static_cast<int>(std::lround(w.height / sy)),
            w.minimized,
        });
    }
    return taskbar_docked(rects, shell_h, dock_x, dock_total_w);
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
            if (act.startsWith(QLatin1String("context-menu\t"))) {
                const QStringList parts = act.split(QLatin1Char('\t'));
                if (parts.size() >= 3) {
                    const int shell_w = shell_window_ ? shell_window_->width() : compositor_out_w_;
                    const int shell_h = shell_window_ ? shell_window_->height() : compositor_out_h_;
                    const int cx = compositor_to_shell(parts[1].toInt(), compositor_out_w_, shell_w);
                    const int cy = compositor_to_shell(parts[2].toInt(), compositor_out_h_, shell_h);
                    const int dock_guard = compositor_to_shell(static_cast<int>(std::lround(76.0 * std::clamp(
                        static_cast<double>(finn::ui::FinnThemeManager::instance().tokens().scale), 0.75, 3.0))),
                        compositor_out_h_, shell_h);
                    if (shell_h <= 0 || cy < shell_h - dock_guard) {
                        openPanel(QStringLiteral("desktop-menu"));
                        emit desktopContextMenuRequested(cx, cy);
                    }
                }
            } else {
                togglePanel(act);
            }
        }
    }

    const QString path =
        QString::fromLatin1(finn::kCompositorStateDir) + QStringLiteral("/windows.tsv");
    QFile f(path);
    std::vector<TrackedWindowItem> next;
    int next_out_w = compositor_out_w_;
    int next_out_h = compositor_out_h_;
    if (f.open(QIODevice::ReadOnly | QIODevice::Text)) {
        while (!f.atEnd()) {
            const QString line = QString::fromUtf8(f.readLine()).trimmed();
            if (line.isEmpty()) continue;
            if (line.startsWith(QLatin1String("#OUT\t"))) {
                const QStringList oc = line.split(QLatin1Char('\t'));
                if (oc.size() >= 3) {
                    const int ow = oc[1].toInt();
                    const int oh = oc[2].toInt();
                    if (ow > 0 && oh > 0) {
                        next_out_w = ow;
                        next_out_h = oh;
                    }
                }
                continue;
            }
            if (line.startsWith(QLatin1Char('#'))) continue;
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
    bool same = (next.size() == open_windows_.size() &&
                 next_out_w == compositor_out_w_ &&
                 next_out_h == compositor_out_h_);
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
        compositor_out_w_ = next_out_w;
        compositor_out_h_ = next_out_h;
        open_windows_ = std::move(next);
        emit windowsChanged();
        if (dockDocked() != was_docked) emit dockDockedChanged();
    }
    pollMacosMenu();
    pollMacosStatus();
    pollMacosPopup();
}

namespace {

QVariantList macosMenuItemsToVariant(const std::vector<finn::macos_menu::Item>& items,
                                     const std::string& parent_path,
                                     const std::string& id_prefix) {
    QVariantList out;
    for (std::size_t i = 0; i < items.size(); ++i) {
        const auto& item = items[i];
        const std::string path =
            finn::macos_menu::join_path(parent_path, static_cast<int>(i));
        QVariantMap m;
        m.insert(QStringLiteral("id"),
                 QString::fromStdString(id_prefix + path));
        m.insert(QStringLiteral("label"), QString::fromStdString(item.title));
        m.insert(QStringLiteral("enabled"), item.enabled && !item.separator);
        m.insert(QStringLiteral("separator"), item.separator);
        m.insert(QStringLiteral("shortcut"),
                 QString::fromStdString(finn::macos_menu::format_shortcut(
                     item.key_equivalent)));
        m.insert(QStringLiteral("children"),
                 macosMenuItemsToVariant(item.children, path, id_prefix));
        out.append(m);
    }
    return out;
}

}  // namespace

void ShellCorona::pollMacosMenu() {
    // finn-darwin publishes macos-menu-<pid>.tsv while its window is active
    // (common/macos_menu_bar.hpp). The newest valid file wins; the bar is
    // only visible while a finn-darwin window is the activated window, so
    // another app's menus never linger over a native FinnOS app.
    bool mac_focused = false;
    for (const auto& w : open_windows_) {
        if (w.activated && !w.minimized &&
            (w.app_id == QLatin1String("finn-darwin") ||
             w.app_id.startsWith(QLatin1String("macos:")) ||
             w.app_id.contains(QLatin1String("finn-darwin")))) {
            mac_focused = true;
            break;
        }
    }

    std::optional<finn::macos_menu::MenuBar> parsed;
    QByteArray raw;
    const QString dir = QString::fromStdString(finn::macos_menu_dir());
    const QFileInfoList entries =
        QDir(dir).entryInfoList({QStringLiteral("macos-menu-*.tsv")}, QDir::Files);
    std::vector<QFileInfo> sorted(entries.begin(), entries.end());
    std::sort(sorted.begin(), sorted.end(), [](const QFileInfo& a, const QFileInfo& b) {
        return a.lastModified() > b.lastModified();
    });
    for (const QFileInfo& info : sorted) {
        QFile f(info.absoluteFilePath());
        if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) continue;
        const QByteArray bytes = f.readAll();
        auto candidate = finn::macos_menu::parse(
            std::string_view(bytes.constData(), static_cast<std::size_t>(bytes.size())));
        if (candidate) {
            parsed = std::move(*candidate);
            raw = bytes;
            break;
        }
    }

    const bool visible = mac_focused && parsed.has_value() && !parsed->items.empty();
    const QString app_name =
        parsed ? QString::fromStdString(parsed->app_name) : QString{};
    const int pid = parsed ? parsed->pid : 0;
    if (raw == macos_menu_raw_ && visible == macos_menu_visible_ &&
        app_name == macos_menu_app_name_ && pid == macos_menu_pid_) {
        return;
    }
    macos_menu_raw_ = raw;
    macos_menu_visible_ = visible;
    macos_menu_app_name_ = app_name;
    macos_menu_pid_ = pid;
    macos_menu_items_ = parsed ? macosMenuItemsToVariant(parsed->items, "", "m:")
                               : QVariantList{};
    if (!visible) macos_menu_dropdown_open_ = false;
    emit macosMenuChanged();
}

void ShellCorona::pollMacosStatus() {
    // NSStatusItem menus (macos-status-<pid>.tsv) belong to menu-bar apps
    // that may have no focused window, so there is no focus gate here: the
    // newest publisher's items render at the right of the top bar until it
    // exits and removes its file.
    std::optional<finn::macos_menu::StatusMenuBar> parsed;
    QByteArray raw;
    const QString dir = QString::fromStdString(finn::macos_menu_dir());
    const QFileInfoList entries =
        QDir(dir).entryInfoList({QStringLiteral("macos-status-*.tsv")}, QDir::Files);
    std::vector<QFileInfo> sorted(entries.begin(), entries.end());
    std::sort(sorted.begin(), sorted.end(), [](const QFileInfo& a, const QFileInfo& b) {
        return a.lastModified() > b.lastModified();
    });
    for (const QFileInfo& info : sorted) {
        QFile f(info.absoluteFilePath());
        if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) continue;
        const QByteArray bytes = f.readAll();
        auto candidate = finn::macos_menu::parse_status(
            std::string_view(bytes.constData(), static_cast<std::size_t>(bytes.size())));
        if (candidate) {
            parsed = std::move(*candidate);
            raw = bytes;
            break;
        }
    }

    const bool visible = parsed.has_value() && !parsed->menus.empty();
    const int pid = parsed ? parsed->pid : 0;
    if (raw == macos_status_raw_ && visible == macos_status_visible_ &&
        pid == macos_status_pid_) {
        return;
    }
    macos_status_raw_ = raw;
    macos_status_visible_ = visible;
    macos_status_pid_ = pid;
    macos_status_items_ = QVariantList{};
    if (parsed) {
        for (std::size_t i = 0; i < parsed->menus.size(); ++i) {
            const auto& menu = parsed->menus[i];
            QVariantMap m;
            m.insert(QStringLiteral("id"),
                     QStringLiteral("s:%1").arg(static_cast<int>(i)));
            m.insert(QStringLiteral("label"), QString::fromStdString(menu.title));
            m.insert(QStringLiteral("hasImage"), menu.has_image);
            m.insert(QStringLiteral("imagePath"),
                     QString::fromStdString(menu.image_path));
            m.insert(QStringLiteral("enabled"), true);
            m.insert(QStringLiteral("separator"), false);
            m.insert(QStringLiteral("shortcut"), QString{});
            m.insert(QStringLiteral("children"),
                     macosMenuItemsToVariant(
                         menu.items, "",
                         QStringLiteral("s:%1:").arg(static_cast<int>(i)).toStdString()));
            macos_status_items_.append(m);
        }
    }
    emit macosStatusChanged();
}

void ShellCorona::pollMacosPopup() {
    std::optional<finn::macos_menu::PopupMenu> parsed;
    QByteArray raw;
    const QString dir = QString::fromStdString(finn::macos_menu_dir());
    const QFileInfoList entries =
        QDir(dir).entryInfoList({QStringLiteral("macos-popup-*.tsv")}, QDir::Files);
    std::vector<QFileInfo> sorted(entries.begin(), entries.end());
    std::sort(sorted.begin(), sorted.end(), [](const QFileInfo& a, const QFileInfo& b) {
        return a.lastModified() > b.lastModified();
    });
    for (const QFileInfo& info : sorted) {
        QFile f(info.absoluteFilePath());
        if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) continue;
        const QByteArray bytes = f.readAll();
        auto candidate = finn::macos_menu::parse_popup(
            std::string_view(bytes.constData(), static_cast<std::size_t>(bytes.size())));
        if (candidate) {
            parsed = std::move(*candidate);
            raw = bytes;
            break;
        }
    }

    const QString key = parsed ? QStringLiteral("%1:%2").arg(parsed->pid).arg(
                                     static_cast<qulonglong>(parsed->sequence))
                               : QString{};
    const bool dismissed = parsed.has_value() && key == macos_popup_dismissed_key_;
    const bool visible = parsed.has_value() && !parsed->items.empty() && !dismissed;
    const int pid = parsed ? parsed->pid : 0;
    if (raw == macos_popup_raw_ && visible == macos_popup_visible_ &&
        pid == macos_popup_pid_) {
        return;
    }
    macos_popup_raw_ = raw;
    macos_popup_visible_ = visible;
    macos_popup_pid_ = pid;
    macos_popup_x_ = parsed ? parsed->x : 0;
    macos_popup_y_ = parsed ? parsed->y : 0;
    macos_popup_items_ = parsed ? macosMenuItemsToVariant(parsed->items, "", "p:")
                                : QVariantList{};
    emit macosPopupChanged();
}

void ShellCorona::dismissMacosPopup() {
    if (macos_popup_pid_ <= 0) return;
    // Remember this (pid, sequence) so the next poll of the same file
    // stays hidden; a new popup bumps the sequence and shows again.
    const QString key = QStringLiteral("%1:%2")
                            .arg(macos_popup_pid_)
                            .arg(QString::fromLatin1(macos_popup_raw_).section(
                                QLatin1Char('\t'), 3, 3));
    macos_popup_dismissed_key_ = key;
    if (!macos_popup_visible_) return;
    macos_popup_visible_ = false;
    emit macosPopupChanged();
}

void ShellCorona::triggerMacosMenuItem(const QString& path) {
    // Item ids carry their surface: "m:<path>" main menu, "s:<idx>:<path>"
    // status-item menu, "p:<path>" transient popup. Bare paths are treated
    // as main menu (legacy).
    bool status = false;
    bool popup = false;
    bool status_button = false;
    int status_index = 0;
    int pid = macos_menu_pid_;
    QString sub_path = path;
    if (path.startsWith(QLatin1String("b:"))) {
        bool ok = false;
        status_index = path.mid(2).toInt(&ok);
        if (!ok) return;
        status_button = true;
        pid = macos_status_pid_;
        sub_path = QStringLiteral("0");
    } else if (path.startsWith(QLatin1String("p:"))) {
        popup = true;
        pid = macos_popup_pid_;
        sub_path = path.mid(2);
    } else if (path.startsWith(QLatin1String("s:"))) {
        const QString rest = path.mid(2);
        const int sep = rest.indexOf(QLatin1Char(':'));
        if (sep <= 0) return;
        bool ok = false;
        status_index = rest.left(sep).toInt(&ok);
        if (!ok) return;
        status = true;
        pid = macos_status_pid_;
        sub_path = rest.mid(sep + 1);
    } else if (path.startsWith(QLatin1String("m:"))) {
        sub_path = path.mid(2);
    }
    if (pid <= 0 || sub_path.isEmpty()) return;
    const QString action_path =
        QString::fromStdString(finn::macos_menu_action_path(pid));
    QDir().mkpath(QFileInfo(action_path).absolutePath());
    const QString tmp_path = action_path + QStringLiteral(".tmp");
    QFile f(tmp_path);
    if (!f.open(QIODevice::WriteOnly | QIODevice::Truncate | QIODevice::Text)) return;
    const std::string payload =
        popup ? finn::macos_menu::serialize_popup_action(pid, sub_path.toStdString())
              : status_button ? finn::macos_menu::serialize_status_button_action(
                                    pid, status_index)
                              : finn::macos_menu::serialize_action(
                                    status, pid, status_index, sub_path.toStdString());
    f.write(payload.c_str());
    f.close();
    QFile::rename(tmp_path, action_path);
    if (popup) dismissMacosPopup();
}

void ShellCorona::setMacosMenuOpen(bool open) {
    if (macos_menu_dropdown_open_ == open) return;
    macos_menu_dropdown_open_ = open;
    updateInputRegion();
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
    auto attachWindowGroup = [](QVariantMap& item,
                                const std::vector<const TrackedWindowItem*>& wins) {
        QVariantList win_list;
        bool any_active = false;
        bool any_minimized = false;
        bool all_minimized = !wins.empty();
        int open_count = 0;
        int min_count = 0;
        QString primary_wid;
        QString first_visible_wid;
        for (const auto* w : wins) {
            QVariantMap wm;
            wm.insert(QStringLiteral("id"), w->id);
            wm.insert(QStringLiteral("title"),
                      w->title.isEmpty() ? item.value(QStringLiteral("name")).toString() : w->title);
            wm.insert(QStringLiteral("activated"), w->activated && !w->minimized);
            wm.insert(QStringLiteral("minimized"), w->minimized);
            win_list.append(wm);

            if (w->activated && !w->minimized) {
                any_active = true;
                primary_wid = w->id;
            }
            if (w->minimized) {
                any_minimized = true;
                ++min_count;
            } else {
                all_minimized = false;
                ++open_count;
                if (first_visible_wid.isEmpty()) first_visible_wid = w->id;
            }
        }
        if (primary_wid.isEmpty()) {
            primary_wid = !first_visible_wid.isEmpty()
                              ? first_visible_wid
                              : (!wins.empty() ? wins.front()->id : QString());
        }
        item.insert(QStringLiteral("running"), !wins.empty());
        item.insert(QStringLiteral("windowCount"), static_cast<int>(wins.size()));
        item.insert(QStringLiteral("openCount"), open_count);
        item.insert(QStringLiteral("minimizedCount"), min_count);
        item.insert(QStringLiteral("active"), any_active);
        item.insert(QStringLiteral("minimized"), all_minimized);
        item.insert(QStringLiteral("allMinimized"), all_minimized);
        item.insert(QStringLiteral("hasMinimized"), any_minimized);
        item.insert(QStringLiteral("windowId"), primary_wid);
        item.insert(QStringLiteral("windows"), win_list);
    };

    QVariantList out;
    QStringList matched_window_ids;
    const QVariantList pinned = app_model_->pinnedApps();
    for (const QVariant& v : pinned) {
        QVariantMap m = v.toMap();
        const QString app_id = m.value(QStringLiteral("appId")).toString();
        const QString app_name = m.value(QStringLiteral("name")).toString();
        const QString app_cmd = m.value(QStringLiteral("command")).toString();
        m.insert(QStringLiteral("pinned"), true);
        m.insert(QStringLiteral("separatorBefore"), false);

        std::vector<const TrackedWindowItem*> group;
        for (const auto& w : open_windows_) {
            if (!matched_window_ids.contains(w.id) &&
                window_matches_app_entry(w, app_id, app_name, app_cmd)) {
                matched_window_ids.append(w.id);
                group.push_back(&w);
            }
        }
        attachWindowGroup(m, group);
        out.append(m);
    }

    // Group any open windows whose app is NOT pinned on the dock by resolved app ID.
    const QVariantList all_apps = app_model_->appsInCategory(QString());
    struct UnpinnedGroup {
        QString key;
        QString app_id;
        QString name;
        QString icon;
        std::vector<const TrackedWindowItem*> wins;
    };
    std::vector<UnpinnedGroup> unpinned_groups;
    for (const auto& w : open_windows_) {
        if (matched_window_ids.contains(w.id)) continue;
        QString resolved_id = w.app_id;
        QString resolved_name = w.title.isEmpty() ? w.app_id : w.title;
        QString resolved_icon;
        for (const QVariant& av : all_apps) {
            const QVariantMap am = av.toMap();
            const QString aid = am.value(QStringLiteral("appId")).toString();
            const QString aname = am.value(QStringLiteral("name")).toString();
            const QString acmd = am.value(QStringLiteral("command")).toString();
            if (window_matches_app_entry(w, aid, aname, acmd)) {
                resolved_id = aid;
                resolved_name = aname;
                resolved_icon = am.value(QStringLiteral("icon")).toString();
                break;
            }
        }
        if (resolved_icon.isEmpty()) {
            resolved_icon = probe_fallback_window_icon(w);
        }
        const QString group_key = (!resolved_id.isEmpty() ? resolved_id : resolved_name).toLower();
        auto it = std::find_if(unpinned_groups.begin(), unpinned_groups.end(),
                               [&](const UnpinnedGroup& g) { return g.key == group_key; });
        if (it != unpinned_groups.end()) {
            it->wins.push_back(&w);
        } else {
            unpinned_groups.push_back(UnpinnedGroup{
                group_key, resolved_id, resolved_name, resolved_icon, {&w}});
        }
    }

    bool added_unpinned = false;
    for (const auto& ug : unpinned_groups) {
        QVariantMap item;
        item.insert(QStringLiteral("appId"), ug.app_id);
        item.insert(QStringLiteral("name"), ug.name);
        item.insert(QStringLiteral("icon"), ug.icon);
        item.insert(QStringLiteral("pinned"), false);
        item.insert(QStringLiteral("separatorBefore"), !added_unpinned && !out.isEmpty());
        attachWindowGroup(item, ug.wins);
        added_unpinned = true;
        out.append(item);
    }
    return out;
}

void ShellCorona::pinApp(const QString& appId) {
    const QString id = appId.trimmed();
    if (id.isEmpty()) return;
    QStringList pins = app_model_->pinnedIds();
    if (pins.contains(id)) return;
    pins.append(id);
    app_model_->setPinnedIds(pins);
    finn::ui::FinnThemeManager::instance().setDockPins(pins);
    emit windowsChanged();
    updateInputRegion();
}

void ShellCorona::unpinApp(const QString& appId) {
    const QString id = appId.trimmed();
    if (id.isEmpty()) return;
    QStringList pins = app_model_->pinnedIds();
    if (pins.removeAll(id) == 0) return;
    app_model_->setPinnedIds(pins);
    finn::ui::FinnThemeManager::instance().setDockPins(pins);
    emit windowsChanged();
    updateInputRegion();
}

void ShellCorona::togglePinApp(const QString& appId) {
    if (isAppPinned(appId)) {
        unpinApp(appId);
    } else {
        pinApp(appId);
    }
}

bool ShellCorona::isAppPinned(const QString& appId) const {
    return app_model_->pinnedIds().contains(appId.trimmed());
}

void ShellCorona::movePinnedApp(int fromIndex, int toIndex) {
    QStringList pins = app_model_->pinnedIds();
    if (fromIndex < 0 || fromIndex >= pins.size() ||
        toIndex < 0 || toIndex >= pins.size() || fromIndex == toIndex) {
        return;
    }
    pins.move(fromIndex, toIndex);
    app_model_->setPinnedIds(pins);
    finn::ui::FinnThemeManager::instance().setDockPins(pins);
    emit windowsChanged();
    updateInputRegion();
}

void ShellCorona::closeAllAppWindows(const QString& appId) {
    const QVariantList items = dockItems();
    for (const QVariant& v : items) {
        const QVariantMap m = v.toMap();
        if (m.value(QStringLiteral("appId")).toString() != appId) continue;
        const QVariantList wins = m.value(QStringLiteral("windows")).toList();
        for (const QVariant& wv : wins) {
            const QString wid = wv.toMap().value(QStringLiteral("id")).toString();
            if (!wid.isEmpty()) sendWindowCommand(QStringLiteral("close"), wid);
        }
        break;
    }
}

void ShellCorona::handleDockAppClick(const QString& appId, const QString& windowId) {
    if (!windowId.isEmpty()) {
        closePanels();
        // If multiple windows of this app are open, cycle through them instead
        // of minimizing the active one when other windows are waiting.
        const QVariantList items = dockItems();
        for (const QVariant& v : items) {
            const QVariantMap m = v.toMap();
            if (m.value(QStringLiteral("appId")).toString() != appId) continue;
            const QVariantList wins = m.value(QStringLiteral("windows")).toList();
            if (wins.size() > 1) {
                int active_idx = -1;
                for (int i = 0; i < wins.size(); ++i) {
                    const QVariantMap wm = wins[i].toMap();
                    if (wm.value(QStringLiteral("activated")).toBool() &&
                        !wm.value(QStringLiteral("minimized")).toBool()) {
                        active_idx = i;
                        break;
                    }
                }
                const int next_idx = (active_idx >= 0) ? ((active_idx + 1) % wins.size()) : 0;
                const QString next_wid = wins[next_idx].toMap().value(QStringLiteral("id")).toString();
                if (!next_wid.isEmpty()) {
                    sendWindowCommand(QStringLiteral("focus"), next_wid);
                    return;
                }
            }
            break;
        }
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
        // finn-session already recorded this launch (every spawn_app branch
        // records recents); recording again here was a second load+rewrite
        // of the same file racing the broker's own write.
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

QString ShellCorona::windowThumbUrl(const QString& windowId) const {
    if (windowId.isEmpty()) return {};
    const QString path = QString::fromLatin1(finn::kCompositorStateDir) +
                         QStringLiteral("/thumbs/%1.png").arg(windowId);
    const QFileInfo fi(path);
    if (!fi.exists() || fi.size() <= 0) return {};
    return QStringLiteral("file://") + path +
           QStringLiteral("?t=%1").arg(fi.lastModified().toMSecsSinceEpoch());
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
    // Tell finn-comp the session locked through the shell UI so it routes
    // keyboard focus to this overlay instead of the app behind it.
    const QString state_dir = QString::fromLatin1(finn::kCompositorStateDir);
    QDir().mkpath(state_dir);
    QFile notify(QString::fromLatin1(finn::kSessionLockPath));
    if (notify.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
        notify.write("lock\n");
        notify.close();
    }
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
    // Tell finn-comp the session is unlocked. Without this the compositor
    // keeps its session-locked flag forever, which disables desktop
    // right-click menus, click-to-focus and shortcuts until it restarts.
    const QString state_dir = QString::fromLatin1(finn::kCompositorStateDir);
    QDir().mkpath(state_dir);
    QFile notify(QString::fromLatin1(finn::kUnlockRequestPath));
    if (notify.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
        notify.write("unlock\n");
        notify.close();
    }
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
