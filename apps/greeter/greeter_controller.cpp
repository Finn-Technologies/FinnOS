#include "greeter_controller.hpp"

#include "system/login_session.hpp"

#include <QCoreApplication>
#include <QDebug>
#include <QElapsedTimer>
#include <QEventLoop>
#include <QLocalSocket>
#include <QTimer>
#include <QVariantMap>

#include <cstddef>
#include <optional>
#include <string>
#include <string_view>

namespace finn::apps {
namespace {

using finn::sys::Reply;

// The socket is local: 2 s to connect is generous. The reply gets 15 s because
// a successful AUTH runs the session-start plan before it writes `OK`, and that
// plan restarts three systemd units.
constexpr int kConnectTimeoutMs = 2000;
constexpr int kReplyTimeoutMs = 15000;
constexpr int kRetryDelayMs = 1000;
// One header line is capped at 1024 bytes on the wire; a reply line and the
// whole account list are capped here so a broken service cannot make this
// client allocate without bound.
constexpr int kMaxReplyLineBytes = 8192;
constexpr int kMaxAccountListBytes = 1 << 20;
constexpr qsizetype kMinPasswordBytes = 8;

std::string_view view_of(const QByteArray& bytes) {
    return std::string_view(bytes.constData(), static_cast<std::size_t>(bytes.size()));
}

// One request, one socket. Nothing is reused: a line left over from a previous
// request would be a way for two requests to be confused.
class Connection {
public:
    bool open() {
        socket_.connectToServer(QString::fromStdString(finn::sys::LoginPaths{}.socket));
        return socket_.waitForConnected(kConnectTimeoutMs);
    }

    bool send(const QByteArray& frame) {
        qint64 sent = 0;
        while (sent < frame.size()) {
            const qint64 written =
                socket_.write(frame.constData() + sent, frame.size() - sent);
            if (written <= 0) return false;
            sent += written;
        }
        return socket_.waitForBytesWritten(kConnectTimeoutMs);
    }

