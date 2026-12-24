// Public interface for finn-comp: FinnOS Qt 6 + Wayland Compositor.
// KWin-inspired architecture: WorkspaceModel + InputRouter + SceneStack +
// Qt Quick GPU Scene Graph (with Dual-Kawase blur) + Qt6WaylandCompositor
// (xdg-shell, xdg-decoration, text-input-v3, viewporter, layer/lock coordination).
//
// Contains ZERO app IDs; windows are managed purely through Wayland protocols.

#ifndef FINN_COMP_SERVER_HPP
#define FINN_COMP_SERVER_HPP

#include "comp/core/finger_scroll.hpp"
#include "comp/core/input_router.hpp"
#include "comp/core/pointer_morph.hpp"
#include "comp/core/scene_stack.hpp"
#include "comp/core/workspace_model.hpp"

#include <QVariantAnimation>
#include <QAbstractListModel>
#include <QElapsedTimer>
#include <QFileSystemWatcher>
#include <QHash>
#include <QImage>
#include <QObject>
#include <QPointer>
#include <QProcess>
#include <QRectF>
#include <QSet>
#include <QSocketNotifier>
#include <QString>
#include <QTimer>
#include <QVariantList>
#include <array>
#include <cstdint>
#include <memory>

#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
#include <QtWaylandCompositor/QWaylandQuickCompositor>
#include <QtWaylandCompositor/QWaylandQuickOutput>
#include <QtWaylandCompositor/QWaylandSurface>
#include <QtWaylandCompositor/QWaylandTextInputManagerV3>
#include <QtWaylandCompositor/QWaylandViewporter>
#include <QtWaylandCompositor/QWaylandXdgDecorationManagerV1>
#include <QtWaylandCompositor/QWaylandXdgPopup>
#include <QtWaylandCompositor/QWaylandXdgShell>
#include <QtWaylandCompositor/QWaylandXdgToplevel>
#include <QHash>
#endif

class QQmlApplicationEngine;
class QQuickWindow;

struct wl_protocol_logger;

struct libinput_device;

namespace finn::comp {

#ifdef FINN_HAVE_FRACTIONAL_SCALE
class FractionalScaleManager;
class PointerGesturesManager;
#endif

// Reactive QAbstractListModel exposing WorkspaceModel windows to CompositorScene.qml
class CompositorWindowListModel final : public QAbstractListModel {
    Q_OBJECT

public:
    enum Role {
        IdRole = Qt::UserRole + 1,
        TitleRole,
        XRole,
        YRole,
        WidthRole,
        HeightRole,
        OpacityRole,
        ScaleRole,
        FocusedRole,
        MaximizedRole,
        FullscreenRole,
        MinimizedRole,
        ServerDecoratedRole,
        ZIndexRole,
        DesktopIndexRole,
        SurfaceObjectRole,
        WindowGeometryRole,
        LayoutBaseRole,
        WantsBackdropBlurRole,
        BackdropInsetLeftRole,
        BackdropInsetRightRole,
        BackdropInsetTopRole,
        BackdropInsetBottomRole,
        BackdropRadiusRole,
    };

    explicit CompositorWindowListModel(WorkspaceModel* workspace,
                                       QObject* parent = nullptr);

    int rowCount(const QModelIndex& parent = QModelIndex()) const override;
    QVariant data(const QModelIndex& index, int role) const override;
    QHash<int, QByteArray> roleNames() const override;

    void bindSurfaceObject(std::uint64_t id, QObject* surface, const QRect& geometry);
    void setWindowGeometry(std::uint64_t id, const QRect& geometry);
    void unbindSurfaceObject(std::uint64_t id);
    void beginAddWindow();
    void endAddWindow();
    void beginRemoveWindow(int row);
    void endRemoveWindow();
    void syncAll();
    void syncWindowRoles();
    void syncGeometryFrames();

private:
    WorkspaceModel* workspace_ = nullptr;
    QHash<std::uint64_t, QPointer<QObject>> surface_objects_;
    QHash<std::uint64_t, QRect> window_geometries_;
};

class CompositorServer final : public QObject {
    Q_OBJECT

