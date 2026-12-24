// Implementation of finn-comp: Qt 6 + Wayland compositor with KWin-inspired
// WorkspaceModel, InputRouter, SceneStack, GPU Qt Quick scene graph, and
// real systemd readiness + lock-request IPC.
//
// Zero app IDs appear anywhere in this file.

#include "comp/server.hpp"

#include "common/paths.hpp"
#include "common/pointer_tuning.hpp"
#include "comp/backdrop_item.hpp"
#ifdef FINN_HAVE_FRACTIONAL_SCALE
#include "comp/fractional_scale.hpp"
#endif
#ifdef FINN_HAVE_POINTER_GESTURES
#include "comp/pointer_gestures.hpp"
#endif
#if defined(FINN_HAVE_FRACTIONAL_SCALE) || defined(FINN_HAVE_POINTER_GESTURES)
#include <wayland-server-core.h>
#include <wayland-server-protocol.h>
#define FINN_HAVE_WAYLAND_SERVER 1
#endif
#include "comp/core/backdrop_crop.hpp"
#include "comp/core/screen_zoom.hpp"
#include "comp/core/surface_geometry.hpp"
#include "comp/client_surface_item.hpp"
#include "comp/cursor_item.hpp"
#include "comp/rounded_clip_item.hpp"
#include "system/sys_files.hpp"
#include "ui/finn/theme.hpp"

#include <QCoreApplication>
#include <QCursor>
#include <QDateTime>
#include <QDir>
#include <QEvent>
#include <QFile>
#include <QFileInfo>
#include <QHoverEvent>
#include <QKeyEvent>
#include <QMetaObject>
#include <QMouseEvent>
#include <QNativeGestureEvent>
#include <QPainter>
#include <QPointer>
#include <QQmlApplicationEngine>
#include <QQmlContext>
#include <QQmlEngine>
#include <QQuickWindow>
#include <QScreen>
#include <QSignalBlocker>
#include <QStandardPaths>
#include <QThreadPool>
#include <QTouchEvent>
#include <QWheelEvent>
#include <QGuiApplication>
#include <cstdio>
#ifdef FINN_HAVE_GUI_PRIVATE
#include <qpa/qwindowsysteminterface.h>
#endif
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <fcntl.h>
#include <grp.h>
#include <limits>
#include <map>
#include <set>
#include <sys/stat.h>
#include <unistd.h>

#ifdef FINN_HAVE_LIBINPUT
#include <libinput.h>
#include <libudev.h>
#include <linux/input-event-codes.h>
#endif

#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
#include <QtWaylandCompositor/QWaylandBufferRef>
#include <QtWaylandCompositor/QWaylandKeymap>
#include <QtWaylandCompositor/QWaylandClient>
#include <QtWaylandCompositor/QWaylandSeat>
#include <QtWaylandCompositor/QWaylandView>
#endif

#ifdef FINN_HAVE_SYSTEMD
#include <systemd/sd-daemon.h>
#include <systemd/sd-bus.h>
#endif

// Standard XKB keysym alias kept explicit for keyboard shortcut routing.
#ifndef XKB_KEY_l
#define XKB_KEY_l 0x006c
#endif

namespace finn::comp {
namespace {

// Setup and wallpaper can both be fullscreen. Only the service's main
// process owns the password field, even when setup shares its cgroup.
qint64 lockOwnerPid(const QString& marker) {
#ifdef FINN_HAVE_SYSTEMD
    if (sd_booted() > 0) {
        sd_bus* bus = nullptr;
        std::uint32_t pid = 0;
        if (sd_bus_open_system(&bus) >= 0) {
            sd_bus_set_method_call_timeout(bus, 250000);
            const int rc = sd_bus_get_property_trivial(bus, "org.freedesktop.systemd1",
                "/org/freedesktop/systemd1/unit/finn_2dshell_2eservice",
                "org.freedesktop.systemd1.Service", "MainPID", nullptr, 'u', &pid);
            sd_bus_unref(bus);
            if (rc >= 0 && pid > 0) return pid;
        }
        qWarning("Cannot identify the lock surface owner");
        return 0;
    }
#endif
    // Standalone development sessions have no service manager.
    QFile file(marker);
    return file.open(QIODevice::ReadOnly) ? file.read(32).trimmed().toLongLong() : 0;
}

std::uint64_t monotonic_now_ms() {
    return static_cast<std::uint64_t>(QDateTime::currentMSecsSinceEpoch());
}

#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
struct SurfaceViewport {
    SurfaceAxis x, y;
    explicit SurfaceViewport(const QWaylandSurface* surface)
        : x{surface->bufferSize().width(), surface->sourceGeometry().width(),
            surface->destinationSize().width(), std::max(1, surface->bufferScale())},
          y{surface->bufferSize().height(), surface->sourceGeometry().height(),
            surface->destinationSize().height(), std::max(1, surface->bufferScale())} {}

