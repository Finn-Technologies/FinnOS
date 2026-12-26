#include "comp/server.hpp"
#include "common/paths.hpp"
#include "system/login_session.hpp"
#include "finn-desktop-v1.h"

#include <QCoreApplication>
#include <QFile>
#include <QFileInfo>
#include <QMouseEvent>
#include <QQuickWindow>
#include <QWaylandQuickCompositor>
#include <QWaylandSeat>
#include <QWaylandKeymap>
#include <sys/mman.h>
#include <unistd.h>

namespace finn::comp {
namespace {
struct Subscription {
    CompositorServer* server;
    QMetaObject::Connection change;
    ~Subscription() { QObject::disconnect(change); }
};

bool allowed(wl_client* client, CompositorServer* server) {
    // A Wayland connection can outlive a login. Group membership alone
    // also includes the greeter and inactive users.
    uid_t uid;
    wl_client_get_credentials(client, nullptr, &uid, nullptr);
    QFile file(kLoginMarkerPath);
    if (!uid || server->sessionLocked() || !file.open(QIODevice::ReadOnly)) return false;
    const auto login = sys::parse_marker(file.read(512).toStdString());
    return login && login->uid == uid && !QFileInfo::exists(kSessionLockPath) &&
           !QFileInfo::exists(kLockRequestPath) && !QFileInfo::exists(kLogoutRequestPath);
}

bool capture(wl_resource* resource, QQuickWindow* output) {
    // Keep pixels off disk and compression off the compositor thread.
    const auto image = output->grabWindow().convertToFormat(QImage::Format_RGB32);
    if (image.isNull()) return false;
    const int fd = memfd_create("finn-frame", MFD_CLOEXEC);
    if (fd < 0) return false;
    const bool ok = write(fd, image.constBits(), image.sizeInBytes()) == image.sizeInBytes();
    if (ok) finn_desktop_v1_send_frame(resource, fd, image.width(), image.height());
    close(fd);
    return ok;
}

void pointer(QQuickWindow* output, int x, int y, uint32_t button, int scroll) {
    const QPointF local(x, y), global = local + output->position();
    const auto btn = static_cast<Qt::MouseButton>(button);
    auto mouse = [&](QEvent::Type type, Qt::MouseButton changed, Qt::MouseButtons down) {
        QMouseEvent event(type, local, global, changed, down, Qt::NoModifier);
        QCoreApplication::sendEvent(output, &event);
    };
    mouse(QEvent::MouseMove, Qt::NoButton, Qt::NoButton);
    if (button) {
        mouse(QEvent::MouseButtonPress, btn, btn);
        mouse(QEvent::MouseButtonRelease, btn, Qt::NoButton);
    }
    if (scroll) {
        QWheelEvent wheel(local, global, {}, QPoint(0, scroll * 120), Qt::NoButton, Qt::NoModifier,
                          Qt::NoScrollPhase, false);
        QCoreApplication::sendEvent(output, &wheel);
    }
}

void key(QQuickWindow* output, int code, int mask) {
    // Keep each chord balanced even if the caller disconnects mid-request.
    constexpr int codes[] = {42, 29, 56, 125, 100};
    constexpr Qt::KeyboardModifier mods[] = {Qt::ShiftModifier, Qt::ControlModifier, Qt::AltModifier,
                                             Qt::MetaModifier, Qt::GroupSwitchModifier};
    Qt::KeyboardModifiers held;
    auto send = [&](int scan, QEvent::Type type) {
        QKeyEvent event(type, scan == 1 ? Qt::Key_Escape : Qt::Key_unknown, held, scan + 8, 0, 0);
        QCoreApplication::sendEvent(output, &event);
    };
    for (int i = 0; i < 5; ++i) {
        if (!(mask & (1 << i))) continue;
        held |= mods[i];
        send(codes[i], QEvent::KeyPress);
    }
    send(code, QEvent::KeyPress);
    send(code, QEvent::KeyRelease);
    for (int i = 4; i >= 0; --i) {
        if (!(mask & (1 << i))) continue;
        held &= ~mods[i];
        send(codes[i], QEvent::KeyRelease);
    }
}
}  // namespace

void CompositorServer::registerDesktopProtocol() {
    static const struct finn_desktop_v1_interface requests = {
        [](wl_client* client, wl_resource* r, uint32_t op, int x, int y, uint32_t button, int scroll) {
            auto* subscription = static_cast<Subscription*>(wl_resource_get_user_data(r));
            auto* server = subscription->server;
            auto* output = server->output_window_.data();
            if (!output || !allowed(client, server))
                return finn_desktop_v1_send_done(r, "Requires your unlocked FinnOS desktop", 0, 0, -1);
            auto done = [&](const char* error = "") {
                finn_desktop_v1_send_done(r, error, output->width(), output->height(),
                                          server->currentDesktop());
            };
            switch (op) {
                case FINN_DESKTOP_V1_OPERATION_CHECK:
                    if (auto* seat = server->wayland_compositor_->defaultSeat()) {
                        if (auto* km = seat->keymap())
                            finn_desktop_v1_send_keyboard(r, km->layout().toUtf8().constData(),
                                                          km->variant().toUtf8().constData());
                    }
                    return done();
                case FINN_DESKTOP_V1_OPERATION_WATCH:
                    if (wl_resource_get_version(r) < 2) return done("Desktop events unavailable");
                    QObject::disconnect(subscription->change);
                    subscription->change = QObject::connect(server, &CompositorServer::stateChanged, server,
                        [r, server, client] {
                            if (allowed(client, server)) {
                                finn_desktop_v1_send_changed(r);
                                wl_client_flush(client);
                            }
                        }, Qt::SingleShotConnection);
                    [[fallthrough]];
                case FINN_DESKTOP_V1_OPERATION_STATE:
                    for (const auto& w : server->workspace().windows()) {
                        if (!w.mapped || w.fullscreen) continue;
                        auto* top = server->toplevel_map_.value(w.id);
                        if (!top) continue;
                        const auto& g = w.target_geometry;
                        // Bound untrusted strings to fit one Wayland message.
                        const auto app = top->appId().left(256).toUtf8();
                        const auto title = QString::fromStdString(w.title).left(768).toUtf8();
                        finn_desktop_v1_send_window(r, w.id, app.constData(), title.constData(), g.x, g.y,
                                                    g.width, g.height, w.desktop_index, w.focused,
                                                    w.minimized, w.maximized);
                    }
                    return done();
                case FINN_DESKTOP_V1_OPERATION_CAPTURE:
                    return done(capture(r, output) ? "" : "Capture failed");
                case FINN_DESKTOP_V1_OPERATION_FOCUS: {
                    const auto* w = server->workspace().find_window(x);
                    if (!w || !w->mapped || w->fullscreen) return done("Window unavailable");
                    if (w->desktop_index >= 0 && w->desktop_index != server->currentDesktop())
                        server->switchDesktop(w->desktop_index);
                    server->focusWindow(x);
                    return done();
                }
                case FINN_DESKTOP_V1_OPERATION_POINTER:
                    if (x < 0 || y < 0 || x >= output->width() || y >= output->height() ||
                        (button > 2 && button != 4) || scroll < -50 || scroll > 50)
                        return done("Invalid pointer action");
                    pointer(output, x, y, button, scroll);
                    return done();
                case FINN_DESKTOP_V1_OPERATION_KEY: {
                    auto* seat = server->wayland_compositor_->defaultSeat();
                    if (!seat || !seat->keyboardFocus()) return done("No keyboard focus");
                    if (x < 1 || x > 127 || y < 0 || y > 31) return done("Invalid key");
                    key(output, x, y);
                    return done();
                }
                default:
                    return done("Unknown action");
            }
        }};
    wl_global_create(wayland_compositor_->display(), &finn_desktop_v1_interface, 2, this,
                     [](wl_client* client, void* data, uint32_t version, uint32_t id) {
                         auto* r = wl_resource_create(client, &finn_desktop_v1_interface, version, id);
                         if (!r) return wl_client_post_no_memory(client);
                         auto* subscription = new Subscription{static_cast<CompositorServer*>(data), {}};
                         wl_resource_set_implementation(r, &requests, subscription, [](wl_resource* resource) {
                             delete static_cast<Subscription*>(wl_resource_get_user_data(resource));
                         });
                     });
}
}  // namespace finn::comp