    Q_PROPERTY(bool eyeCare READ eyeCare NOTIFY stateChanged)
    Q_PROPERTY(bool darkTheme READ darkTheme NOTIFY stateChanged)
    Q_PROPERTY(double wallpaperDimOpacity READ wallpaperDimOpacity NOTIFY wallpaperDimChanged)
    Q_PROPERTY(double screenZoom READ screenZoom NOTIFY screenZoomChanged)
    Q_PROPERTY(double screenZoomX READ screenZoomX NOTIFY screenZoomChanged)
    Q_PROPERTY(double screenZoomY READ screenZoomY NOTIFY screenZoomChanged)
    Q_PROPERTY(bool reducedMotion READ reducedMotion NOTIFY stateChanged)
    Q_PROPERTY(bool sessionLocked READ sessionLocked NOTIFY stateChanged)
    Q_PROPERTY(bool overviewActive READ overviewActive NOTIFY stateChanged)
    Q_PROPERTY(int currentDesktop READ currentDesktop NOTIFY stateChanged)
    Q_PROPERTY(int desktopCount READ desktopCount NOTIFY stateChanged)
    Q_PROPERTY(QString formFactor READ formFactor NOTIFY stateChanged)
    Q_PROPERTY(QString socketPath READ socketPath CONSTANT)
    Q_PROPERTY(bool waylandActive READ waylandActive CONSTANT)
    Q_PROPERTY(bool softwareRenderer READ softwareRenderer CONSTANT)
    Q_PROPERTY(int backdropVersion READ backdropVersion NOTIFY backdropChanged)
    Q_PROPERTY(QVariantList overlayBlurRects READ overlayBlurRects NOTIFY overlayBlurRectsChanged)
    Q_PROPERTY(double cursorX READ cursorX NOTIFY cursorPositionChanged)
    Q_PROPERTY(double cursorY READ cursorY NOTIFY cursorPositionChanged)
    Q_PROPERTY(double cursorHotspotX READ cursorHotspotX NOTIFY cursorChanged)
    Q_PROPERTY(double cursorHotspotY READ cursorHotspotY NOTIFY cursorChanged)
    Q_PROPERTY(int cursorSize READ cursorSize NOTIFY cursorChanged)
    Q_PROPERTY(bool cursorVisible READ cursorVisible NOTIFY cursorChanged)
    Q_PROPERTY(int cursorVersion READ cursorVersion NOTIFY cursorChanged)
    Q_PROPERTY(double uiScale READ uiScale NOTIFY uiScaleChanged)
    Q_PROPERTY(int titlebarHeight READ titlebarHeight NOTIFY uiScaleChanged)
    Q_PROPERTY(QString cursorShapeName READ cursorShapeName NOTIFY cursorChanged)
    Q_PROPERTY(QVariantList activePopups READ activePopups NOTIFY popupsChanged)
    // Drag-to-edge snap preview ghost. Zone is a SnapZone value (0 none,
    // 1 maximize, 2 left, 3 right, 4-7 quarters); the rect is the landing
    // rectangle for the dragged window. Notified only when the zone
    // changes, never per pointer-motion event.
    Q_PROPERTY(bool snapPreviewActive READ snapPreviewActive NOTIFY snapPreviewChanged)
    Q_PROPERTY(int snapPreviewZone READ snapPreviewZone NOTIFY snapPreviewChanged)
    Q_PROPERTY(int snapPreviewX READ snapPreviewX NOTIFY snapPreviewChanged)
    Q_PROPERTY(int snapPreviewY READ snapPreviewY NOTIFY snapPreviewChanged)
    Q_PROPERTY(int snapPreviewWidth READ snapPreviewWidth NOTIFY snapPreviewChanged)
    Q_PROPERTY(int snapPreviewHeight READ snapPreviewHeight NOTIFY snapPreviewChanged)
    // Split-screen assist picker state, mirrored from WorkspaceModel.
    Q_PROPERTY(bool snapAssistActive READ snapAssistActive NOTIFY snapAssistChanged)
    Q_PROPERTY(quint64 snapAssistAnchorId READ snapAssistAnchorId NOTIFY snapAssistChanged)
    Q_PROPERTY(int snapAssistX READ snapAssistX NOTIFY snapAssistChanged)
    Q_PROPERTY(int snapAssistY READ snapAssistY NOTIFY snapAssistChanged)
    Q_PROPERTY(int snapAssistWidth READ snapAssistWidth NOTIFY snapAssistChanged)
    Q_PROPERTY(int snapAssistHeight READ snapAssistHeight NOTIFY snapAssistChanged)
    Q_PROPERTY(int snapAssistSlotIndex READ snapAssistSlotIndex NOTIFY snapAssistChanged)
    Q_PROPERTY(int snapAssistSlotCount READ snapAssistSlotCount NOTIFY snapAssistChanged)
    Q_PROPERTY(int snapAssistCandidateCount READ snapAssistCandidateCount NOTIFY snapAssistChanged)
    Q_PROPERTY(QVariantList snapAssistPlacedIds READ snapAssistPlacedIds NOTIFY snapAssistChanged)

public:
    explicit CompositorServer(QObject* parent = nullptr);
    ~CompositorServer() override;