    QSize size() const { return {x.extent(), y.extent()}; }
    bool cropped() const {
        return x.visible_pixels() < x.buffer || y.visible_pixels() < y.buffer;
    }
};

QPointF surface_point(QWaylandXdgSurface* xdg, const RectI& g, int inset, const QPointF& point) {
    QRect rect = xdg->windowGeometry();
    if (rect.width() <= 16 || rect.height() <= 16)
        rect = QRect(QPoint(), xdg->surface()->destinationSize());
    return {surface_coordinate(point.x() - g.x, g.width, rect.x(), rect.width()),
            surface_coordinate(std::max(0.0, point.y() - g.y - inset),
                               g.height - inset, rect.y(), rect.height())};
}
#endif

#ifdef FINN_HAVE_WAYLAND_SERVER
// While libwayland destroys a client, its resource table still lists the
// resources already freed, so nothing of a closing client may be looked up.
std::set<const wl_client*> closing_clients;

struct ClientWatch {
    wl_listener closing;
    wl_listener closed;
};

void on_client_closing(wl_listener*, void* data) {
    closing_clients.insert(static_cast<wl_client*>(data));
}

void on_client_closed(wl_listener* listener, void* data) {
    closing_clients.erase(static_cast<wl_client*>(data));
    ClientWatch* watch = wl_container_of(listener, watch, closed);
    delete watch;
}

void watch_client(wl_client* client) {
    if (!client || wl_client_get_destroy_listener(client, on_client_closing)) return;
    auto* watch = new ClientWatch{};
    watch->closing.notify = on_client_closing;
    watch->closed.notify = on_client_closed;
    wl_client_add_destroy_listener(client, &watch->closing);
    wl_client_add_destroy_late_listener(client, &watch->closed);
}

// Focus changes can still name a surface after its client has gone, and by then
// the QWaylandSurface may itself be freed. Liveness is therefore recorded here,
// from libwayland, and the pointer is only ever used as a key.
std::map<const QWaylandSurface*, wl_resource*> surface_resources;

struct SurfaceWatch {
    wl_listener destroyed;
    const QWaylandSurface* surface;
};

void on_surface_destroyed(wl_listener* listener, void*) {
    SurfaceWatch* watch = wl_container_of(listener, watch, destroyed);
    surface_resources.erase(watch->surface);
    wl_list_remove(&watch->destroyed.link);
    delete watch;
}

void watch_surface(QWaylandSurface* surface) {
    wl_resource* resource = surface ? surface->resource() : nullptr;
    if (!resource) return;
    watch_client(wl_resource_get_client(resource));
    auto* watch = new SurfaceWatch{};
    watch->destroyed.notify = on_surface_destroyed;
    watch->surface = surface;
    wl_resource_add_destroy_listener(resource, &watch->destroyed);
    surface_resources[surface] = resource;
}

wl_resource* live_resource(const QWaylandSurface* surface) {
    const auto found = surface_resources.find(surface);
    if (found == surface_resources.end() ||
        closing_clients.count(wl_resource_get_client(found->second))) {
        return nullptr;
    }
    return found->second;
}

wl_client* live_client(const QWaylandSurface* surface) {
    wl_resource* resource = live_resource(surface);
    return resource ? wl_resource_get_client(resource) : nullptr;
}
#endif

}  // namespace

// ---- CompositorWindowListModel ----

CompositorWindowListModel::CompositorWindowListModel(WorkspaceModel* workspace,
                                                     QObject* parent)
    : QAbstractListModel(parent), workspace_(workspace) {}

int CompositorWindowListModel::rowCount(const QModelIndex& parent) const {
    if (parent.isValid() || !workspace_) return 0;
    return static_cast<int>(workspace_->windows().size());
}

QVariant CompositorWindowListModel::data(const QModelIndex& index, int role) const {
    if (!workspace_ || !index.isValid()) return {};
    const auto& wins = workspace_->windows();
    if (index.row() < 0 || static_cast<std::size_t>(index.row()) >= wins.size()) return {};
    const auto& w = wins[static_cast<std::size_t>(index.row())];
    switch (role) {
        case IdRole:              return static_cast<quint64>(w.id);
        case TitleRole:           return QString::fromStdString(w.title);
        case XRole:               return w.spring_x.value();
        case YRole:               return w.spring_y.value();
        case WidthRole:           return w.spring_w.value();
        case HeightRole:          return w.spring_h.value();
        case OpacityRole:         return w.spring_opacity.value();
        case ScaleRole:           return w.spring_scale.value();
        case FocusedRole:         return w.focused;
        case MaximizedRole:       return w.maximized;
        case FullscreenRole:      return w.fullscreen;
        case MinimizedRole:       return w.minimized;
        case ServerDecoratedRole: return w.server_decorated;
        case ZIndexRole:          return w.z_index(index.row() + (w.focused ? 500 : 0));
        case DesktopIndexRole:    return w.desktop_index;
        case SurfaceObjectRole:   return QVariant::fromValue(surface_objects_.value(w.id).data());
        case LayoutBaseRole:
            if (w.layout_elapsed < 0) return QRectF();
            if (w.maximized || w.fullscreen)
                return QRectF(w.start_x, w.start_y, w.start_width, w.start_height);
            return QRectF(w.target_geometry.x, w.target_geometry.y,
                          w.target_geometry.width, w.target_geometry.height);
        case WindowGeometryRole:  return window_geometries_.value(w.id);
        case WantsBackdropBlurRole:   return w.backdrop.wants_blur;
        case BackdropInsetLeftRole:   return w.backdrop.inset_left;
        case BackdropInsetRightRole:  return w.backdrop.inset_right;
        case BackdropInsetTopRole:    return w.backdrop.inset_top;
        case BackdropInsetBottomRole: return w.backdrop.inset_bottom;
        case BackdropRadiusRole:      return w.backdrop.corner_radius;
        default:                  return {};
    }
}

QHash<int, QByteArray> CompositorWindowListModel::roleNames() const {
    return {
        {IdRole, "windowId"},
        {TitleRole, "title"},
        {XRole, "winX"},
        {YRole, "winY"},
        {WidthRole, "winWidth"},
        {HeightRole, "winHeight"},
        {OpacityRole, "winOpacity"},
        {ScaleRole, "winScale"},
        {FocusedRole, "focused"},
        {MaximizedRole, "maximized"},
        {FullscreenRole, "fullscreen"},
        {MinimizedRole, "minimized"},
        {ServerDecoratedRole, "serverDecorated"},
        {ZIndexRole, "zIndex"},
        {DesktopIndexRole, "desktopIndex"},
        {SurfaceObjectRole, "surfaceObject"},
        {LayoutBaseRole, "layoutBase"},
        {WindowGeometryRole, "xdgWindowGeometry"},
        {WantsBackdropBlurRole, "wantsBackdropBlur"},
        {BackdropInsetLeftRole, "backdropInsetLeft"},
        {BackdropInsetRightRole, "backdropInsetRight"},
        {BackdropInsetTopRole, "backdropInsetTop"},
        {BackdropInsetBottomRole, "backdropInsetBottom"},
        {BackdropRadiusRole, "backdropRadius"},
    };
}

void CompositorWindowListModel::bindSurfaceObject(std::uint64_t id, QObject* surface,
                                                   const QRect& geometry) {
    surface_objects_.insert(id, surface);
    window_geometries_.insert(id, geometry);
}

void CompositorWindowListModel::setWindowGeometry(std::uint64_t id, const QRect& geometry) {
    if (!surface_objects_.contains(id) || window_geometries_.value(id) == geometry) return;
    window_geometries_[id] = geometry;
    for (int row = 0; row < rowCount(); ++row) {
        if (workspace_->windows()[static_cast<std::size_t>(row)].id != id) continue;
        emit dataChanged(index(row), index(row), {WindowGeometryRole});
        break;
    }
}

void CompositorWindowListModel::unbindSurfaceObject(std::uint64_t id) {
    surface_objects_.remove(id);
    window_geometries_.remove(id);
}

void CompositorWindowListModel::beginAddWindow() {
    const int row = rowCount();
    beginInsertRows(QModelIndex(), row, row);
}

void CompositorWindowListModel::endAddWindow() {
    endInsertRows();
}

void CompositorWindowListModel::beginRemoveWindow(int row) {
    beginRemoveRows(QModelIndex(), row, row);
}

void CompositorWindowListModel::endRemoveWindow() {
    endRemoveRows();
}

void CompositorWindowListModel::syncAll() {
    beginResetModel();
    endResetModel();
}

void CompositorWindowListModel::syncWindowRoles() {
    const int n = rowCount();
    if (n <= 0) return;
    // The surface is bound before endInsertRows. Geometry changes have
    // their own notification and never require a second shell object lookup.
    emit dataChanged(index(0), index(n - 1),
                     {TitleRole, XRole, YRole, WidthRole, HeightRole, LayoutBaseRole, OpacityRole, ScaleRole,
                      FocusedRole, MaximizedRole, FullscreenRole, MinimizedRole,
                      ServerDecoratedRole, ZIndexRole, DesktopIndexRole,
                      WantsBackdropBlurRole, BackdropInsetLeftRole, BackdropInsetRightRole,
                      BackdropInsetTopRole, BackdropInsetBottomRole, BackdropRadiusRole});
}

void CompositorWindowListModel::syncGeometryFrames() {
    const int n = rowCount();
    if (n <= 0) return;
    emit dataChanged(index(0), index(n - 1),
                     {XRole, YRole, WidthRole, HeightRole, LayoutBaseRole, OpacityRole, ScaleRole,
                      FocusedRole, MaximizedRole, FullscreenRole, MinimizedRole, ZIndexRole});
}

// ---- CompositorServer ----

CompositorServer::CompositorServer(QObject* parent)
    : QObject(parent),
      window_model_(new CompositorWindowListModel(&workspace_, this)),
      socket_path_(QString::fromLatin1(finn::kWaylandPath)),
      last_activity_msec_(monotonic_now_ms()) {
    frame_timer_.setTimerType(Qt::PreciseTimer);
    frame_timer_.setInterval(16);  // Synchronized to display refresh (updated in setOutputSize)
    connect(&frame_timer_, &QTimer::timeout, this, [this]() {
        // Keep a fallback clock for hidden outputs and stalled presentation.
        if (output_window_ && output_window_->isExposed() && frame_clock_.elapsed() < 64)
            output_window_->update();
        else
            stepFrame();
    });

    auto& theme = finn::ui::FinnThemeManager::instance();
    ui_scale_ = std::clamp(theme.settings().scale, 0.75, 3.0);
    workspace_.set_ui_scale(ui_scale_);
    connect(&theme, &finn::ui::FinnThemeManager::themeChanged,
            this, &CompositorServer::syncSettings);
    wallpaper_dimming_.setDuration(finn::ui::motion::theme_ms);
    connect(&wallpaper_dimming_, &QVariantAnimation::valueChanged, this,
            [this](const QVariant& value) { setWallpaperDimAlpha(value.toInt()); });

    // The theme watcher already reloads settings within 50 ms of a change
    // (syncSettings via themeChanged); this timer only needs to service the
    // idle auto-lock check, whose granularity is minutes. 1500 ms of idle
    // wakeups forever bought nothing -- 5 s is still instant for a lock.
    settings_timer_.setInterval(5000);
    connect(&settings_timer_, &QTimer::timeout, this,
            &CompositorServer::pollSettingsAndIdle);

    // Screenshot requests arrive as a file in the watched state directory
    // (see the directoryChanged handler below, which now polls captures
    // immediately). This timer is only a fallback for a missed watch, so it
    // no longer needs to stat the file 8x/second forever.
    capture_timer_.setInterval(1000);
    connect(&capture_timer_, &QTimer::timeout, this,
            &CompositorServer::pollCaptureRequests);

    watchdog_timer_.setInterval(5000);
    connect(&watchdog_timer_, &QTimer::timeout, this, []() {
#ifdef FINN_HAVE_SYSTEMD
        sd_notify(0, "WATCHDOG=1");
#endif
    });

    // React immediately to /run/finn/state IPC changes (window-cmd, blur-rects)
    // instead of waiting for the fallback poll timer.
    const QString state_dir = QString::fromLatin1(finn::kCompositorStateDir);
    if (QDir(state_dir).exists()) {
        state_watcher_.addPath(state_dir);
    }
    connect(&state_watcher_, &QFileSystemWatcher::directoryChanged, this,
            [this](const QString&) {
                pollWindowCommands();
                pollSessionLockFiles();
                pollOverlayBlurRects();
                pollDockTargets();
                pollCaptureRequests();
            });

    // Fallback only: the watcher above reacts instantly, and this timer's
    // remaining job is re-adding the watch if the state directory was created
    // after startup. 200 ms of polling three files forever was pure idle
    // wakeups; 1 s bounds the damage when the watch is genuinely absent.
    window_cmd_timer_.setInterval(1000);
    connect(&window_cmd_timer_, &QTimer::timeout, this, [this]() {
        const QString dir = QString::fromLatin1(finn::kCompositorStateDir);
        if (state_watcher_.directories().isEmpty() && QDir(dir).exists()) {
            state_watcher_.addPath(dir);
        }
        pollWindowCommands();
        pollSessionLockFiles();
        pollOverlayBlurRects();
        pollDockTargets();
        pollCaptureRequests();
    });

    // Coalesce backdrop blur refreshes by one display frame so live content
    // behind glass (video, scrolling, cursor) is never more than a frame
    // behind. Window motion bypasses this timer and refreshes per frame.
    backdrop_timer_.setSingleShot(true);
    backdrop_timer_.setTimerType(Qt::PreciseTimer);
    backdrop_timer_.setInterval(16);
    connect(&backdrop_timer_, &QTimer::timeout, this,
            &CompositorServer::flushBackdropRefresh);

    // Debounce windows.tsv disk writes during continuous window drags.
    window_state_flush_timer_.setSingleShot(true);
    window_state_flush_timer_.setInterval(35);
    connect(&window_state_flush_timer_, &QTimer::timeout, this,
            &CompositorServer::writeWindowStateFile);
}

CompositorServer::~CompositorServer() {
#if defined(FINN_HAVE_WAYLAND_SERVER) && defined(FINN_HAVE_QT_WAYLAND_COMPOSITOR)
    if (modifier_observer_) wl_protocol_logger_destroy(modifier_observer_);
#endif
    stopLibinputGestures();
    if (xwayland_proc_ && xwayland_proc_->state() != QProcess::NotRunning) {
        xwayland_proc_->terminate();
        xwayland_proc_->waitForFinished(1000);
    }
}

QString CompositorServer::formFactor() const {
    const auto id = finn::ui::form_factor_id(workspace_.form_factor());
    return QString::fromLatin1(id.data(), static_cast<qsizetype>(id.size()));
}

bool CompositorServer::waylandActive() const {
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    return wayland_compositor_ != nullptr && wayland_compositor_->isCreated();
#else
    return false;
#endif
}

bool CompositorServer::softwareRenderer() const {
    return qEnvironmentVariable("QT_QUICK_BACKEND")
               .compare(QStringLiteral("software"), Qt::CaseInsensitive) == 0 ||
           QQuickWindow::graphicsApi() == QSGRendererInterface::Software;
}

int CompositorServer::read_auto_lock_minutes() {
    return finn::sys::load_merged_settings().auto_lock_minutes;
}

void CompositorServer::request_lock() {
    const QString state_dir = QString::fromLatin1(finn::kCompositorStateDir);
    QDir().mkpath(state_dir);
    QFile req(QString::fromLatin1(finn::kLockRequestPath));
    if (req.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
        req.write("lock\n");
        req.close();
    }
    session_locked_ = true;
    emit stateChanged();
    syncKeyboardFocus();
}

void CompositorServer::ensureWaylandSocketPermissions() {
    const QByteArray path_utf8 = socket_path_.toUtf8();
    if (!QFileInfo::exists(socket_path_)) return;
    ::chmod(path_utf8.constData(), 0660);
    if (struct group* gr = ::getgrnam("finn"); gr != nullptr) {
        if (::chown(path_utf8.constData(), 0, gr->gr_gid) != 0) {
            // Non-root dev runs keep owner permissions cleanly.
        }
    }
}

void CompositorServer::startXwaylandIfEnabled() {
    if (qEnvironmentVariableIntValue("FINN_DISABLE_XWAYLAND") == 1) return;
    const QString xw = QStandardPaths::findExecutable(QStringLiteral("Xwayland"));
    if (xw.isEmpty()) return;

    xwayland_proc_ = new QProcess(this);
    xwayland_proc_->setProgram(xw);
    xwayland_proc_->setArguments({QStringLiteral("-rootless"), QStringLiteral("-noreset")});
    // Started on demand when X11 clients request a display in Linux sessions.
}

bool CompositorServer::start(QQmlApplicationEngine* engine,
                             const QString& socket_override,
                             bool preview_mode) {
    if (!socket_override.isEmpty()) {
        socket_path_ = socket_override;
    }

    syncSettings();
    pollSettingsAndIdle();
    settings_timer_.start();
    capture_timer_.start();
    watchdog_timer_.start();
    window_cmd_timer_.start();

#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    if (!preview_mode) {
        const QFileInfo sock_info(socket_path_);
        QDir().mkpath(sock_info.absolutePath());
        qputenv("XDG_RUNTIME_DIR", sock_info.absolutePath().toUtf8());

        wayland_compositor_ = new QWaylandQuickCompositor(this);
#ifdef FINN_HAVE_WAYLAND_SERVER
        connect(wayland_compositor_, &QWaylandCompositor::surfaceCreated, this,
                [](QWaylandSurface* surface) { watch_surface(surface); });
#endif
        wayland_compositor_->setSocketName(sock_info.fileName().toUtf8());
        wayland_compositor_->setRetainedSelectionEnabled(true);
#ifdef FINN_DESKTOP_PROTOCOL
        registerDesktopProtocol();
#endif
#ifdef FINN_HAVE_FRACTIONAL_SCALE
        fractional_scale_ =
            std::make_unique<FractionalScaleManager>(wayland_compositor_->display());
        fractional_scale_->setPreferredScale(ui_scale_);
#endif
#ifdef FINN_HAVE_POINTER_GESTURES
        pointer_gestures_ =
            std::make_unique<PointerGesturesManager>(wayland_compositor_->display());
#endif

        xdg_shell_ = new QWaylandXdgShell(wayland_compositor_);
        xdg_decoration_ = new QWaylandXdgDecorationManagerV1();
        xdg_decoration_->setExtensionContainer(wayland_compositor_);
        xdg_decoration_->setParent(wayland_compositor_);
        // A client may paint a caption, custom controls or no frame at all.
        // Only xdg-decoration can hand ownership to the compositor.
        xdg_decoration_->setPreferredMode(QWaylandXdgToplevel::ServerSideDecoration);
        // Deliberately do not advertise zwp_text_input_manager_v3: FinnOS
        // has no input-method server, and with the manager present Qt
        // routes key events through the (absent) IM for clients that
        // enable text input (Firefox/GDK), silently dropping typed text.
        // Without it those clients fall back to plain wl_keyboard key
        // events, which is how Chromium/Qt clients already receive keys.
        // (text_input_ stays null; on-screen keyboards/IME panels would
        // need a real IM host first.)
        // Qt 6's software scene graph clips wp_viewporter destination rects instead
        // of scaling the SHM buffer; omit wp_viewporter on the software backend so
        // HiDPI clients fall back to wl_surface.set_buffer_scale, which renders cleanly.
        if (!softwareRenderer()) {
            viewporter_ = new QWaylandViewporter(wayland_compositor_);
        }

        connect(xdg_shell_, &QWaylandXdgShell::toplevelCreated, this,
                [this](QWaylandXdgToplevel* toplevel, QWaylandXdgSurface* xdg_surface) {
                    const QString title = toplevel->title().isEmpty()
                                              ? QStringLiteral("Application")
                                              : toplevel->title();
                    const bool ssd = toplevel->decorationMode() ==
                                     QWaylandXdgToplevel::ServerSideDecoration;
                    const auto out_rect = workspace_.outputs().empty()
                                              ? RectI{0, 0, 1280, 832}
                                              : workspace_.outputs().front().geometry;
                    const bool start_fullscreen = toplevel->fullscreen();
                    const int init_w = start_fullscreen ? out_rect.width : 800;
                    const int init_h = start_fullscreen ? out_rect.height : 500;
                    window_model_->beginAddWindow();
                    const std::uint64_t wid =
                        workspace_.add_window(title.toStdString(), init_w, init_h, ssd, false);
                    if (start_fullscreen) {
                        workspace_.set_fullscreen(wid, true, false);
                    }
                    toplevel_map_.insert(wid, toplevel);
                    window_model_->bindSurfaceObject(wid, xdg_surface->surface(), xdg_surface->windowGeometry());
                    // A client can send set_window_geometry before attaching the new
                    // buffer. Pair the rectangle with the commit that presents it.
                    connect(xdg_surface->surface(), &QWaylandSurface::redraw, this,
                            [this, wid, xdg = QPointer<QWaylandXdgSurface>(xdg_surface)]() {
                                if (xdg) window_model_->setWindowGeometry(wid, xdg->windowGeometry());
                            });
                    window_model_->endAddWindow();
                    window_model_->syncWindowRoles();

                    QList<QWaylandXdgToplevel::State> states;
                    states.append(QWaylandXdgToplevel::ActivatedState);
                    if (start_fullscreen) {
                        states.append(QWaylandXdgToplevel::FullscreenState);
                        const int out_scale = (wayland_output_ && wayland_output_->scaleFactor() > 1)
                                                  ? wayland_output_->scaleFactor() : 1;
                        toplevel->sendConfigure(QSize(out_rect.width / out_scale,
                                                      out_rect.height / out_scale), states);
                    } else {
                        // QSize(0, 0) lets the Wayland client choose its own exact native window size
                        toplevel->sendConfigure(QSize(0, 0), states);
                    }

                    ensureFrameTimerRunning();
                    syncKeyboardFocus();
                    // add_window clears overview_active_; without this
                    // notify, QML keeps showing overview over the new window.
                    emit stateChanged();

                    connect(toplevel, &QWaylandXdgToplevel::decorationModeChanged, this,
                            [this, wid, toplevel]() {
                                auto* w = workspace_.find_window(wid);
                                const bool server = toplevel->decorationMode() ==
                                                    QWaylandXdgToplevel::ServerSideDecoration;
                                if (!w || w->server_decorated == server) return;
                                w->server_decorated = server;
                                window_model_->syncWindowRoles();
                                if (w->initial_size_committed && !w->fullscreen)
                                    sendToplevelConfigure(wid);
                                scheduleBackdropRefresh(wid);
                            });

                    if (auto* surf = xdg_surface->surface()) {
                        auto maybe_refresh_backdrop = [this, wid]() {
                            // Fullscreen/overlay surfaces (e.g. the shell overlay) do not sit
                            // behind app windows; skipping their redraws avoids full-screen
                            // GPU-to-CPU readbacks on every dock hover or clock tick.
                            if (const auto* w = workspace_.find_window(wid)) {
                                if (w->fullscreen || w->scene_layer() >= SceneLayer::LayerTop) return;
                            }
                            scheduleBackdropRefresh(wid);
                        };
                        connect(surf, &QWaylandSurface::redraw, this, maybe_refresh_backdrop);
                        connect(surf, &QWaylandSurface::hasContentChanged, this, [this, wid, maybe_refresh_backdrop]() {
                            maybe_refresh_backdrop();
                            if (const auto* w = workspace_.find_window(wid); w && w->focused) {
                                syncKeyboardFocus();
                            }
                        });
                        // QPointer guards: this lambda is connected to SURFACE
                        // signals but dereferences the TOPLEVEL. A client that
                        // destroys its toplevel and then commits the final
                        // unmap frame fires these signals with the toplevel
                        // already freed (observed SIGSEGV in fullscreen()).
                        auto sync_surface_size = [this, wid,
                                                  xdgPtr = QPointer<QWaylandXdgSurface>(xdg_surface),
                                                  topPtr = QPointer<QWaylandXdgToplevel>(toplevel),
                                                  surfPtr = QPointer<QWaylandSurface>(surf)]() {
                            QWaylandXdgToplevel* toplevel = topPtr.data();
                            QWaylandSurface* surf = surfPtr.data();
                            if (!toplevel || !surf || !xdgPtr) return;
                            if (surf->destinationSize().isEmpty()) return;
                            const SurfaceViewport viewport(surf);
                            const QRect rect = xdgPtr->windowGeometry();
                            const QSize sz(viewport.x.window_extent(rect.x(), rect.width()),
                                           viewport.y.window_extent(rect.y(), rect.height()));
                            const auto* w = workspace_.find_window(wid);
                            // An older configure can be acknowledged after a reversal.
                            // Only requests change state. Ignore buffers for the old layout.
                            if (!w || grab_.window_id == wid || w->fullscreen ||
                                toplevel->fullscreen() || toplevel->maximized() != w->maximized) return;
                            if (w->initial_size_committed &&
                                (!w->spring_w.settled() || !w->spring_h.settled())) return;
                            if (workspace_.commit_surface_size(wid, sz.width(), sz.height())) {
                                window_model_->syncWindowRoles();
                                writeWindowStateFile();
                                scheduleBackdropRefresh(wid);
                            }
                        };
                        // Read geometry and buffer dimensions from the same completed commit.
                        connect(surf, &QWaylandSurface::destinationSizeChanged, this, sync_surface_size, Qt::QueuedConnection);
                        connect(surf, &QWaylandSurface::sourceGeometryChanged, this, sync_surface_size, Qt::QueuedConnection);
                        connect(surf, &QWaylandSurface::bufferSizeChanged, this, sync_surface_size, Qt::QueuedConnection);
                        connect(surf, &QWaylandSurface::bufferScaleChanged, this, sync_surface_size, Qt::QueuedConnection);
                    }

                    connect(toplevel, &QWaylandXdgToplevel::titleChanged, this, [this, wid, toplevel]() {
                        if (auto* w = workspace_.find_window(wid)) {
                            w->title = toplevel->title().toStdString();
                            window_model_->syncWindowRoles();
                            writeWindowStateFile();
                        }
                    });
                    connect(toplevel, &QWaylandXdgToplevel::appIdChanged, this,
                            &CompositorServer::writeWindowStateFile);
                    if (const QSize ms = toplevel->minSize(); ms.width() > 0 || ms.height() > 0) {
                        workspace_.set_window_min_size(wid, ms.width(), ms.height());
                    }
                    connect(toplevel, &QWaylandXdgToplevel::minSizeChanged, this, [this, wid, toplevel]() {
                        const QSize ms = toplevel->minSize();
                        workspace_.set_window_min_size(wid, ms.width(), ms.height());
                    });
                    connect(toplevel, &QWaylandXdgToplevel::setMaximized, this, [this, wid]() {
                        workspace_.set_maximized(wid, true);
                        sendToplevelConfigure(wid);
                        ensureFrameTimerRunning();
                        window_model_->syncWindowRoles();
                        writeWindowStateFile();
                        scheduleBackdropRefresh(wid);
                    });
                    connect(toplevel, &QWaylandXdgToplevel::unsetMaximized, this, [this, wid]() {
                        workspace_.set_maximized(wid, false);
                        sendToplevelConfigure(wid);
                        ensureFrameTimerRunning();
                        window_model_->syncWindowRoles();
                        writeWindowStateFile();
                        scheduleBackdropRefresh(wid);
                    });
                    connect(toplevel, &QWaylandXdgToplevel::setFullscreen, this, [this, wid, xdg_surface]() {
                        workspace_.set_fullscreen(wid, true, xdg_surface->surface() && xdg_surface->surface()->hasContent());
                        sendToplevelConfigure(wid);
                        ensureFrameTimerRunning();
                        window_model_->syncWindowRoles();
                        writeWindowStateFile();
                        scheduleBackdropRefresh(wid);
                    });
                    connect(toplevel, &QWaylandXdgToplevel::unsetFullscreen, this, [this, wid]() {
                        workspace_.set_fullscreen(wid, false, true);
                        sendToplevelConfigure(wid);
                        ensureFrameTimerRunning();
                        window_model_->syncWindowRoles();
                        writeWindowStateFile();
                        scheduleBackdropRefresh(wid);
                    });
                    connect(toplevel, &QWaylandXdgToplevel::resizingChanged, this, [this, wid, toplevel]() {
                        const auto* w = workspace_.find_window(wid);
                        // Finish the snap only after the client acknowledges
                        // its resize. Sending both together lets it skip the size.
                        if (w && w->snap != SnapEdge::None && toplevel->resizing())
                            sendToplevelConfigure(wid);
                    });
                    connect(toplevel, &QWaylandXdgToplevel::setMinimized, this, [this, wid]() {
                        minimizeWindow(wid);
                    });
                    connect(toplevel, &QWaylandXdgToplevel::startMove, this,
                            [this, wid](QWaylandSeat*) {
                                startWindowMove(wid);
                                if (grab_.window_id == wid) grab_.client_requested = true;
                            });
                    connect(toplevel, &QWaylandXdgToplevel::startResize, this,
                            [this, wid](QWaylandSeat*, Qt::Edges edges) {
                                int mask = ResizeEdgeNone;
                                if (edges & Qt::LeftEdge) mask |= ResizeEdgeLeft;
                                if (edges & Qt::RightEdge) mask |= ResizeEdgeRight;
                                if (edges & Qt::TopEdge) mask |= ResizeEdgeTop;
                                if (edges & Qt::BottomEdge) mask |= ResizeEdgeBottom;
                                startWindowResize(wid, mask);
                                if (grab_.window_id == wid) grab_.client_requested = true;
                            });
                    // A disconnect can destroy these resources in any order.
                    const auto detach = [this, wid]() { detachToplevel(wid); };
                    connect(toplevel, &QObject::destroyed, this, detach);
                    connect(xdg_surface, &QObject::destroyed, this, detach);
                    if (auto* surf = xdg_surface->surface())
                        connect(surf, &QWaylandSurface::surfaceDestroyed, this, detach);
                    writeWindowStateFile();
                    scheduleBackdropRefresh(wid);
                });

        connect(window_model_, &QAbstractItemModel::dataChanged, this, [this] {
            if (!popup_entries_.isEmpty()) rebuildActivePopups();
        });
        connect(xdg_shell_, &QWaylandXdgShell::popupCreated, this,
                [this](QWaylandXdgPopup* popup, QWaylandXdgSurface* xdg_surface) {
                    if (!popup || !xdg_surface) return;
                    PopupEntry entry;
                    entry.popup = popup;
                    entry.xdg_surface = xdg_surface;
                    entry.surface = xdg_surface->surface();
                    auto* parent = popup->parentXdgSurface();
                    for (const auto& pe : popup_entries_) {
                        if (parent && pe.xdg_surface == parent) {
                            entry.root = pe.root;
                            entry.root_id = pe.root_id;
                            entry.relative = pe.relative;
                            break;
                        }
                    }
                    if (!entry.root && parent) {
                        for (auto it = toplevel_map_.cbegin(); it != toplevel_map_.cend(); ++it) {
                            if (it.value() && it.value()->xdgSurface() == parent) {
                                entry.root_id = it.key();
                                entry.root = parent;
                                break;
                            }
                        }
                    }
                    const QSize size = popup->positionerSize();
                    const auto transform = popupTransform(entry);
                    if (!entry.surface || size.isEmpty() || transform.scale_x <= 0 || transform.scale_y <= 0) {
                        popup->sendPopupDone();
                        return;
                    }
                    const auto out = workspace_.primary_output().geometry;
                    const QPoint desired = popup->unconstrainedPosition();
                    const QRect anchor = popup->anchorRect();
                    auto place = [&](Qt::Orientation axis, double start, double scale, int base, int len,
                                     int pos, int extent, int edge, int distance) {
                        return place_popup_axis(start, scale, base, len, pos, extent, edge, distance,
                            popup->flipConstraints().testFlag(axis), popup->slideConstraints().testFlag(axis),
                            popup->resizeConstraints().testFlag(axis));
                    };
                    const auto x = place(Qt::Horizontal, transform.x, transform.scale_x, out.x, out.width,
                                         desired.x(), size.width(), anchor.x(), anchor.width());
                    const auto y = place(Qt::Vertical, transform.y, transform.scale_y, out.y, out.height,
                                         desired.y(), size.height(), anchor.y(), anchor.height());
                    popup->sendConfigure(QRect(x.position, y.position, x.size, y.size));
                    entry.relative += QPointF(x.position, y.position);
                    popup_entries_.append(entry);
                    rebuildActivePopups();
                    connect(xdg_surface, &QWaylandXdgSurface::windowGeometryChanged, this,
                            &CompositorServer::rebuildActivePopups);
                    connect(popup, &QObject::destroyed, this, [this, popup]() {
                        popup_entries_.removeIf([popup](const PopupEntry& pe) { return pe.popup == popup; });
                        rebuildActivePopups();
                    });
                });

        wayland_compositor_->create();
#ifdef FINN_HAVE_WAYLAND_SERVER
        // Qt owns the XKB state. Observe its outgoing modifier mask so remaps,
        // repeated keys and focus changes cannot invert a local toggle counter.
        modifier_observer_ = wl_display_add_protocol_logger(
            wayland_compositor_->display(),
            [](void* data, wl_protocol_logger_type direction, const wl_protocol_logger_message* msg) {
                if (direction != WL_PROTOCOL_LOGGER_EVENT ||
                    msg->message_opcode != WL_KEYBOARD_MODIFIERS || msg->arguments_count != 5 ||
                    std::strcmp(wl_resource_get_class(msg->resource), "wl_keyboard") != 0) return;
                auto* self = static_cast<CompositorServer*>(data);
                const auto locked = msg->arguments[3].u;
                constexpr auto lock_mask = 1u << 1;  // XKB core Lock modifier
                const bool changed = ((locked ^ self->locked_modifiers_) & lock_mask) != 0;
                self->locked_modifiers_ = locked;
                if (!changed && self->caps_initialized_) return;
                self->caps_initialized_ = true;
                QTimer::singleShot(0, self, [self] {
                    finn::sys::sync_caps_lock((self->locked_modifiers_ & lock_mask) != 0);
                });
            }, this);
#endif
        if (xdg_decoration_) {
            xdg_decoration_->initialize();
        }
        if (auto* seat = wayland_compositor_->defaultSeat()) {
            if (auto* km = seat->keymap()) {
                km->setLayout(QString::fromStdString(kb_layout_.empty() ? "us" : kb_layout_));
                km->setVariant(QString::fromStdString(kb_variant_));
            }
            connect(seat, &QWaylandSeat::cursorSurfaceRequest, this,
                    &CompositorServer::handleCursorSurfaceRequest);
            connect(seat, &QWaylandSeat::mouseFocusChanged, this,
                    [this](QWaylandView* newFocus, QWaylandView*) {
                        if (!newFocus) {
                            applyCursorShape(PointerShape::Default);
                        }
                    });
            // Clients like Firefox render content inside a child wl_subsurface,
            // while listening for wl_keyboard.enter/key only on the parent
            // xdg_toplevel wl_surface. If focus lands on a child subsurface,
            // redirect keyboard focus to its owning toplevel surface.
            // Also mirror focus enter/leave/modifiers to any sibling wl_keyboard
            // resources of the same client: Qt6's QWaylandKeyboard only targets
            // one resource per client (QMultiMap::value), starving clients that
            // bind wl_seat twice (e.g. GTK + Gecko).
            connect(seat, &QWaylandSeat::keyboardFocusChanged, this,
                    [this, seat](QWaylandSurface* newFocus, QWaylandSurface* oldFocus) {
#ifdef FINN_HAVE_WAYLAND_SERVER
                        auto collect_sibling_kbds = [](wl_client* client) {
                            std::vector<wl_resource*> kbds;
                            if (!client) return kbds;
                            wl_client_for_each_resource(
                                client,
                                [](wl_resource* res, void* data) -> wl_iterator_result {
                                    const char* cls = wl_resource_get_class(res);
                                    if (cls && std::strcmp(cls, "wl_keyboard") == 0) {
                                        static_cast<std::vector<wl_resource*>*>(data)->push_back(res);
                                    }
                                    return WL_ITERATOR_CONTINUE;
                                },
                                &kbds);
                            std::sort(kbds.begin(), kbds.end(), [](wl_resource* a, wl_resource* b) {
                                return wl_resource_get_id(a) < wl_resource_get_id(b);
                            });
                            // Qt6 QWaylandKeyboard already targets the most recently bound
                            // resource (highest id); return all earlier siblings.
                            if (!kbds.empty()) kbds.pop_back();
                            return kbds;
                        };
                        if (auto* old_resource = live_resource(oldFocus)) {
                            auto sibs = collect_sibling_kbds(wl_resource_get_client(old_resource));
                            if (!sibs.empty()) {
                                const std::uint32_t serial = wayland_compositor_->nextSerial();
                                for (wl_resource* kbd : sibs) {
                                    wl_keyboard_send_leave(kbd, serial, old_resource);
                                }
                            }
                        }
                        if (auto* new_resource = live_resource(newFocus)) {
                            auto sibs = collect_sibling_kbds(wl_resource_get_client(new_resource));
                            if (!sibs.empty()) {
                                const std::uint32_t serial = wayland_compositor_->nextSerial();
                                wl_array empty_keys;
                                wl_array_init(&empty_keys);
                                const Qt::KeyboardModifiers qmods = QGuiApplication::keyboardModifiers();
                                std::uint32_t depressed = 0;
                                if (qmods & Qt::ShiftModifier) depressed |= (1u << 0);
                                if (qmods & Qt::ControlModifier) depressed |= (1u << 2);
                                if (qmods & Qt::AltModifier) depressed |= (1u << 3);
                                if (qmods & Qt::MetaModifier) depressed |= (1u << 6);
                                for (wl_resource* kbd : sibs) {
                                    wl_keyboard_send_modifiers(kbd, serial, depressed, 0, locked_modifiers_, 0);
                                    wl_keyboard_send_enter(kbd, serial, new_resource, &empty_keys);
                                }
                                wl_array_release(&empty_keys);
                            }
                        }
                        auto client_for = live_client;
#else
                        Q_UNUSED(oldFocus);
                        // Builds without the optional protocol extensions can check
                        // the Qt compositor's list before consulting a surface.
                        auto client_for = [this](QWaylandSurface* surface) -> QWaylandClient* {
                            return wayland_compositor_->surfaces().contains(surface) ? surface->client() : nullptr;
                        };
#endif
                        auto* focus_client = client_for(newFocus);
                        if (!focus_client) return;
                        for (auto it = toplevel_map_.constBegin(); it != toplevel_map_.constEnd(); ++it) {
                            if (it.value() && it.value()->xdgSurface() &&
                                it.value()->xdgSurface()->surface() == newFocus) {
                                return;  // Already a toplevel surface.
                            }
                        }
                        // Check if newFocus belongs to the same client as a toplevel
                        // (e.g. Firefox's Gecko subsurface); prefer the focused toplevel.
                        QWaylandSurface* redirect = nullptr;
                        if (auto* focused_top = toplevel_map_.value(workspace_.focused_window_id(), nullptr)) {
                            if (focused_top->xdgSurface() && focused_top->xdgSurface()->surface() &&
                                client_for(focused_top->xdgSurface()->surface()) == focus_client) {
                                redirect = focused_top->xdgSurface()->surface();
                            }
                        }
                        if (!redirect) {
                            for (auto it = toplevel_map_.constBegin(); it != toplevel_map_.constEnd(); ++it) {
                                if (it.value() && it.value()->xdgSurface() &&
                                    it.value()->xdgSurface()->surface() &&
                                    client_for(it.value()->xdgSurface()->surface()) == focus_client) {
                                    redirect = it.value()->xdgSurface()->surface();
                                    break;
                                }
                            }
                        }
                        if (redirect && redirect != newFocus) {
                            QPointer<QWaylandSurface> safe_redirect(redirect);
                            QMetaObject::invokeMethod(
                                this,
                                [this, seat, safe_redirect]() {
                                    if (!seat || !safe_redirect) return;
                                    if (seat->keyboardFocus() != safe_redirect.data()) {
                                        seat->setKeyboardFocus(safe_redirect.data());
                                    }
                                },
                                Qt::QueuedConnection);
                        }
                    });
        }
        ensureWaylandSocketPermissions();
        startXwaylandIfEnabled();
    }
#else
    Q_UNUSED(preview_mode);
#endif

    if (preview_mode) {
        // Populate neutral placeholder surfaces for host visual verification (zero app IDs!)
        workspace_.add_window("Window A", 520, 340, true, false);
        workspace_.add_window("Window B", 540, 360, false, false);
        window_model_->syncAll();
    }

    if (engine) {
        qmlRegisterType<CompositorBackdropItem>("FinnComp", 1, 0, "CompositorBackdrop");
        qmlRegisterType<CompositorCursorItem>("FinnComp", 1, 0, "CompositorCursor");
        qmlRegisterType<RoundedClipItem>("FinnComp", 1, 0, "RoundedClip");
        qmlRegisterType<ClientSurfaceItem>("FinnComp", 1, 0, "ClientSurfaceItem");
        engine->rootContext()->setContextProperty(QStringLiteral("FinnComp"), this);
        engine->rootContext()->setContextProperty(QStringLiteral("FinnCompWindows"), window_model_);
    }
    reloadWallpaperQuarter();
    pollOverlayBlurRects();

    frame_clock_.restart();
    frame_timer_.start();

#ifdef FINN_HAVE_SYSTEMD
    sd_notify(0, "READY=1\nSTATUS=FinnOS Qt 6 Wayland Compositor active");
#endif
    emit stateChanged();
    return true;
}

void CompositorServer::attachOutputWindow(QQuickWindow* window) {
    output_window_ = window;
    if (!output_window_) return;
    // Hide the underlying QPA/hardware cursor so the compositor-rendered Figma
    // vector morphing cursor is the single authoritative pointer on screen.
    output_window_->setCursor(Qt::BlankCursor);
    output_window_->installEventFilter(this);
    connect(window, &QQuickWindow::afterAnimating, this, [this, window]() {
        if (window != output_window_ || !frame_timer_.isActive()) return;
        stepFrame();
        if (frame_timer_.isActive()) window->update();
    });
    startLibinputGestures();
    if (output_window_->width() > 0 && output_window_->height() > 0) {
        setOutputSize(output_window_->width(), output_window_->height());
        cursor_x_ = static_cast<double>(output_window_->width()) * 0.5;
        cursor_y_ = static_cast<double>(output_window_->height()) * 0.5;
        emit cursorPositionChanged();
    }
    if (QScreen* screen = output_window_->screen()) {
        connect(screen, &QScreen::geometryChanged, this, [this](const QRect& geom) {
            if (!output_window_) return;
            const int w = geom.width() > 0 ? geom.width() : output_window_->width();
            const int h = geom.height() > 0 ? geom.height() : output_window_->height();
            if (w > 0 && h > 0) {
                output_window_->resize(w, h);
                setOutputSize(w, h);
            }
        });
        connect(screen, &QScreen::refreshRateChanged, this, [this]() {
            if (output_window_) setOutputSize(output_window_->width(), output_window_->height());
        });
    }
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    if (wayland_compositor_ && !wayland_output_) {
        wayland_output_ = new QWaylandQuickOutput(wayland_compositor_, output_window_);
        wayland_output_->setSizeFollowsWindow(true);
        const int out_scale = workspace_.outputs().empty()
                                  ? 1
                                  : static_cast<int>(workspace_.primary_output().scale);
        wayland_output_->setScaleFactor(out_scale);
        wayland_compositor_->setDefaultOutput(wayland_output_);
    }
#endif
}

