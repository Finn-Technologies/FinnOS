// ShellCorona: KDE Plasma-inspired unified System UI controller for finn-shell.
// Coordinates form-factor adaptation (Desktop, Tablet, Mobile, TV), app registry
// & Spotlight search, honest hardware/system status, receding Figma notifications,
// running window tracking, and real lock-screen authentication.

#ifndef FINN_SHELL_CORE_SHELL_CORONA_HPP
#define FINN_SHELL_CORE_SHELL_CORONA_HPP

#include "session/app_registry.hpp"
#include "shell/display_insets.hpp"
#include "shell/dock_rule.hpp"
#include "shell/popover_blur.hpp"
#include "shell/search.hpp"
#include "system/desktop_services.hpp"
#include "system/sys_files.hpp"
#include "ui/finn/form_factor.hpp"

#include <QAbstractListModel>
#include <QElapsedTimer>
#include <QFileSystemWatcher>
#include <QPointer>
#include <QObject>
#include <QProcess>
#include <QRectF>
#include <QString>
#include <QStringList>
#include <QTimer>
#include <QVariantList>
#include <QVariantMap>
#include <cstdint>
#include <vector>

class QQuickWindow;

namespace finn::shell {

struct NotificationItem {
    std::uint32_t id = 0;
    QString app_name;
    QString icon_name;
    QString summary;
    QString body;
    QString time_label;
    int timeout_ms = 5000;
};

struct TrackedWindowItem {
    QString id;
    QString title;
    QString app_id;
    bool activated = false;
    bool minimized = false;
    int x = 0;
    int y = 0;
    int width = 0;
    int height = 0;
};

class AppCatalogModel final : public QAbstractListModel {
    Q_OBJECT
    // Bumped on every catalog reload / pin / running change so QML bindings
    // that read catalog views (Start Menu favourites, folders, recents,
    // Spotlight recommendations) re-evaluate. Without this the bindings only
    // depend on Qt.uiLanguage and never refresh, so newly installed apps stay
    // invisible until the shell restarts or the language changes.
    Q_PROPERTY(int catalogVersion READ catalogVersion NOTIFY catalogChanged)

public:
    enum Role {
        IdRole = Qt::UserRole + 1,
        NameRole,
        IconRole,
        CategoryRole,
        NoteRole,
        SourceRole,
        InstalledRole,
        PinnedRole,
        RunningRole,
    };

    explicit AppCatalogModel(QObject* parent = nullptr);

    int rowCount(const QModelIndex& parent = QModelIndex()) const override;
    QVariant data(const QModelIndex& index, int role) const override;
    QHash<int, QByteArray> roleNames() const override;

    Q_INVOKABLE void reload();
    void setPinnedIds(const QStringList& pins);
    const QStringList& pinnedIds() const { return pinned_ids_; }
    void setRunningAppIds(const QStringList& running);

    const std::vector<finn::App>& apps() const { return apps_; }
    int catalogVersion() const { return catalog_version_; }

    Q_INVOKABLE QVariantList pinnedApps() const;
    Q_INVOKABLE QVariantList favoriteApps(int limit = 10) const;
    Q_INVOKABLE QVariantList categoryFolders() const;
    Q_INVOKABLE QVariantList appsInCategory(const QString& category) const;
    Q_INVOKABLE QVariantList recentApps(int limit = 8) const;
    Q_INVOKABLE QVariantList searchQuery(const QString& query) const;

signals:
    void catalogChanged();

private:
    QVariantMap toMap(const finn::App& app) const;

    std::vector<finn::App> apps_;
    int catalog_version_ = 0;
    QStringList pinned_ids_;
    QStringList running_ids_;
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

    Q_INVOKABLE quint32 push(const QString& appName, quint32 replacesId,
                             const QString& iconName, const QString& summary,
                             const QString& body, int timeoutMs = 5000);
    Q_INVOKABLE void dismiss(quint32 id);
    Q_INVOKABLE void clearAll();

signals:
    void countChanged();

private:
    std::vector<NotificationItem> items_;
    std::uint32_t next_id_ = 1;
};

class ShellCorona final : public QObject {
    Q_OBJECT