    bool start(QQmlApplicationEngine* engine,
               const QString& socket_override = {},
               bool preview_mode = false);
    void attachOutputWindow(QQuickWindow* window);

    Q_INVOKABLE void setOutputSize(int width, int height);

    bool eyeCare() const { return eye_care_; }
    bool darkTheme() const { return dark_theme_; }
    double wallpaperDimOpacity() const { return wallpaper_dim_alpha_ / 255.0; }
    double screenZoom() const;
    double screenZoomX() const;
    double screenZoomY() const;
    bool reducedMotion() const { return workspace_.reduced_motion(); }
    bool sessionLocked() const { return session_locked_; }
    bool overviewActive() const { return workspace_.overview_active(); }
    int currentDesktop() const { return workspace_.current_desktop(); }
    int desktopCount() const { return workspace_.desktop_count(); }
    QString formFactor() const;
    QString socketPath() const { return socket_path_; }
    bool waylandActive() const;
    bool softwareRenderer() const;
    int backdropVersion() const { return backdrop_version_; }
    QVariantList overlayBlurRects() const { return overlay_blur_rects_; }
    QImage sampleBlurredBackdrop(quint64 excludeWindowId, const QRectF& screenRect) const;

    double cursorX() const { return cursor_x_; }
    double cursorY() const { return cursor_y_; }
    double cursorHotspotX() const;
    double cursorHotspotY() const;
    int cursorSize() const { return cursor_size_; }
    double uiScale() const { return ui_scale_; }
    int titlebarHeight() const { return WindowNode::titlebar_height(ui_scale_); }
    bool cursorVisible() const { return cursor_visible_; }
    int cursorVersion() const { return cursor_version_; }
    QString cursorShapeName() const;
    QVariantList activePopups() const { return active_popups_; }
    bool snapPreviewActive() const { return snap_preview_zone_ != SnapZone::None; }
    int snapPreviewZone() const { return static_cast<int>(snap_preview_zone_); }
    int snapPreviewX() const { return snap_preview_rect_.x; }
    int snapPreviewY() const { return snap_preview_rect_.y; }
    int snapPreviewWidth() const { return snap_preview_rect_.width; }
    int snapPreviewHeight() const { return snap_preview_rect_.height; }
    bool snapAssistActive() const { return workspace_.snap_assist_active(); }
    quint64 snapAssistAnchorId() const {
        return static_cast<quint64>(workspace_.snap_assist_anchor_id());
    }
    int snapAssistX() const { return workspace_.snap_assist_slot_rect().x; }
    int snapAssistY() const { return workspace_.snap_assist_slot_rect().y; }
    int snapAssistWidth() const { return workspace_.snap_assist_slot_rect().width; }
    int snapAssistHeight() const { return workspace_.snap_assist_slot_rect().height; }
    int snapAssistSlotIndex() const { return workspace_.snap_assist_slot_index(); }
    int snapAssistSlotCount() const { return workspace_.snap_assist_slot_count(); }
    int snapAssistCandidateCount() const { return snap_assist_candidate_count_; }
    QVariantList snapAssistPlacedIds() const {
        QVariantList out;
        if (!workspace_.snap_assist_active()) return out;
        for (const std::uint64_t id : workspace_.snap_assist_placed_ids()) {
            out.append(QVariant::fromValue(static_cast<quint64>(id)));
        }
        return out;
    }
    PointerMorphFrame evaluateCursorFrame() const { return pointer_morph_.evaluate(); }
    double cursorCustomBlend() const { return pointer_morph_.custom_blend(); }
    QImage customCursorImage() const { return custom_cursor_image_; }
    Q_INVOKABLE void setCursorShape(const QString& shapeName);