void CompositorServer::setOutputSize(int width, int height) {
    if (width <= 0 || height <= 0) return;
    const bool size_changed = workspace_.outputs().empty() ||
                              workspace_.outputs().front().geometry.width != width ||
                              workspace_.outputs().front().geometry.height != height;
    [[maybe_unused]] const RectI prev_usable = workspace_.outputs().empty()
                                  ? RectI{0, 0, 0, 0}
                                  : workspace_.primary_output().usable_area;
    // Keep wl_output.scale at 1: FinnUI apps and finn-session (QT_SCALE_FACTOR)
    // apply the user display scale directly, so setting wl_output.scale=2 at
    // >=175% would double-scale apps to 4x and break live 200%->125% switches.
    const int out_scale = 1;
    // Match DesktopShell.qml's dockedBarHeight so maximized and snapped windows
    // kiss the docked taskbar cleanly with zero gap and zero overlap at every scale.
    workspace_.set_ui_scale(ui_scale_);
    const int docked_bar_h = compute_docked_bar_height(width, ui_scale_);
    OutputInfo out;
    out.id = 1;
    out.name = "primary";
    out.geometry = RectI{0, 0, width, height};
    out.usable_area = RectI{0, 0, width, std::max(100, height - docked_bar_h)};
    out.scale = static_cast<double>(out_scale);
    if (output_window_ && output_window_->screen() && output_window_->screen()->refreshRate() > 1.0) {
        out.refresh_mhz = static_cast<int>(std::lround(output_window_->screen()->refreshRate() * 1000.0));
        const int interval_ms = std::clamp(1000000 / std::max(24000, out.refresh_mhz), 4, 33);
        frame_timer_.setInterval(interval_ms);
        backdrop_timer_.setInterval(interval_ms);
    }
    out.primary = true;
    workspace_.set_outputs({out});
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    if (wayland_output_) {
        wayland_output_->setScaleFactor(out_scale);
        const RectI ua = workspace_.primary_output().usable_area;
        wayland_output_->setAvailableGeometry(
            QRect(ua.x / out_scale, ua.y / out_scale,
                  ua.width / out_scale, ua.height / out_scale));
        const bool usable_changed = prev_usable.width != ua.width || prev_usable.height != ua.height;
        if (usable_changed || size_changed) {
            for (auto it = toplevel_map_.constBegin(); it != toplevel_map_.constEnd(); ++it) {
                const std::uint64_t wid = it.key();
                auto* top = it.value();
                auto* w = workspace_.find_window(wid);
                if (!top || !w) continue;
                if (w->fullscreen) {
                    w->target_geometry = out.geometry;
                } else if (w->maximized) {
                    w->target_geometry = ua;
                } else {
                    // Normal windows keep their geometry across a mode
                    // switch unless it no longer fits: shrink and move
                    // them fully inside the new output so titlebars stay
                    // reachable instead of stranded off-screen.
                    RectI& g = w->target_geometry;
                    const RectI& area = out.geometry;
                    bool changed = false;
                    if (g.width > area.width) {
                        g.width = area.width;
                        changed = true;
                    }
                    if (g.height > area.height) {
                        g.height = area.height;
                        changed = true;
                    }
                    if (g.x < area.x) {
                        g.x = area.x;
                        changed = true;
                    }
                    if (g.y < area.y) {
                        g.y = area.y;
                        changed = true;
                    }
                    if (g.x + g.width > area.x + area.width) {
                        g.x = area.x + area.width - g.width;
                        changed = true;
                    }
                    if (g.y + g.height > area.y + area.height) {
                        g.y = area.y + area.height - g.height;
                        changed = true;
                    }
                    if (!changed) continue;
                }
                sendToplevelConfigure(wid);
            }
            ensureFrameTimerRunning();
            window_model_->syncGeometryFrames();
            writeWindowStateFile();
        }
    }
#endif
    if (size_changed) {
        scheduleBackdropRefresh();
    }
    emit stateChanged();
}

void CompositorServer::pollCaptureRequests() {
    if (!output_window_) return;
    const QString req_path = QString::fromLatin1(finn::kCompositorStateDir) + QStringLiteral("/capture-request");
    if (!QFileInfo::exists(req_path)) return;
    QFile req(req_path);
    if (!req.open(QIODevice::ReadOnly | QIODevice::Text)) return;
    const QString target_png = QString::fromUtf8(req.readLine().left(1024)).trimmed();
    req.close();
    QFile::remove(req_path);
    if (target_png.isEmpty()) return;

    // This compositor runs as root, so the capture target is confined to
    // where clients legitimately put screenshots: the state directory and
    // the signed-in user's Pictures folder. Anything else is refused
    // rather than letting a session app overwrite an arbitrary file.
    const QString home = QDir::homePath();
    const QStringList allowed_roots = {
        QString::fromLatin1(finn::kCompositorStateDir),
        home.isEmpty() ? QString() : QDir(home).filePath(QStringLiteral("Pictures")),
        QStringLiteral("/tmp"),
    };
    if (!QFileInfo(target_png).isAbsolute()) return;
    const QString target_abs = QDir::cleanPath(target_png);
    bool allowed = false;
    for (const QString& root : allowed_roots) {
        if (root.isEmpty()) continue;
        const QString prefix = QDir::cleanPath(root) + QLatin1Char('/');
        if (target_abs.startsWith(prefix)) {
            allowed = true;
            break;
        }
    }
    if (!allowed) {
        qWarning("finn-comp: refusing capture outside allowed directories: %s",
                 qPrintable(target_abs));
        return;
    }

    // grabWindow() only sees what the scene graph has rendered. On the
    // software backends (linuxfb/software) the render loop is threaded
    // and idle between frames, so a direct grab can return the stale
    // clear colour from the last present. Force one synchronous frame
    // through the basic render loop first. The threaded loop's
    // setRenderLoop takes effect on the next expose; grabWindow then
    // renders synchronously into the grabbed image. The request file
    // is already consumed and callers poll for the .done marker, so
    // completing after a short deferral is fine.
    auto do_grab = [this, target_abs]() {
        const QImage frame = output_window_ ? output_window_->grabWindow() : QImage();
        if (!frame.isNull() && frame.save(target_abs, "PNG")) {
            ::chmod(target_abs.toUtf8().constData(), 0644);
        }
        QFile done(target_abs + QStringLiteral(".done"));
        if (done.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
            done.write("ok\n");
            done.close();
            ::chmod((target_abs + QStringLiteral(".done")).toUtf8().constData(), 0644);
        }
    };
    if (output_window_->rendererInterface() &&
        output_window_->rendererInterface()->graphicsApi() == QSGRendererInterface::Software) {
        QTimer::singleShot(120, this, do_grab);
        return;
    }
    do_grab();
}

void CompositorServer::writeWindowStateFile() {
    const QString state_dir = QString::fromLatin1(finn::kCompositorStateDir);
    QDir().mkpath(state_dir);
    ::chmod(state_dir.toUtf8().constData(), 0775);
    const QString tmp_path = state_dir + QStringLiteral("/windows.tsv.tmp");
    const QString dst_path = state_dir + QStringLiteral("/windows.tsv");
    QFile f(tmp_path);
    if (!f.open(QIODevice::WriteOnly | QIODevice::Truncate | QIODevice::Text)) return;

    const auto out = workspace_.primary_output().geometry;
    QByteArray buf;
    buf.append(QStringLiteral("#OUT\t%1\t%2\n").arg(out.width).arg(out.height).toUtf8());

    for (const auto& w : workspace_.windows()) {
        if (!w.mapped || w.fullscreen) continue;
        QString app_id;
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
        if (auto* top = toplevel_map_.value(w.id, nullptr)) {
            app_id = top->appId();
        }
#endif
        QString clean_title = QString::fromStdString(w.title);
        clean_title.replace(QLatin1Char('\t'), QLatin1Char(' ')).replace(QLatin1Char('\n'), QLatin1Char(' '));
        app_id.replace(QLatin1Char('\t'), QLatin1Char(' ')).replace(QLatin1Char('\n'), QLatin1Char(' '));
        buf.append(QStringLiteral("%1\t%2\t%3\t%4\t%5\t%6\t%7\t%8\t%9\t%10\n")
                       .arg(w.id)
                       .arg(app_id)
                       .arg(clean_title)
                       .arg(w.target_geometry.x)
                       .arg(w.target_geometry.y)
                       .arg(w.target_geometry.width)
                       .arg(w.target_geometry.height)
                       .arg(w.focused ? 1 : 0)
                       .arg(w.minimized ? 1 : 0)
                       .arg(w.maximized ? 1 : 0)
                       .toUtf8());
    }
    f.write(buf);
    f.close();
    ::chmod(tmp_path.toUtf8().constData(), 0644);
    ::rename(tmp_path.toUtf8().constData(), dst_path.toUtf8().constData());
}

// finn-shell writes these files on UI-initiated lock/unlock. Keeping the
// compositor's session-locked flag in step is what re-enables desktop
// right-click menus, click-to-focus and shortcuts after an unlock (they
// stayed dead after the first lock until finn-comp was restarted), and
// routes keyboard focus to the lock overlay while locked.
void CompositorServer::pollSessionLockFiles() {
    const QString unlock_path = QString::fromLatin1(finn::kUnlockRequestPath);
    if (QFileInfo::exists(unlock_path)) {
        QFile::remove(unlock_path);
        noteUserActivity();
        if (session_locked_) {
            lock_owner_pid_ = 0;
            lock_owner_retry_.invalidate();
            session_locked_ = false;
            emit stateChanged();
            syncKeyboardFocus();
        }
        return;
    }
    const QString lock_path = QString::fromLatin1(finn::kSessionLockPath);
    if (QFileInfo::exists(lock_path)) {
        // Keep the acknowledgement for retry if the service manager is busy.
        if (lock_owner_retry_.isValid() && lock_owner_retry_.elapsed() < 1000) return;
        lock_owner_pid_ = lockOwnerPid(lock_path);
        if (lock_owner_pid_ > 0) {
            lock_owner_retry_.invalidate();
            QFile::remove(lock_path);
        } else {
            lock_owner_retry_.start();
        }
        if (!session_locked_) {
            session_locked_ = true;
            emit stateChanged();
        }
        // An idle lock already set the flag before the overlay was ready.
        syncKeyboardFocus();
    }
}

// FinnUI apps draw their own maximize button and cannot reach this
// process, so their hover snap-layout menu asks through a state-dir file
// (same trust boundary as window-cmd: 0775 root:finn, written by finn).
// Content is one line: "<window title>\t<preset>\n". The press that
// clicked the menu tile already focused the window in the compositor's
// press handler, so resolution prefers the focused window: focused title
// match, then any title match, then the focused window itself.
void CompositorServer::pollWindowLayout() {
    const QString path =
        QString::fromLatin1(finn::kCompositorStateDir) + QStringLiteral("/window-layout");
    if (!QFileInfo::exists(path)) return;
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) return;
    const QString line = QString::fromUtf8(f.readLine()).trimmed();
    f.close();
    QFile::remove(path);
    if (line.isEmpty()) return;

    const int tab = line.lastIndexOf(QLatin1Char('\t'));
    QString title;
    QString preset_text = line;
    if (tab > 0) {
        title = line.left(tab).trimmed();
        preset_text = line.mid(tab + 1).trimmed();
    }
    bool ok = false;
    const int preset = preset_text.toInt(&ok);
    if (!ok) return;

    const std::uint64_t focused = workspace_.focused_window_id();
    std::uint64_t target = 0;
    if (const auto* fw = workspace_.find_window(focused);
        fw && !title.isEmpty() && QString::fromStdString(fw->title) == title) {
        target = focused;
    } else if (!title.isEmpty()) {
        for (const auto& w : workspace_.windows()) {
            if (QString::fromStdString(w.title) == title) {
                target = w.id;
                break;
            }
        }
    }
    if (target == 0) target = focused;
    if (target != 0) applySnapLayout(static_cast<quint64>(target), preset);
}

void CompositorServer::pollWindowCommands() {
    pollWindowLayout();
    const QString cmd_path =
        QString::fromLatin1(finn::kCompositorStateDir) + QStringLiteral("/window-cmd");
    if (!QFileInfo::exists(cmd_path)) return;
    QFile f(cmd_path);
    if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) return;
    const QString line = QString::fromUtf8(f.readLine()).trimmed();
    f.close();
    QFile::remove(cmd_path);
    if (line.isEmpty()) return;

    const QStringList parts = line.split(QLatin1Char(' '), Qt::SkipEmptyParts);
    if (parts.size() < 2) return;
    const QString verb = parts[0];
    bool ok = false;
    const quint64 argument = parts[1].toULongLong(&ok);
    if (!ok || argument == 0) return;
    const bool yielding = verb == QLatin1String("yield-focus");
    const quint64 wid = yielding ? workspace_.focused_window_id() : argument;
    if (yielding) {
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
        // The argument identifies the dismissing overlay's process. A late
        // request must leave a newly focused app or the lock screen alone.
        const auto* overlay = workspace_.find_window(wid);
        if (session_locked_ || !overlay || !overlay->fullscreen) return;
        auto* top = toplevel_map_.value(wid, nullptr);
        auto* xdg = top ? top->xdgSurface() : nullptr;
        auto* surface = xdg ? xdg->surface() : nullptr;
#ifdef FINN_HAVE_WAYLAND_SERVER
        if (!live_client(surface)) return;
#endif
        if (!surface || !surface->client()) return;
        const auto owner = surface->client()->processId();
        if (owner <= 0 || static_cast<quint64>(owner) != argument) return;
        workspace_.restore_focus(wid);
        syncKeyboardFocus();
#else
        return;
#endif
    } else if (verb == QLatin1String("focus")) {
        if (!workspace_.find_window(wid)) return;
        workspace_.cancel_snap_assist();
        workspace_.set_minimized(wid, false);
        workspace_.focus_window(wid);
        syncKeyboardFocus();
    } else if (verb == QLatin1String("minimize")) {
        pollDockTargets();
        captureWindowPreviewNow(wid);
        workspace_.set_minimized(wid, true);
        syncKeyboardFocus();
    } else if (verb == QLatin1String("toggle")) {
        if (const auto* w = workspace_.find_window(wid)) {
            if (w->focused && !w->minimized) {
                pollDockTargets();
                captureWindowPreviewNow(wid);
                workspace_.set_minimized(wid, true);
                syncKeyboardFocus();
            } else {
                workspace_.set_minimized(wid, false);
                workspace_.focus_window(wid);
                syncKeyboardFocus();
            }
        }
    } else if (verb == QLatin1String("close")) {
        closeWindow(wid);
        return;
    }
    ensureFrameTimerRunning();
    window_model_->syncWindowRoles();
    writeWindowStateFile();
    scheduleBackdropRefresh(wid);
    publishSnapAssist();
}

void CompositorServer::pollSettingsAndIdle() {
    finn::ui::FinnThemeManager::instance().reload();
    // Idle auto-lock protects a signed-in session only. With nobody signed
    // in the greeter owns the display, and a lock request written now would
    // be consumed by the shell that starts at login — the password would be
    // asked twice, once at the greeter and again on the lock screen.
    if (!QFileInfo::exists(QString::fromLatin1(finn::kLoginMarkerPath))) return;
    if (InputRouter::should_auto_lock(monotonic_now_ms(), last_activity_msec_,
                                      auto_lock_minutes_, session_locked_)) {
        request_lock();
    }
}

#ifdef FINN_HAVE_LIBINPUT
static void configureTap(libinput_device* device, bool enabled) {
    if (libinput_device_config_tap_set_enabled(device, enabled ? LIBINPUT_CONFIG_TAP_ENABLED
                                                             : LIBINPUT_CONFIG_TAP_DISABLED)
        != LIBINPUT_CONFIG_STATUS_SUCCESS)
        qWarning("Cannot change tap-to-click on %s", libinput_device_get_name(device));
}
#endif

void CompositorServer::syncSettings() {
    const auto& s = finn::ui::FinnThemeManager::instance().settings();
    bool dirty = false;
    bool backdrop_dirty = false;
    const auto& theme = finn::ui::FinnThemeManager::instance();
    if (eye_care_ != theme.eyeCareActive()) {
        eye_care_ = theme.eyeCareActive();
        dirty = true;
    }
    if (dark_theme_ != theme.isDark()) {
        dark_theme_ = theme.isDark();
        dirty = true;
        backdrop_dirty = true;
    }
    const QString configured_wp = QString::fromStdString(s.wallpaper);
    if (configured_wp != configured_wallpaper_path_) {
        configured_wallpaper_path_ = configured_wp;
        backdrop_dirty = true;
    }
    screen_zoom_enabled_ = s.screen_zoom_enabled;
    if (!screen_zoom_enabled_ && screen_zoom_level_ != 0) {
        screen_zoom_level_ = 0;
        emit screenZoomChanged();
    }
    if (workspace_.reduced_motion() != s.reduced_motion) {
        workspace_.set_reduced_motion(s.reduced_motion);
        pointer_morph_.set_reduced_motion(s.reduced_motion);
        dirty = true;
    }
    const int clamped_cursor = std::clamp(s.cursor_size, 16, 96);
    if (cursor_size_ != clamped_cursor) {
        cursor_size_ = clamped_cursor;
        ++cursor_version_;
        emit cursorChanged();
    }
    const double next_ui_scale = std::clamp(s.scale, 0.75, 3.0);
    if (std::abs(next_ui_scale - ui_scale_) > 0.01) {
        ui_scale_ = next_ui_scale;
#ifdef FINN_HAVE_FRACTIONAL_SCALE
        if (fractional_scale_) fractional_scale_->setPreferredScale(ui_scale_);
#endif
        emit uiScaleChanged();
        dirty = true;
        if (output_window_) {
            setOutputSize(output_window_->width(), output_window_->height());
        }
    }
    auto_lock_minutes_ = s.auto_lock_minutes;
    pointer_speed_ = finn::input::clamp_pointer_speed(s.pointer_speed);
    finger_speed_ = finn::input::clamp_pointer_speed(s.finger_speed);
    trackpad_speed_ = finn::input::clamp_pointer_speed(s.trackpad_speed);
    scroll_speed_ = finn::input::clamp_scroll_speed(s.scroll_speed);
    natural_scroll_ = s.natural_scroll;
    if (tap_to_click_ != s.tap_to_click) {
        tap_to_click_ = s.tap_to_click;
#ifdef FINN_HAVE_LIBINPUT
        for (auto* device : std::as_const(touchpads_)) configureTap(device, tap_to_click_);
#endif
    }
    const auto prev_ff = workspace_.form_factor();
    workspace_.set_form_factor_override(s.form_factor);
    if (workspace_.form_factor() != prev_ff) {
        dirty = true;
    }
    if (kb_layout_ != s.kb_layout || kb_variant_ != s.kb_variant) {
        kb_layout_ = s.kb_layout.empty() ? "us" : s.kb_layout;
        kb_variant_ = s.kb_variant;
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
        if (wayland_compositor_) {
            if (auto* seat = wayland_compositor_->defaultSeat()) {
                if (auto* km = seat->keymap()) {
                    km->setLayout(QString::fromStdString(kb_layout_));
                    km->setVariant(QString::fromStdString(kb_variant_));
                }
            }
        }
#endif
    }

    updateWallpaperDimming(s.dark && s.dim_wallpaper_in_dark_mode, s.reduced_motion);
    if (backdrop_dirty) {
        scheduleBackdropRefresh();
    }
    if (dirty) emit stateChanged();
}

void CompositorServer::updateWallpaperDimming(bool dim, bool reduced_motion) {
    constexpr int kDimAlpha = 158;
    const int target = dim ? kDimAlpha : 0;
    const bool immediate = reduced_motion || wallpaper_dim_target_ < 0;
    if (wallpaper_dim_target_ == target && !immediate) return;
    wallpaper_dim_target_ = target;
    wallpaper_dimming_.stop();
    if (immediate) {
        setWallpaperDimAlpha(target);
        return;
    }
    {
        const QSignalBlocker blocker(&wallpaper_dimming_);
        wallpaper_dimming_.setStartValue(wallpaper_dim_alpha_);
        wallpaper_dimming_.setEndValue(target);
        wallpaper_dimming_.setCurrentTime(0);
    }
    wallpaper_dimming_.start();
}

void CompositorServer::setWallpaperDimAlpha(int alpha) {
    if (wallpaper_dim_alpha_ == alpha) return;
    wallpaper_dim_alpha_ = alpha;
    emit wallpaperDimChanged();
    ++backdrop_version_;
    emit backdropChanged();
}

void CompositorServer::stepFrame() {
    const qint64 ns = frame_clock_.nsecsElapsed();
    frame_clock_.restart();
    const double dt = std::clamp(static_cast<double>(ns) * 1e-9, 0.001, 0.05);

    const bool win_anim = workspace_.step_animations(dt);
    const bool cursor_was_anim = pointer_morph_.is_animating();
    const bool cursor_anim = pointer_morph_.step(dt);

    if (win_anim) {
        window_anim_dirty_ = true;
        window_model_->syncGeometryFrames();
        // Bump backdropVersion directly without blocking the frame loop on
        // GPU-to-CPU surface readbacks or PNG thumbnail encoding; cached
        // thumbnails and wallpaper slice at full display refresh rate.
        const auto& windows = workspace_.windows();
        if (std::none_of(windows.begin(), windows.end(),
                         [](const auto& w) { return w.layout_elapsed >= 0; })) {
            ++backdrop_version_;
            emit backdropChanged();
        }
    }
    if (cursor_anim || cursor_was_anim) {
        ++cursor_version_;
        emit cursorChanged();
    }

    // Window list changes (add/remove/minimize via toplevel traffic) all
    // animate, so this also keeps the split picker in step with them.
    publishSnapAssist();

    if (!win_anim && !cursor_anim) {
        frame_timer_.stop();
        // Cursor-only morph animations must not trigger window-state disk I/O
        // or backdrop readbacks when they settle.
        if (window_anim_dirty_) {
            window_anim_dirty_ = false;
            writeWindowStateFile();
            scheduleBackdropRefresh();
        }
    }
}

void CompositorServer::reportWindowMoved(quint64 id, int x, int y) {
    if (auto* w = workspace_.find_window(id)) {
        if (!w->maximized && !w->fullscreen &&
            (w->target_geometry.x != x || w->target_geometry.y != y)) {
            w->target_geometry.x = x;
            w->target_geometry.y = y;
            w->saved_geometry.x = x;
            w->saved_geometry.y = y;
            w->spring_x.set(static_cast<double>(x), 0.0);
            w->spring_y.set(static_cast<double>(y), 0.0);
            if (!window_state_flush_timer_.isActive()) {
                window_state_flush_timer_.start();
            }
            if (dirty_thumbs_.isEmpty()) {
                // QQuickItem::update() coalesces per vsync, so bumping the
                // backdrop version synchronously tracks window drags with zero
                // timer lag and without painting more than once per frame.
                ++backdrop_version_;
                emit backdropChanged();
            } else {
                scheduleBackdropRefresh();
            }
        }
    }
}

