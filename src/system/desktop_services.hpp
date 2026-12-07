// Unified asynchronous Qt6/QtDBus hardware & desktop services backend shared by
// finn-shell and Settings. Every probe reports real OS hardware/daemon state.

#ifndef FINN_SYSTEM_DESKTOP_SERVICES_HPP
#define FINN_SYSTEM_DESKTOP_SERVICES_HPP

#include <QObject>
#include <QString>
#include <QStringList>
#include <QVector>
#include <functional>

#include "system/sys_files.hpp"

class QProcess;
class QTimer;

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

class FinnDesktopServices final : public QObject {
    Q_OBJECT

public:
    explicit FinnDesktopServices(QObject* parent = nullptr);

    static FinnDesktopServices& instance();

    const AudioState& audio() const { return audio_; }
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