    WorkspaceModel& workspace() { return workspace_; }
    CompositorWindowListModel* windowModel() const { return window_model_; }

    // Trigger lock request file in /run/finn/state/lock-request (shared with finn-shell)
    Q_INVOKABLE void request_lock();
    Q_INVOKABLE void focusWindow(quint64 id);
    Q_INVOKABLE void closeWindow(quint64 id);
    Q_INVOKABLE void toggleMaximize(quint64 id);
    Q_INVOKABLE void minimizeWindow(quint64 id);
    Q_INVOKABLE void startWindowMove(quint64 id);
    Q_INVOKABLE void startWindowResize(quint64 id, int edges);
    Q_INVOKABLE void reportWindowMoved(quint64 id, int x, int y);
    Q_INVOKABLE void snapWindowLeft(quint64 id);
    Q_INVOKABLE void snapWindowRight(quint64 id);
    // Hover-maximize snap layouts (preset is a SnapLayoutPreset value) and
    // the split-screen picker actions. applySnapLayout snaps the window to
    // a layout's first slot and opens the picker for the rest.
    Q_INVOKABLE void applySnapLayout(quint64 id, int preset);
    Q_INVOKABLE void pickSnapAssistWindow(quint64 id);
    Q_INVOKABLE void cancelSnapAssist();
    Q_INVOKABLE void toggleOverview();
    Q_INVOKABLE void switchDesktop(int index);
    Q_INVOKABLE void handleShortcutKey(quint32 modifiers, quint32 keysym);
    Q_INVOKABLE void dispatchTrackpadSwipe(int fingers, double dx, double dy);
    Q_INVOKABLE void dispatchTrackpadPinch(int fingers, double scale);
    Q_INVOKABLE void noteUserActivity();

    bool eventFilter(QObject* watched, QEvent* event) override;