void CompositorServer::focusWindow(quint64 id) {
    noteUserActivity();
    // Explicit focus requests (dock, shell, scene click-to-focus) take the
    // user out of the split picker; picker picks go through
    // pickSnapAssistWindow() instead and are unaffected.
    workspace_.cancel_snap_assist();
    workspace_.focus_window(id);
    syncKeyboardFocus();
    // Restoring a minimized window retargets its opacity and scale springs.
    // If the minimize animation already stopped the frame timer, nothing
    // ticks those springs and the window stays invisible at opacity 0.
    ensureFrameTimerRunning();
    window_model_->syncGeometryFrames();
    writeWindowStateFile();
    scheduleBackdropRefresh();
    publishSnapAssist();
}

#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
void CompositorServer::detachToplevel(std::uint64_t wid) {
    if (!toplevel_map_.remove(wid)) return;
    window_model_->unbindSurfaceObject(wid);
    // wl_client_destroy tears down every resource synchronously. Moving
    // focus inside a destructor can configure another dying toplevel.
    // Refresh delegates and choose a new focus only after the batch.
    if (detached_windows_.isEmpty())
        QTimer::singleShot(0, this, &CompositorServer::removeDetachedWindows);
    detached_windows_.insert(wid);
}

void CompositorServer::removeDetachedWindows() {
    QSet<std::uint64_t> removed;
    removed.swap(detached_windows_);
    const bool lost_focus = removed.contains(workspace_.focused_window_id());
    for (const auto wid : removed) {
        if (grab_.window_id == wid) {
            grab_ = {};
            clearSnapPreview();
        }
        surface_thumbs_.remove(wid);
        backdrop_analyzed_sizes_.remove(wid);
        preview_thumb_saved_ms_.remove(wid);
        preview_thumb_in_flight_.remove(wid);
        dirty_thumbs_.remove(wid);
        QFile::remove(QString::fromLatin1(finn::kCompositorStateDir) +
                      QStringLiteral("/thumbs/%1.png").arg(wid));
        const auto& wins = workspace_.windows();
        const auto it = std::find_if(wins.begin(), wins.end(), [wid](const auto& w) { return w.id == wid; });
        if (it == wins.end()) continue;
        window_model_->beginRemoveWindow(static_cast<int>(it - wins.begin()));
        workspace_.remove_window(wid);
        window_model_->endRemoveWindow();
    }
    // A click on a status item can put a masked fullscreen overlay just
    // behind the window it opened. Keep typing in the previous workspace
    // window when the overlay passes the center of the desktop through.
    const auto next = workspace_.focused_window_id();
    const auto* w = workspace_.find_window(next);
    if (lost_focus && !session_locked_ && w && w->fullscreen) {
        const auto& out = workspace_.primary_output().geometry;
        if (hitTestWindowAt(out.x + out.width / 2, out.y + out.height / 2) != next)
            workspace_.restore_focus(next);
    }
    window_model_->syncWindowRoles();
    syncKeyboardFocus();
    writeWindowStateFile();
    scheduleBackdropRefresh();
    publishSnapAssist();
}
#endif

void CompositorServer::syncKeyboardFocus() {
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    if (!detached_windows_.isEmpty()) return;
#endif
    const std::uint64_t fid = workspace_.focused_window_id();
    if (last_keyboard_focus_wid_ != fid) {
        const std::uint64_t prev = last_keyboard_focus_wid_;
        last_keyboard_focus_wid_ = fid;
        if (prev != 0 && workspace_.find_window(prev)) {
            sendToplevelConfigure(prev);
        }
        if (fid != 0 && workspace_.find_window(fid)) {
            sendToplevelConfigure(fid);
        }
    }
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    if (!wayland_compositor_) return;
    auto* seat = wayland_compositor_->defaultSeat();
    if (!seat) return;
    if (session_locked_) {
        QWaylandSurface* target = nullptr;
        for (const auto& w : workspace_.windows()) {
            if (!w.mapped || !w.fullscreen || lock_owner_pid_ <= 0) continue;
            auto* top = toplevel_map_.value(w.id, nullptr);
            auto* xdg = top ? top->xdgSurface() : nullptr;
            auto* surface = xdg ? xdg->surface() : nullptr;
            if (surface && surface->client() && surface->client()->processId() == lock_owner_pid_) {
                target = surface;
                break;
            }
        }
        if (seat->keyboardFocus() != target) {
            seat->setKeyboardFocus(target);
        }
        return;
    }
    if (fid == 0) {
        if (seat->keyboardFocus() != nullptr) {
            seat->setKeyboardFocus(nullptr);
        }
        return;
    }
    if (auto* top = toplevel_map_.value(fid, nullptr)) {
        if (auto* xdg = top->xdgSurface()) {
            if (auto* surf = xdg->surface()) {
                if (seat->keyboardFocus() != surf) {
                    seat->setKeyboardFocus(surf);
                }
            }
        }
    }
#endif
}

std::uint64_t CompositorServer::hitTestWindowAt(int x, int y) const {
    const auto& wins = workspace_.windows();
    std::uint64_t hit = 0;
    int best_z = std::numeric_limits<int>::min();
    const int cur_desktop = workspace_.current_desktop();
    for (std::size_t i = 0; i < wins.size(); ++i) {
        const auto& w = wins[i];
        if (!w.mapped || w.minimized) continue;
        if (w.desktop_index >= 0 && w.desktop_index != cur_desktop) continue;
        const RectI g = w.fullscreen
                            ? (workspace_.outputs().empty()
                                   ? RectI{0, 0, 1280, 832}
                                   : workspace_.outputs().front().geometry)
                            : w.target_geometry;
        if (x < g.x || y < g.y || x >= g.x + g.width || y >= g.y + g.height) continue;
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
        // Respect wl_surface.set_input_region so transparent click-through
        // overlays (such as the fullscreen shell surface outside its dock/panels)
        // never steal focus from windows beneath them.
        if (auto* top = toplevel_map_.value(w.id, nullptr)) {
            if (auto* xdg = top->xdgSurface()) {
                if (auto* surf = xdg->surface()) {
                    const int top_bar = w.content_inset(ui_scale_);
                    if (y >= g.y + top_bar &&
                        !surf->inputRegionContains(surface_point(xdg, g, top_bar, QPointF(x, y)))) {
                        continue;
                    }
                }
            }
        }
#endif
        const int z = w.z_index(static_cast<int>(i) + (w.focused ? 500 : 0));
        if (z > best_z) {
            best_z = z;
            hit = w.id;
        }
    }
    return hit;
}

#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
// Match the parent WaylandQuickItem's transform, which can differ by
// axis after rounding. A nested popup carries its cumulative local offset.
CompositorServer::PopupTransform CompositorServer::popupTransform(const PopupEntry& pe) const {
    const auto* w = workspace_.find_window(pe.root_id);
    if (!w || !w->mapped || w->minimized || !pe.root || !pe.root->surface()) return {};
    if (w->desktop_index >= 0 && w->desktop_index != workspace_.current_desktop()) return {};
    const auto g = w->fullscreen ? workspace_.primary_output().geometry : w->target_geometry;
    const int inset = w->content_inset(ui_scale_);
    auto local = pe.root->windowGeometry().size();
    if (local.width() <= 16 || local.height() <= 16) local = pe.root->surface()->destinationSize();
    const double sx = local.width() > 16 ? double(g.width) / local.width() : 1.;
    const double sy = local.height() > 16 ? double(g.height - inset) / local.height() : 1.;
    return {g.x + pe.relative.x() * sx, g.y + inset + pe.relative.y() * sy, sx, sy};
}

void CompositorServer::rebuildActivePopups() {
    QVariantList list;
    list.reserve(popup_entries_.size());
    for (const auto& pe : popup_entries_) {
        if (!pe.surface || !pe.xdg_surface) continue;
        const auto t = popupTransform(pe);
        if (t.scale_x <= 0 || t.scale_y <= 0) continue;
        const QPoint offset = pe.xdg_surface->windowGeometry().topLeft();
        QVariantMap m;
        m.insert(QStringLiteral("surface"), QVariant::fromValue(pe.surface.data()));
        m.insert(QStringLiteral("x"), t.x - offset.x() * t.scale_x);
        m.insert(QStringLiteral("y"), t.y - offset.y() * t.scale_y);
        m.insert(QStringLiteral("scaleX"), t.scale_x);
        m.insert(QStringLiteral("scaleY"), t.scale_y);
        m.insert(QStringLiteral("z"), layer_z_base(SceneLayer::LayerOverlay) +
                                      std::min<int>(list.size(), 999));
        list.append(m);
    }
    if (list == active_popups_) return;
    active_popups_ = list;
    emit popupsChanged();
}
#endif

void CompositorServer::closeWindow(quint64 id) {
    noteUserActivity();
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    if (auto* top = toplevel_map_.value(id, nullptr)) {
        top->sendClose();
        return;
    }
#endif
    workspace_.remove_window(id);
    window_model_->syncAll();
    publishSnapAssist();
}

void CompositorServer::publishSnapAssist() {
    SnapAssistSignature sig;
    sig.active = workspace_.snap_assist_active();
    sig.anchor = static_cast<quint64>(workspace_.snap_assist_anchor_id());
    const RectI slot = workspace_.snap_assist_slot_rect();
    sig.x = slot.x;
    sig.y = slot.y;
    sig.w = slot.width;
    sig.h = slot.height;
    sig.index = workspace_.snap_assist_slot_index();
    sig.count = workspace_.snap_assist_slot_count();
    if (sig.active) {
        sig.candidates =
            static_cast<int>(workspace_.snap_assist_candidates().size());
        for (const std::uint64_t placed : workspace_.snap_assist_placed_ids()) {
            sig.placed.append(QVariant::fromValue(static_cast<quint64>(placed)));
        }
    }
    snap_assist_candidate_count_ = sig.candidates;
    if (sig == snap_assist_signature_) return;
    snap_assist_signature_ = sig;
    emit snapAssistChanged();
}

void CompositorServer::updateSnapPreview(SnapZone zone, std::uint64_t window_id) {
    if (zone == snap_preview_zone_) return;
    snap_preview_zone_ = zone;
    snap_preview_rect_ = RectI{};
    if (zone != SnapZone::None) {
        const RectI ua = workspace_.primary_output().usable_area;
        if (zone == SnapZone::Maximize) {
            snap_preview_rect_ = ua;
        } else if (const auto* w = workspace_.find_window(window_id)) {
            snap_preview_rect_ = snap_rect_for(ua, snap_edge_for_zone(zone),
                                               w->min_width, w->min_height);
        }
    }
    emit snapPreviewChanged();
}

void CompositorServer::clearSnapPreview() {
    if (snap_preview_zone_ == SnapZone::None) return;
    snap_preview_zone_ = SnapZone::None;
    snap_preview_rect_ = RectI{};
    emit snapPreviewChanged();
}

void CompositorServer::applySnapZone(std::uint64_t window_id, SnapZone zone) {
    if (zone == SnapZone::Maximize) {
        workspace_.set_maximized(window_id, true);
    } else {
        workspace_.begin_snap_assist(window_id, snap_preset_for_zone(zone),
                                     snap_edge_for_zone(zone));
    }
    clearSnapPreview();
    sendToplevelConfigure(window_id);
    ensureFrameTimerRunning();
    window_model_->syncGeometryFrames();
    writeWindowStateFile();
    scheduleBackdropRefresh(window_id);
    publishSnapAssist();
}

void CompositorServer::sendToplevelConfigure(std::uint64_t wid, bool resizing) {
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    auto* top = toplevel_map_.value(wid, nullptr);
    const auto* w = workspace_.find_window(wid);
    if (!top || !w) return;
    auto* xdg = top->xdgSurface();
    auto* surface = xdg ? xdg->surface() : nullptr;
    if (!surface) return;
    double preferred = 0;
#ifdef FINN_HAVE_WAYLAND_SERVER
    auto* resource = live_resource(surface);
    if (!resource) return;
#ifdef FINN_HAVE_FRACTIONAL_SCALE
    if (fractional_scale_) preferred = fractional_scale_->preferredScaleFor(resource);
#endif
#endif
    QList<QWaylandXdgToplevel::State> st;
    if (w->focused) st.append(QWaylandXdgToplevel::ActivatedState);
    if (w->maximized) st.append(QWaylandXdgToplevel::MaximizedState);
    if (w->fullscreen) st.append(QWaylandXdgToplevel::FullscreenState);
    const int inset = w->content_inset(ui_scale_);
    const int content_h = inset ? std::max(120, w->target_geometry.height - inset)
                                : w->target_geometry.height;
    const SurfaceViewport viewport(surface);
    const auto sx = viewport.x.configure_scale(viewport.cropped(), preferred);
    const auto sy = viewport.y.configure_scale(viewport.cropped(), preferred);
    const QSize cfg_size = (!w->initial_size_committed && !w->maximized && !w->fullscreen)
                               ? QSize(0, 0)
                               : QSize(std::max(1, static_cast<int>(std::lround(w->target_geometry.width / sx))),
                                       std::max(1, static_cast<int>(std::lround(content_h / sy))));
    // Qt advertises xdg-shell v1. With no tiled states, clients may
    // ignore an ordinary size hint and keep drawing their old frame.
    if (resizing || (w->snap != SnapEdge::None && !top->resizing() &&
                     cfg_size != surface->destinationSize()))
        st.append(QWaylandXdgToplevel::ResizingState);
    top->sendConfigure(cfg_size, st);
#else
    Q_UNUSED(wid);
    Q_UNUSED(resizing);
#endif
}

PointerShape CompositorServer::cursorShapeForEdges(std::uint8_t edges) const {
    const bool l = (edges & ResizeEdgeLeft) != 0;
    const bool r = (edges & ResizeEdgeRight) != 0;
    const bool t = (edges & ResizeEdgeTop) != 0;
    const bool b = (edges & ResizeEdgeBottom) != 0;
    if ((t && l) || (b && r)) return PointerShape::ResizeNWSE;
    if ((t && r) || (b && l)) return PointerShape::ResizeNESW;
    if (l || r) return PointerShape::ResizeEW;
    if (t || b) return PointerShape::ResizeNS;
    return PointerShape::Default;
}

void CompositorServer::updateResizeHoverCursor(double px, double py) {
    if (session_locked_ || workspace_.overview_active() || grab_.mode != GrabMode::None) {
        return;
    }
    const int ix = static_cast<int>(std::lround(px));
    const int iy = static_cast<int>(std::lround(py));
    // Find topmost visible non-fullscreen window whose border contains (ix, iy).
    std::uint8_t hit_edges = ResizeEdgeNone;
    const auto& wins = workspace_.windows();
    int best_z = std::numeric_limits<int>::min();
    for (std::size_t i = 0; i < wins.size(); ++i) {
        const auto& w = wins[i];
        if (!w.mapped || w.minimized || w.fullscreen) continue;
        if (w.desktop_index >= 0 && w.desktop_index != workspace_.current_desktop()) continue;
        const RectI& g = w.target_geometry;
        if (ix < g.x - 2 || ix >= g.x + g.width + 2 ||
            iy < g.y - 2 || iy >= g.y + g.height + 2) {
            continue;
        }
        const int z = w.z_index(static_cast<int>(i) + (w.focused ? 500 : 0));
        if (z > best_z) {
            best_z = z;
            if (w.maximized) {
                hit_edges = ResizeEdgeNone;
            } else {
                // Allow edge/corner resize on both SSD and CSD windows; CSD
                // windows use a tighter grab band so inner controls stay clickable.
                const int edge_px = w.server_decorated ? 12 : 6;
                const int corner_px = w.server_decorated ? 20 : 12;
                hit_edges = hit_test_window_edges(g, ix, iy, edge_px, corner_px);
            }
        }
    }
    if (hit_edges != ResizeEdgeNone) {
        resize_hover_active_ = true;
        applyCursorShape(cursorShapeForEdges(hit_edges));
    } else if (resize_hover_active_) {
        resize_hover_active_ = false;
        applyCursorShape(PointerShape::Default);
    }
}

void CompositorServer::startWindowMove(quint64 id) {
    noteUserActivity();
    auto* w = workspace_.find_window(id);
    if (!w) return;
    // Grabbing a titlebar to rearrange by hand ends any open split
    // picker: the user has taken over the layout themselves.
    if (workspace_.snap_assist_active()) {
        workspace_.cancel_snap_assist();
        publishSnapAssist();
    }
    clearSnapPreview();
    workspace_.focus_window(id);
    grab_ = {};
    grab_.mode = GrabMode::Move;
    grab_.window_id = id;
    grab_.start_pointer = QPointF(cursor_x_, cursor_y_);
    grab_.start_geometry = w->target_geometry;
    grab_.pending_unmaximize = (w->maximized || w->fullscreen);
    if (grab_.pending_unmaximize) {
        const double gw = std::max(1.0, static_cast<double>(w->target_geometry.width));
        grab_.anchor_ratio_x = std::clamp((cursor_x_ - w->target_geometry.x) / gw, 0.08, 0.92);
        grab_.anchor_offset_y = std::clamp(cursor_y_ - w->target_geometry.y, 8.0, 36.0);
    }
    window_model_->syncGeometryFrames();
    writeWindowStateFile();
}

void CompositorServer::startWindowResize(quint64 id, int edges) {
    noteUserActivity();
    const auto mask = static_cast<std::uint8_t>(edges & 0x0F);
    if (mask == ResizeEdgeNone) return;
    auto* w = workspace_.find_window(id);
    if (!w || w->maximized || w->fullscreen) return;
    if (workspace_.snap_assist_active()) {
        workspace_.cancel_snap_assist();
        publishSnapAssist();
    }
    workspace_.focus_window(id);
    grab_ = {};
    grab_.mode = GrabMode::Resize;
    grab_.window_id = id;
    grab_.resize_edges = mask;
    grab_.start_pointer = QPointF(cursor_x_, cursor_y_);
    grab_.start_geometry = w->target_geometry;
    resize_configure_clock_.restart();
    applyCursorShape(cursorShapeForEdges(mask));
    sendToplevelConfigure(id, true);
    window_model_->syncGeometryFrames();
}

void CompositorServer::toggleMaximize(quint64 id) {
    noteUserActivity();
    workspace_.toggle_maximize(id);
    sendToplevelConfigure(id);
    ensureFrameTimerRunning();
    window_model_->syncGeometryFrames();
    writeWindowStateFile();
    scheduleBackdropRefresh(id);
    publishSnapAssist();
}

void CompositorServer::minimizeWindow(quint64 id) {
    noteUserActivity();
    if (grab_.window_id == id) {
        grab_ = {};
        clearSnapPreview();
    }
    pollDockTargets();
    captureWindowPreviewNow(id);
    workspace_.set_minimized(id, true);
    ensureFrameTimerRunning();
    window_model_->syncGeometryFrames();
    writeWindowStateFile();
    scheduleBackdropRefresh(id);
    publishSnapAssist();
}

void CompositorServer::snapWindowLeft(quint64 id) {
    noteUserActivity();
    workspace_.begin_snap_assist(id, SnapLayoutPreset::HalvesLeft);
    sendToplevelConfigure(id);
    if (!frame_timer_.isActive()) { frame_clock_.restart(); frame_timer_.start(); }
    window_model_->syncGeometryFrames();
    writeWindowStateFile();
    scheduleBackdropRefresh(id);
    publishSnapAssist();
}

void CompositorServer::snapWindowRight(quint64 id) {
    noteUserActivity();
    workspace_.begin_snap_assist(id, SnapLayoutPreset::HalvesRight);
    sendToplevelConfigure(id);
    if (!frame_timer_.isActive()) { frame_clock_.restart(); frame_timer_.start(); }
    window_model_->syncGeometryFrames();
    writeWindowStateFile();
    scheduleBackdropRefresh(id);
    publishSnapAssist();
}

void CompositorServer::applySnapLayout(quint64 id, int preset) {
    noteUserActivity();
    if (preset < static_cast<int>(SnapLayoutPreset::HalvesLeft) ||
        preset > static_cast<int>(SnapLayoutPreset::Quarters)) {
        return;
    }
    if (!workspace_.find_window(id)) return;
    workspace_.begin_snap_assist(id, static_cast<SnapLayoutPreset>(preset));
    sendToplevelConfigure(id);
    ensureFrameTimerRunning();
    window_model_->syncGeometryFrames();
    writeWindowStateFile();
    scheduleBackdropRefresh(id);
    publishSnapAssist();
}

void CompositorServer::pickSnapAssistWindow(quint64 id) {
    noteUserActivity();
    if (!workspace_.snap_assist_pick(id)) return;
    sendToplevelConfigure(id);
    syncKeyboardFocus();
    ensureFrameTimerRunning();
    window_model_->syncGeometryFrames();
    writeWindowStateFile();
    scheduleBackdropRefresh(id);
    publishSnapAssist();
}

void CompositorServer::cancelSnapAssist() {
    if (!workspace_.snap_assist_active()) return;
    workspace_.cancel_snap_assist();
    publishSnapAssist();
}

void CompositorServer::toggleOverview() {
    noteUserActivity();
    workspace_.toggle_overview();
    if (!frame_timer_.isActive()) { frame_clock_.restart(); frame_timer_.start(); }
    window_model_->syncGeometryFrames();
    emit stateChanged();
    publishSnapAssist();
}

void CompositorServer::switchDesktop(int index) {
    noteUserActivity();
    workspace_.switch_desktop(index);
    if (!frame_timer_.isActive()) { frame_clock_.restart(); frame_timer_.start(); }
    window_model_->syncGeometryFrames();
    emit stateChanged();
    publishSnapAssist();
}

void CompositorServer::handleShortcutKey(quint32 modifiers, quint32 keysym) {
    noteUserActivity();
    if ((modifiers & ModSuper) && keysym == XKB_KEY_l && !session_locked_) {
        request_lock();
        return;
    }
    const ShortcutAction act =
        input_router_.match_key(modifiers, keysym, session_locked_);
    executeShortcutAction(act);
}

void CompositorServer::dispatchTrackpadSwipe(int fingers, double dx, double dy) {
    noteUserActivity();
    const ShortcutAction act =
        input_router_.recognize_trackpad_swipe(fingers, dx, dy, session_locked_);
    executeShortcutAction(act);
}

void CompositorServer::dispatchTrackpadPinch(int fingers, double scale) {
    noteUserActivity();
    const ShortcutAction act =
        input_router_.recognize_trackpad_pinch(fingers, scale, session_locked_);
    executeShortcutAction(act);
}