    std::optional<QByteArray> read_line(int timeout_ms) {
        QElapsedTimer clock;
        clock.start();
        for (;;) {
            // LIST is one reply of several lines; a read may deliver the whole
            // reply at once, so keep the bytes past this line for the next call
            // instead of discarding them.
            const qsizetype newline = buffer_.indexOf('\n');
            if (newline >= 0) {
                const QByteArray line = buffer_.left(newline);
                buffer_.remove(0, newline + 1);
                return line;
            }
            if (buffer_.size() > kMaxReplyLineBytes) return std::nullopt;
            const int remaining = timeout_ms - static_cast<int>(clock.elapsed());
            if (remaining <= 0) return std::nullopt;
            if (socket_.bytesAvailable() == 0 && !socket_.waitForReadyRead(remaining)) {
                if (socket_.bytesAvailable() == 0) return std::nullopt;
            }
            buffer_ += socket_.readAll();
            // A peer that closed with nothing buffered ended the reply: a
            // partial line is a missing reply, never half of an answer.
            if (socket_.state() != QLocalSocket::ConnectedState &&
                socket_.bytesAvailable() == 0 && !buffer_.contains('\n')) {
                return std::nullopt;
            }
        }
    }

private:
    QLocalSocket socket_;
    QByteArray buffer_;
};

// A secret is wiped before its buffer is released, on every path out of the
// function that holds it.
class WipeText {
public:
    explicit WipeText(QString& text) : text_(text) {}
    ~WipeText() { text_.fill(QChar(0)); }
    WipeText(const WipeText&) = delete;
    WipeText& operator=(const WipeText&) = delete;

private:
    QString& text_;
};

class WipeBytes {
public:
    explicit WipeBytes(QByteArray& bytes) : bytes_(bytes) {}
    ~WipeBytes() { bytes_.fill('\0'); }
    WipeBytes(const WipeBytes&) = delete;
    WipeBytes& operator=(const WipeBytes&) = delete;

private:
    QByteArray& bytes_;
};

// One sentence per reply, from the catalogue. There is deliberately no path
// that hands the wire text to the screen: a translator cannot translate a
// sentence the service never put in the catalogue.
QString reply_error(Reply reply) {
    switch (reply) {
        case Reply::AuthFailed:
            return QCoreApplication::translate("FinnOS", "Incorrect password");
        case Reply::PasswordTooShort:
            return QCoreApplication::translate(
                "FinnOS", "The new password must be at least 8 characters.");
        case Reply::SessionActive:
            return QCoreApplication::translate(
                "FinnOS", "A session is already running on this machine.");
        case Reply::Unavailable:
            // The service answered; it could not carry the request out. This
            // is not the same fact as "nothing is listening".
            return QCoreApplication::translate(
                "FinnOS", "The login service could not complete that request.");
        case Reply::AccountStatusUnknown:
            return QCoreApplication::translate(
                "FinnOS",
                "Account status is unavailable. An administrator must check /etc/shadow.");
        case Reply::SessionStartFailed:
            return QCoreApplication::translate(
                "FinnOS", "Your session could not start. Try again.");
        case Reply::PasswordChangeNotRequired:
            // The service refused a change it did not ask for, so no change is
            // in flight that this screen could finish.
            return QCoreApplication::translate(
                "FinnOS", "This machine is already setting a new password for that account.");
        case Reply::PermissionDenied:
            // A transport refusal: the peer was not the greeter.
            return QCoreApplication::translate(
                "FinnOS", "The login service refused this request.");
        case Reply::ProtocolError:
        case Reply::Ok:
        case Reply::LoggedIn:
        case Reply::LoggedOut:
        case Reply::PasswordChanged:
        case Reply::Count:
        case Reply::PasswordChangeRequired:
        case Reply::Locked:
            // A reply this request did not ask for is a protocol error. Say
            // that, rather than borrowing the password-change sentence: the
            // wire text itself is never shown.
            return QCoreApplication::translate(
                "FinnOS", "The login service answered unexpectedly.");
    }
    // The switch covers every Reply; this is the compiler's copy of the last
    // sentence, not a case the service can reach.
    return QCoreApplication::translate(
        "FinnOS", "The login service answered unexpectedly.");
}

}  // namespace

GreeterController::GreeterController(QObject* parent) : QObject(parent) {
    lockout_timer_.setInterval(1000);
    connect(&lockout_timer_, &QTimer::timeout, this, [this] { tick_lockout(); });
    retry_timer_.setSingleShot(true);
    retry_timer_.setInterval(kRetryDelayMs);
    connect(&retry_timer_, &QTimer::timeout, this, [this] { retry_list(); });
}

void GreeterController::connectService() {
    retry_timer_.stop();
    setError({});
    if (loadAccounts() == ListResult::Done) {
        setServiceAvailable(true);
        return;
    }
    setServiceAvailable(false);
    if (error_.isEmpty()) {
        setError(QCoreApplication::translate("FinnOS", "The login service is not running."));
    }
    // Only LIST retries, and only once: every other request is a decision the
    // user made and must not be repeated behind their back.
    retry_timer_.start();
}

void GreeterController::retry_list() {
    setError({});
    if (loadAccounts() == ListResult::Done) {
        setServiceAvailable(true);
        return;
    }
    setServiceAvailable(false);
    if (error_.isEmpty()) {
        setError(QCoreApplication::translate("FinnOS", "The login service is not running."));
    }
}

GreeterController::ListResult GreeterController::loadAccounts() {
    Connection connection;
    const QByteArray frame = QByteArray::fromStdString(
        finn::sys::format_request(finn::sys::RequestHeader{}, {}, {}));
    if (!connection.open() || !connection.send(frame)) return ListResult::Unreachable;

    QElapsedTimer clock;
    clock.start();
    const std::optional<QByteArray> header = connection.read_line(kReplyTimeoutMs);
    if (!header) return ListResult::Unreachable;

    int count = 0;
    const Reply reply = finn::sys::parse_reply(view_of(*header), &count);
    if (reply != Reply::Count) return list_failed(reply);

    QVariantList rows;
    int total_bytes = 0;
    for (int index = 0; index < count; ++index) {
        const int remaining = kReplyTimeoutMs - static_cast<int>(clock.elapsed());
        if (remaining <= 0) return list_failed(Reply::ProtocolError);
        const std::optional<QByteArray> line = connection.read_line(remaining);
        if (!line) return list_failed(Reply::ProtocolError);
        total_bytes += static_cast<int>(line->size());
        if (total_bytes > kMaxAccountListBytes) return list_failed(Reply::ProtocolError);

        const std::optional<finn::sys::AccountLine> row =
            finn::sys::parse_account_line(view_of(*line));
        // A row this client cannot read is not an account it may offer: the
        // whole answer is refused rather than shown short.
        if (!row) return list_failed(Reply::ProtocolError);
        rows.append(QVariantMap{
            {QStringLiteral("username"), QString::fromStdString(row->username)},
            {QStringLiteral("displayName"), QString::fromStdString(row->display_name)},
            {QStringLiteral("avatar"), QString::fromStdString(row->avatar)},
        });
    }

    setAccounts(rows);
    setError({});
    return ListResult::Done;
}

GreeterController::ListResult GreeterController::list_failed(Reply reply) {
    // The service answered, but no usable list came back. That is not a form
    // the user can sign in with: the screen must offer Connecting/Retry, so
    // the next attempt can recover without restarting the greeter. A stale
    // list would be a lie about who may sign in, so none is kept.
    setAccounts({});
    setError(reply_error(reply));
    qWarning() << "finn-greeter: LIST could not be used; retrying";
    return ListResult::Unreachable;
}

std::optional<QByteArray> GreeterController::request(const QByteArray& frame) {
    Connection connection;
    if (!connection.open() || !connection.send(frame)) return std::nullopt;
    return connection.read_line(kReplyTimeoutMs);
}

void GreeterController::selectUser(const QString& username) {
    // The retained old password belongs to the account that was selected, and
    // a change step is about that account only.
    forget_old_password();
    setPasswordChangeRequired(false);
    lockout_timer_.stop();
    setLockoutSeconds(0);
    setError({});
    setSelectedUser(username);
}

void GreeterController::submitPassword(QString password) {
    WipeText wipe_password(password);
    if (busy_ || session_starting_ || selected_user_.isEmpty()) return;

    QByteArray payload = password.toUtf8();
    WipeBytes wipe_payload(payload);

    finn::sys::RequestHeader header;
    header.verb = finn::sys::Verb::Auth;
    header.username = selected_user_.toStdString();
    header.first_bytes = static_cast<std::size_t>(payload.size());
    QByteArray frame = QByteArray::fromStdString(
        finn::sys::format_request(header, view_of(payload), {}));
    WipeBytes wipe_frame(frame);

    setError({});
    setBusy(true);
    // Paint the disabled form before a request that may take the whole 15 s:
    // the reply to a successful AUTH waits for the session-start plan.
    QCoreApplication::processEvents(QEventLoop::ExcludeUserInputEvents);

    const std::optional<QByteArray> line = request(frame);
    if (!line) {
        setBusy(false);
        setServiceAvailable(false);
        setError(QCoreApplication::translate("FinnOS", "The login service is not running."));
        return;
    }

    int seconds = 0;
    const Reply reply = finn::sys::parse_reply(view_of(*line), &seconds);
    switch (reply) {
        case Reply::LoggedIn:
            // The service stops this process after the reply, so the form is
            // never re-enabled: there is no session to come back to.
            setSessionStarting(true);
            return;
        case Reply::PasswordChangeRequired:
            // The password was right and is the only key to the new one. A
            // retained copy from an earlier attempt is released first, so no
            // older secret outlives this one.
            forget_old_password();
            old_password_ = payload;
            setPasswordChangeRequired(true);
            setBusy(false);
            return;
        case Reply::Locked:
            setBusy(false);
            start_lockout(seconds);
            return;
        default:
            setBusy(false);
            setError(reply_error(reply));
            return;
    }
}

void GreeterController::submitNewPassword(QString newPassword) {
    WipeText wipe_password(newPassword);
    if (busy_ || session_starting_ || selected_user_.isEmpty()) return;
    // Without the change the service asked for, there is no old password to
    // send and the service would refuse the request anyway.
    if (!password_change_required_ || old_password_.isEmpty()) return;

    QByteArray new_payload = newPassword.toUtf8();
    WipeBytes wipe_new(new_payload);
    // The service counts bytes too: one rule, one place.
    if (new_payload.size() < kMinPasswordBytes) {
        setError(QCoreApplication::translate(
            "FinnOS", "The new password must be at least 8 characters."));
        return;
    }

    finn::sys::RequestHeader header;
    header.verb = finn::sys::Verb::Chpass;
    header.username = selected_user_.toStdString();
    header.first_bytes = static_cast<std::size_t>(old_password_.size());
    header.second_bytes = static_cast<std::size_t>(new_payload.size());
    QByteArray frame = QByteArray::fromStdString(
        finn::sys::format_request(header, view_of(old_password_), view_of(new_payload)));
    WipeBytes wipe_frame(frame);

    setError({});
    setBusy(true);
    QCoreApplication::processEvents(QEventLoop::ExcludeUserInputEvents);

    const std::optional<QByteArray> line = request(frame);
    if (!line) {
        setBusy(false);
        setServiceAvailable(false);
        setError(QCoreApplication::translate("FinnOS", "The login service is not running."));
        return;
    }

    int seconds = 0;
    const Reply reply = finn::sys::parse_reply(view_of(*line), &seconds);
    switch (reply) {
        case Reply::PasswordChanged:
            // The new password is proven by signing in with it: one path
            // starts a session, and a change that cannot log in is not
            // reported as success.
            forget_old_password();
            setPasswordChangeRequired(false);
            setBusy(false);
            submitPassword(newPassword);
            return;
        case Reply::PasswordChangeNotRequired:
            // A change the service did not ask for: drop the step and say why
            // nothing happened.
            forget_old_password();
            setPasswordChangeRequired(false);
            setBusy(false);
            setError(reply_error(reply));
            return;
        case Reply::Locked:
            // The account is locked, not the change: drop the step so the
            // countdown is the one thing the screen shows, and ask for the
            // password again when the wait is over.
            forget_old_password();
            setPasswordChangeRequired(false);
            setBusy(false);
            start_lockout(seconds);
            return;
        default:
            setBusy(false);
            setError(reply_error(reply));
            return;
    }
}

void GreeterController::power(const QString& action) {
    const std::string verb = action.trimmed().toStdString();
    // The service accepts exactly these three; nothing else is sent.
    if (verb != "reboot" && verb != "poweroff" && verb != "suspend") return;

    finn::sys::RequestHeader header;
    header.verb = finn::sys::Verb::Power;
    header.power = verb;
    const QByteArray frame =
        QByteArray::fromStdString(finn::sys::format_request(header, {}, {}));

    setError({});
    const std::optional<QByteArray> line = request(frame);
    if (!line) {
        setServiceAvailable(false);
        setError(QCoreApplication::translate("FinnOS", "The login service is not running."));
        return;
    }

    const Reply reply = finn::sys::parse_reply(view_of(*line));
    // `OK` is the only success; a refusal is shown, never swallowed.
    if (reply == Reply::Ok) return;
    setError(reply_error(reply));
}

void GreeterController::clearError() {
    setError({});
}

void GreeterController::forget_old_password() {
    old_password_.fill('\0');
    old_password_.clear();
}

void GreeterController::start_lockout(int seconds) {
    setError({});
    setLockoutSeconds(seconds > 0 ? seconds : 0);
    if (lockout_seconds_ > 0) {
        lockout_timer_.start();
    } else {
        lockout_timer_.stop();
    }
}

void GreeterController::tick_lockout() {
    if (lockout_seconds_ <= 1) {
        lockout_timer_.stop();
        setLockoutSeconds(0);
        return;
    }
    setLockoutSeconds(lockout_seconds_ - 1);
}

void GreeterController::setAccounts(const QVariantList& rows) {
    accounts_ = rows;
    emit accountsChanged();

    if (selected_user_.isEmpty()) {
        if (!accounts_.isEmpty()) {
            setSelectedUser(
                accounts_.first().toMap().value(QStringLiteral("username")).toString());
        }
        return;
    }
    for (const QVariant& row : accounts_) {
        if (row.toMap().value(QStringLiteral("username")).toString() == selected_user_) return;
    }
    // The account is gone: never keep selected a name the service did not list.
    setSelectedUser(accounts_.isEmpty()
                        ? QString()
                        : accounts_.first()
                              .toMap()
                              .value(QStringLiteral("username"))
                              .toString());
}

void GreeterController::setBusy(bool busy) {
    if (busy_ == busy) return;
    busy_ = busy;
    emit busyChanged();
}

void GreeterController::setError(const QString& error) {
    if (error_ == error) return;
    error_ = error;
    emit errorChanged();
}

void GreeterController::setLockoutSeconds(int seconds) {
    const int value = seconds > 0 ? seconds : 0;
    if (lockout_seconds_ == value) return;
    lockout_seconds_ = value;
    emit lockoutSecondsChanged();
}

void GreeterController::setServiceAvailable(bool available) {
    if (service_available_ == available) return;
    service_available_ = available;
    emit serviceAvailableChanged();
}

void GreeterController::setSelectedUser(const QString& username) {
    if (selected_user_ == username) return;
    selected_user_ = username;
    emit selectedUserChanged();
}

void GreeterController::setPasswordChangeRequired(bool required) {
    if (password_change_required_ == required) return;
    password_change_required_ = required;
    emit passwordChangeRequiredChanged();
}

void GreeterController::setSessionStarting(bool starting) {
    if (session_starting_ == starting) return;
    session_starting_ = starting;
    emit sessionStartingChanged();
}

}  // namespace finn::apps