    Q_PROPERTY(bool waylandSession READ waylandSession CONSTANT)
    Q_PROPERTY(double outputScaleRatio READ outputScaleRatio NOTIFY windowsChanged)
    Q_PROPERTY(QString activePanel READ activePanel NOTIFY panelChanged)
    Q_PROPERTY(double notificationStackExpandProgress READ notificationStackExpandProgress NOTIFY notificationStackExpandProgressChanged)
    Q_PROPERTY(bool locked READ locked NOTIFY lockStateChanged)
    Q_PROPERTY(bool touchIdAvailable READ touchIdAvailable NOTIFY lockStateChanged)
    Q_PROPERTY(bool scanningTouchId READ scanningTouchId NOTIFY lockStateChanged)
    Q_PROPERTY(bool verifyingUnlock READ verifyingUnlock NOTIFY lockStateChanged)
    Q_PROPERTY(QString unlockError READ unlockError NOTIFY lockStateChanged)
    Q_PROPERTY(QString currentUser READ currentUser NOTIFY userChanged)
    Q_PROPERTY(QString currentDisplayName READ currentDisplayName NOTIFY userChanged)
    Q_PROPERTY(QVariantList userAccounts READ userAccounts NOTIFY userChanged)

    // Clock & Date
    Q_PROPERTY(QString dockDateText READ dockDateText NOTIFY clockChanged)
    Q_PROPERTY(QString dockTimeText READ dockTimeText NOTIFY clockChanged)
    Q_PROPERTY(QString lockDateText READ lockDateText NOTIFY clockChanged)
    Q_PROPERTY(QString lockTimeText READ lockTimeText NOTIFY clockChanged)

    // Honest hardware & system status (never fabricated when absent)
    Q_PROPERTY(bool wifiAvailable READ wifiAvailable NOTIFY statusChanged)
    Q_PROPERTY(bool wifiEnabled READ wifiEnabled NOTIFY statusChanged)
    Q_PROPERTY(QString wifiSsid READ wifiSsid NOTIFY statusChanged)
    Q_PROPERTY(bool wiredConnected READ wiredConnected NOTIFY statusChanged)
    Q_PROPERTY(QString wiredLabel READ wiredLabel NOTIFY statusChanged)
    Q_PROPERTY(QString networkIcon READ networkIcon NOTIFY statusChanged)
    Q_PROPERTY(QString networkTitle READ networkTitle NOTIFY statusChanged)
    Q_PROPERTY(QString networkSubtitle READ networkSubtitle NOTIFY statusChanged)
    Q_PROPERTY(bool networkActive READ networkActive NOTIFY statusChanged)
    Q_PROPERTY(bool bluetoothAvailable READ bluetoothAvailable NOTIFY statusChanged)
    Q_PROPERTY(bool bluetoothEnabled READ bluetoothEnabled NOTIFY statusChanged)
    Q_PROPERTY(QString bluetoothSubtitle READ bluetoothSubtitle NOTIFY statusChanged)
    Q_PROPERTY(bool audioAvailable READ audioAvailable NOTIFY statusChanged)
    Q_PROPERTY(double volumeLevel READ volumeLevel NOTIFY statusChanged)
    Q_PROPERTY(bool audioMuted READ audioMuted NOTIFY statusChanged)
    Q_PROPERTY(QString volumeIcon READ volumeIcon NOTIFY statusChanged)
    Q_PROPERTY(QString audioDeviceName READ audioDeviceName NOTIFY statusChanged)
    Q_PROPERTY(bool brightnessAvailable READ brightnessAvailable NOTIFY statusChanged)
    Q_PROPERTY(double brightnessLevel READ brightnessLevel NOTIFY statusChanged)
    Q_PROPERTY(bool batteryAvailable READ batteryAvailable NOTIFY statusChanged)
    Q_PROPERTY(int batteryPercent READ batteryPercent NOTIFY statusChanged)
    Q_PROPERTY(bool batteryCharging READ batteryCharging NOTIFY statusChanged)
    Q_PROPERTY(bool batteryDischarging READ batteryDischarging NOTIFY statusChanged)
    Q_PROPERTY(bool acOnline READ acOnline NOTIFY statusChanged)
    Q_PROPERTY(QString batteryIcon READ batteryIcon NOTIFY statusChanged)
    Q_PROPERTY(QString batteryText READ batteryText NOTIFY statusChanged)
    Q_PROPERTY(bool mediaAvailable READ mediaAvailable NOTIFY statusChanged)
    Q_PROPERTY(bool mediaPlaying READ mediaPlaying NOTIFY statusChanged)
    Q_PROPERTY(QString mediaTitle READ mediaTitle NOTIFY statusChanged)
    Q_PROPERTY(QString mediaArtist READ mediaArtist NOTIFY statusChanged)
    Q_PROPERTY(double mediaProgress READ mediaProgress NOTIFY statusChanged)