    static int read_auto_lock_minutes();

signals:
    void stateChanged();
    void shellActionRequested(const QString& action);
    void backdropChanged();
    void wallpaperDimChanged();
    void overlayBlurRectsChanged();
    void cursorPositionChanged();
    void screenZoomChanged();
    void cursorChanged();
    void uiScaleChanged();
    void popupsChanged();
    void snapPreviewChanged();
    void snapAssistChanged();

private:
    void pollSettingsAndIdle();
    void syncSettings();
    void updateWallpaperDimming(bool dim, bool reduced_motion);
    void setWallpaperDimAlpha(int alpha);
    QPointF desktopPoint(const QPointF& position) const;
    bool handleSystemKey(QEvent* event);
    bool handleScreenZoomKey(QEvent* event);
    void pollCaptureRequests();
    void pollWindowCommands();
    void pollWindowLayout();
    // Emits snapAssistChanged only when the assist signature (anchor,
    // slot rect, step, placed ids, candidate count) actually changed, so
    // QML bindings stay quiet while nothing relevant moved.
    void publishSnapAssist();
    void registerDesktopProtocol();
    void updateSnapPreview(SnapZone zone, std::uint64_t window_id);
    void clearSnapPreview();
    void applySnapZone(std::uint64_t window_id, SnapZone zone);
    void pollSessionLockFiles();
    void pollOverlayBlurRects();
    void pollDockTargets();
    void writePreviewThumbnail(std::uint64_t wid, const QImage& img, bool force = false);
    void captureWindowPreviewNow(std::uint64_t wid);
    void writeWindowStateFile();
    bool reloadWallpaperQuarter();
    void scheduleBackdropRefresh(std::uint64_t dirty_window_id = 0);
    void flushBackdropRefresh();
    void stepFrame();
    void ensureWaylandSocketPermissions();
    void startXwaylandIfEnabled();
    void executeShortcutAction(ShortcutAction act);
    void writeShellActionFile(const QString& action);
    void startLibinputGestures();
    void stopLibinputGestures();
    void handleLibinputEvents();
    void ensureCursorTemplates();
    bool classifyCursorImage(const QImage& img, int hot_x, int hot_y, PointerShape* out_shape);
    void applyCursorShape(PointerShape shape);
    void ensureFrameTimerRunning();
    void sendToplevelConfigure(std::uint64_t wid, bool resizing = false);
    void syncKeyboardFocus();
    std::uint64_t hitTestWindowAt(int x, int y) const;
    PointerShape cursorShapeForEdges(std::uint8_t edges) const;
    void updateResizeHoverCursor(double px, double py);
#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    void handleCursorSurfaceRequest(QWaylandSurface* surface, int hotspot_x, int hotspot_y);
    void syncWaylandCursorBuffer();
#endif

    enum class GrabMode { None, Move, Resize };
    struct InteractiveGrab {
        GrabMode mode = GrabMode::None;
        std::uint64_t window_id = 0;
        std::uint8_t resize_edges = ResizeEdgeNone;
        QPointF start_pointer;
        RectI start_geometry{};
        bool client_requested = false;
        bool pending_unmaximize = false;
        double anchor_ratio_x = 0.5;
        double anchor_offset_y = 18.0;
        bool moved = false;
    };
    InteractiveGrab grab_;
    bool resize_hover_active_ = false;
    QElapsedTimer resize_configure_clock_;
    SnapZone snap_preview_zone_ = SnapZone::None;
    RectI snap_preview_rect_{};
    int snap_assist_candidate_count_ = 0;
    struct SnapAssistSignature {
        bool active = false;
        quint64 anchor = 0;
        int x = 0, y = 0, w = 0, h = 0;
        int index = 0, count = 0, candidates = 0;
        QVariantList placed;
        bool operator==(const SnapAssistSignature&) const = default;
    };
    SnapAssistSignature snap_assist_signature_;

    WorkspaceModel workspace_;
    InputRouter input_router_;
    CompositorWindowListModel* window_model_ = nullptr;
    QPointer<QQuickWindow> output_window_;

    bool screen_zoom_enabled_ = false;
    int screen_zoom_level_ = 0;
    QSet<int> screen_zoom_keys_;
    QSet<int> system_keys_;
    int last_keyboard_light_ = 50;