void CompositorServer::forwardClientPinch(int phase, int fingers,
                                          double dx, double dy,
                                          double scale, double rotation,
                                          bool cancelled) {
    noteUserActivity();
    if (session_locked_ || workspace_.overview_active() || fingers != 2) return;
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    if (!wayland_compositor_) return;
    auto* seat = wayland_compositor_->defaultSeat();
    if (!seat) return;

    const QPointF pos = desktopPoint(QPointF(cursor_x_, cursor_y_));
    std::uint64_t wid =
        hitTestWindowAt(static_cast<int>(std::lround(pos.x())),
                        static_cast<int>(std::lround(pos.y())));
    if (wid == 0) wid = workspace_.focused_window_id();
    QWaylandSurface* target_surf = nullptr;
    if (auto* top = toplevel_map_.value(wid, nullptr)) {
        if (auto* xdg = top->xdgSurface()) target_surf = xdg->surface();
    }
    if (!target_surf) return;

    // Ensure the target surface has pointer focus (and a valid focusResource
    // via sendMouseMoveEvent) so browsers/editors receive pinch or Ctrl+wheel.
    if (auto* view = target_surf->primaryView()) {
        if (!seat->mouseFocus() || !seat->mouseFocus()->surface() ||
            seat->mouseFocus()->surface()->client() != target_surf->client()) {
            const auto* w = workspace_.find_window(wid);
            const QPointF local = w ? QPointF(pos.x() - w->target_geometry.x,
                                              pos.y() - w->target_geometry.y)
                                    : QPointF(0, 0);
            seat->sendMouseMoveEvent(view, local, pos);
        }
    }

#ifdef FINN_HAVE_POINTER_GESTURES
    if (pointer_gestures_ && live_resource(target_surf) &&
        pointer_gestures_->hasPinchListener(live_resource(target_surf))) {
        const std::uint32_t now_ms = wayland_compositor_->currentTimeMsecs();
        if (phase == 0) {
            pointer_gestures_->sendPinchBegin(
                live_resource(target_surf), wayland_compositor_->nextSerial(),
                now_ms, static_cast<std::uint32_t>(fingers));
        } else if (phase == 1) {
            pointer_gestures_->sendPinchUpdate(
                live_resource(target_surf), now_ms, dx, dy, scale, rotation);
        } else {
            pointer_gestures_->sendPinchEnd(
                live_resource(target_surf), wayland_compositor_->nextSerial(),
                now_ms, cancelled);
        }
        return;
    }
#else
    Q_UNUSED(dx);
    Q_UNUSED(dy);
    Q_UNUSED(rotation);
    Q_UNUSED(cancelled);
#endif

    // Fallback for clients that do not bind zwp_pointer_gestures_v1: convert
    // cumulative log-scale changes into Ctrl+wheel zoom detents.
    if (phase == 0) {
        pinch_zoom_accum_ = 0.0;
        pinch_last_scale_ = 1.0;
    } else if (phase == 1 && scale > 0.01 && pinch_last_scale_ > 0.01) {
        pinch_zoom_accum_ += std::log(scale / pinch_last_scale_);
        pinch_last_scale_ = scale;
        constexpr double kStep = 0.08;
        const int detents = static_cast<int>(pinch_zoom_accum_ / kStep);
        if (detents != 0) {
            pinch_zoom_accum_ -= detents * kStep;
            // Linux evdev KEY_LEFTCTRL = 29; Wayland keycodes are evdev codes.
            constexpr uint kEvdevLeftCtrl = 29;
            seat->sendKeyPressEvent(kEvdevLeftCtrl);
            seat->sendMouseWheelEvent(Qt::Vertical, detents * 120);
            seat->sendKeyReleaseEvent(kEvdevLeftCtrl);
        }
    } else if (phase == 2) {
        pinch_zoom_accum_ = 0.0;
        pinch_last_scale_ = 1.0;
    }
#else
    Q_UNUSED(phase);
    Q_UNUSED(dx);
    Q_UNUSED(dy);
    Q_UNUSED(scale);
    Q_UNUSED(rotation);
    Q_UNUSED(cancelled);
#endif
}

void CompositorServer::writeShellActionFile(const QString& action) {
    const QString path =
        QString::fromLatin1(finn::kCompositorStateDir) + QStringLiteral("/shell-action");
    QFile f(path);
    if (f.open(QIODevice::WriteOnly | QIODevice::Truncate | QIODevice::Text)) {
        f.write((action + QLatin1Char('\n')).toUtf8());
        f.close();
    }
}

void CompositorServer::executeShortcutAction(ShortcutAction act) {
    switch (act) {
        case ShortcutAction::RequestLock:
            request_lock();
            break;
        case ShortcutAction::ToggleOverview:
            toggleOverview();
            break;
        case ShortcutAction::CycleFocusForward:
            workspace_.cycle_focus(true);
            syncKeyboardFocus();
            window_model_->syncGeometryFrames();
            writeWindowStateFile();
            scheduleBackdropRefresh();
            break;
        case ShortcutAction::CycleFocusBackward:
            workspace_.cycle_focus(false);
            syncKeyboardFocus();
            window_model_->syncGeometryFrames();
            writeWindowStateFile();
            scheduleBackdropRefresh();
            break;
        case ShortcutAction::SnapLeft:
            snapWindowLeft(workspace_.focused_window_id());
            break;
        case ShortcutAction::SnapRight:
            snapWindowRight(workspace_.focused_window_id());
            break;
        case ShortcutAction::ToggleMaximize:
            toggleMaximize(workspace_.focused_window_id());
            break;
        case ShortcutAction::ToggleShowDesktop:
            workspace_.toggle_show_desktop();
            if (!frame_timer_.isActive()) { frame_clock_.restart(); frame_timer_.start(); }
            window_model_->syncGeometryFrames();
            writeWindowStateFile();
            scheduleBackdropRefresh();
            break;
        case ShortcutAction::CloseFocused:
            if (workspace_.focused_window_id() != 0) {
                closeWindow(workspace_.focused_window_id());
            }
            break;
        case ShortcutAction::SwitchDesktopPrev:
            workspace_.switch_desktop_relative(-1);
            window_model_->syncGeometryFrames();
            writeWindowStateFile();
            scheduleBackdropRefresh();
            emit stateChanged();
            break;
        case ShortcutAction::SwitchDesktopNext:
            workspace_.switch_desktop_relative(1);
            window_model_->syncGeometryFrames();
            writeWindowStateFile();
            scheduleBackdropRefresh();
            emit stateChanged();
            break;
        case ShortcutAction::ToggleLauncher:
            writeShellActionFile(QStringLiteral("home"));
            emit shellActionRequested(QStringLiteral("home"));
            break;
        case ShortcutAction::ToggleSearch:
            writeShellActionFile(QStringLiteral("search"));
            emit shellActionRequested(QStringLiteral("search"));
            break;
        default:
            break;
    }
    publishSnapAssist();
}

double CompositorServer::screenZoom() const {
    return kScreenZoomLevels[static_cast<std::size_t>(screen_zoom_level_)];
}

double CompositorServer::screenZoomX() const {
    return output_window_ ? screen_zoom_offset(output_window_->width(), cursor_x_, screenZoom()) : 0.0;
}

double CompositorServer::screenZoomY() const {
    return output_window_ ? screen_zoom_offset(output_window_->height(), cursor_y_, screenZoom()) : 0.0;
}

QPointF CompositorServer::desktopPoint(const QPointF& position) const {
    return {screen_zoom_scene_coordinate(position.x(), screenZoomX(), screenZoom()),
            screen_zoom_scene_coordinate(position.y(), screenZoomY(), screenZoom())};
}

bool CompositorServer::handleScreenZoomKey(QEvent* event) {
    if (event->type() != QEvent::ShortcutOverride &&
        event->type() != QEvent::KeyPress && event->type() != QEvent::KeyRelease) return false;

    auto* key = static_cast<QKeyEvent*>(event);
    if (event->type() == QEvent::KeyRelease) {
        return !key->isAutoRepeat() ? screen_zoom_keys_.remove(key->key())
                                    : screen_zoom_keys_.contains(key->key());
    }

    const auto modifiers = key->modifiers() & ~Qt::KeypadModifier;
    const auto chord = Qt::ControlModifier | Qt::AltModifier;
    if (!screen_zoom_enabled_ ||
        (modifiers != chord && !(key->key() == Qt::Key_Plus && modifiers == (chord | Qt::ShiftModifier))))
        return false;

    const int last = static_cast<int>(kScreenZoomLevels.size()) - 1;
    int next = screen_zoom_level_;
    switch (key->key()) {
        case Qt::Key_Equal:
        case Qt::Key_Plus: next = std::min(last, next + 1); break;
        case Qt::Key_Minus: next = std::max(0, next - 1); break;
        case Qt::Key_0: next = 0; break;
        default: return false;
    }
    key->accept();
    if (event->type() == QEvent::KeyPress) {
        screen_zoom_keys_.insert(key->key());
        noteUserActivity();
        if (screen_zoom_level_ != next) {
            screen_zoom_level_ = next;
            emit screenZoomChanged();
        }
    }
    return true;
}

bool CompositorServer::handleSystemKey(QEvent* event) {
    if (event->type() != QEvent::KeyPress && event->type() != QEvent::KeyRelease) return false;
    auto* key = static_cast<QKeyEvent*>(event);
    const int code = key->key();
    if (event->type() == QEvent::KeyRelease) {
        return key->isAutoRepeat() ? system_keys_.contains(code)
                                   : system_keys_.remove(code);
    }
    // The seat forwards keys directly to the focused application. Handle
    // screen lock here as well, including with a non-shell surface focused.
    if (code == Qt::Key_L || code == Qt::Key_Q) {
        if (key->isAutoRepeat()) return system_keys_.contains(code);
        const auto mods = key->modifiers();
        std::uint32_t bits = ModNone;
        if (mods & Qt::MetaModifier) bits |= ModSuper;
        if (mods & Qt::AltModifier) bits |= ModAlt;
        if (mods & Qt::ControlModifier) bits |= ModCtrl;
        if (mods & Qt::ShiftModifier) bits |= ModShift;
        const auto sym = code == Qt::Key_L ? keys::kKey_l : keys::kKey_q;
        if (input_router_.match_key(bits, sym, session_locked_) != ShortcutAction::RequestLock ||
            !QFileInfo::exists(QString::fromLatin1(finn::kLoginMarkerPath))) return false;
        system_keys_.insert(code);
        key->accept();
        request_lock();
        return true;
    }
    // Modern Apple keyboards have display brightness keys but no dedicated
    // keyboard brightness keys. Keep unmodified brightness for the display.
    if (key->modifiers() == Qt::NoModifier &&
        (code == Qt::Key_MonBrightnessDown || code == Qt::Key_MonBrightnessUp)) {
        const auto panel = finn::sys::read_backlight();
        if (panel.device != "apple-panel-bl") return false;
        const int target = panel.percent + (code == Qt::Key_MonBrightnessUp ? 5 : -5);
        if (!finn::sys::write_backlight_percent(target)) return false;
        system_keys_.insert(code);
        key->accept();
        noteUserActivity();
        return true;
    }
    const bool shifted = key->modifiers() == Qt::ShiftModifier;
    const bool up = code == Qt::Key_KeyboardBrightnessUp || (shifted && code == Qt::Key_MonBrightnessUp);
    const bool down = code == Qt::Key_KeyboardBrightnessDown || (shifted && code == Qt::Key_MonBrightnessDown);
    const bool toggle = code == Qt::Key_KeyboardLightOnOff;
    if (!up && !down && !toggle) return false;
    if (toggle && key->isAutoRepeat()) return system_keys_.contains(code);

    const auto light = finn::sys::read_keyboard_light();
    if (!light.available) return false;
    int target = light.percent + (up ? 10 : -10);
    if (toggle) {
        if (light.brightness > 0) last_keyboard_light_ = std::max(light.percent, 1);
        target = light.brightness > 0 ? 0 : last_keyboard_light_;
    }
    if (!finn::sys::write_keyboard_light(target)) return false;
    noteUserActivity();
    system_keys_.insert(code);
    key->accept();
    return true;
}

bool CompositorServer::eventFilter(QObject* watched, QEvent* event) {
    if (watched == output_window_ && event) {
        if (handleSystemKey(event) || handleScreenZoomKey(event)) return true;
        if (event->type() == QEvent::KeyPress && workspace_.snap_assist_active()) {
            auto* ke = static_cast<QKeyEvent*>(event);
            if (ke->key() == Qt::Key_Escape && !ke->isAutoRepeat()) {
                cancelSnapAssist();
                return true;
            }
        }
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
        // Forward keyboard events directly at seat level rather than relying
        // on Qt Quick activeFocusItem: clients that render in a child
        // wl_subsurface (such as Firefox) otherwise have activeFocus on the
        // subsurface item while wl_keyboard focus is on the parent toplevel,
        // causing WaylandQuickItem::keyPressEvent to drop every keystroke.
        if (event->type() == QEvent::KeyPress || event->type() == QEvent::KeyRelease) {
            noteUserActivity();
            if (wayland_compositor_) {
                if (auto* seat = wayland_compositor_->defaultSeat()) {
                    if (session_locked_ || !seat->keyboardFocus()) {
                        syncKeyboardFocus();
                    }
                    if (session_locked_ && !seat->keyboardFocus()) return true;
                    if (seat->keyboardFocus()) {
                        auto* ke = static_cast<QKeyEvent*>(event);
                        seat->sendFullKeyEvent(ke);
#ifdef FINN_HAVE_WAYLAND_SERVER
                        // Mirror key/modifier events to any sibling wl_keyboard
                        // resources for clients that bind wl_seat multiple times
                        // (Qt6 QWaylandKeyboard only delivers to one resource).
                        if (wl_resource* surf_res = live_resource(seat->keyboardFocus())) {
                            wl_client* client = wl_resource_get_client(surf_res);
                            std::vector<wl_resource*> kbds;
                            if (client) {
                                wl_client_for_each_resource(
                                    client,
                                    [](wl_resource* res, void* data) -> wl_iterator_result {
                                        const char* cls = wl_resource_get_class(res);
                                        if (cls && std::strcmp(cls, "wl_keyboard") == 0) {
                                            static_cast<std::vector<wl_resource*>*>(data)->push_back(res);
                                        }
                                        return WL_ITERATOR_CONTINUE;
                                    },
                                    &kbds);
                            }
                            if (kbds.size() > 1) {
                                std::sort(kbds.begin(), kbds.end(), [](wl_resource* a, wl_resource* b) {
                                    return wl_resource_get_id(a) < wl_resource_get_id(b);
                                });
                                kbds.pop_back();  // already sent by QWaylandKeyboard
                                const std::uint32_t raw_sc = ke->nativeScanCode();
                                // Qt's nativeScanCode() carries the +8 XKB offset on Linux
                                // (matching QWaylandKeyboardPrivate::toWaylandKey).
                                const std::uint32_t evdev_key =
                                    (raw_sc >= 8) ? (raw_sc - 8) : raw_sc;
                                const std::uint32_t state =
                                    (event->type() == QEvent::KeyPress)
                                        ? WL_KEYBOARD_KEY_STATE_PRESSED
                                        : WL_KEYBOARD_KEY_STATE_RELEASED;
                                const std::uint32_t serial = wayland_compositor_->nextSerial();
                                const std::uint32_t time_ms = wayland_compositor_->currentTimeMsecs();
                                const Qt::KeyboardModifiers qmods = ke->modifiers();
                                std::uint32_t depressed = 0;
                                if (qmods & Qt::ShiftModifier) depressed |= (1u << 0);
                                if (qmods & Qt::ControlModifier) depressed |= (1u << 2);
                                if (qmods & Qt::AltModifier) depressed |= (1u << 3);
                                if (qmods & Qt::MetaModifier) depressed |= (1u << 6);
                                for (wl_resource* kbd : kbds) {
                                    if (!ke->isAutoRepeat()) {
                                        wl_keyboard_send_key(kbd, serial, time_ms, evdev_key, state);
                                    }
                                    wl_keyboard_send_modifiers(kbd, serial, depressed, 0, locked_modifiers_, 0);
                                }
                            }
                        }
#endif
                        return true;
                    }
                }
            }
        }
        // Forward wheel / two-finger scroll directly at seat level using our
        // input-region-aware hit test. The fullscreen finn-shell overlay sits
        // above all app windows (z=5000), so QML wheel delivery always lands
        // on the shell's WaylandQuickItem and gets dropped outside panels.
        if (event->type() == QEvent::Wheel) {
            noteUserActivity();
            auto* we = static_cast<QWheelEvent*>(event);
            const QPointF pos = desktopPoint(we->position());
            const int ix = static_cast<int>(std::lround(pos.x()));
            const int iy = static_cast<int>(std::lround(pos.y()));
            const std::uint64_t hit_wid = hitTestWindowAt(ix, iy);
            if (hit_wid != 0 && wayland_compositor_) {
                if (auto* seat = wayland_compositor_->defaultSeat()) {
                    if (auto* top = toplevel_map_.value(hit_wid, nullptr)) {
                        if (auto* xdg = top->xdgSurface()) {
                            if (auto* surf = xdg->surface()) {
                                if (auto* view = surf->primaryView()) {
                                    if (!seat->mouseFocus() || !seat->mouseFocus()->surface() ||
                                        seat->mouseFocus()->surface()->client() != surf->client()) {
                                        const auto* w = workspace_.find_window(hit_wid);
                                        const int top_bar = w ? w->content_inset(ui_scale_) : 0;
                                        const QPointF local =
                                            w ? surface_point(xdg, w->target_geometry, top_bar, pos)
                                              : QPointF(0, 0);
                                        seat->sendMouseMoveEvent(view, local, pos);
                                    }
                                }
                                int dy = we->angleDelta().y();
                                int dx = we->angleDelta().x();
                                if (dy == 0 && dx == 0) {
                                    dy = we->pixelDelta().y() * 8;
                                    dx = we->pixelDelta().x() * 8;
                                }
                                // Our libinput events already include speed and direction.
                                using finn::input::ScrollSource;
                                auto source = ScrollSource::Wheel;
                                if (we->source() == Qt::MouseEventSynthesizedByApplication)
                                    source = ScrollSource::Tuned;
                                else if (we->device()->type() == QInputDevice::DeviceType::TouchPad)
                                    source = ScrollSource::Touchpad;
                                else if (finn::input::qemu_pointer(we->device()->name().toStdString()))
                                    source = ScrollSource::VirtualPointer;
                                const auto forward = [&](int angle) {
                                    return finn::input::forwarded_angle(
                                        angle, source, scroll_speed_, finger_speed_,
                                        natural_scroll_, we->inverted());
                                };
                                dy = forward(dy);
                                dx = forward(dx);
                                if (dy != 0) seat->sendMouseWheelEvent(Qt::Vertical, dy);
                                if (dx != 0) seat->sendMouseWheelEvent(Qt::Horizontal, dx);
                                we->accept();
                                return true;
                            }
                        }
                    }
                }
            }
        }
#endif
        if (event->type() == QEvent::Resize && screen_zoom_level_ != 0) emit screenZoomChanged();
        if (event->type() == QEvent::MouseMove ||
            event->type() == QEvent::MouseButtonPress ||
            event->type() == QEvent::MouseButtonRelease) {
            auto* me = static_cast<QMouseEvent*>(event);
            const QPointF pointer = me->position();
            if (std::abs(pointer.x() - cursor_x_) > 0.01 || std::abs(pointer.y() - cursor_y_) > 0.01) {
                cursor_x_ = pointer.x();
                cursor_y_ = pointer.y();
                emit cursorPositionChanged();
                // Request presentation immediately, even when workspace animations are idle.
                if (output_window_) output_window_->requestUpdate();
                if (screen_zoom_level_ != 0) emit screenZoomChanged();
            }
            const QPointF pos = desktopPoint(pointer);
            if (!cursor_visible_) {
                cursor_visible_ = true;
                emit cursorChanged();
            }
            noteUserActivity();

            // Active compositor interactive move / resize grab
            if (grab_.mode != GrabMode::None) {
                if (event->type() == QEvent::MouseMove) {
                    const double dx = pos.x() - grab_.start_pointer.x();
                    const double dy = pos.y() - grab_.start_pointer.y();
                    if (grab_.mode == GrabMode::Move) {
                        if (grab_.pending_unmaximize) {
                            if (std::hypot(dx, dy) >= 6.0) {
                                if (const auto* w = workspace_.find_window(grab_.window_id)) {
                                    const int rw = w->saved_geometry.width > 0 ? w->saved_geometry.width : 800;
                                    const int new_x = static_cast<int>(std::lround(pos.x() - rw * grab_.anchor_ratio_x));
                                    const int new_y = std::max(0, static_cast<int>(std::lround(pos.y() - grab_.anchor_offset_y)));
                                    workspace_.restore_for_drag(grab_.window_id, new_x, new_y);
                                    sendToplevelConfigure(grab_.window_id);
                                    ensureFrameTimerRunning();
                                    grab_.pending_unmaximize = false;
                                    grab_.moved = true;
                                    grab_.start_pointer = pos;
                                    grab_.start_geometry = workspace_.find_window(grab_.window_id)->target_geometry;
                                    window_model_->syncGeometryFrames();
                                    writeWindowStateFile();
                                    scheduleBackdropRefresh(grab_.window_id);
                                }
                            }
                            return true;
                        }
                        if (std::hypot(dx, dy) >= 1.0) grab_.moved = true;
                        const int nx = grab_.start_geometry.x + static_cast<int>(std::lround(dx));
                        const int ny = std::max(0, grab_.start_geometry.y + static_cast<int>(std::lround(dy)));
                        workspace_.move_window(grab_.window_id, nx, ny, false);
                        // Edge/corner snap preview: the zone (and therefore
                        // the ghost rectangle) only changes a few times per
                        // drag, so this costs one zone test per motion
                        // event and one repaint per zone change.
                        if (!session_locked_ && !workspace_.overview_active()) {
                            const RectI ua = workspace_.primary_output().usable_area;
                            updateSnapPreview(
                                snap_zone_at(ua, static_cast<int>(std::lround(pos.x())),
                                             static_cast<int>(std::lround(pos.y()))),
                                grab_.window_id);
                        }
                        window_model_->syncGeometryFrames();
                        if (!window_state_flush_timer_.isActive()) {
                            window_state_flush_timer_.start();
                        }
                        if (dirty_thumbs_.isEmpty()) {
                            ++backdrop_version_;
                            emit backdropChanged();
                        } else {
                            scheduleBackdropRefresh();
                        }
                        return true;
                    } else if (grab_.mode == GrabMode::Resize) {
                        grab_.moved = true;
                        const auto* rw_node = workspace_.find_window(grab_.window_id);
                        const int min_w = rw_node ? rw_node->min_width : 380;
                        const int min_h = rw_node ? rw_node->min_height : 280;
                        int nx = grab_.start_geometry.x;
                        int ny = grab_.start_geometry.y;
                        int nw = grab_.start_geometry.width;
                        int nh = grab_.start_geometry.height;
                        const int idx = static_cast<int>(std::lround(dx));
                        const int idy = static_cast<int>(std::lround(dy));
                        const bool has_h_edge = (grab_.resize_edges & (ResizeEdgeLeft | ResizeEdgeRight)) != 0;
                        const bool has_v_edge = (grab_.resize_edges & (ResizeEdgeTop | ResizeEdgeBottom)) != 0;
                        int raw_nw = nw;
                        int raw_nh = nh;
                        if (grab_.resize_edges & ResizeEdgeLeft) {
                            raw_nw = grab_.start_geometry.width - idx;
                            nw = std::max(min_w, raw_nw);
                            nx = grab_.start_geometry.x + (grab_.start_geometry.width - nw);
                        } else if (grab_.resize_edges & ResizeEdgeRight) {
                            raw_nw = grab_.start_geometry.width + idx;
                            nw = std::max(min_w, raw_nw);
                        }
                        if (grab_.resize_edges & ResizeEdgeTop) {
                            raw_nh = grab_.start_geometry.height - idy;
                            const int clamped_nh = std::max(min_h, raw_nh);
                            int cand_ny = grab_.start_geometry.y + (grab_.start_geometry.height - clamped_nh);
                            if (cand_ny < 0) {
                                nh = std::max(min_h, grab_.start_geometry.y + grab_.start_geometry.height);
                                ny = 0;
                            } else {
                                nh = clamped_nh;
                                ny = cand_ny;
                            }
                        } else if (grab_.resize_edges & ResizeEdgeBottom) {
                            raw_nh = grab_.start_geometry.height + idy;
                            nh = std::max(min_h, raw_nh);
                        }

                        // Morph pointer to indicate when a resize limit is reached:
                        // - Forbidden when all active resize axes hit minimum size
                        // - Remaining free axis arrow when one axis of a corner hits minimum
                        const bool hit_min_w = has_h_edge && (raw_nw < min_w);
                        const bool hit_min_h = has_v_edge && (raw_nh < min_h);
                        PointerShape resize_cursor = cursorShapeForEdges(grab_.resize_edges);
                        if ((has_h_edge && !has_v_edge && hit_min_w) ||
                            (has_v_edge && !has_h_edge && hit_min_h) ||
                            (has_h_edge && has_v_edge && hit_min_w && hit_min_h)) {
                            resize_cursor = PointerShape::Forbidden;
                        } else if (has_h_edge && has_v_edge && hit_min_w) {
                            resize_cursor = PointerShape::ResizeNS;
                        } else if (has_h_edge && has_v_edge && hit_min_h) {
                            resize_cursor = PointerShape::ResizeEW;
                        }
                        if (pointer_morph_.target_shape() != resize_cursor) {
                            applyCursorShape(resize_cursor);
                        }

                        workspace_.resize_window_rect(grab_.window_id, nx, ny, nw, nh, false);
                        window_model_->syncGeometryFrames();
                        if (!resize_configure_clock_.isValid() || resize_configure_clock_.elapsed() >= 16) {
                            resize_configure_clock_.restart();
                            sendToplevelConfigure(grab_.window_id, true);
                        }
                        if (!window_state_flush_timer_.isActive()) {
                            window_state_flush_timer_.start();
                        }
                        ++backdrop_version_;
                        emit backdropChanged();
                        return true;
                    }
                } else if (event->type() == QEvent::MouseButtonRelease) {
                    const GrabMode finished_mode = grab_.mode;
                    const std::uint64_t finished_wid = grab_.window_id;
                    // A client-initiated grab began with a press delivered
                    // by QWaylandQuickItem. It needs the matching release,
                    // even when the compositor consumed every motion.
                    const bool consume_release = !grab_.client_requested;
                    const bool did_move = grab_.moved;
                    const SnapZone release_zone =
                        (finished_mode == GrabMode::Move && did_move) ? snap_preview_zone_
                                                                      : SnapZone::None;
                    const double release_dx = pos.x() - grab_.start_pointer.x();
                    const double release_dy = pos.y() - grab_.start_pointer.y();
                    grab_ = {};
                    if (finished_mode == GrabMode::Resize) {
                        sendToplevelConfigure(finished_wid, false);
                    }
                    clearSnapPreview();
                    // Dropping on a previewed zone snaps (and, for halves
                    // and corners, opens the split picker for the rest).
                    // The travel guard keeps a plain titlebar click that
                    // happens to rest on an edge from snapping.
                    if (release_zone != SnapZone::None &&
                        std::hypot(release_dx, release_dy) >= 4.0) {
                        applySnapZone(finished_wid, release_zone);
                        updateResizeHoverCursor(pos.x(), pos.y());
                        return consume_release;
                    }
                    if (did_move) {
                        writeWindowStateFile();
                        scheduleBackdropRefresh(finished_wid);
                    }
                    updateResizeHoverCursor(pos.x(), pos.y());
                    if (finished_mode == GrabMode::Resize || did_move) {
                        return consume_release;
                    }
                }
            }

            if (event->type() == QEvent::MouseMove) {
                updateResizeHoverCursor(pos.x(), pos.y());
            }

            // Interacting with a window puts it above every other window. The
            // Wayland client surface consumes the press before the QML
            // hit-target behind it runs, so the raise is decided here, on the
            // output window, from the committed window geometry.
            if (event->type() == QEvent::MouseButtonPress &&
                (me->button() == Qt::LeftButton || me->button() == Qt::RightButton) &&
                !session_locked_ && !workspace_.overview_active() && !workspace_.snap_assist_active()) {
                const int ix = static_cast<int>(std::lround(pos.x()));
                const int iy = static_cast<int>(std::lround(pos.y()));
                // Check edge/corner resize border first (including the 2px
                // outer halo where updateResizeHoverCursor already shows a
                // resize arrow) for both SSD and CSD windows.
                if (me->button() == Qt::LeftButton) {
                    std::uint64_t border_wid = 0;
                    std::uint8_t border_edges = ResizeEdgeNone;
                    int best_bz = std::numeric_limits<int>::min();
                    const auto& wins = workspace_.windows();
                    const int cur_desktop = workspace_.current_desktop();
                    for (std::size_t i = 0; i < wins.size(); ++i) {
                        const auto& w = wins[i];
                        if (!w.mapped || w.minimized || w.fullscreen) continue;
                        if (w.desktop_index >= 0 && w.desktop_index != cur_desktop) continue;
                        const RectI& g = w.target_geometry;
                        if (ix < g.x - 2 || ix >= g.x + g.width + 2 ||
                            iy < g.y - 2 || iy >= g.y + g.height + 2) {
                            continue;
                        }
                        const int z = w.z_index(static_cast<int>(i) + (w.focused ? 500 : 0));
                        if (z > best_bz) {
                            best_bz = z;
                            border_wid = w.id;
                            if (w.maximized) {
                                border_edges = ResizeEdgeNone;
                            } else {
                                const int edge_px = w.server_decorated ? 12 : 6;
                                const int corner_px = w.server_decorated ? 20 : 12;
                                border_edges = hit_test_window_edges(g, ix, iy, edge_px, corner_px);
                            }
                        }
                    }
                    if (border_wid != 0 && border_edges != ResizeEdgeNone) {
                        if (border_wid != workspace_.focused_window_id()) {
                            workspace_.focus_window(border_wid);
                            window_model_->syncGeometryFrames();
                            writeWindowStateFile();
                            scheduleBackdropRefresh();
                        }
                        syncKeyboardFocus();
                        startWindowResize(border_wid, border_edges);
                        return true;
                    }
                }
                const std::uint64_t hit_wid = hitTestWindowAt(ix, iy);
                if (hit_wid != 0) {
                    if (hit_wid != workspace_.focused_window_id()) {
                        workspace_.focus_window(hit_wid);
                        window_model_->syncGeometryFrames();
                        writeWindowStateFile();
                        scheduleBackdropRefresh();
                    }
                    syncKeyboardFocus();
                } else if (me->button() == Qt::RightButton) {
                    writeShellActionFile(QStringLiteral("context-menu\t%1\t%2").arg(ix).arg(iy));
                }
            }
        } else if (event->type() == QEvent::HoverMove) {
            auto* he = static_cast<QHoverEvent*>(event);
            const QPointF pos = he->position();
            if (std::abs(pos.x() - cursor_x_) > 0.01 || std::abs(pos.y() - cursor_y_) > 0.01) {
                cursor_x_ = pos.x();
                cursor_y_ = pos.y();
                emit cursorPositionChanged();
                if (screen_zoom_level_ != 0) emit screenZoomChanged();
            }
            if (!cursor_visible_) {
                cursor_visible_ = true;
                emit cursorChanged();
            }
            const QPointF logical = desktopPoint(pos);
            updateResizeHoverCursor(logical.x(), logical.y());
        } else if (event->type() == QEvent::NativeGesture) {
            auto* ng = static_cast<QNativeGestureEvent*>(event);
            switch (ng->gestureType()) {
                case Qt::BeginNativeGesture:
                    gesture_fingers_ = ng->fingerCount() > 0 ? ng->fingerCount() : 2;
                    gesture_dx_ = 0.0;
                    gesture_dy_ = 0.0;
                    gesture_scale_ = 1.0;
                    gesture_pinch_active_ = false;
                    break;
                case Qt::PanNativeGesture:
                    gesture_dx_ += ng->delta().x();
                    gesture_dy_ += ng->delta().y();
                    break;
                case Qt::ZoomNativeGesture:
                    if (!gesture_pinch_active_ && gesture_fingers_ == 2) {
                        forwardClientPinch(0, 2, 0.0, 0.0, 1.0, 0.0, false);
                    }
                    gesture_pinch_active_ = true;
                    gesture_scale_ *= (1.0 + ng->value());
                    if (gesture_fingers_ == 2) {
                        forwardClientPinch(1, 2, 0.0, 0.0, gesture_scale_, 0.0, false);
                    }
                    break;
                case Qt::SwipeNativeGesture: {
                    const double deg = ng->value();
                    const double rad = deg * 3.14159265358979323846 / 180.0;
                    dispatchTrackpadSwipe(std::max(3, ng->fingerCount()),
                                          std::cos(rad) * 80.0,
                                          -std::sin(rad) * 80.0);
                    break;
                }
                case Qt::EndNativeGesture:
                    if (gesture_pinch_active_) {
                        if (gesture_fingers_ == 2) {
                            forwardClientPinch(2, 2, 0.0, 0.0, gesture_scale_, 0.0, false);
                        } else {
                            dispatchTrackpadPinch(gesture_fingers_, gesture_scale_);
                        }
                    } else if (std::abs(gesture_dx_) > 1.0 || std::abs(gesture_dy_) > 1.0) {
                        dispatchTrackpadSwipe(gesture_fingers_, gesture_dx_, gesture_dy_);
                    }
                    gesture_fingers_ = 0;
                    gesture_dx_ = 0.0;
                    gesture_dy_ = 0.0;
                    gesture_scale_ = 1.0;
                    gesture_pinch_active_ = false;
                    break;
                default:
                    break;
            }
        } else if (event->type() == QEvent::TouchBegin ||
                   event->type() == QEvent::TouchUpdate ||
                   event->type() == QEvent::TouchEnd) {
            auto* te = static_cast<QTouchEvent*>(event);
            const auto pts = te->points();
            // Built-in touchpads are not handled here: the udev rule
            // excludes them from the seat and finn-comp claims them
            // through a libinput path context (see startLibinputGestures),
            // which delivers proper pointer motion/buttons/scroll. The
            // touch handling below is for touchscreens only.
            if (!pts.isEmpty()) {
                QPointF center(0.0, 0.0);
                for (const auto& pt : pts) center += pt.position();
                center /= static_cast<qreal>(pts.size());
                if (event->type() == QEvent::TouchBegin || pts.size() > touch_max_fingers_) {
                    touch_start_center_ = center;
                    touch_max_fingers_ = static_cast<int>(pts.size());
                }
                if (event->type() == QEvent::TouchBegin && !session_locked_ &&
                    !workspace_.overview_active()) {
                    const QPointF logical = desktopPoint(center);
                    const std::uint64_t hit_wid =
                        hitTestWindowAt(static_cast<int>(logical.x()),
                                        static_cast<int>(logical.y()));
                    if (hit_wid != 0 && hit_wid != workspace_.focused_window_id()) {
                        workspace_.focus_window(hit_wid);
                        window_model_->syncGeometryFrames();
                        writeWindowStateFile();
                        scheduleBackdropRefresh();
                    }
                    if (hit_wid != 0) syncKeyboardFocus();
                }
                if (event->type() == QEvent::TouchEnd) {
                    if (touch_max_fingers_ >= 3) {
                        const QPointF d = center - touch_start_center_;
                        dispatchTrackpadSwipe(touch_max_fingers_, d.x(), d.y());
                    }
                    touch_max_fingers_ = 0;
                }
            }
        }
    }
    return QObject::eventFilter(watched, event);
}

