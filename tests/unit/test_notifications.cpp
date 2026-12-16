// Notification model + org.freedesktop.Notifications service.
// Logic is driven directly; the bus round-trip at the end runs only when a
// session bus is reachable (dbus-run-session) and says so when it is not.

#include "shell/core/notification_service.hpp"

#include <QCoreApplication>
#include <QDBusConnection>
#include <QDBusInterface>
#include <QDBusReply>
#include <QEventLoop>
#include <QTimer>
#include <cassert>
#include <cstdio>
#include <vector>

using namespace finn::shell;

namespace {

struct Closed {
    quint32 id;
    quint32 reason;
};

// Receives NotificationClosed from the bus, as an application would.
class BusClosedReceiver final : public QObject {
    Q_OBJECT
public:
    std::vector<Closed> seen;
public slots:
    void onClosed(uint id, uint reason) { seen.push_back({id, reason}); }
};

void wait(int ms) {
    QEventLoop loop;
    QTimer::singleShot(ms, &loop, &QEventLoop::quit);
    loop.exec();
}

QVariantMap urgency(int level) {
    return {{QStringLiteral("urgency"), QVariant::fromValue<uchar>(static_cast<uchar>(level))}};
}

void testAgeLabels() {
    assert(notificationAgeLabel(-5) == "now");
    assert(notificationAgeLabel(59) == "now");
    assert(notificationAgeLabel(60) == "1m");
    assert(notificationAgeLabel(59 * 60 + 59) == "59m");
    assert(notificationAgeLabel(3600) == "1h");
    assert(notificationAgeLabel(23 * 3600 + 3599) == "23h");
    assert(notificationAgeLabel(48 * 3600) == "2d");
}

void testText() {
    assert(plainNotificationText("  <b>Bold</b> &amp; <i>plain</i>  ", 100) == "Bold & plain");
    assert(plainNotificationText("a<br/>b<BR>c", 100) == "a\nb\nc");
    assert(plainNotificationText("<a href=\"x\">link</a><img src=\"http://e/x.png\"/>", 100) == "link");
    // Text that is not one of the allowed tags is content, not markup.
    assert(plainNotificationText("1 < 2 and 3 > 2", 100) == "1 < 2 and 3 > 2");
    assert(plainNotificationText("&lt;b&gt;", 100) == "<b>");
    assert(plainNotificationText("&amp;lt;", 100) == "&lt;");
    const QString cut = plainNotificationText(QString(500, QLatin1Char('x')), 20);
    assert(cut.size() == 20 && cut.endsWith(QChar(0x2026)));
    assert(plainNotificationText("", 20).isEmpty());
}

void testIcons() {
    assert(notificationIconName("files", {}) == "files");
    assert(notificationIconName("dialog-information", {}) == "dialog-information");
    // Untrusted clients cannot point the shell at files or the network.
    assert(notificationIconName("/etc/passwd", {}) == "info");
    assert(notificationIconName("file:///tmp/x.png", {}) == "info");
    assert(notificationIconName("https://example.com/i.png", {}) == "info");
    assert(notificationIconName("../secret", {}) == "info");
    assert(notificationIconName(QString(200, QLatin1Char('a')), {}) == "info");
    const QVariantMap entry{{"desktop-entry", "org.example.App.desktop"}};
    assert(notificationIconName("", entry) == "org.example.App");
    assert(notificationIconName("/bad", entry) == "org.example.App");
    assert(notificationIconName("", {}) == "info");
}

void testModelIdsAndReplacement() {
    NotificationListModel model;
    std::vector<Closed> closed;
    QObject::connect(&model, &NotificationListModel::closed,
                     [&](quint32 id, quint32 reason) { closed.push_back({id, reason}); });

    const quint32 a = model.push("App", 0, "files", "one", "body", 0);
    const quint32 b = model.push("App", 0, "files", "two", "body", 0);
    assert(a != 0 && b != 0 && a != b && model.count() == 2);
    // Newest first.
    assert(model.data(model.index(0), NotificationListModel::SummaryRole) == "two");

    // Replacement keeps id and position and does not add a row.
    assert(model.push("App", a, "files", "one v2", "new body", 0) == a);
    assert(model.count() == 2);
    assert(model.data(model.index(1), NotificationListModel::SummaryRole) == "one v2");
    assert(model.data(model.index(1), NotificationListModel::TimeRole) == "now");

    // An unknown replaces_id never lets a client choose an id.
    const quint32 c = model.push("App", 9999, "files", "three", "", 0);
    assert(c != 9999 && c != a && c != b && model.count() == 3);
    const quint32 d = model.push("App", 0, "files", "four", "", 0);
    assert(d != c && d != 9999);

    // Defaults for missing fields.
    const quint32 e = model.push("", 0, "", "five", "", 0);
    assert(model.data(model.index(0), NotificationListModel::AppNameRole) == "FinnOS");
    assert(model.data(model.index(0), NotificationListModel::IconRole) == "info");

    assert(model.close(e, NotificationCloseReason::Closed));
    assert(!model.close(e, NotificationCloseReason::Closed));
    assert(closed.size() == 1 && closed[0].id == e && closed[0].reason == 3);

    model.dismiss(a);
    assert(closed.size() == 2 && closed[1].id == a && closed[1].reason == 2);
    model.dismiss(a);  // already gone: no second signal
    assert(closed.size() == 2);

    const int remaining = model.count();
    model.clearAll();
    assert(model.count() == 0);
    assert(static_cast<int>(closed.size()) == 2 + remaining);
    assert(closed.back().reason == 2);
}

void testModelExpiry() {
    NotificationListModel model;
    std::vector<Closed> closed;
    QObject::connect(&model, &NotificationListModel::closed,
                     [&](quint32 id, quint32 reason) { closed.push_back({id, reason}); });

    const quint32 brief = model.push("App", 0, "files", "brief", "", 40);
    const quint32 sticky = model.push("App", 0, "files", "sticky", "", 0);
    wait(120);
    assert(!model.contains(brief) && model.contains(sticky));
    assert(closed.size() == 1 && closed[0].id == brief && closed[0].reason == 1);

    // Replacing with a longer timeout must cancel the earlier post's expiry.
    const quint32 id = model.push("App", 0, "files", "v1", "", 40);
    model.push("App", id, "files", "v2", "", 400);
    wait(120);
    assert(model.contains(id));
    // Replacing with "never" does too.
    model.push("App", id, "files", "v3", "", 0);
    wait(450);
    assert(model.contains(id));
    // Dismissed before the timer fires: the timer must not report a second close.
    const quint32 gone = model.push("App", 0, "files", "gone", "", 40);
    model.dismiss(gone);
    const std::size_t before = closed.size();
    wait(120);
    assert(closed.size() == before);
    model.clearAll();
}

void testModelCapEvictsOldest() {
    NotificationListModel model;
    std::vector<Closed> closed;
    QObject::connect(&model, &NotificationListModel::closed,
                     [&](quint32 id, quint32 reason) { closed.push_back({id, reason}); });
    const quint32 oldest = model.push("App", 0, "files", "0", "", 0);
    for (std::size_t i = 1; i < kMaxNotifications; ++i) model.push("App", 0, "files", "n", "", 0);
    assert(model.count() == static_cast<int>(kMaxNotifications) && closed.empty());
    model.push("App", 0, "files", "overflow", "", 0);
    assert(model.count() == static_cast<int>(kMaxNotifications));
    assert(!model.contains(oldest));
    assert(closed.size() == 1 && closed[0].id == oldest && closed[0].reason == 4);
    model.clearAll();
}

void testService() {
    NotificationListModel model;
    NotificationService service(&model);
    std::vector<Closed> closed;
    QObject::connect(&service, &NotificationService::notificationClosed,
                     [&](quint32 id, quint32 reason) { closed.push_back({id, reason}); });

    assert(service.getCapabilities() == QStringList{"body"});

    const quint32 id = service.notify("Mail", 0, "mail", "<b>Hi</b>", "x &amp; y", {}, {}, 0);
    assert(id != 0 && model.count() == 1);
    assert(model.data(model.index(0), NotificationListModel::SummaryRole) == "Hi");
    assert(model.data(model.index(0), NotificationListModel::BodyRole) == "x & y");
    assert(model.data(model.index(0), NotificationListModel::IconRole) == "mail");

    assert(service.notify("Mail", id, "mail", "Hi again", "", {}, {}, 0) == id);
    assert(model.count() == 1);

    // Untrusted sizes are bounded.
    service.notify(QString(500, QLatin1Char('a')), 0, "", QString(5000, QLatin1Char('s')),
                   QString(5000, QLatin1Char('b')), {}, {}, 0);
    assert(model.data(model.index(0), NotificationListModel::SummaryRole).toString().size()
           == kMaxNotificationSummaryChars);
    assert(model.data(model.index(0), NotificationListModel::BodyRole).toString().size()
           == kMaxNotificationBodyChars);
    assert(model.data(model.index(0), NotificationListModel::AppNameRole).toString().size()
           == kMaxNotificationAppNameChars);

    service.closeNotification(id);
    assert(!model.contains(id) && closed.size() == 1 && closed[0].reason == 3);
    service.closeNotification(id);  // late client: not an error, no signal
    assert(closed.size() == 1);
    model.clearAll();
    closed.clear();

    // expire_timeout: explicit, server default (-1), and critical never expiring.
    const quint32 timed = service.notify("A", 0, "", "timed", "", {}, {}, 40);
    const quint32 dflt = service.notify("A", 0, "", "default", "", {}, {}, -1);
    const quint32 critical = service.notify("A", 0, "", "critical", "", {}, urgency(2), -1);
    const quint32 low = service.notify("A", 0, "", "low", "", {}, urgency(0), -1);
    wait(120);
    assert(!model.contains(timed));
    assert(model.contains(dflt) && model.contains(low) && model.contains(critical));
    assert(closed.size() == 1 && closed[0].id == timed && closed[0].reason == 1);
    model.clearAll();
}

// Talks to the service over a real session bus under a private name so a
// running desktop's own notification daemon is never disturbed.
bool testBus() {
    QDBusConnection bus = QDBusConnection::sessionBus();
    if (!bus.isConnected()) return false;

    NotificationListModel model;
    NotificationService service(&model);
    const QString name = QStringLiteral("org.finnos.test.Notifications%1")
                             .arg(QCoreApplication::applicationPid());
    const bool registered = service.registerOn(bus, name);
    assert(registered);

    QDBusInterface iface(name, kNotificationsPath, "org.freedesktop.Notifications", bus);
    assert(iface.isValid());

    const QDBusReply<QStringList> caps = iface.call("GetCapabilities");
    assert(caps.isValid() && caps.value() == QStringList{"body"});

    const QDBusMessage info = iface.call("GetServerInformation");
    assert(info.type() == QDBusMessage::ReplyMessage && info.arguments().size() == 4);
    assert(info.arguments().at(0).toString() == "finn-shell");
    assert(info.arguments().at(1).toString() == "FinnOS");
    assert(info.arguments().at(3).toString() == kNotificationsSpecVersion);

    const QDBusReply<uint> id = iface.call("Notify", "Mail", 0u, "mail", "Subject", "Body",
                                           QStringList{}, QVariantMap{}, 0);
    assert(id.isValid() && id.value() != 0 && model.count() == 1);
    const QDBusReply<uint> again = iface.call("Notify", "Mail", id.value(), "mail", "Subject 2",
                                              "Body", QStringList{}, QVariantMap{}, 0);
    assert(again.value() == id.value() && model.count() == 1);

    BusClosedReceiver receiver;
    const bool subscribed = bus.connect(name, kNotificationsPath, "org.freedesktop.Notifications",
                                        "NotificationClosed", &receiver,
                                        SLOT(onClosed(uint, uint)));
    assert(subscribed);
    iface.call("CloseNotification", id.value());
    assert(model.count() == 0);
    wait(100);
    assert(receiver.seen.size() == 1 && receiver.seen[0].id == id.value() && receiver.seen[0].reason == 3);

    // Closing an id that is gone is a no-op, not a bus error.
    const QDBusMessage late = iface.call("CloseNotification", id.value());
    assert(late.type() == QDBusMessage::ReplyMessage);
    wait(50);
    assert(receiver.seen.size() == 1);

    // Expiry reaches the client as reason 1.
    const QDBusReply<uint> brief = iface.call("Notify", "Mail", 0u, "", "Brief", "",
                                              QStringList{}, QVariantMap{}, 40);
    wait(150);
    assert(receiver.seen.size() == 2 && receiver.seen[1].id == brief.value()
           && receiver.seen[1].reason == 1);
    return true;
}

}  // namespace

int main(int argc, char** argv) {
    QCoreApplication app(argc, argv);
    testAgeLabels();
    testText();
    testIcons();
    testModelIdsAndReplacement();
    testModelExpiry();
    testModelCapEvictsOldest();
    testService();
    if (testBus()) {
        std::puts("test_notifications: OK (including session-bus round-trip)");
    } else {
        std::puts("test_notifications: OK (no D-Bus session bus: bus round-trip SKIPPED)");
    }
    return 0;
}

#include "test_notifications.moc"
