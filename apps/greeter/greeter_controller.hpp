// The greeter's half of the login protocol.
//
// It is a client of /run/finn/login.sock, not an authority: nothing here
// creates, edits, disables, locks, or unlocks an account, and no password
// reaches a file, an argv, an environment, or a log. Every answer the screen
// shows is either a fact the service sent or the catalogue's sentence for the
// reply it sent — never the wire text itself.

#ifndef FINN_APPS_GREETER_CONTROLLER_HPP
#define FINN_APPS_GREETER_CONTROLLER_HPP

#include "system/login_session.hpp"

#include <QByteArray>
#include <QObject>
#include <QString>
#include <QTimer>
#include <QVariantList>

#include <optional>

namespace finn::apps {

class GreeterController : public QObject {
    Q_OBJECT

    // The rows are { username, displayName, avatar } and nothing else: the
    // QML's grid reads exactly those keys.
    Q_PROPERTY(QVariantList accounts READ accounts NOTIFY accountsChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(QString error READ error NOTIFY errorChanged)
    Q_PROPERTY(int lockoutSeconds READ lockoutSeconds NOTIFY lockoutSecondsChanged)
    Q_PROPERTY(bool serviceAvailable READ serviceAvailable NOTIFY serviceAvailableChanged)
    Q_PROPERTY(QString selectedUser READ selectedUser NOTIFY selectedUserChanged)
    Q_PROPERTY(bool passwordChangeRequired READ passwordChangeRequired NOTIFY
                   passwordChangeRequiredChanged)
    Q_PROPERTY(bool sessionStarting READ sessionStarting NOTIFY sessionStartingChanged)

public:
    explicit GreeterController(QObject* parent = nullptr);

    QVariantList accounts() const { return accounts_; }
    bool busy() const { return busy_; }
    QString error() const { return error_; }
    int lockoutSeconds() const { return lockout_seconds_; }
    bool serviceAvailable() const { return service_available_; }
    QString selectedUser() const { return selected_user_; }
    bool passwordChangeRequired() const { return password_change_required_; }
    bool sessionStarting() const { return session_starting_; }

    // LIST. The first attempt is retried once, because the compositor can be
    // up before the service has bound its socket.
    Q_INVOKABLE void connectService();
    Q_INVOKABLE void selectUser(const QString& username);
    // Both take the text by value: the copy is the one this object can
    // overwrite, and it is overwritten before it is released.
    Q_INVOKABLE void submitPassword(QString password);
    Q_INVOKABLE void submitNewPassword(QString newPassword);
    Q_INVOKABLE void power(const QString& action);
    Q_INVOKABLE void clearError();

signals:
    void accountsChanged();
    void busyChanged();
    void errorChanged();
    void lockoutSecondsChanged();
    void serviceAvailableChanged();
    void selectedUserChanged();
    void passwordChangeRequiredChanged();
    void sessionStartingChanged();

private:
    // Done means the service answered, even if the answer was an error.
    enum class ListResult { Done, Unreachable };

    ListResult loadAccounts();
    ListResult list_failed(finn::sys::Reply reply);
    std::optional<QByteArray> request(const QByteArray& frame);
    void retry_list();
    void start_lockout(int seconds);
    void tick_lockout();
    // The retained old password is the only key to the new one; it is wiped the
    // moment the change is done, refused, or the account selection changes.
    void forget_old_password();

    void setAccounts(const QVariantList& rows);
    void setBusy(bool busy);
    void setError(const QString& error);
    void setLockoutSeconds(int seconds);
    void setServiceAvailable(bool available);
    void setSelectedUser(const QString& username);
    void setPasswordChangeRequired(bool required);
    void setSessionStarting(bool starting);

    QVariantList accounts_;
    QString selected_user_;
    QString error_;
    bool busy_ = false;
    bool service_available_ = false;
    bool password_change_required_ = false;
    bool session_starting_ = false;
    int lockout_seconds_ = 0;
    QByteArray old_password_;
    QTimer lockout_timer_;
    QTimer retry_timer_;
};

}  // namespace finn::apps

#endif  // FINN_APPS_GREETER_CONTROLLER_HPP