    QString socket_path_;
    bool dark_theme_ = false;
    int wallpaper_dim_alpha_ = 0;
    int wallpaper_dim_target_ = -1;
    QVariantAnimation wallpaper_dimming_;
    bool session_locked_ = false;
    qint64 lock_owner_pid_ = 0;
    QElapsedTimer lock_owner_retry_;
    int auto_lock_minutes_ = 5;
    double pointer_speed_ = 1.0;
    double finger_speed_ = 1.0;
    double trackpad_speed_ = 0.85;
    double scroll_speed_ = 1.0;
    bool eye_care_ = false;
    bool tap_to_click_ = true;
    QSet<libinput_device*> touchpads_;
    bool natural_scroll_ = true;
    std::string kb_layout_ = "us";
    std::string kb_variant_;
    std::uint64_t last_activity_msec_ = 0;

    QTimer frame_timer_;
    QElapsedTimer frame_clock_;
    bool window_anim_dirty_ = false;
    QTimer settings_timer_;
    QTimer capture_timer_;
    QTimer watchdog_timer_;
    QTimer window_cmd_timer_;
    QFileSystemWatcher state_watcher_;
    QTimer backdrop_timer_;
    QTimer window_state_flush_timer_;
    QString configured_wallpaper_path_;
    QProcess* xwayland_proc_ = nullptr;

    QImage wallpaper_quarter_;
    QImage wallpaper_quarter_blurred_;
    QSize wallpaper_output_size_;
    QString wallpaper_path_cache_;
    qint64 wallpaper_mtime_cache_ = 0;
    bool wallpaper_dark_cache_ = false;
    QHash<std::uint64_t, QImage> surface_thumbs_;
    QHash<std::uint64_t, QSize> backdrop_analyzed_sizes_;
    QHash<std::uint64_t, std::uint64_t> preview_thumb_saved_ms_;
    QSet<std::uint64_t> preview_thumb_in_flight_;
    QSet<std::uint64_t> dirty_thumbs_;
    int backdrop_version_ = 0;
    // Memoised backdrop samples. Every input that changes a sample already
    // bumps backdrop_version_ (wallpaper reload, thumbnail refresh, dim
    // animation, window animation frames), and the key also carries the
    // wallpaper image identities, dark flag, and dim alpha, so a hit is
    // pixel-identical to recomputing. Cleared whenever the version moves on;
    // turns repeated paints of a static scene (each item otherwise re-blurs
    // and re-copies its slice every paint) into a lookup.
    struct BackdropCacheKey {
        int version = 0;
        quint64 exclude_id = 0;
        int x = 0, y = 0, w = 0, h = 0;
        quint64 wallpaper_key = 0;
        quint64 wallpaper_blurred_key = 0;
        int dim_alpha = 0;
        bool dark = false;
        bool operator==(const BackdropCacheKey&) const = default;
        friend size_t qHash(const BackdropCacheKey& k, size_t seed = 0) {
            size_t h = seed;
            h = h ^ qHash(k.version) ^ (0x9e3779b9u + (h << 6) + (h >> 2));
            h = h ^ qHash(k.exclude_id) ^ (0x9e3779b9u + (h << 6) + (h >> 2));
            h = h ^ qHash(k.x) ^ qHash(k.y) ^ qHash(k.w) ^ qHash(k.h);
            h = h ^ qHash(k.wallpaper_key) ^ qHash(k.wallpaper_blurred_key);
            h = h ^ qHash(k.dim_alpha) ^ qHash(k.dark);
            return h;
        }
    };
    mutable QHash<BackdropCacheKey, QImage> backdrop_cache_;
    mutable int backdrop_cache_version_ = -1;
    QVariantList overlay_blur_rects_;
    QByteArray blur_rects_raw_;
    QByteArray dock_targets_raw_;