void CompositorServer::startLibinputGestures() {
#ifdef FINN_HAVE_LIBINPUT
    if (libinput_ctx_) return;
    static const struct libinput_interface kIface = {
        [](const char* path, int flags, void*) -> int {
            const int fd = ::open(path, flags | O_NONBLOCK | O_CLOEXEC);
            return fd < 0 ? -errno : fd;
        },
        [](int fd, void*) {
            if (fd >= 0) ::close(fd);
        },
    };
    struct udev* udev = udev_new();
    if (!udev) return;
    struct libinput* li = libinput_udev_create_context(&kIface, nullptr, udev);
    if (!li) {
        udev_unref(udev);
        return;
    }
    if (libinput_udev_assign_seat(li, "seat0") != 0) {
        libinput_unref(li);
        udev_unref(udev);
        return;
    }
    udev_ctx_ = udev;
    libinput_ctx_ = li;
    const int fd = libinput_get_fd(li);
    if (fd >= 0) {
        libinput_notifier_ = new QSocketNotifier(fd, QSocketNotifier::Read, this);
        connect(libinput_notifier_, &QSocketNotifier::activated, this,
                &CompositorServer::handleLibinputEvents);
    }
    // Touchpads and mice are moved to seat99 by udev rule
    // (99-finn-pointer) so Qt's seat-bound libinput backend does not consume
    // them first. Claim them here by path instead; the same event processing
    // (tap config + pointer forwarding) applies, and the Settings page can
    // tune pointer speed, scroll speed and direction in one place.
    struct libinput* pli = libinput_path_create_context(&kIface, nullptr);
    if (pli) {
        libinput_path_ctx_ = pli;
        // Subscribe before enumerating so a newly attached pad cannot fall
        // between the initial scan and the first processed udev event.
        auto* monitor = udev_monitor_new_from_netlink(udev, "udev");
        if (monitor &&
            udev_monitor_filter_add_match_subsystem_devtype(monitor, "input", nullptr) >= 0 &&
            udev_monitor_enable_receiving(monitor) >= 0) {
            udev_monitor_ = monitor;
            udev_monitor_notifier_ = new QSocketNotifier(
                udev_monitor_get_fd(monitor), QSocketNotifier::Read, this);
            connect(udev_monitor_notifier_, &QSocketNotifier::activated, this, [this, monitor]() {
                while (auto* device = udev_monitor_receive_device(monitor)) {
                    udev_device_unref(device);
                }
                scanPointerDevices();
            });
        } else {
            if (monitor) udev_monitor_unref(monitor);
            qWarning("finn-comp: pointer hotplug monitoring unavailable");
        }
        scanPointerDevices();
    }
#endif
}

void CompositorServer::scanPointerDevices() {
#ifdef FINN_HAVE_LIBINPUT
    if (!libinput_path_ctx_ || !udev_ctx_) return;
    auto* li = static_cast<struct libinput*>(libinput_path_ctx_);
    auto* udev = static_cast<struct udev*>(udev_ctx_);
    // /sys/class/input/event* entries are symlinks to directories;
    // QDir::Dirs without FollowSymlinks silently drops them, which left
    // the path context empty. isDir() follows the symlink.
    const QFileInfoList entries = QDir(QStringLiteral("/sys/class/input"))
        .entryInfoList(QStringList{QStringLiteral("event*")},
                       QDir::AllEntries | QDir::NoDotAndDotDot);
    for (const QFileInfo& info : entries) {
        if (!info.isDir()) continue;
        struct udev_device* dev =
            udev_device_new_from_syspath(udev, info.filePath().toUtf8().constData());
        if (!dev) continue;
        // Input tags may be recorded on the parent input device rather than
        // the event node, so walk the parent chain.
        // udev_device_get_parent() returns a borrowed reference owned by
        // the child — it must NOT be unreffed (doing so corrupts libudev's
        // chain and crashes in get_property_value on the next hop).
        bool is_pad = false;
        bool is_mouse = false;
        bool is_stick = false;
        bool is_touchscreen = false;
        bool is_tablet = false;
        bool on_pointer_seat = false;
        for (struct udev_device* probe = dev; probe;
             probe = udev_device_get_parent(probe)) {
            const auto has = [probe](const char* key) {
                const char* value = udev_device_get_property_value(probe, key);
                return value && std::strcmp(value, "1") == 0;
            };
            is_pad = is_pad || has("ID_INPUT_TOUCHPAD");
            is_mouse = is_mouse || has("ID_INPUT_MOUSE");
            is_stick = is_stick || has("ID_INPUT_POINTINGSTICK");
            is_touchscreen = is_touchscreen || has("ID_INPUT_TOUCHSCREEN");
            is_tablet = is_tablet || has("ID_INPUT_TABLET");
            const char* seat = udev_device_get_property_value(probe, "ID_SEAT");
            if (seat && std::strcmp(seat, "seat99") == 0) on_pointer_seat = true;
        }
        // Touchpads have always been ours. Mice and pointing sticks join
        // them only once the udev rule moved them off seat0; touchscreens and
        // tablets remain absolute devices handled by Qt.
        const bool claim_pointer =
            is_pad || (on_pointer_seat && (is_mouse || is_stick) &&
                       !is_touchscreen && !is_tablet);
        const char* node = udev_device_get_devnode(dev);
        const QString path = node ? QString::fromLatin1(node)
                                  : QStringLiteral("/dev/input/") + info.fileName();
        udev_device_unref(dev);
        if (!claim_pointer || libinput_path_devices_.contains(path)) continue;
        if (libinput_path_add_device(li, path.toUtf8().constData())) {
            libinput_path_devices_.insert(path);
        } else {
            qWarning("finn-comp pointer scan: failed to claim %s",
                     qPrintable(path));
        }
    }
    // Create the dispatch notifier once libinput has an epoll fd (it may
    // not exist until the first device was added above).
    if (!libinput_path_notifier_) {
        const int fd = libinput_get_fd(li);
        if (fd >= 0) {
            libinput_path_notifier_ =
                new QSocketNotifier(fd, QSocketNotifier::Read, this);
            connect(libinput_path_notifier_, &QSocketNotifier::activated, this,
                    &CompositorServer::handleLibinputEvents);
        }
    }
#endif
}

void CompositorServer::stopLibinputGestures() {
#ifdef FINN_HAVE_LIBINPUT
    if (libinput_notifier_) {
        libinput_notifier_->setEnabled(false);
        libinput_notifier_->deleteLater();
        libinput_notifier_ = nullptr;
    }
    if (libinput_path_notifier_) {
        libinput_path_notifier_->setEnabled(false);
        libinput_path_notifier_->deleteLater();
        libinput_path_notifier_ = nullptr;
    }
    if (udev_monitor_notifier_) {
        udev_monitor_notifier_->setEnabled(false);
        udev_monitor_notifier_->deleteLater();
        udev_monitor_notifier_ = nullptr;
    }
    if (udev_monitor_) {
        udev_monitor_unref(static_cast<struct udev_monitor*>(udev_monitor_));
        udev_monitor_ = nullptr;
    }
    touchpads_.clear();
    if (libinput_path_ctx_) {
        libinput_unref(static_cast<struct libinput*>(libinput_path_ctx_));
        libinput_path_ctx_ = nullptr;
        libinput_path_devices_.clear();
    }
    if (libinput_ctx_) {
        libinput_unref(static_cast<struct libinput*>(libinput_ctx_));
        libinput_ctx_ = nullptr;
    }
    if (udev_ctx_) {
        udev_unref(static_cast<struct udev*>(udev_ctx_));
        udev_ctx_ = nullptr;
    }
#endif
}

