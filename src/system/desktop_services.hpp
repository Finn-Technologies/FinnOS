// Unified asynchronous Qt6/QtDBus hardware & desktop services backend shared by
// finn-shell and Settings. Every probe reports real OS hardware/daemon state.

#ifndef FINN_SYSTEM_DESKTOP_SERVICES_HPP
#define FINN_SYSTEM_DESKTOP_SERVICES_HPP

#include <QObject>
#include <QTimer>
#include <QString>
#include <algorithm>
#include <cmath>
#include <QStringList>
#include <QVector>
#include <functional>

#include "system/sys_files.hpp"

class QProcess;

namespace finn::sys {

struct AudioSink {
    int id = -1;
    QString name;
    bool is_default = false;
};

enum class AudioBackend { None, WirePlumber, Pulse };

struct AudioState {
    AudioBackend backend = AudioBackend::None;
    bool available = false;
    bool muted = false;
    int volume_percent = 0;
    int default_sink_id = -1;
    QString sink_name;
    QVector<AudioSink> sinks;
};

struct WifiNetwork {
    QString ssid;
    int signal = 0;
    bool active = false;
    bool secured = false;
};

struct NetworkState {
    bool nm_running = false;
    bool wifi_hardware = false;
    bool wifi_enabled = false;
    bool wired_connected = false;
    QString wired_label;
    QString active_wifi_ssid;
    QString ipv4_summary;
    QVector<WifiNetwork> networks;
};

struct BluetoothDevice {
    QString address;
    QString name;
    bool connected = false;
    bool paired = false;
};

struct BluetoothState {
    bool available = false;
    bool powered = false;
    QString controller_name;
    QVector<BluetoothDevice> devices;
};

struct MediaState {
    bool active = false;
    bool playing = false;
    QString service_name;
    QString player_identity;
    QString title;
    QString artist;
    double progress = 0.0;
};

// Change detection for the 3 s poll: stateUpdated is emitted only when
// one of these actually moved, so Settings/shell bindings stop
// re-evaluating twenty times a minute over identical values.
inline bool operator==(const AudioState& a, const AudioState& b) {
    return a.backend == b.backend && a.available == b.available && a.muted == b.muted &&
           a.volume_percent == b.volume_percent && a.default_sink_id == b.default_sink_id &&
           a.sink_name == b.sink_name && a.sinks.size() == b.sinks.size() &&
           std::equal(a.sinks.begin(), a.sinks.end(), b.sinks.begin(),
                      [](const AudioSink& x, const AudioSink& y) {
                          return x.id == y.id && x.name == y.name && x.is_default == y.is_default;
                      });
}
inline bool operator==(const WifiNetwork& a, const WifiNetwork& b) {
    return a.ssid == b.ssid && a.signal == b.signal && a.active == b.active && a.secured == b.secured;
}
inline bool operator==(const NetworkState& a, const NetworkState& b) {
    return a.nm_running == b.nm_running && a.wifi_hardware == b.wifi_hardware &&
           a.wifi_enabled == b.wifi_enabled && a.wired_connected == b.wired_connected &&
           a.wired_label == b.wired_label && a.active_wifi_ssid == b.active_wifi_ssid &&
           a.ipv4_summary == b.ipv4_summary && a.networks.size() == b.networks.size() &&
           std::equal(a.networks.begin(), a.networks.end(), b.networks.begin());
}
inline bool operator==(const BluetoothDevice& a, const BluetoothDevice& b) {
    return a.address == b.address && a.name == b.name && a.connected == b.connected && a.paired == b.paired;
}
inline bool operator==(const BluetoothState& a, const BluetoothState& b) {
    return a.available == b.available && a.powered == b.powered &&
           a.controller_name == b.controller_name && a.devices.size() == b.devices.size() &&
           std::equal(a.devices.begin(), a.devices.end(), b.devices.begin());
}
inline bool operator==(const MediaState& a, const MediaState& b) {
    return a.active == b.active && a.playing == b.playing && a.service_name == b.service_name &&
           a.player_identity == b.player_identity && a.title == b.title && a.artist == b.artist &&
           std::abs(a.progress - b.progress) < 1e-9;
}
inline bool operator==(const BacklightInfo& a, const BacklightInfo& b) {
    return a.available == b.available && a.device == b.device &&
           a.brightness == b.brightness && a.max_brightness == b.max_brightness &&
           a.percent == b.percent;
}
inline bool operator==(const BatteryInfo& a, const BatteryInfo& b) {
    return a.available == b.available && a.name == b.name &&
           a.capacity_percent == b.capacity_percent && a.charging == b.charging &&
           a.discharging == b.discharging && a.ac_online == b.ac_online &&
           a.state == b.state && a.status_text == b.status_text;
}

class FinnDesktopServices final : public QObject {
    Q_OBJECT

public:
    explicit FinnDesktopServices(QObject* parent = nullptr);

    static FinnDesktopServices& instance();

    const AudioState& audio() const { return audio_; }
    const BacklightInfo& keyboardLight() const { return keyboard_light_; }
    const BacklightInfo& backlight() const { return backlight_; }
    const BatteryInfo& battery() const { return battery_; }
    const NetworkState& network() const { return network_; }
    const BluetoothState& bluetooth() const { return bluetooth_; }
    const MediaState& media() const { return media_; }

public slots:
    void refreshAll();
    void refreshAudio();
    void refreshNetwork();
    void refreshBluetooth();
    void refreshMedia();

    void setVolumePercent(int percent);
    void setMuted(bool muted);
    void toggleMute();
    void setDefaultAudioSink(int sinkId);
    void setKeyboardLight(int percent);
    void setBrightnessPercent(int percent);
    void setWifiEnabled(bool enabled);
    void connectWifi(const QString& ssid, const QString& password = {});
    void setBluetoothPowered(bool powered);
    void toggleBluetoothDevice(const QString& address, bool connect);
    void mediaPlayPause();
    void mediaNext();
    void mediaPrevious();
    bool triggerPowerAction(const QString& action);  // suspend, reboot, poweroff

signals:
    void stateUpdated();
    void commandError(const QString& message);
    void wifiConnectFinished(bool ok, const QString& ssid, const QString& message);

private:
    void runProbe(const QString& tag, const QString& program,
                  const QStringList& args,
                  std::function<void(int exit_code, const QString& out)> on_done);

    void refreshPulseAudio(AudioState next);
    QString wirePlumberTarget() const;
    void flushPendingVolume();
    void flushPendingBrightness();

    AudioState audio_;
    BacklightInfo backlight_;
    BacklightInfo keyboard_light_;
    QTimer keyboard_debounce_;
    int pending_keyboard_ = 0;
    BatteryInfo battery_;
    NetworkState network_;
    BluetoothState bluetooth_;
    MediaState media_;

    QTimer* poll_timer_ = nullptr;
    QTimer* volume_debounce_ = nullptr;
    QTimer* brightness_debounce_ = nullptr;
    int pending_volume_ = -1;
    int pending_brightness_ = -1;
    QStringList in_flight_;
    QProcess* wifi_connect_proc_ = nullptr;
};

}  // namespace finn::sys

#endif