    // Trackpad multi-finger gesture state (Qt NativeGesture / Touch + native libinput)
    int gesture_fingers_ = 0;
    double gesture_dx_ = 0.0;
    double gesture_dy_ = 0.0;
    double gesture_scale_ = 1.0;
    bool gesture_pinch_active_ = false;
    double pinch_zoom_accum_ = 0.0;
    double pinch_last_scale_ = 1.0;
    QPointF touch_start_center_;
    int touch_max_fingers_ = 0;
    Qt::MouseButtons libinput_buttons_ = Qt::NoButton;
    FingerScroll finger_scroll_x_;
    FingerScroll finger_scroll_y_;
    QSet<QString> libinput_qt_claimed_;
    void* libinput_ctx_ = nullptr;
    void* libinput_path_ctx_ = nullptr;
    QSet<QString> libinput_path_devices_;
    void* udev_ctx_ = nullptr;
    QSocketNotifier* libinput_notifier_ = nullptr;
    QSocketNotifier* libinput_path_notifier_ = nullptr;
    void* udev_monitor_ = nullptr;
    QSocketNotifier* udev_monitor_notifier_ = nullptr;
    void scanPointerDevices();

    // Compositor-managed Figma morphing pointer state
    PointerMorphController pointer_morph_;
    double cursor_x_ = 640.0;
    double cursor_y_ = 416.0;
    int cursor_size_ = 28;
    double ui_scale_ = 1.0;
    bool cursor_visible_ = true;
    int cursor_version_ = 0;
    QImage custom_cursor_image_;
    double custom_hot_x_ = 0.0;
    double custom_hot_y_ = 0.0;
    struct CursorTemplate {
        PointerShape shape = PointerShape::Default;
        std::array<float, 16 * 16> alpha{};
        double norm = 0.0;
        double hot_nx = 0.5;
        double hot_ny = 0.5;
    };
    std::vector<CursorTemplate> cursor_templates_;

#ifdef FINN_HAVE_QT_WAYLAND_COMPOSITOR
    wl_protocol_logger* modifier_observer_ = nullptr;
    std::uint32_t locked_modifiers_ = 0;
    bool caps_initialized_ = false;
    QWaylandQuickCompositor* wayland_compositor_ = nullptr;
    QWaylandQuickOutput* wayland_output_ = nullptr;
    QWaylandXdgShell* xdg_shell_ = nullptr;
    QWaylandXdgDecorationManagerV1* xdg_decoration_ = nullptr;
    QWaylandTextInputManagerV3* text_input_ = nullptr;
    QWaylandViewporter* viewporter_ = nullptr;
    QHash<std::uint64_t, QWaylandXdgToplevel*> toplevel_map_;
    QSet<std::uint64_t> detached_windows_;
    void detachToplevel(std::uint64_t wid);
    void removeDetachedWindows();
#ifdef FINN_HAVE_FRACTIONAL_SCALE
    std::unique_ptr<FractionalScaleManager> fractional_scale_;
#endif
#ifdef FINN_HAVE_POINTER_GESTURES
    std::unique_ptr<PointerGesturesManager> pointer_gestures_;
#endif
    void forwardClientPinch(int phase, int fingers, double dx, double dy,
                            double scale, double rotation, bool cancelled);
    QPointer<QWaylandSurface> cursor_surface_;
    int cursor_surface_hot_x_ = 0;
    int cursor_surface_hot_y_ = 0;
    struct PopupEntry {
        QWaylandXdgPopup* popup = nullptr;
        QPointer<QWaylandXdgSurface> xdg_surface;
        QPointer<QWaylandSurface> surface;
        QPointer<QWaylandXdgSurface> root;
        std::uint64_t root_id = 0;
        QPointF relative;
    };
    struct PopupTransform {
        double x = 0;
        double y = 0;
        double scale_x = 0;
        double scale_y = 0;
    };
    PopupTransform popupTransform(const PopupEntry& entry) const;
    QList<PopupEntry> popup_entries_;
    void rebuildActivePopups();
#endif
    std::uint64_t last_keyboard_focus_wid_ = 0;
    QVariantList active_popups_;
};

}  // namespace finn::comp

#endif  // FINN_COMP_SERVER_HPP
