// Implements FinnDesktopServices: async hardware, audio, network, bluetooth,
// MPRIS media, and power actions shared by finn-shell and Settings.

#include "system/desktop_services.hpp"

#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QDBusInterface>
#include <QDBusMessage>
#include <QDBusReply>
#include <QDir>
#include <QFile>
#include <QHostAddress>
#include <QNetworkInterface>
#include <QCoreApplication>
#include <QProcess>
#include <QProcessEnvironment>
#include <QRegularExpression>
#include <QStandardPaths>
#include <QTimer>
#include <algorithm>
#include <cmath>
#include <memory>

#include "session/client.hpp"
#include "system/nmcli_security.hpp"
#include <unistd.h>

namespace finn::sys {
namespace {

bool has_binary(const QString& name) {
    return !QStandardPaths::findExecutable(name).isEmpty();
}

/// Splits a `nmcli -t` colon-delimited line while unescaping `\:` and `\\`.
QStringList split_nmcli_terse_line(const QString& line) {
    QStringList fields;
    QString cur;
    cur.reserve(line.size());
    for (int i = 0; i < line.size(); ++i) {
        const QChar ch = line.at(i);
        if (ch == QLatin1Char('\\') && i + 1 < line.size()) {
            cur.append(line.at(++i));
        } else if (ch == QLatin1Char(':')) {
            fields.push_back(cur);
            cur.clear();
        } else {
            cur.append(ch);
        }
    }
    fields.push_back(cur);
    return fields;
}

}  // namespace

FinnDesktopServices& FinnDesktopServices::instance() {
    static FinnDesktopServices svc;
    return svc;
}

FinnDesktopServices::FinnDesktopServices(QObject* parent) : QObject(parent) {
    poll_timer_ = new QTimer(this);
    poll_timer_->setInterval(3000);
    connect(poll_timer_, &QTimer::timeout, this, &FinnDesktopServices::refreshAll);
    poll_timer_->start();

    // Coalesce continuous slider drags so PipeWire / backlight writes stay
    // smooth and never spawn a storm of child processes.
    volume_debounce_ = new QTimer(this);
    volume_debounce_->setSingleShot(true);
    volume_debounce_->setInterval(25);
    connect(volume_debounce_, &QTimer::timeout, this,
            &FinnDesktopServices::flushPendingVolume);

    keyboard_debounce_.setSingleShot(true);
    keyboard_debounce_.setInterval(35);
    connect(&keyboard_debounce_, &QTimer::timeout, this, [this] {
        if (!write_keyboard_light(pending_keyboard_))
            emit commandError(QCoreApplication::translate("FinnOS", "Could not change keyboard brightness"));
        keyboard_light_ = read_keyboard_light();
        emit stateUpdated();
    });
    brightness_debounce_ = new QTimer(this);
    brightness_debounce_->setSingleShot(true);
    brightness_debounce_->setInterval(20);
    connect(brightness_debounce_, &QTimer::timeout, this,
            &FinnDesktopServices::flushPendingBrightness);

    QTimer::singleShot(50, this, &FinnDesktopServices::refreshAll);
}

void FinnDesktopServices::runProbe(
    const QString& tag, const QString& program, const QStringList& args,
    std::function<void(int exit_code, const QString& out)> on_done) {
    if (in_flight_.contains(tag)) return;
    if (!has_binary(program)) {
        on_done(-1, {});
        return;
    }

    in_flight_.push_back(tag);
    auto* proc = new QProcess(this);
    auto env = QProcessEnvironment::systemEnvironment();
    // These utilities expose localized text rather than a structured API.
    env.insert(QStringLiteral("LC_ALL"), QStringLiteral("C"));
    proc->setProcessEnvironment(env);
    // A hung helper (e.g. nmcli waiting on an unresponsive NetworkManager)
    // must not wedge this probe tag forever: kill it after 15 s and let the
    // normal finish path clear the in-flight marker exactly once.
    auto done = std::make_shared<bool>(false);
    auto finish = [this, proc, tag, on_done, done](int code, const QString& out) {
        if (*done) return;
        *done = true;
        in_flight_.removeAll(tag);
        proc->deleteLater();
        on_done(code, out);
    };
    connect(proc, &QProcess::finished, this,
            [proc, finish](int code, QProcess::ExitStatus status) {
                const QString out =
                    QString::fromUtf8(proc->readAllStandardOutput()).trimmed();
                finish(status == QProcess::NormalExit ? code : -1, out);
            });
    connect(proc, &QProcess::errorOccurred, this,
            [finish](QProcess::ProcessError error) {
                if (error != QProcess::FailedToStart) return;
                finish(-1, {});
            });
    auto* watchdog = new QTimer(proc);
    watchdog->setSingleShot(true);
    watchdog->setInterval(15000);
    connect(watchdog, &QTimer::timeout, proc,
            [proc]() { proc->kill(); });
    proc->start(program, args);
    watchdog->start();
}

void FinnDesktopServices::refreshAll() {
    const AudioState prev_audio = audio_;
    const auto prev_keyboard = keyboard_light_;
    if (!keyboard_debounce_.isActive()) keyboard_light_ = read_keyboard_light();
    const BacklightInfo prev_backlight = backlight_;
    const BatteryInfo prev_battery = battery_;
    const NetworkState prev_network = network_;
    const BluetoothState prev_bluetooth = bluetooth_;
    const MediaState prev_media = media_;
    backlight_ = read_backlight();
    battery_ = read_battery();
    refreshAudio();
    refreshNetwork();
    refreshBluetooth();
    refreshMedia();
    // The 3 s poll used to emit unconditionally, forcing every bound
    // Settings/shell property to re-evaluate over identical values.
    // Signal only real changes; explicit actions emit directly.
    if (audio_ == prev_audio && keyboard_light_ == prev_keyboard && backlight_ == prev_backlight &&
        battery_ == prev_battery && network_ == prev_network &&
        bluetooth_ == prev_bluetooth && media_ == prev_media) {
        return;
    }
    emit stateUpdated();
}

void FinnDesktopServices::refreshAudio() {
    if (!has_binary(QStringLiteral("wpctl"))) {
        refreshPulseAudio({});
        return;
    }

    runProbe(QStringLiteral("wpctl_status"), QStringLiteral("wpctl"), {QStringLiteral("status")},
             [this](int code, const QString& out) {
        AudioState next;
        if (code != 0 || out.isEmpty()) {
            refreshPulseAudio(std::move(next));
            return;
        }
        next.backend = AudioBackend::WirePlumber;
        bool in_audio = false;
        bool in_sinks = false;
        static const QRegularExpression sink_re(
            QStringLiteral("^[^0-9*]*(\\*?)\\s*(\\d+)\\.\\s+(.+?)(?:\\s*\\[vol:.*\\])?$"));
        for (const QString& raw_line : out.split(QLatin1Char('\n'))) {
            const QString line = raw_line.trimmed();
            if (line == QLatin1String("Audio")) {
                in_audio = true;
                continue;
            }
            if (!in_audio) continue;
            if (line == QLatin1String("Video") || line == QLatin1String("Settings")) break;
            if (line.contains(QStringLiteral("Sinks:"))) {
                in_sinks = true;
                continue;
            }
            if (line.contains(QStringLiteral("Sources:")) || line.contains(QStringLiteral("Filters:")) ||
                line.contains(QStringLiteral("Streams:")) || line.contains(QStringLiteral("Devices:"))) {
                in_sinks = false;
                continue;
            }
            if (!in_sinks) continue;
            const auto match = sink_re.match(raw_line);
            if (!match.hasMatch()) continue;
            AudioSink sink;
            sink.is_default = match.captured(1) == QLatin1String("*");
            sink.id = match.captured(2).toInt();
            sink.name = match.captured(3).trimmed();
            if (sink.is_default) {
                next.default_sink_id = sink.id;
                next.sink_name = sink.name;
            }
            next.sinks.push_back(std::move(sink));
        }
        // A usable ALSA sink can appear before WirePlumber picks a default.
        if (next.default_sink_id < 0 && !next.sinks.isEmpty()) {
            next.default_sink_id = next.sinks.first().id;
            next.sink_name = next.sinks.first().name;
        }
        const QString target = next.default_sink_id >= 0 ? QString::number(next.default_sink_id)
                                                         : QStringLiteral("@DEFAULT_AUDIO_SINK@");
        runProbe(QStringLiteral("wpctl_vol"), QStringLiteral("wpctl"),
                 {QStringLiteral("get-volume"), target},
                 [this, next = std::move(next)](int volume_code, const QString& volume) mutable {
            static const QRegularExpression re(QStringLiteral("Volume:\\s*([0-9]+(?:\\.[0-9]+)?)"));
            const auto match = re.match(volume);
            if (volume_code != 0 || !match.hasMatch()) {
                refreshPulseAudio(std::move(next));
                return;
            }
            next.available = true;
            next.volume_percent = std::clamp(qRound(match.captured(1).toDouble() * 100.0), 0, 100);
            next.muted = volume.contains(QStringLiteral("MUTED"), Qt::CaseInsensitive);
            audio_ = std::move(next);
            emit stateUpdated();
        });
    });
}

void FinnDesktopServices::refreshPulseAudio(AudioState next) {
    runProbe(QStringLiteral("pactl_vol"), QStringLiteral("pactl"),
             {QStringLiteral("get-sink-volume"), QStringLiteral("@DEFAULT_SINK@")},
             [this, next = std::move(next)](int code, const QString& out) mutable {
        static const QRegularExpression re(QStringLiteral("(\\d+)%"));
        const auto match = re.match(out);
        if (code == 0 && match.hasMatch()) {
            next.backend = AudioBackend::Pulse;
            next.available = true;
            next.volume_percent = std::clamp(match.captured(1).toInt(), 0, 100);
        }
        audio_ = std::move(next);
        emit stateUpdated();
        if (audio_.backend == AudioBackend::Pulse) {
            runProbe(QStringLiteral("pactl_mute"), QStringLiteral("pactl"),
                     {QStringLiteral("get-sink-mute"), QStringLiteral("@DEFAULT_SINK@")},
                     [this](int mute_code, const QString& mute) {
                if (mute_code == 0 && audio_.backend == AudioBackend::Pulse) {
                    audio_.muted = mute.contains(QStringLiteral("yes"), Qt::CaseInsensitive);
                    emit stateUpdated();
                }
            });
        }
    });
}

QString FinnDesktopServices::wirePlumberTarget() const {
    return audio_.default_sink_id >= 0 ? QString::number(audio_.default_sink_id)
                                      : QStringLiteral("@DEFAULT_AUDIO_SINK@");
}

void FinnDesktopServices::refreshNetwork() {
    // Immediate local IPv4 summary and direct interface detection fallback
    // (works even when NetworkManager is not running, e.g. systemd-networkd / VM DHCP).
    QStringList ips;
    bool iface_wired_connected = false;
    QString iface_wired_label;
    bool iface_wifi_hw = false;

    for (const QNetworkInterface& iface : QNetworkInterface::allInterfaces()) {
        if (!iface.isValid() ||
            (iface.flags() & QNetworkInterface::IsLoopBack)) {
            continue;
        }
        const QString name = iface.name();
        const bool is_wifi = (iface.type() == QNetworkInterface::Wifi) ||
                             name.startsWith(QLatin1String("wl"));
        const bool is_eth = (iface.type() == QNetworkInterface::Ethernet) ||
                            name.startsWith(QLatin1String("en")) ||
                            name.startsWith(QLatin1String("eth"));
        if (is_wifi) iface_wifi_hw = true;

        if (!(iface.flags() & QNetworkInterface::IsUp)) continue;
        bool has_addr = false;
        for (const QNetworkAddressEntry& entry : iface.addressEntries()) {
            if (entry.ip().protocol() == QAbstractSocket::IPv4Protocol) {
                has_addr = true;
                ips << QStringLiteral("%1 (%2)").arg(entry.ip().toString(), name);
            } else if (entry.ip().protocol() == QAbstractSocket::IPv6Protocol &&
                       !entry.ip().isLinkLocal()) {
                has_addr = true;
            }
        }
        if (is_eth && (iface.flags() & QNetworkInterface::IsRunning) && has_addr) {
            iface_wired_connected = true;
            if (iface_wired_label.isEmpty()) iface_wired_label = name;
        }
    }
    network_.ipv4_summary = ips.join(QStringLiteral(", "));

    runProbe(
        QStringLiteral("nmcli_dev"), QStringLiteral("nmcli"),
        {QStringLiteral("-t"), QStringLiteral("-f"),
         QStringLiteral("DEVICE,TYPE,STATE,CONNECTION"), QStringLiteral("dev")},
        [this, iface_wired_connected, iface_wired_label, iface_wifi_hw](int code, const QString& out) {
            NetworkState next = network_;
            next.wifi_hardware = false;
            next.wired_connected = false;
            next.wired_label.clear();
            next.active_wifi_ssid.clear();
            if (code != 0) {
                next.nm_running = false;
                next.networks.clear();
                next.wifi_enabled = false;
                next.wifi_hardware = iface_wifi_hw;
                next.wired_connected = iface_wired_connected;
                next.wired_label = iface_wired_label;
                network_ = next;
                emit stateUpdated();
                return;
            }
            next.nm_running = true;
            for (const QString& line : out.split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
                const QStringList parts = split_nmcli_terse_line(line);
                if (parts.size() < 4) continue;
                const QString& dev = parts[0];
                const QString& type = parts[1];
                const QString& state = parts[2];
                const QString& conn = parts[3];
                if (type == QStringLiteral("wifi")) {
                    next.wifi_hardware = true;
                    if (state.startsWith(QStringLiteral("connected"))) {
                        next.active_wifi_ssid = conn;
                    }
                } else if (type == QStringLiteral("ethernet") &&
                           state.startsWith(QStringLiteral("connected"))) {
                    next.wired_connected = true;
                    next.wired_label =
                        conn.isEmpty() ? dev : QStringLiteral("%1 (%2)").arg(conn, dev);
                }
            }
            // If NetworkManager reports ethernet as unmanaged (e.g. systemd-networkd),
            // preserve the kernel interface check so Ethernet status is never lost.
            if (!next.wired_connected && iface_wired_connected) {
                next.wired_connected = true;
                next.wired_label = iface_wired_label;
            }
            network_ = next;
            emit stateUpdated();

            if (network_.wifi_hardware) {
                runProbe(
                    QStringLiteral("nmcli_radio"), QStringLiteral("nmcli"),
                    {QStringLiteral("-t"), QStringLiteral("-f"),
                     QStringLiteral("WIFI"), QStringLiteral("general")},
                    [this](int rcode, const QString& rout) {
                        if (rcode == 0 && network_.nm_running) {
                            network_.wifi_enabled =
                                rout.trimmed().compare(QStringLiteral("enabled"),
                                                       Qt::CaseInsensitive) == 0;
                            emit stateUpdated();
                        }
                    });
                runProbe(
                    QStringLiteral("nmcli_wifi"), QStringLiteral("nmcli"),
                    {QStringLiteral("-t"), QStringLiteral("-f"),
                     QStringLiteral("IN-USE,SSID,SIGNAL,SECURITY"),
                     QStringLiteral("dev"), QStringLiteral("wifi"),
                     QStringLiteral("list"), QStringLiteral("--rescan"),
                     QStringLiteral("auto")},
                    [this](int wcode, const QString& wout) {
                        if (wcode != 0 || !network_.nm_running) return;
                        QVector<WifiNetwork> list;
                        for (const QString& line :
                             wout.split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
                            const QStringList f = split_nmcli_terse_line(line);
                            if (f.size() < 4 || f[1].isEmpty()) continue;
                            WifiNetwork w;
                            w.active = (f[0] == QStringLiteral("*"));
                            w.ssid = f[1];
                            w.signal = f[2].toInt();
                            w.secured = nmcli_security_is_secured(f[3].toStdString());
                            list.push_back(std::move(w));
                        }
                        network_.networks = std::move(list);
                        emit stateUpdated();
                    });
            } else {
                network_.wifi_enabled = false;
                network_.networks.clear();
            }
        });
}

void FinnDesktopServices::refreshBluetooth() {
    runProbe(QStringLiteral("bt_show"), QStringLiteral("bluetoothctl"),
             {QStringLiteral("show")},
             [this](int code, const QString& out) {
                 BluetoothState next;
                 if (code == 0 && out.contains(QStringLiteral("Controller"))) {
                     next.available = true;
                     for (const QString& line : out.split(QLatin1Char('\n'))) {
                         const QString trimmed = line.trimmed();
                         if (trimmed.startsWith(QStringLiteral("Name:"))) {
                             next.controller_name =
                                 trimmed.mid(5).trimmed();
                         } else if (trimmed.startsWith(QStringLiteral("Powered:"))) {
                             next.powered =
                                 trimmed.mid(8).trimmed() == QStringLiteral("yes");
                         }
                     }
                 }
                 bluetooth_ = next;
                 emit stateUpdated();

                 if (bluetooth_.available && bluetooth_.powered) {
                     runProbe(
                         QStringLiteral("bt_devs"), QStringLiteral("bluetoothctl"),
                         {QStringLiteral("devices")},
                         [this](int dcode, const QString& dout) {
                             if (dcode != 0) return;
                             QVector<BluetoothDevice> devs;
                             for (const QString& line :
                                  dout.split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
                                 // Format: Device XX:XX:XX:XX:XX:XX Name
                                 const QString t = line.trimmed();
                                 if (!t.startsWith(QStringLiteral("Device "))) continue;
                                 const int sp = t.indexOf(QLatin1Char(' '), 7);
                                 if (sp < 0) continue;
                                 BluetoothDevice d;
                                 d.address = t.mid(7, sp - 7);
                                 d.name = t.mid(sp + 1).trimmed();
                                 d.paired = true;
                                 devs.push_back(std::move(d));
                             }
                             bluetooth_.devices = std::move(devs);
                             emit stateUpdated();
                         });
                 }
             });
}

void FinnDesktopServices::refreshMedia() {
    MediaState next;
    auto bus = QDBusConnection::sessionBus();
    if (!bus.isConnected()) {
        media_ = next;
        return;
    }
    const QDBusReply<QStringList> names = bus.interface()->registeredServiceNames();
    if (!names.isValid()) {
        media_ = next;
        return;
    }
    for (const QString& svc : names.value()) {
        if (!svc.startsWith(QStringLiteral("org.mpris.MediaPlayer2."))) continue;
        QDBusInterface player(svc, QStringLiteral("/org/mpris/MediaPlayer2"),
                              QStringLiteral("org.mpris.MediaPlayer2.Player"), bus);
        if (!player.isValid()) continue;
        const QString status = player.property("PlaybackStatus").toString();
        const QVariantMap meta = player.property("Metadata").toMap();
        next.active = true;
        next.playing = (status == QStringLiteral("Playing"));
        next.service_name = svc;
        next.player_identity = svc.mid(23);
        next.title = meta.value(QStringLiteral("xesam:title")).toString();
        const QStringList artists =
            meta.value(QStringLiteral("xesam:artist")).toStringList();
        next.artist = artists.join(QStringLiteral(", "));
        if (next.title.isEmpty()) next.title = next.player_identity;
        const qlonglong length_us = meta.value(QStringLiteral("mpris:length")).toLongLong();
        const qlonglong pos_us = player.property("Position").toLongLong();
        if (length_us > 0 && pos_us >= 0) {
            next.progress = std::clamp(static_cast<double>(pos_us) / static_cast<double>(length_us),
                                       0.0, 1.0);
        }
        break;
    }
    media_ = next;
}

void FinnDesktopServices::setVolumePercent(int percent) {
    const int p = std::clamp(percent, 0, 100);
    audio_.volume_percent = p;
    if (p > 0 && audio_.muted) {
        audio_.muted = false;
    }
    emit stateUpdated();
    pending_volume_ = p;
    if (!volume_debounce_->isActive()) {
        volume_debounce_->start();
    }
}

void FinnDesktopServices::flushPendingVolume() {
    if (pending_volume_ < 0) return;
    const int p = pending_volume_;
    pending_volume_ = -1;

    if (audio_.available && audio_.backend == AudioBackend::WirePlumber) {
        if (p > 0) {
            QProcess::startDetached(
                QStringLiteral("wpctl"),
                {QStringLiteral("set-mute"), wirePlumberTarget(),
                 QStringLiteral("0")});
        }
        const QString arg = QString::number(p / 100.0, 'f', 2);
        QProcess::startDetached(
            QStringLiteral("wpctl"),
            {QStringLiteral("set-volume"), QStringLiteral("-l"),
             QStringLiteral("1.0"), wirePlumberTarget(), arg});
        QTimer::singleShot(120, this, &FinnDesktopServices::refreshAudio);
        return;
    }
    if (audio_.available && audio_.backend == AudioBackend::Pulse) {
        QProcess::startDetached(
            QStringLiteral("pactl"),
            {QStringLiteral("set-sink-volume"), QStringLiteral("@DEFAULT_SINK@"),
             QStringLiteral("%1%").arg(p)});
        QTimer::singleShot(120, this, &FinnDesktopServices::refreshAudio);
    }
}

void FinnDesktopServices::setMuted(bool muted) {
    audio_.muted = muted;
    emit stateUpdated();
    if (audio_.available && audio_.backend == AudioBackend::WirePlumber) {
        QProcess::startDetached(
            QStringLiteral("wpctl"),
            {QStringLiteral("set-mute"), wirePlumberTarget(),
             muted ? QStringLiteral("1") : QStringLiteral("0")});
        QTimer::singleShot(120, this, &FinnDesktopServices::refreshAudio);
        return;
    }
    if (audio_.available && audio_.backend == AudioBackend::Pulse) {
        QProcess::startDetached(
            QStringLiteral("pactl"),
            {QStringLiteral("set-sink-mute"), QStringLiteral("@DEFAULT_SINK@"),
             muted ? QStringLiteral("1") : QStringLiteral("0")});
        QTimer::singleShot(120, this, &FinnDesktopServices::refreshAudio);
    }
}

void FinnDesktopServices::toggleMute() {
    setMuted(!audio_.muted);
}

void FinnDesktopServices::setDefaultAudioSink(int sinkId) {
    if (sinkId < 0 || !has_binary(QStringLiteral("wpctl"))) return;
    QProcess::startDetached(
        QStringLiteral("wpctl"),
        {QStringLiteral("set-default"), QString::number(sinkId)});
    audio_.default_sink_id = sinkId;
    for (auto& s : audio_.sinks) {
        s.is_default = (s.id == sinkId);
        if (s.is_default) audio_.sink_name = s.name;
    }
    emit stateUpdated();
    QTimer::singleShot(150, this, &FinnDesktopServices::refreshAudio);
}

void FinnDesktopServices::setKeyboardLight(int percent) {
    if (!keyboard_light_.available) return;
    pending_keyboard_ = std::clamp(percent, 0, 100);
    keyboard_light_.percent = pending_keyboard_;
    if (!keyboard_debounce_.isActive()) keyboard_debounce_.start();
    emit stateUpdated();
}

void FinnDesktopServices::setBrightnessPercent(int percent) {
    if (!backlight_.available) return;
    const int p = std::clamp(percent, 1, 100);
    backlight_.percent = p;
    emit stateUpdated();
    pending_brightness_ = p;
    if (!brightness_debounce_->isActive()) {
        brightness_debounce_->start();
    }
}

void FinnDesktopServices::flushPendingBrightness() {
    if (pending_brightness_ < 0) return;
    const int p = pending_brightness_;
    pending_brightness_ = -1;

    std::string err;
    if (write_backlight_percent(p, finn::kBacklightClassPath, &err)) {
        backlight_ = read_backlight();
        emit stateUpdated();
        return;
    }

    // Standard unprivileged Linux backlight API: systemd-logind Session.SetBrightness
    // works without root or custom setuid helpers when running in a logind session.
    const BacklightInfo info = read_backlight();
    if (info.available && info.max_brightness > 0) {
        const quint32 raw = static_cast<quint32>(std::clamp(
            static_cast<int>(std::lround(p * info.max_brightness / 100.0)),
            1, info.max_brightness));
        QDBusInterface session(
            QStringLiteral("org.freedesktop.login1"),
            QStringLiteral("/org/freedesktop/login1/session/auto"),
            QStringLiteral("org.freedesktop.login1.Session"),
            QDBusConnection::systemBus());
        if (session.isValid()) {
            const QDBusReply<void> reply = session.call(
                QStringLiteral("SetBrightness"),
                QStringLiteral("backlight"),
                QString::fromStdString(info.device),
                raw);
            if (reply.isValid()) {
                backlight_ = read_backlight();
                emit stateUpdated();
                return;
            }
        }
    }

    if (has_binary(QStringLiteral("brightnessctl"))) {
        QProcess::startDetached(QStringLiteral("brightnessctl"),
                                {QStringLiteral("set"),
                                 QStringLiteral("%1%").arg(p)});
        QTimer::singleShot(120, this, [this]() {
            backlight_ = read_backlight();
            emit stateUpdated();
        });
        return;
    }
    emit commandError(QString::fromStdString(err));
}

void FinnDesktopServices::setWifiEnabled(bool enabled) {
    if (!has_binary(QStringLiteral("nmcli"))) return;
    QProcess::startDetached(QStringLiteral("nmcli"),
                            {QStringLiteral("radio"), QStringLiteral("wifi"),
                             enabled ? QStringLiteral("on")
                                     : QStringLiteral("off")});
    QTimer::singleShot(300, this, &FinnDesktopServices::refreshNetwork);
}

void FinnDesktopServices::connectWifi(const QString& ssid,
                                      const QString& password) {
    if (ssid.trimmed().isEmpty()) {
        const QString msg = QStringLiteral("Wi-Fi network name is empty");
        emit commandError(msg);
        emit wifiConnectFinished(false, ssid, msg);
        return;
    }
    if (!has_binary(QStringLiteral("nmcli"))) {
        const QString msg = QStringLiteral("NetworkManager (nmcli) is not available");
        emit commandError(msg);
        emit wifiConnectFinished(false, ssid, msg);
        return;
    }
    if (wifi_connect_proc_ && wifi_connect_proc_->state() != QProcess::NotRunning) {
        const QString msg = QStringLiteral("A Wi-Fi connection is already in progress");
        emit commandError(msg);
        emit wifiConnectFinished(false, ssid, msg);
        return;
    }

    // Pass passphrases via `nmcli --ask` stdin rather than argv so secrets
    // never appear in `/proc/<pid>/cmdline`.
    QStringList args;
    if (!password.isEmpty()) {
        args << QStringLiteral("--ask");
    }
    args << QStringLiteral("dev") << QStringLiteral("wifi")
         << QStringLiteral("connect") << ssid;
    // Keep saved credentials scoped to the logged-in user.
    if (::geteuid() != 0)
        args << QStringLiteral("private") << QStringLiteral("yes");

    auto* proc = new QProcess(this);
    wifi_connect_proc_ = proc;
    // nmcli localizes human-readable output; keep machine parsing stable.
    QProcessEnvironment env = QProcessEnvironment::systemEnvironment();
    env.insert(QStringLiteral("LC_ALL"), QStringLiteral("C"));
    proc->setProcessEnvironment(env);
    // Association can hang indefinitely when NetworkManager or the driver
    // firmware stalls. Bound the attempt: kill nmcli after 30 s and report
    // a real failure instead of leaving the UI in "connecting" forever.
    auto timed_out = std::make_shared<bool>(false);
    auto* watchdog = new QTimer(proc);
    watchdog->setSingleShot(true);
    watchdog->setInterval(30000);
    connect(watchdog, &QTimer::timeout, proc, [proc, timed_out]() {
        *timed_out = true;
        proc->kill();
    });
    connect(proc, &QProcess::started, proc, [proc, password]() {
        if (!password.isEmpty()) {
            QByteArray secret = password.toUtf8();
            secret.append('\n');
            proc->write(secret);
            secret.fill('\0');
        }
        proc->closeWriteChannel();
    });
    connect(proc, &QProcess::finished, this,
            [this, proc, ssid, timed_out](int code, QProcess::ExitStatus status) {
                const QString err =
                    QString::fromUtf8(proc->readAllStandardError()).trimmed();
                const QString out =
                    QString::fromUtf8(proc->readAllStandardOutput()).trimmed();
                if (wifi_connect_proc_ == proc) wifi_connect_proc_ = nullptr;
                proc->deleteLater();
                const bool ok =
                    !*timed_out && status == QProcess::NormalExit && code == 0;
                if (ok) {
                    emit wifiConnectFinished(
                        true, ssid, QStringLiteral("Connected to %1").arg(ssid));
                } else {
                    const QString detail = !err.isEmpty() ? err : out;
                    const QString msg =
                        *timed_out
                            ? QStringLiteral("Timed out connecting to %1").arg(ssid)
                            : detail.isEmpty()
                                  ? QStringLiteral("Failed to connect to %1 (exit %2)")
                                        .arg(ssid)
                                        .arg(code)
                                  : detail;
                    emit commandError(msg);
                    emit wifiConnectFinished(false, ssid, msg);
                }
                refreshNetwork();
            });
    connect(proc, &QProcess::errorOccurred, this,
            [this, proc, ssid](QProcess::ProcessError error) {
                if (error != QProcess::FailedToStart) return;
                if (wifi_connect_proc_ == proc) wifi_connect_proc_ = nullptr;
                const QString msg = QStringLiteral("Failed to launch nmcli for %1").arg(ssid);
                proc->deleteLater();
                emit commandError(msg);
                emit wifiConnectFinished(false, ssid, msg);
            });
    proc->start(QStringLiteral("nmcli"), args);
    watchdog->start();
}

void FinnDesktopServices::setBluetoothPowered(bool powered) {
    if (!has_binary(QStringLiteral("bluetoothctl"))) return;
    QProcess::startDetached(QStringLiteral("bluetoothctl"),
                            {QStringLiteral("power"),
                             powered ? QStringLiteral("on")
                                     : QStringLiteral("off")});
    QTimer::singleShot(300, this, &FinnDesktopServices::refreshBluetooth);
}

void FinnDesktopServices::toggleBluetoothDevice(const QString& address,
                                                bool connect_dev) {
    if (!has_binary(QStringLiteral("bluetoothctl"))) return;
    QProcess::startDetached(QStringLiteral("bluetoothctl"),
                            {connect_dev ? QStringLiteral("connect")
                                         : QStringLiteral("disconnect"),
                             address});
    QTimer::singleShot(500, this, &FinnDesktopServices::refreshBluetooth);
}

void FinnDesktopServices::mediaPlayPause() {
    if (!media_.active || media_.service_name.isEmpty()) return;
    QDBusInterface player(media_.service_name,
                          QStringLiteral("/org/mpris/MediaPlayer2"),
                          QStringLiteral("org.mpris.MediaPlayer2.Player"));
    player.asyncCall(QStringLiteral("PlayPause"));
    QTimer::singleShot(150, this, &FinnDesktopServices::refreshMedia);
}

void FinnDesktopServices::mediaNext() {
    if (!media_.active || media_.service_name.isEmpty()) return;
    QDBusInterface player(media_.service_name,
                          QStringLiteral("/org/mpris/MediaPlayer2"),
                          QStringLiteral("org.mpris.MediaPlayer2.Player"));
    player.asyncCall(QStringLiteral("Next"));
    QTimer::singleShot(150, this, &FinnDesktopServices::refreshMedia);
}

void FinnDesktopServices::mediaPrevious() {
    if (!media_.active || media_.service_name.isEmpty()) return;
    QDBusInterface player(media_.service_name,
                          QStringLiteral("/org/mpris/MediaPlayer2"),
                          QStringLiteral("org.mpris.MediaPlayer2.Player"));
    player.asyncCall(QStringLiteral("Previous"));
    QTimer::singleShot(150, this, &FinnDesktopServices::refreshMedia);
}

bool FinnDesktopServices::triggerPowerAction(const QString& action) {
    finn::SessionClient client;
    std::string err;
    if (client.power_action(action.toStdString(), &err)) return true;
    emit commandError(QString::fromStdString(err));
    return false;
}

}  // namespace finn::sys