void CompositorServer::handleLibinputEvents() {
#ifdef FINN_HAVE_LIBINPUT
    auto process = [this](struct libinput* li, bool from_path) {
    if (!li) return;
    libinput_dispatch(li);
    bool path_device_removed = false;
    QPointF motion;
    while (struct libinput_event* ev = libinput_get_event(li)) {
        const enum libinput_event_type type = libinput_event_get_type(ev);
        if (type == LIBINPUT_EVENT_DEVICE_REMOVED) {
            touchpads_.remove(libinput_event_get_device(ev));
            // A replugged touchpad typically reuses the same /dev/input
            // path; forget it here so the rescan below can claim the new
            // device instance at that path.
            if (from_path) {
                if (auto* dev = libinput_event_get_device(ev)) {
                    if (const char* sn = libinput_device_get_sysname(dev)) {
                        libinput_path_devices_.remove(
                            QStringLiteral("/dev/input/") +
                            QString::fromLatin1(sn));
                        path_device_removed = true;
                    }
                }
            }
        } else if (type == LIBINPUT_EVENT_DEVICE_ADDED) {
            // Pointer devices are claimed by this libinput context, not by
            // Qt's evdev handler: the udev rule moves touchpads and mice to
            // seat99, and this path context owns them. Enable tap-to-click
            // and clickfinger for touchpads here; libinput ships with tap
            // disabled, so without this taps never become button events.
            auto* dev = libinput_event_get_device(ev);
            if (dev) {
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
                if (caps_initialized_ && libinput_device_has_capability(dev, LIBINPUT_DEVICE_CAP_KEYBOARD)) {
                    finn::sys::sync_caps_lock((locked_modifiers_ & (1u << 1)) != 0);
                }
#endif
                // A device that still reaches the seat's libinput context is
                // already delivering events through Qt. Forwarding it again
                // would double every press/release, so remember it and skip
                // its seat events below. Path-context devices never need the
                // skip: they are ours alone.
                if (!from_path) {
                    if (struct udev_device* udev_dev =
                            libinput_device_get_udev_device(dev)) {
                        const char* mouse_prop = udev_device_get_property_value(
                            udev_dev, "ID_INPUT_MOUSE");
                        const char* pad_prop = udev_device_get_property_value(
                            udev_dev, "ID_INPUT_TOUCHPAD");
                        const bool is_mouse =
                            mouse_prop && std::strcmp(mouse_prop, "1") == 0;
                        const bool is_pad =
                            pad_prop && std::strcmp(pad_prop, "1") == 0;
                        if (is_mouse && !is_pad) {
                            if (const char* sn = libinput_device_get_sysname(dev)) {
                                libinput_qt_claimed_.insert(QString::fromLatin1(sn));
                            }
                        }
                    }
                }
                // Tap/click config calls are no-ops returning an error on
                // devices without those features, and the getters report
                // support (finger count / method mask), so this is safe
                // for every pointer device.
                if (libinput_device_config_tap_get_finger_count(dev) > 0) {
                    touchpads_.insert(dev);
                    configureTap(dev, tap_to_click_);
                    libinput_device_config_tap_set_button_map(
                        dev, LIBINPUT_CONFIG_TAP_MAP_LRM);
                }
                if (libinput_device_config_click_get_methods(dev) &
                    LIBINPUT_CONFIG_CLICK_METHOD_CLICKFINGER) {
                    libinput_device_config_click_set_method(
                        dev, LIBINPUT_CONFIG_CLICK_METHOD_CLICKFINGER);
                }
            }
        } else if (type == LIBINPUT_EVENT_POINTER_MOTION ||
                   type == LIBINPUT_EVENT_POINTER_MOTION_ABSOLUTE ||
                   type == LIBINPUT_EVENT_POINTER_BUTTON ||
                   type == LIBINPUT_EVENT_POINTER_SCROLL_WHEEL ||
                   type == LIBINPUT_EVENT_POINTER_SCROLL_FINGER ||
                   type == LIBINPUT_EVENT_POINTER_SCROLL_CONTINUOUS) {
            // Forward pointer events to the output window through the same
            // QPA entry point Qt's evdev handler uses, so the seat, the
            // compositor cursor and window interactions all see pointer
            // motion, clicks (including taps) and scrolling.
            // Seat devices Qt already claimed (recorded above) are skipped
            // so their events are never delivered twice.
            noteUserActivity();
            const char* ev_sysname = nullptr;
            if (auto* ev_dev = libinput_event_get_device(ev)) {
                ev_sysname = libinput_device_get_sysname(ev_dev);
            }
            // Path-context devices are ours alone (the udev rule keeps
            // them out of the seat), so their events always forward.
            const bool qt_claims =
                !from_path && ev_sysname &&
                libinput_qt_claimed_.contains(QString::fromLatin1(ev_sysname));
            if (output_window_ && !qt_claims) {
                auto sendMouse = [this](QEvent::Type etype, const QPointF& local,
                                        Qt::MouseButton btn) {
                    const QPointF global = output_window_->position() + local;
                    // Motion can arrive at hundreds of Hz. Qt already tracks delivered key changes.
                    const auto modifiers = etype == QEvent::MouseMove
                        ? QGuiApplication::keyboardModifiers() : QGuiApplication::queryKeyboardModifiers();
#ifdef FINN_HAVE_GUI_PRIVATE
                    // Each relative sample uses the cursor updated by the previous one.
                    QWindowSystemInterface::handleMouseEvent<QWindowSystemInterface::SynchronousDelivery>(
                        output_window_, local, global, libinput_buttons_, btn,
                        etype, modifiers);
#else
                    QMouseEvent mouse(etype, local, global, btn, libinput_buttons_, modifiers);
                    QCoreApplication::sendEvent(output_window_, &mouse);
#endif
                };
                const QPointF at(cursor_x_, cursor_y_);
                if (type == LIBINPUT_EVENT_POINTER_MOTION) {
                    auto* p = libinput_event_get_pointer_event(ev);
                    const bool pad = libinput_device_config_tap_get_finger_count(
                        libinput_event_get_device(ev)) > 0;
                    const double speed = pad ? trackpad_speed_ : pointer_speed_;
                    motion += QPointF(libinput_event_pointer_get_dx(p),
                                      libinput_event_pointer_get_dy(p)) * speed;
                    // Drain adjacent motion as one update, stopping before clicks or scrolls.
                    if (from_path && libinput_next_event_type(li) == LIBINPUT_EVENT_POINTER_MOTION) {
                        libinput_event_destroy(ev);
                        continue;
                    }
                    const double dx = motion.x(), dy = motion.y();
                    motion = {};
                    const double nx = std::clamp(
                        cursor_x_ + dx, 0.0,
                        static_cast<double>(
                            std::max(0, output_window_->width() - 1)));
                    const double ny = std::clamp(
                        cursor_y_ + dy, 0.0,
                        static_cast<double>(
                            std::max(0, output_window_->height() - 1)));
                    sendMouse(QEvent::MouseMove, QPointF(nx, ny),
                              Qt::NoButton);
                } else if (type == LIBINPUT_EVENT_POINTER_MOTION_ABSOLUTE) {
                    auto* p = libinput_event_get_pointer_event(ev);
                    const QPointF local(
                        libinput_event_pointer_get_absolute_x_transformed(
                            p, static_cast<uint32_t>(output_window_->width())),
                        libinput_event_pointer_get_absolute_y_transformed(
                            p, static_cast<uint32_t>(output_window_->height())));
                    sendMouse(QEvent::MouseMove, local, Qt::NoButton);
                } else if (type == LIBINPUT_EVENT_POINTER_BUTTON) {
                    auto* p = libinput_event_get_pointer_event(ev);
                    const Qt::MouseButton btn =
                        libinput_event_pointer_get_button(p) == BTN_RIGHT
                            ? Qt::RightButton
                            : libinput_event_pointer_get_button(p) == BTN_MIDDLE
                                  ? Qt::MiddleButton
                                  : Qt::LeftButton;
                    if (libinput_event_pointer_get_button_state(p) ==
                        LIBINPUT_BUTTON_STATE_PRESSED) {
                        libinput_buttons_ |= btn;
                        sendMouse(QEvent::MouseButtonPress, at, btn);
                    } else {
                        libinput_buttons_ &= ~btn;
                        sendMouse(QEvent::MouseButtonRelease, at, btn);
                    }
                } else {
                    auto* p = libinput_event_get_pointer_event(ev);
                    // Asking for an axis the event does not carry is a
                    // libinput client bug, so check before reading.
                    const auto angle = [this, p, type](enum libinput_pointer_axis axis,
                                                       FingerScroll& finger) {
                        if (!libinput_event_pointer_has_axis(p, axis)) return 0;
                        if (type == LIBINPUT_EVENT_POINTER_SCROLL_WHEEL) {
                            auto* device = libinput_event_get_device(
                                libinput_event_pointer_get_base_event(p));
                            const char* name = libinput_device_get_name(device);
                            using finn::input::ScrollSource;
                            const auto source = name && finn::input::qemu_pointer(name)
                                ? ScrollSource::VirtualPointer : ScrollSource::Wheel;
                            return finn::input::forwarded_angle(
                                -static_cast<int>(std::lround(
                                    libinput_event_pointer_get_scroll_value_v120(p, axis))),
                                source, scroll_speed_, finger_speed_, natural_scroll_, false);
                        }
                        return finger.take(
                            libinput_event_pointer_get_scroll_value(p, axis),
                            type == LIBINPUT_EVENT_POINTER_SCROLL_FINGER ? finger_speed_ : scroll_speed_,
                            type == LIBINPUT_EVENT_POINTER_SCROLL_FINGER && natural_scroll_);
                    };
                    const QPoint angle_delta(
                        angle(LIBINPUT_POINTER_AXIS_SCROLL_HORIZONTAL, finger_scroll_x_),
                        angle(LIBINPUT_POINTER_AXIS_SCROLL_VERTICAL, finger_scroll_y_));
                    if (!angle_delta.isNull()) {
                        const QPointF global = output_window_->position() + at;
#if defined(FINN_HAVE_GUI_PRIVATE) && QT_VERSION >= QT_VERSION_CHECK(6, 8, 0)
                        QWindowSystemInterface::handleWheelEvent(
                            output_window_, at, global, QPoint(), angle_delta,
                            QGuiApplication::queryKeyboardModifiers(), Qt::NoScrollPhase,
                            Qt::MouseEventSynthesizedByApplication);
#else
                        QCoreApplication::postEvent(
                            output_window_,
                            new QWheelEvent(at, global, QPoint(), angle_delta,
                                            libinput_buttons_,
                                            QGuiApplication::queryKeyboardModifiers(),
                                            Qt::NoScrollPhase, false,
                                            Qt::MouseEventSynthesizedByApplication));
#endif
                    }
                }
            }
        } else if (type == LIBINPUT_EVENT_GESTURE_SWIPE_BEGIN) {
            auto* g = libinput_event_get_gesture_event(ev);
            gesture_fingers_ = libinput_event_gesture_get_finger_count(g);
            gesture_dx_ = 0.0;
            gesture_dy_ = 0.0;
        } else if (type == LIBINPUT_EVENT_GESTURE_SWIPE_UPDATE) {
            auto* g = libinput_event_get_gesture_event(ev);
            gesture_dx_ += libinput_event_gesture_get_dx(g);
            gesture_dy_ += libinput_event_gesture_get_dy(g);
        } else if (type == LIBINPUT_EVENT_GESTURE_SWIPE_END) {
            auto* g = libinput_event_get_gesture_event(ev);
            if (!libinput_event_gesture_get_cancelled(g)) {
                dispatchTrackpadSwipe(gesture_fingers_, gesture_dx_, gesture_dy_);
            }
            gesture_fingers_ = 0;
            gesture_dx_ = 0.0;
            gesture_dy_ = 0.0;
        } else if (type == LIBINPUT_EVENT_GESTURE_PINCH_BEGIN) {
            auto* g = libinput_event_get_gesture_event(ev);
            gesture_fingers_ = libinput_event_gesture_get_finger_count(g);
            gesture_scale_ = 1.0;
            if (gesture_fingers_ == 2) {
                forwardClientPinch(0, 2, 0.0, 0.0, 1.0, 0.0, false);
            }
        } else if (type == LIBINPUT_EVENT_GESTURE_PINCH_UPDATE) {
            auto* g = libinput_event_get_gesture_event(ev);
            gesture_scale_ = libinput_event_gesture_get_scale(g);
            if (gesture_fingers_ == 2) {
                forwardClientPinch(
                    1, 2,
                    libinput_event_gesture_get_dx(g),
                    libinput_event_gesture_get_dy(g),
                    gesture_scale_,
                    libinput_event_gesture_get_angle_delta(g),
                    false);
            }
        } else if (type == LIBINPUT_EVENT_GESTURE_PINCH_END) {
            auto* g = libinput_event_get_gesture_event(ev);
            const bool cancelled = libinput_event_gesture_get_cancelled(g) != 0;
            if (gesture_fingers_ == 2) {
                forwardClientPinch(2, 2, 0.0, 0.0, gesture_scale_, 0.0, cancelled);
            } else if (!cancelled) {
                dispatchTrackpadPinch(gesture_fingers_, gesture_scale_);
            }
            gesture_fingers_ = 0;
            gesture_scale_ = 1.0;
        }
        libinput_event_destroy(ev);
    }
    if (path_device_removed) scanPointerDevices();
    };
    if (libinput_ctx_) {
        process(static_cast<struct libinput*>(libinput_ctx_), false);
    }
    if (libinput_path_ctx_) {
        process(static_cast<struct libinput*>(libinput_path_ctx_), true);
    }
#endif
}

void CompositorServer::noteUserActivity() {
    last_activity_msec_ = monotonic_now_ms();
}

namespace {

// Division-free, clamp-free-interior, row-major separable box blur pass.
// Uses fixed-point reciprocal multiplication ((sum * inv_span) >> 16) and
// thread-local scratch buffers so both horizontal and vertical passes
// auto-vectorize cleanly with zero per-frame heap allocations.
void fast_box_blur_pass(QImage& img, int rad) {
    const int w = img.width();
    const int h = img.height();
    if (w <= 0 || h <= 0 || rad <= 0) return;
    const int span = 2 * rad + 1;
    const std::uint32_t inv_span = static_cast<std::uint32_t>((65536 + span / 2) / span);

    thread_local std::vector<QRgb> tmp_buf;
    thread_local std::vector<int> col_r, col_g, col_b, col_a;
    const std::size_t pixels = static_cast<std::size_t>(w) * static_cast<std::size_t>(h);
    if (tmp_buf.size() < pixels) tmp_buf.resize(pixels);
    if (static_cast<int>(col_r.size()) < w) {
        col_r.resize(static_cast<std::size_t>(w));
        col_g.resize(static_cast<std::size_t>(w));
        col_b.resize(static_cast<std::size_t>(w));
        col_a.resize(static_cast<std::size_t>(w));
    }

    const int x_mid_start = std::min(rad, w);
    const int x_mid_end = std::max(x_mid_start, w - rad - 1);

    // Horizontal pass: img -> tmp_buf
    for (int y = 0; y < h; ++y) {
        const QRgb* src = reinterpret_cast<const QRgb*>(img.constScanLine(y));
        QRgb* dst = tmp_buf.data() + static_cast<std::size_t>(y) * static_cast<std::size_t>(w);
        int sr = 0, sg = 0, sb = 0, sa = 0;
        for (int i = -rad; i <= rad; ++i) {
            const QRgb c = src[std::clamp(i, 0, w - 1)];
            sr += qRed(c); sg += qGreen(c); sb += qBlue(c); sa += qAlpha(c);
        }
        for (int x = 0; x < x_mid_start; ++x) {
            dst[x] = qRgba((sr * inv_span) >> 16, (sg * inv_span) >> 16,
                           (sb * inv_span) >> 16, (sa * inv_span) >> 16);
            const QRgb out_c = src[std::clamp(x - rad, 0, w - 1)];
            const QRgb in_c = src[std::clamp(x + rad + 1, 0, w - 1)];
            sr += qRed(in_c) - qRed(out_c);
            sg += qGreen(in_c) - qGreen(out_c);
            sb += qBlue(in_c) - qBlue(out_c);
            sa += qAlpha(in_c) - qAlpha(out_c);
        }
        for (int x = x_mid_start; x < x_mid_end; ++x) {
            dst[x] = qRgba((sr * inv_span) >> 16, (sg * inv_span) >> 16,
                           (sb * inv_span) >> 16, (sa * inv_span) >> 16);
            const QRgb out_c = src[x - rad];
            const QRgb in_c = src[x + rad + 1];
            sr += qRed(in_c) - qRed(out_c);
            sg += qGreen(in_c) - qGreen(out_c);
            sb += qBlue(in_c) - qBlue(out_c);
            sa += qAlpha(in_c) - qAlpha(out_c);
        }
        for (int x = x_mid_end; x < w; ++x) {
            dst[x] = qRgba((sr * inv_span) >> 16, (sg * inv_span) >> 16,
                           (sb * inv_span) >> 16, (sa * inv_span) >> 16);
            const QRgb out_c = src[std::clamp(x - rad, 0, w - 1)];
            const QRgb in_c = src[std::clamp(x + rad + 1, 0, w - 1)];
            sr += qRed(in_c) - qRed(out_c);
            sg += qGreen(in_c) - qGreen(out_c);
            sb += qBlue(in_c) - qBlue(out_c);
            sa += qAlpha(in_c) - qAlpha(out_c);
        }
    }

    // Row-major vertical pass: tmp_buf -> img
    std::fill_n(col_r.data(), w, 0);
    std::fill_n(col_g.data(), w, 0);
    std::fill_n(col_b.data(), w, 0);
    std::fill_n(col_a.data(), w, 0);
    for (int i = -rad; i <= rad; ++i) {
        const QRgb* row = tmp_buf.data() +
                          static_cast<std::size_t>(std::clamp(i, 0, h - 1)) * static_cast<std::size_t>(w);
        for (int x = 0; x < w; ++x) {
            const QRgb c = row[x];
            col_r[x] += qRed(c);
            col_g[x] += qGreen(c);
            col_b[x] += qBlue(c);
            col_a[x] += qAlpha(c);
        }
    }
    for (int y = 0; y < h; ++y) {
        QRgb* dst = reinterpret_cast<QRgb*>(img.scanLine(y));
        const QRgb* out_row = tmp_buf.data() +
                              static_cast<std::size_t>(std::clamp(y - rad, 0, h - 1)) * static_cast<std::size_t>(w);
        const QRgb* in_row = tmp_buf.data() +
                             static_cast<std::size_t>(std::clamp(y + rad + 1, 0, h - 1)) * static_cast<std::size_t>(w);
        for (int x = 0; x < w; ++x) {
            dst[x] = qRgba((col_r[x] * inv_span) >> 16,
                           (col_g[x] * inv_span) >> 16,
                           (col_b[x] * inv_span) >> 16,
                           (col_a[x] * inv_span) >> 16);
            const QRgb oc = out_row[x];
            const QRgb ic = in_row[x];
            col_r[x] += qRed(ic) - qRed(oc);
            col_g[x] += qGreen(ic) - qGreen(oc);
            col_b[x] += qBlue(ic) - qBlue(oc);
            col_a[x] += qAlpha(ic) - qAlpha(oc);
        }
    }
}

// Fixed-point saturation boost (256 = 1.0x) on premultiplied ARGB32 pixels.
// Clamping each channel to [0, alpha] keeps premultiplied alpha valid while
// keeping translucent frosted glass luminous instead of washing toward grey.
void apply_backdrop_saturation(QImage& img, int factor_fp) {
    const int w = img.width();
    const int h = img.height();
    if (w <= 0 || h <= 0 || factor_fp == 256) return;
    for (int y = 0; y < h; ++y) {
        QRgb* row = reinterpret_cast<QRgb*>(img.scanLine(y));
        for (int x = 0; x < w; ++x) {
            const QRgb c = row[x];
            const int a = qAlpha(c);
            const int r = qRed(c);
            const int g = qGreen(c);
            const int b = qBlue(c);
            const int luma = (77 * r + 150 * g + 29 * b) >> 8;
            const int nr = std::clamp(luma + (((r - luma) * factor_fp) >> 8), 0, a);
            const int ng = std::clamp(luma + (((g - luma) * factor_fp) >> 8), 0, a);
            const int nb = std::clamp(luma + (((b - luma) * factor_fp) >> 8), 0, a);
            row[x] = qRgba(nr, ng, nb, a);
        }
    }
}

// Three quarter-res box passes of radius 4 approximate a Gaussian with
// sigma = sqrt(20) ~= 4.47 sampled px (~17.9 screen px, matching Figma
// blur_glass = 35). Callers supply kBackdropMarginPx = 12 context on crops.
void blur_frosted_quarter(QImage& img) {
    fast_box_blur_pass(img, 4);
    fast_box_blur_pass(img, 4);
    fast_box_blur_pass(img, 4);
}

}  // namespace

bool CompositorServer::reloadWallpaperQuarter() {
    const auto out = workspace_.outputs().empty()
                         ? RectI{0, 0, 1280, 800}
                         : workspace_.outputs().front().geometry;
    const QSize out_sz(std::max(64, out.width), std::max(64, out.height));
    QString wp = configured_wallpaper_path_;
    if (wp.isEmpty() || !QFileInfo::exists(wp)) {
        wp.clear();
        for (const QString& cand : {
                 QString::fromLatin1(finn::kWallpaperDir) + QStringLiteral("/default.webp"),
                 QStringLiteral("/usr/share/finn/wallpaper/default.webp"),
                 QStringLiteral("assets/wallpaper/default.webp")}) {
            if (QFileInfo::exists(cand)) {
                wp = cand;
                break;
            }
        }
    }
    const qint64 wp_mtime = wp.isEmpty() ? 0 : QFileInfo(wp).lastModified().toMSecsSinceEpoch();
    if (!wallpaper_quarter_.isNull() && wallpaper_output_size_ == out_sz &&
        wallpaper_path_cache_ == wp && wallpaper_mtime_cache_ == wp_mtime &&
        wallpaper_dark_cache_ == dark_theme_) {
        return false;
    }

    const QSize qsz(std::max(16, out_sz.width() / 4), std::max(16, out_sz.height() / 4));
    QImage qimg(qsz, QImage::Format_ARGB32_Premultiplied);
    qimg.fill(dark_theme_ ? QColor(11, 14, 20) : QColor(232, 238, 247));

    QImage raw(wp);
    if (!raw.isNull()) {
        QImage scaled = raw.scaled(qsz, Qt::KeepAspectRatioByExpanding, Qt::SmoothTransformation)
                            .convertToFormat(QImage::Format_ARGB32_Premultiplied);
        const int ox = std::max(0, (scaled.width() - qsz.width()) / 2);
        const int oy = std::max(0, (scaled.height() - qsz.height()) / 2);
        qimg = scaled.copy(ox, oy, qsz.width(), qsz.height());
    }
    // Pre-blur and subtly saturate the quarter-res wallpaper once so
    // wallpaper-only glass surfaces (dock pills, bottom-most windows, popovers
    // over desktop) skip per-frame blurring entirely and match dynamic crops.
    QImage blurred = qimg.copy();
    blur_frosted_quarter(blurred);
    apply_backdrop_saturation(blurred, 312);

    wallpaper_quarter_ = std::move(qimg);
    wallpaper_quarter_blurred_ = std::move(blurred);
    wallpaper_output_size_ = out_sz;
    wallpaper_path_cache_ = wp;
    wallpaper_mtime_cache_ = wp_mtime;
    wallpaper_dark_cache_ = dark_theme_;
    return true;
}

void CompositorServer::scheduleBackdropRefresh(std::uint64_t dirty_window_id) {
    if (dirty_window_id != 0) {
        dirty_thumbs_.insert(dirty_window_id);
    }
    if (!backdrop_timer_.isActive()) {
        backdrop_timer_.start();
    }
}

void CompositorServer::flushBackdropRefresh() {
    // Only bump backdropVersion (which invalidates every backdrop item's
    // cached blur sample and forces a full re-blur repaint) when the
    // wallpaper, window metadata, or a surface thumbnail actually
    // changed. Bumping unconditionally made every flush invalidate all
    // samples at display rate — a CPU/memory burn loop under the
    // software renderer with several windows open.
    bool backdrop_changed = reloadWallpaperQuarter();
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    bool backdrop_meta_changed = backdrop_changed;
    bool thumb_changed = false;
    const auto thumb_checksum = [](const QImage& im) {
        std::uint64_t h = 1469598103934665603ULL;
        const int step_x = std::max(1, im.width() / 32);
        const int step_y = std::max(1, im.height() / 32);
        for (int y = 0; y < im.height(); y += step_y) {
            const auto* row =
                reinterpret_cast<const QRgb*>(im.constScanLine(y));
            for (int x = 0; x < im.width(); x += step_x) {
                h ^= static_cast<std::uint64_t>(row[x]);
                h *= 1099511628211ULL;
            }
        }
        return h;
    };
    if (!dirty_thumbs_.isEmpty()) {
        const QSet<std::uint64_t> pending = dirty_thumbs_;
        dirty_thumbs_.clear();
        const std::uint64_t now = monotonic_now_ms();
        const auto& wins = workspace_.windows();
        const int cur_desktop = workspace_.current_desktop();
        const auto needs_backdrop_sample = [&](const WindowNode* w) -> bool {
            if (!w || w->fullscreen || w->minimized) return false;
            if (!w->backdrop.analyzed || !surface_thumbs_.contains(w->id)) return true;
            if (w->desktop_index >= 0 && w->desktop_index != cur_desktop) return false;
            const QRectF wr(w->spring_x.value(), w->spring_y.value(),
                            w->spring_w.value(), w->spring_h.value());
            const QRectF expanded = wr.adjusted(-24.0, -24.0, 24.0, 24.0);
            for (const QVariant& item : overlay_blur_rects_) {
                const QVariantMap m = item.toMap();
                if (m.value(QStringLiteral("opacity"), 1.0).toDouble() <= 0.01) continue;
                const QRectF br(m.value(QStringLiteral("x")).toDouble(),
                                m.value(QStringLiteral("y")).toDouble(),
                                m.value(QStringLiteral("w")).toDouble(),
                                m.value(QStringLiteral("h")).toDouble());
                if (br.intersects(expanded)) return true;
            }
            int wz = std::numeric_limits<int>::min();
            for (std::size_t i = 0; i < wins.size(); ++i) {
                if (wins[i].id == w->id) {
                    wz = wins[i].z_index(static_cast<int>(i) + (wins[i].focused ? 500 : 0));
                    break;
                }
            }
            for (std::size_t i = 0; i < wins.size(); ++i) {
                const auto& other = wins[i];
                if (other.id == w->id || other.fullscreen || other.minimized) continue;
                if (!other.backdrop.wants_blur && !other.server_decorated) continue;
                if (other.desktop_index >= 0 && other.desktop_index != cur_desktop) continue;
                const int oz = other.z_index(static_cast<int>(i) + (other.focused ? 500 : 0));
                if (oz <= wz) continue;
                const QRectF orr(other.spring_x.value(), other.spring_y.value(),
                                 other.spring_w.value(), other.spring_h.value());
                if (orr.intersects(expanded)) return true;
            }
            return false;
        };
        for (std::uint64_t wid : pending) {
            auto* top = toplevel_map_.value(wid, nullptr);
            if (!top || !top->xdgSurface() || !top->xdgSurface()->surface()) continue;
            auto* w = workspace_.find_window(wid);
            const bool need_backdrop = needs_backdrop_sample(w);
            const auto saved_it = preview_thumb_saved_ms_.constFind(wid);
            const bool need_preview =
                grab_.mode == GrabMode::None && !frame_timer_.isActive() &&
                !preview_thumb_in_flight_.contains(wid) &&
                (saved_it == preview_thumb_saved_ms_.constEnd() ||
                 (now - saved_it.value()) >= 1500);
            if (!need_backdrop && !need_preview) continue;
            auto* surf = top->xdgSurface()->surface();
            if (auto* view = surf->primaryView()) {
                QWaylandBufferRef buf = view->currentBuffer();
                if (buf.hasContent()) {
                    QImage img = buf.image();
                    if (!img.isNull()) {
                        const SurfaceViewport viewport(surf);
                        if (viewport.cropped()) {
                            const auto src = surf->sourceGeometry();
                            const QRect visible(qRound(src.x() * viewport.x.scale),
                                                qRound(src.y() * viewport.y.scale),
                                                viewport.x.visible_pixels(), viewport.y.visible_pixels());
                            const auto region = visible.intersected(img.rect());
                            if (region.isEmpty()) continue;
                            img = img.copy(region);
                        }
                        if (w && !w->fullscreen &&
                            (!w->backdrop.analyzed ||
                             backdrop_analyzed_sizes_.value(wid) != img.size())) {
                            SurfaceBackdropMetrics m;
                            if (!img.hasAlphaChannel()) {
                                m.analyzed = true;
                                m.wants_blur = false;
                            } else {
                                const QImage argb = (img.format() == QImage::Format_ARGB32 ||
                                                     img.format() == QImage::Format_ARGB32_Premultiplied)
                                                        ? img
                                                        : img.convertToFormat(QImage::Format_ARGB32);
                                m = analyze_surface_backdrop(argb.width(), argb.height(),
                                    [&argb](int x, int y) noexcept -> std::uint8_t {
                                        const auto* row = reinterpret_cast<const QRgb*>(argb.constScanLine(y));
                                        return static_cast<std::uint8_t>(qAlpha(row[x]));
                                    });
                                const QSize dest = viewport.size();
                                if (dest.width() > 0 && dest.height() > 0 &&
                                    argb.width() > 0 && argb.height() > 0) {
                                    const double sx = static_cast<double>(dest.width()) / argb.width();
                                    const double sy = static_cast<double>(dest.height()) / argb.height();
                                    m.inset_left = static_cast<int>(std::lround(m.inset_left * sx));
                                    m.inset_right = static_cast<int>(std::lround(m.inset_right * sx));
                                    m.inset_top = static_cast<int>(std::lround(m.inset_top * sy));
                                    m.inset_bottom = static_cast<int>(std::lround(m.inset_bottom * sy));
                                    m.corner_radius *= std::min(sx, sy);
                                }
                            }
                            backdrop_analyzed_sizes_.insert(wid, img.size());
                            if (w->backdrop.wants_blur != m.wants_blur ||
                                w->backdrop.inset_left != m.inset_left ||
                                w->backdrop.inset_right != m.inset_right ||
                                w->backdrop.inset_top != m.inset_top ||
                                w->backdrop.inset_bottom != m.inset_bottom ||
                                std::abs(w->backdrop.corner_radius - m.corner_radius) > 0.75) {
                                w->backdrop = m;
                                backdrop_meta_changed = true;
                            }
                        }
                        if (need_backdrop) {
                            const int qw = std::max(8, img.width() / 4);
                            const int qh = std::max(8, img.height() / 4);
                            QImage scaled = img.scaled(qw, qh, Qt::IgnoreAspectRatio, Qt::FastTransformation);
                            if (scaled.format() != QImage::Format_ARGB32_Premultiplied) {
                                scaled = scaled.convertToFormat(QImage::Format_ARGB32_Premultiplied);
                            }
                            const auto existing = surface_thumbs_.constFind(wid);
                            const bool same_thumb =
                                existing != surface_thumbs_.constEnd() &&
                                existing.value().size() == scaled.size() &&
                                thumb_checksum(existing.value()) ==
                                    thumb_checksum(scaled);
                            if (!same_thumb) {
                                surface_thumbs_.insert(wid, std::move(scaled));
                                thumb_changed = true;
                            }
                        }
                        if (need_preview) {
                            writePreviewThumbnail(wid, img, false);
                        }
                    }
                }
            }
        }
    }
    backdrop_changed = backdrop_meta_changed || thumb_changed;
    if (backdrop_meta_changed) {
        window_model_->syncWindowRoles();
    }
#endif
    if (backdrop_changed) {
        ++backdrop_version_;
        emit backdropChanged();
    }
}