    // Open windows (foreign-toplevel) & live Dock taskbar items (pinned + unpinned open apps)
    Q_PROPERTY(QVariantList openWindows READ openWindows NOTIFY windowsChanged)
    Q_PROPERTY(QVariantList dockItems READ dockItems NOTIFY windowsChanged)
    // macOS global menu bar: the focused finn-darwin app's published menu
    // tree, rendered at the top of the screen by MacOSMenuBar.qml.
    Q_PROPERTY(bool macosMenuVisible READ macosMenuVisible NOTIFY macosMenuChanged)
    Q_PROPERTY(QString macosMenuAppName READ macosMenuAppName NOTIFY macosMenuChanged)
    Q_PROPERTY(int macosMenuPid READ macosMenuPid NOTIFY macosMenuChanged)
    Q_PROPERTY(QVariantList macosMenuItems READ macosMenuItems NOTIFY macosMenuChanged)
    // NSStatusItem menus published by finn-darwin (menu-bar apps), shown at
    // the right of the same top bar regardless of window focus.
    Q_PROPERTY(bool macosStatusVisible READ macosStatusVisible NOTIFY macosStatusChanged)
    Q_PROPERTY(int macosStatusPid READ macosStatusPid NOTIFY macosStatusChanged)
    Q_PROPERTY(QVariantList macosStatusItems READ macosStatusItems NOTIFY macosStatusChanged)
    // Transient popUpMenu* popup published by finn-darwin.
    Q_PROPERTY(bool macosPopupVisible READ macosPopupVisible NOTIFY macosPopupChanged)
    Q_PROPERTY(int macosPopupPid READ macosPopupPid NOTIFY macosPopupChanged)
    Q_PROPERTY(int macosPopupX READ macosPopupX NOTIFY macosPopupChanged)
    Q_PROPERTY(int macosPopupY READ macosPopupY NOTIFY macosPopupChanged)
    Q_PROPERTY(QVariantList macosPopupItems READ macosPopupItems NOTIFY macosPopupChanged)
    // True when a window reaches the taskbar: the dock then slides down to the
    // bottom edge and its glass surfaces unify into one full-width bar.
    Q_PROPERTY(bool dockDocked READ dockDocked NOTIFY dockDockedChanged)
    Q_PROPERTY(bool oobeActive READ oobeActive NOTIFY oobeActiveChanged)

    // Display notch / safe-area insets (false/0 on non-notched displays)
    Q_PROPERTY(int topLeftInset READ topLeftInset NOTIFY displayInsetsChanged)
    Q_PROPERTY(int topRightInset READ topRightInset NOTIFY displayInsetsChanged)
    Q_PROPERTY(bool hasNotch READ hasNotch NOTIFY displayInsetsChanged)
    Q_PROPERTY(int notchHeight READ notchHeight NOTIFY displayInsetsChanged)
    Q_PROPERTY(int notchWidth READ notchWidth NOTIFY displayInsetsChanged)

public:
    explicit ShellCorona(QObject* parent = nullptr);
    ~ShellCorona() override;

    bool oobeActive() const { return oobe_active_; }
    int topLeftInset() const { return display_insets_.left_margin; }
    int topRightInset() const { return display_insets_.right_margin; }
    bool hasNotch() const { return display_insets_.has_notch; }
    int notchHeight() const { return display_insets_.logical_top_inset(); }
    int notchWidth() const { return display_insets_.logical_notch_width(); }

    void refreshLanguage();
    AppCatalogModel* appModel() const { return app_model_; }
    NotificationListModel* notificationModel() const { return notif_model_; }

    bool waylandSession() const;
    double outputScaleRatio() const;
    void attachWindow(QQuickWindow* window);
    void updateInputRegion();
    void publishBlurRects();

    QString activePanel() const { return active_panel_; }
    double notificationStackExpandProgress() const { return notification_stack_expand_progress_; }
    bool locked() const { return locked_; }
    bool touchIdAvailable() const { return touch_id_available_; }
    bool scanningTouchId() const { return touch_id_available_ && touch_id_proc_; }
    bool verifyingUnlock() const { return verifying_unlock_; }
    QString unlockError() const { return unlock_error_; }
    QString currentUser() const { return selected_user_; }
    QString currentDisplayName() const { return selected_display_name_; }
    QVariantList userAccounts() const { return user_accounts_; }

    QString dockDateText() const { return dock_date_text_; }
    QString dockTimeText() const { return dock_time_text_; }
    QString lockDateText() const { return lock_date_text_; }
    QString lockTimeText() const { return lock_time_text_; }

    bool wifiAvailable() const { return wifi_available_; }
    bool wifiEnabled() const { return wifi_enabled_; }
    QString wifiSsid() const { return wifi_ssid_; }
    bool wiredConnected() const { return wired_connected_; }
    QString wiredLabel() const { return wired_label_; }
    QString networkIcon() const;
    QString networkTitle() const;
    QString networkSubtitle() const;
    bool networkActive() const;
    bool bluetoothAvailable() const { return bt_available_; }
    bool bluetoothEnabled() const { return bt_enabled_; }
    QString bluetoothSubtitle() const { return bt_subtitle_; }
    bool audioAvailable() const { return audio_available_; }
    double volumeLevel() const { return volume_level_; }
    bool audioMuted() const { return audio_muted_; }
    QString volumeIcon() const;
    QString audioDeviceName() const { return audio_device_name_; }
    bool brightnessAvailable() const { return brightness_available_; }
    double brightnessLevel() const { return brightness_level_; }
    bool batteryAvailable() const { return battery_available_; }
    int batteryPercent() const { return battery_percent_; }
    bool batteryCharging() const { return battery_charging_; }
    bool batteryDischarging() const { return battery_discharging_; }
    bool acOnline() const { return ac_online_; }
    QString batteryIcon() const;
    QString batteryText() const { return battery_text_; }
    bool mediaAvailable() const { return media_available_; }
    bool mediaPlaying() const { return media_playing_; }
    QString mediaTitle() const { return media_title_; }
    QString mediaArtist() const { return media_artist_; }
    double mediaProgress() const { return media_progress_; }

    QVariantList openWindows() const;
    QVariantList dockItems() const;
    bool dockDocked() const;