void CompositorServer::writePreviewThumbnail(std::uint64_t wid, const QImage& img, bool force) {
    if (img.isNull() || img.width() < 8 || img.height() < 8) return;
    const auto* w = workspace_.find_window(wid);
    if (!w || w->fullscreen || w->scene_layer() >= SceneLayer::LayerTop) return;

    const std::uint64_t now = monotonic_now_ms();
    if (!force) {
        if (preview_thumb_in_flight_.contains(wid)) return;
        const auto it = preview_thumb_saved_ms_.constFind(wid);
        if (it != preview_thumb_saved_ms_.constEnd() && (now - it.value()) < 1500) {
            return;
        }
    }
    preview_thumb_saved_ms_.insert(wid, now);

    const QString thumbs_dir =
        QString::fromLatin1(finn::kCompositorStateDir) + QStringLiteral("/thumbs");
    const QString tmp = thumbs_dir + QStringLiteral("/%1.png.tmp").arg(wid);
    const QString dst = thumbs_dir + QStringLiteral("/%1.png").arg(wid);

    if (force) {
        QDir().mkpath(thumbs_dir);
        ::chmod(thumbs_dir.toUtf8().constData(), 0755);
        const QImage preview =
            img.scaled(360, 240, Qt::KeepAspectRatio, Qt::SmoothTransformation);
        if (preview.save(tmp, "PNG")) {
            ::chmod(tmp.toUtf8().constData(), 0644);
            ::rename(tmp.toUtf8().constData(), dst.toUtf8().constData());
        }
        return;
    }

    // Offload high-quality downscaling and PNG encoding so periodic hover
    // redraws never stall pointer motion on the compositor main thread.
    preview_thumb_in_flight_.insert(wid);
    QImage snapshot = img.copy();
    QPointer<CompositorServer> self(this);
    QThreadPool::globalInstance()->start([self, wid, thumbs_dir, tmp, dst, snapshot = std::move(snapshot)]() {
        QDir().mkpath(thumbs_dir);
        ::chmod(thumbs_dir.toUtf8().constData(), 0755);
        const QImage preview =
            snapshot.scaled(360, 240, Qt::KeepAspectRatio, Qt::SmoothTransformation);
        if (preview.save(tmp, "PNG")) {
            ::chmod(tmp.toUtf8().constData(), 0644);
            ::rename(tmp.toUtf8().constData(), dst.toUtf8().constData());
        }
        if (self) {
            QMetaObject::invokeMethod(self, [self, wid]() {
                if (self) self->preview_thumb_in_flight_.remove(wid);
            }, Qt::QueuedConnection);
        }
    });
}

void CompositorServer::captureWindowPreviewNow(std::uint64_t wid) {
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    auto* top = toplevel_map_.value(wid, nullptr);
    if (!top || !top->xdgSurface() || !top->xdgSurface()->surface()) return;
    auto* surf = top->xdgSurface()->surface();
    if (auto* view = surf->primaryView()) {
        QWaylandBufferRef buf = view->currentBuffer();
        if (buf.hasContent()) {
            const QImage img = buf.image();
            if (!img.isNull()) {
                writePreviewThumbnail(wid, img, true);
            }
        }
    }
#else
    Q_UNUSED(wid);
#endif
}

void CompositorServer::pollDockTargets() {
    const QString path =
        QString::fromLatin1(finn::kCompositorStateDir) + QLatin1Char('/') +
        QString::fromLatin1(finn::kDockTargetsFile);
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly)) return;
    const QByteArray raw = f.readAll();
    if (raw == dock_targets_raw_) return;
    dock_targets_raw_ = raw;

    int top = 0;
    const QList<QByteArray> lines = raw.split('\n');
    for (const QByteArray& raw_line : lines) {
        if (raw_line.startsWith("#TOP\t")) {
            top = raw_line.mid(5).toInt();
            continue;
        }
        const QString line = QString::fromUtf8(raw_line).trimmed();
        if (line.isEmpty() || line.startsWith(QLatin1Char('#'))) continue;
        const QStringList p = line.split(QLatin1Char('\t'));
        if (p.size() < 3) continue;
        bool ok_id = false;
        const std::uint64_t wid = p[0].toULongLong(&ok_id);
        if (!ok_id || wid == 0) continue;
        bool ok_x = false, ok_y = false;
        const double dx = p[1].toDouble(&ok_x);
        const double dy = p[2].toDouble(&ok_y);
        if (!ok_x || !ok_y || !std::isfinite(dx) || !std::isfinite(dy)) continue;
        const int cx = static_cast<int>(std::lround(std::clamp(dx, -100000.0, 100000.0)));
        const int cy = static_cast<int>(std::lround(std::clamp(dy, -100000.0, 100000.0)));
        workspace_.set_minimize_target(wid, cx, cy);
    }
    const auto previous = workspace_.primary_output().usable_area;
    const auto changed = workspace_.set_shell_top(top);
    const auto area = workspace_.primary_output().usable_area;
    if (previous == area) return;
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    if (wayland_output_)
        wayland_output_->setAvailableGeometry(QRect(area.x, area.y, area.width, area.height));
#endif
    for (const auto wid : changed) sendToplevelConfigure(wid);
    // The top bar can appear or disappear between a press and its
    // release. Resetting the model would destroy the surface's mouse grab.
    window_model_->syncGeometryFrames();
    writeWindowStateFile();
    ensureFrameTimerRunning();
    emit stateChanged();
}

void CompositorServer::pollOverlayBlurRects() {
    const QString path =
        QString::fromLatin1(finn::kCompositorStateDir) + QLatin1Char('/') +
        QString::fromLatin1(finn::kBlurRectsFile);
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly)) return;
    const QByteArray raw = f.readAll();
    if (raw == blur_rects_raw_) return;
    blur_rects_raw_ = raw;

    QVariantList next;
    const QList<QByteArray> lines = raw.split('\n');
    for (const QByteArray& raw_line : lines) {
        const QString line = QString::fromUtf8(raw_line).trimmed();
        if (line.isEmpty() || line.startsWith(QLatin1Char('#'))) continue;
        const QStringList p = line.split(QLatin1Char('\t'));
        if (p.size() < 5) continue;
        bool ok_all = true;
        // Five-column records from an older shell are fully opaque.
        double vals[6] = {0, 0, 0, 0, 0, 1};
        for (int i = 0; i < std::min(6, static_cast<int>(p.size())); ++i) {
            bool ok = false;
            vals[i] = p[i].toDouble(&ok);
            if (!ok || !std::isfinite(vals[i])) ok_all = false;
        }
        if (!ok_all) continue;
        QVariantMap m;
        m.insert(QStringLiteral("x"), vals[0]);
        m.insert(QStringLiteral("y"), vals[1]);
        m.insert(QStringLiteral("w"), std::clamp(vals[2], 0.0, 100000.0));
        m.insert(QStringLiteral("h"), std::clamp(vals[3], 0.0, 100000.0));
        m.insert(QStringLiteral("r"), std::clamp(vals[4], 0.0, 1000.0));
        m.insert(QStringLiteral("opacity"), std::clamp(vals[5], 0.0, 1.0));
        next.append(m);
    }
    overlay_blur_rects_ = std::move(next);
    emit overlayBlurRectsChanged();
}

QImage CompositorServer::sampleBlurredBackdrop(quint64 excludeWindowId,
                                               const QRectF& screenRect) const {
    if (screenRect.width() <= 0.0 || screenRect.height() <= 0.0) return {};
    if (wallpaper_quarter_.isNull()) return {};

    const BackdropCrop geom = backdrop_crop(screenRect.x(), screenRect.y(),
                                            screenRect.width(), screenRect.height());

    const BackdropCacheKey cache_key{
        backdrop_version_, excludeWindowId,
        qRound(screenRect.x()), qRound(screenRect.y()),
        qRound(screenRect.width()), qRound(screenRect.height()),
        static_cast<quint64>(wallpaper_quarter_.cacheKey()),
        static_cast<quint64>(wallpaper_quarter_blurred_.cacheKey()),
        wallpaper_dim_alpha_, dark_theme_};
    if (backdrop_cache_version_ != backdrop_version_) {
        backdrop_cache_.clear();
        backdrop_cache_version_ = backdrop_version_;
    }
    if (const auto it = backdrop_cache_.constFind(cache_key);
        it != backdrop_cache_.constEnd()) {
        return it.value();
    }

    // 1. Find target z-index (0 = fullscreen shell overlay above all normal windows)
    int target_z = std::numeric_limits<int>::max();
    const auto& wins = workspace_.windows();
    if (excludeWindowId != 0) {
        for (std::size_t i = 0; i < wins.size(); ++i) {
            if (wins[i].id == excludeWindowId) {
                target_z = wins[i].z_index(static_cast<int>(i) + (wins[i].focused ? 500 : 0));
                break;
            }
        }
    }

    // 2. Collect all visible lower windows intersecting this region.
    struct DrawWin {
        int z;
        const WindowNode* node;
    };
    std::vector<DrawWin> lower;
    lower.reserve(wins.size());
    const QRectF expanded = screenRect.adjusted(-24.0, -24.0, 24.0, 24.0);
    for (std::size_t i = 0; i < wins.size(); ++i) {
        const auto& w = wins[i];
        if (w.id == excludeWindowId || w.fullscreen || w.minimized || w.spring_opacity.value() < 0.05) {
            continue;
        }
        if (w.desktop_index >= 0 && w.desktop_index != workspace_.current_desktop()) continue;
        const int wz = w.z_index(static_cast<int>(i) + (w.focused ? 500 : 0));
        if (wz >= target_z) continue;
        const QRectF wr(w.spring_x.value(), w.spring_y.value(),
                        w.spring_w.value(), w.spring_h.value());
        if (!wr.intersects(expanded)) continue;
        if (!surface_thumbs_.contains(w.id)) continue;
        lower.push_back(DrawWin{wz, &w});
    }

    const QColor scrim(9, 11, 16, wallpaper_dim_alpha_);
    // A uniform tint can be applied after the wallpaper-only blur. This keeps
    // both cached images valid throughout the transition.
    if (lower.empty() && !wallpaper_quarter_blurred_.isNull()) {
        const QRect src_r(geom.origin_x, geom.origin_y, geom.width, geom.height);
        QImage out;
        if (wallpaper_quarter_blurred_.rect().contains(src_r)) {
            out = wallpaper_quarter_blurred_.copy(src_r);
        } else {
            out = QImage(geom.width, geom.height, QImage::Format_ARGB32_Premultiplied);
            out.fill(dark_theme_ ? QColor(11, 14, 20) : QColor(232, 238, 247));
            QPainter p(&out);
            p.drawImage(QPoint(-geom.origin_x, -geom.origin_y), wallpaper_quarter_blurred_);
        }
        if (wallpaper_dim_alpha_ > 0) {
            QPainter p(&out);
            p.fillRect(out.rect(), scrim);
        }
        if (backdrop_cache_.size() > 64) backdrop_cache_.clear();
        backdrop_cache_.insert(cache_key, out);
        return out;
    }

    QImage crop(geom.canvas_width, geom.canvas_height, QImage::Format_ARGB32_Premultiplied);
    crop.fill(dark_theme_ ? QColor(11, 14, 20) : QColor(232, 238, 247));

    QPainter cp(&crop);
    // A whole-pixel sample origin keeps a moving pane aligned with the scene.
    const QPoint origin(kBackdropMarginPx - geom.origin_x, kBackdropMarginPx - geom.origin_y);
    cp.drawImage(origin, wallpaper_quarter_);
    if (wallpaper_dim_alpha_ > 0) cp.fillRect(crop.rect(), scrim);
    cp.setRenderHint(QPainter::SmoothPixmapTransform, true);
    cp.translate(origin);

    if (lower.size() > 1) {
        std::sort(lower.begin(), lower.end(),
                  [](const DrawWin& a, const DrawWin& b) { return a.z < b.z; });
    }

    for (const auto& dw : lower) {
        const QImage thumb = surface_thumbs_.value(dw.node->id);
        if (thumb.isNull()) continue;
        // cp is already translated into quarter-res scene space above, so lower
        // windows share the same coordinate origin as wallpaper_quarter_.
        const QRectF dst(dw.node->spring_x.value() * kBackdropScale,
                         dw.node->spring_y.value() * kBackdropScale,
                         dw.node->spring_w.value() * kBackdropScale,
                         dw.node->spring_h.value() * kBackdropScale);
        cp.setOpacity(dw.node->spring_opacity.value());
        cp.drawImage(dst, thumb);
    }
    cp.end();

    // Three quarter-resolution passes of radius 4 match Figma blur_glass = 35
    // (with kBackdropMarginPx = 12 avoiding clamped edge artifacts). Boost
    // saturation only on the cropped result so margin pixels cost nothing.
    blur_frosted_quarter(crop);
    QImage result = crop.copy(kBackdropMarginPx, kBackdropMarginPx, geom.width, geom.height);
    apply_backdrop_saturation(result, 312);
    if (backdrop_cache_.size() > 64) backdrop_cache_.clear();
    backdrop_cache_.insert(cache_key, result);
    return result;
}

double CompositorServer::cursorHotspotX() const {
    const double scale = static_cast<double>(cursor_size_) / kPointerCanonicalSize;
    const double vec_hx = pointer_morph_.evaluate().hot_x * scale;
    const double cb = pointer_morph_.custom_blend();
    return vec_hx + (custom_hot_x_ - vec_hx) * cb;
}

double CompositorServer::cursorHotspotY() const {
    const double scale = static_cast<double>(cursor_size_) / kPointerCanonicalSize;
    const double vec_hy = pointer_morph_.evaluate().hot_y * scale;
    const double cb = pointer_morph_.custom_blend();
    return vec_hy + (custom_hot_y_ - vec_hy) * cb;
}

QString CompositorServer::cursorShapeName() const {
    return QString::fromLatin1(pointer_shape_name(pointer_morph_.target_shape()));
}

void CompositorServer::ensureFrameTimerRunning() {
    if (!frame_timer_.isActive()) {
        frame_clock_.restart();
        frame_timer_.start();
    }
}

void CompositorServer::applyCursorShape(PointerShape shape) {
    if (pointer_morph_.custom_blend() <= 0.001 &&
        !pointer_morph_.is_animating() &&
        pointer_morph_.target_shape() == shape && cursor_visible_) {
        return;
    }
    pointer_morph_.set_custom_active(false);
    pointer_morph_.set_target(shape);
    if (!cursor_visible_) {
        cursor_visible_ = true;
    }
    ++cursor_version_;
    emit cursorChanged();
    if (pointer_morph_.is_animating()) {
        ensureFrameTimerRunning();
    }
}

void CompositorServer::setCursorShape(const QString& shapeName) {
    applyCursorShape(pointer_shape_from_name(shapeName.toStdString()));
}

void CompositorServer::ensureCursorTemplates() {
    if (!cursor_templates_.empty()) return;

    auto extract_template = [](PointerShape shape, const QImage& img, double hot_x_28, double hot_y_28) {
        CursorTemplate tmpl;
        tmpl.shape = shape;
        tmpl.hot_nx = hot_x_28 / kPointerCanonicalSize;
        tmpl.hot_ny = hot_y_28 / kPointerCanonicalSize;
        const QImage small = img.scaled(16, 16, Qt::IgnoreAspectRatio, Qt::SmoothTransformation)
                                .convertToFormat(QImage::Format_ARGB32);
        double sum_sq = 0.0;
        for (int y = 0; y < 16; ++y) {
            const auto* row = reinterpret_cast<const QRgb*>(small.constScanLine(y));
            for (int x = 0; x < 16; ++x) {
                const float a = static_cast<float>(qAlpha(row[x])) / 255.0f;
                tmpl.alpha[static_cast<std::size_t>(y * 16 + x)] = a;
                sum_sq += static_cast<double>(a) * static_cast<double>(a);
            }
        }
        tmpl.norm = std::sqrt(sum_sq);
        return tmpl;
    };

    for (int i = 0; i < kPointerShapeCount; ++i) {
        const auto shape = static_cast<PointerShape>(i);
        const auto frame = build_pointer_frame(shape, 0.0);
        if (shape == PointerShape::Loading) {
            // Register 4 rotational phases so any animated XCursor loading frame matches cleanly.
            for (int k = 0; k < 4; ++k) {
                const double ang = static_cast<double>(k) * (3.14159265358979323846 * 0.25);
                cursor_templates_.push_back(extract_template(
                    shape, render_pointer_shape_image(shape, 28, false, ang), frame.hot_x, frame.hot_y));
            }
        } else {
            cursor_templates_.push_back(extract_template(
                shape, render_pointer_shape_image(shape, 28, false, 0.0), frame.hot_x, frame.hot_y));
        }
    }
}

bool CompositorServer::classifyCursorImage(const QImage& img, int hot_x, int hot_y,
                                           PointerShape* out_shape) {
    if (img.isNull() || img.width() <= 0 || img.height() <= 0 || !out_shape) return false;
    ensureCursorTemplates();

    const QImage small = img.scaled(16, 16, Qt::IgnoreAspectRatio, Qt::SmoothTransformation)
                            .convertToFormat(QImage::Format_ARGB32);
    std::array<float, 16 * 16> sample{};
    double sample_sq = 0.0;
    for (int y = 0; y < 16; ++y) {
        const auto* row = reinterpret_cast<const QRgb*>(small.constScanLine(y));
        for (int x = 0; x < 16; ++x) {
            const float a = static_cast<float>(qAlpha(row[x])) / 255.0f;
            sample[static_cast<std::size_t>(y * 16 + x)] = a;
            sample_sq += static_cast<double>(a) * static_cast<double>(a);
        }
    }
    const double sample_norm = std::sqrt(sample_sq);
    if (sample_norm < 1e-4) return false;

    const double hnx = static_cast<double>(hot_x) / static_cast<double>(img.width());
    const double hny = static_cast<double>(hot_y) / static_cast<double>(img.height());

    double best_score = -1.0;
    PointerShape best_shape = PointerShape::Default;
    for (const auto& tmpl : cursor_templates_) {
        if (tmpl.norm < 1e-4) continue;
        double dot = 0.0;
        for (std::size_t k = 0; k < sample.size(); ++k) {
            dot += static_cast<double>(sample[k]) * static_cast<double>(tmpl.alpha[k]);
        }
        const double cosine = dot / (sample_norm * tmpl.norm);
        const double hot_dist = std::hypot(hnx - tmpl.hot_nx, hny - tmpl.hot_ny);
        const double hot_bonus = std::exp(-hot_dist * 4.5);
        const double score = 0.82 * cosine + 0.18 * hot_bonus;
        if (score > best_score) {
            best_score = score;
            best_shape = tmpl.shape;
        }
    }

    if (best_score >= 0.70) {
        *out_shape = best_shape;
        return true;
    }
    return false;
}

#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
void CompositorServer::handleCursorSurfaceRequest(QWaylandSurface* surface,
                                                  int hotspot_x,
                                                  int hotspot_y) {
    if (cursor_surface_ && cursor_surface_ != surface) {
        disconnect(cursor_surface_, nullptr, this, nullptr);
    }
    cursor_surface_ = surface;
    cursor_surface_hot_x_ = hotspot_x;
    cursor_surface_hot_y_ = hotspot_y;

    if (!surface) {
        if (cursor_visible_) {
            cursor_visible_ = false;
            ++cursor_version_;
            emit cursorChanged();
        }
        return;
    }

    if (!cursor_visible_) {
        cursor_visible_ = true;
    }

    connect(surface, &QWaylandSurface::redraw, this,
            &CompositorServer::syncWaylandCursorBuffer, Qt::UniqueConnection);
    connect(surface, &QWaylandSurface::hasContentChanged, this,
            &CompositorServer::syncWaylandCursorBuffer, Qt::UniqueConnection);
    syncWaylandCursorBuffer();
}

void CompositorServer::syncWaylandCursorBuffer() {
    if (!cursor_surface_) return;
    QWaylandView* view = cursor_surface_->primaryView();
    if (!view) return;
    QWaylandBufferRef buf = view->currentBuffer();
    if (!buf.hasContent()) return;
    const QImage img = buf.image();
    if (img.isNull()) return;

    PointerShape matched = PointerShape::Default;
    if (classifyCursorImage(img, cursor_surface_hot_x_, cursor_surface_hot_y_, &matched)) {
        applyCursorShape(matched);
    } else {
        // Custom third-party cursor surface: cross-morph smoothly to client buffer.
        custom_cursor_image_ = img.convertToFormat(QImage::Format_ARGB32_Premultiplied);
        const double sx = static_cast<double>(cursor_size_) / std::max(1, img.width());
        const double sy = static_cast<double>(cursor_size_) / std::max(1, img.height());
        custom_hot_x_ = static_cast<double>(cursor_surface_hot_x_) * sx;
        custom_hot_y_ = static_cast<double>(cursor_surface_hot_y_) * sy;
        pointer_morph_.set_custom_active(true);
        ++cursor_version_;
        emit cursorChanged();
        if (pointer_morph_.is_animating()) {
            ensureFrameTimerRunning();
        }
    }
}
#endif

}  // namespace finn::comp