    bool macosMenuVisible() const { return macos_menu_visible_; }
    QString macosMenuAppName() const { return macos_menu_app_name_; }
    int macosMenuPid() const { return macos_menu_pid_; }
    QVariantList macosMenuItems() const { return macos_menu_items_; }
    bool macosStatusVisible() const { return macos_status_visible_; }
    int macosStatusPid() const { return macos_status_pid_; }
    QVariantList macosStatusItems() const { return macos_status_items_; }
    bool macosPopupVisible() const { return macos_popup_visible_; }
    int macosPopupPid() const { return macos_popup_pid_; }
    int macosPopupX() const { return macos_popup_x_; }
    int macosPopupY() const { return macos_popup_y_; }
    QVariantList macosPopupItems() const { return macos_popup_items_; }

    // Shell actions callable from SystemUI QML across Desktop/Tablet/Mobile/TV
    Q_INVOKABLE void triggerMacosMenuItem(const QString& path);
    Q_INVOKABLE void setMacosMenuOpen(bool open);
    Q_INVOKABLE void dismissMacosPopup();
    Q_INVOKABLE void togglePanel(const QString& panelName);
    Q_INVOKABLE void openPanel(const QString& panelName);
    Q_INVOKABLE void closePanels();
    Q_INVOKABLE void registerPopoverBlur(QQuickItem* panel, QQuickItem* surface, qreal radius);
    Q_INVOKABLE bool copyToClipboard(const QString& text);
    Q_INVOKABLE void setHoverBlurRect(double x, double y, double w, double h, double radius);
    Q_INVOKABLE void clearHoverBlurRect();
    Q_INVOKABLE void setDockProgress(double progress);
    Q_INVOKABLE void setNotificationStackExpandProgress(double progress);

    Q_INVOKABLE void launchApp(const QString& appId);
    Q_INVOKABLE void handleDockAppClick(const QString& appId, const QString& windowId);
    Q_INVOKABLE void pinApp(const QString& appId);
    Q_INVOKABLE void unpinApp(const QString& appId);
    Q_INVOKABLE void togglePinApp(const QString& appId);
    Q_INVOKABLE bool isAppPinned(const QString& appId) const;
    Q_INVOKABLE void movePinnedApp(int fromIndex, int toIndex);
    Q_INVOKABLE void closeAllAppWindows(const QString& appId);
    Q_INVOKABLE void openTarget(const QString& target);
    Q_INVOKABLE void openSettings(const QString& pageId = {});
    Q_INVOKABLE void activateWindow(const QString& windowId);
    Q_INVOKABLE void closeWindow(const QString& windowId);
    Q_INVOKABLE QString windowThumbUrl(const QString& windowId) const;

    Q_INVOKABLE void toggleWifi();
    Q_INVOKABLE void handleNetworkTileClick();
    Q_INVOKABLE void toggleBluetooth();
    Q_INVOKABLE void setVolume(double level01);
    Q_INVOKABLE void toggleMute();
    Q_INVOKABLE void setBrightness(double level01);
    Q_INVOKABLE void mediaPrev();
    Q_INVOKABLE void mediaPlayPause();
    Q_INVOKABLE void mediaNext();

    Q_INVOKABLE void lockNow();
    Q_INVOKABLE void attemptTouchId();
    Q_INVOKABLE void attemptUnlock(const QString& password);
    Q_INVOKABLE void reboot();
    Q_INVOKABLE void powerOff();

    void startSystemIntegration();

signals:
    void panelChanged();
    void lockStateChanged();
    void unlockFailedShake();
    void userChanged();
    void clockChanged();
    void statusChanged();
    void windowsChanged();
    void dockDockedChanged();
    void notificationStackExpandProgressChanged();
    void macosMenuChanged();
    void macosStatusChanged();
    void macosPopupChanged();
    void oobeActiveChanged();
    void displayInsetsChanged();
    void desktopContextMenuRequested(int x, int y);

private:
    void updateClock();
    void refreshHardwareStatus();
    void syncFromDesktopServices();
    void pollOpenWindows();
    void pollMacosMenu();
    void pollMacosStatus();
    void pollMacosPopup();
    void yieldOverlayFocus();
    void sendWindowCommand(const QString& verb, const QString& argument);
    void loadUsers();
    void setupLockWatchers();
    void setupCatalogWatchers();
    void maybeLaunchFirstBootOobe();
    void consumeLockRequest();
    void pollOtaStatus();
    void runTouchId(bool probe);
    void cancelTouchId();
    bool touch_id_available_ = false;
    QPointer<QProcess> touch_id_proc_;
    void finishUnlockSuccess();
    void finishUnlockFailure(const QString& reason);

    AppCatalogModel* app_model_ = nullptr;
    NotificationListModel* notif_model_ = nullptr;

    QString active_panel_;
    double notification_stack_expand_progress_ = 0.0;
    bool locked_ = false;
    bool verifying_unlock_ = false;
    QString unlock_error_;

    QString selected_user_;
    QString selected_display_name_;
    QVariantList user_accounts_;

    QString dock_date_text_;
    QString dock_time_text_;
    QString lock_date_text_;
    QString lock_time_text_;

    finn::sys::FinnDesktopServices services_;

    bool wifi_available_ = false;
    bool wifi_enabled_ = false;
    QString wifi_ssid_ = QStringLiteral("Unavailable");
    bool wired_connected_ = false;
    QString wired_label_;
    bool bt_available_ = false;
    bool bt_enabled_ = false;
    QString bt_subtitle_ = QStringLiteral("Unavailable");
    bool audio_available_ = false;
    double volume_level_ = 0.0;
    bool audio_muted_ = false;
    QString audio_device_name_;
    bool brightness_available_ = false;
    double brightness_level_ = 0.0;
    bool battery_available_ = false;
    int battery_percent_ = 0;
    bool battery_charging_ = false;
    bool battery_discharging_ = false;
    bool ac_online_ = true;
    QString battery_text_ = QStringLiteral("Plugged in");
    bool media_available_ = false;
    bool media_playing_ = false;
    QString media_title_ = QStringLiteral("No media playing");
    QString media_artist_;
    double media_progress_ = 0.0;

    std::vector<TrackedWindowItem> open_windows_;
    QVariantList macos_menu_items_;
    QString macos_menu_app_name_;
    int macos_menu_pid_ = 0;
    QString macos_menu_window_id_;
    QElapsedTimer macos_menu_focus_loss_;
    bool macos_menu_visible_ = false;
    bool macos_menu_dropdown_open_ = false;
    QByteArray macos_menu_raw_;
    QVariantList macos_status_items_;
    int macos_status_pid_ = 0;
    bool macos_status_visible_ = false;
    QByteArray macos_status_raw_;
    QVariantList macos_popup_items_;
    int macos_popup_pid_ = 0;
    int macos_popup_x_ = 0;
    int macos_popup_y_ = 0;
    bool macos_popup_visible_ = false;
    QByteArray macos_popup_raw_;
    QString macos_popup_dismissed_key_;
    int compositor_out_w_ = 0;
    int compositor_out_h_ = 0;

    QTimer clock_timer_;
    QTimer status_timer_;
    QTimer windows_timer_;
    QTimer catalog_reload_timer_;
    QTimer ota_timer_;
    QString notified_ota_version_;
    bool notified_ota_pending_ = false;
    QFileSystemWatcher lock_watcher_;
    QFileSystemWatcher catalog_watcher_;
    QStringList catalog_watch_targets_;
    QPointer<QProcess> auth_proc_;
    QPointer<QProcess> oobe_proc_;
    bool oobe_active_ = false;
    QRectF hover_blur_rect_;
    double hover_blur_radius_ = 0.0;
    std::vector<PopoverBlur> popover_blurs_;
    double dock_progress_ = 0.0;
    QByteArray dock_targets_raw_;
    QByteArray blur_rects_raw_;
    QPointer<QQuickWindow> shell_window_;
    void refreshDisplayInsets();
    DisplayInsets display_insets_;
};

}  // namespace finn::shell

#endif  // FINN_SHELL_CORE_SHELL_CORONA_HPP
