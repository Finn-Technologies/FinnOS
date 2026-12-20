#include "compat/xwayland.hpp"

#include <X11/Xauth.h>

#include <fcntl.h>
#include <signal.h>
#include <spawn.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

#include <cerrno>
#include <cstddef>
#include <cstdio>
#include <cstring>
#include <iterator>

extern char** environ;

namespace finn::compat {
namespace {

void close_fd(int& fd) {
    if (fd >= 0) ::close(fd);
    fd = -1;
}

int listen_on(const std::string& path, bool abstract) {
    sockaddr_un address{};
    address.sun_family = AF_UNIX;
    if (path.size() >= sizeof(address.sun_path)) return -1;
    std::memcpy(address.sun_path + (abstract ? 1 : 0), path.data(), path.size());
    const int fd = ::socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (fd < 0) return -1;
    const auto size = static_cast<socklen_t>(offsetof(sockaddr_un, sun_path) + path.size() + 1);
    // Never unlink another login's socket to make a display number available.
    if (::bind(fd, reinterpret_cast<sockaddr*>(&address), size) != 0) {
        ::close(fd);
        return -1;
    }
    if ((!abstract && ::chmod(path.c_str(), 0600) != 0) || ::listen(fd, 32) != 0) {
        if (!abstract) ::unlink(path.c_str());
        ::close(fd);
        return -1;
    }
    return fd;
}

bool make_authority(const std::string& runtime, std::string number, std::string& path) {
    char host[256]{};
    char name[] = "MIT-MAGIC-COOKIE-1";
    char cookie[16];
    if (::gethostname(host, sizeof(host)) != 0 || ::getentropy(cookie, sizeof(cookie)) != 0) return false;
    Xauth auth{FamilyLocal, static_cast<unsigned short>(std::strlen(host)), host,
               static_cast<unsigned short>(number.size()), number.data(),
               sizeof(name) - 1, name, sizeof(cookie), cookie};
    auto temp = runtime + "/xauthority-XXXXXX";
    const int fd = ::mkostemp(temp.data(), O_CLOEXEC);
    if (fd < 0) return false;
    FILE* file = ::fdopen(fd, "wb");
    const bool ok = file && XauWriteAuth(file, &auth) != 0;
    const int result = file ? std::fclose(file) : ::close(fd);
    if (!ok || result != 0) {
        ::unlink(temp.c_str());
        return false;
    }
    path = temp;
    return true;
}

}  // namespace

Xwayland::~Xwayland() {
    close_listeners();
    if (child_ > 0) {
        ::kill(child_, SIGTERM);
        // A stalled graphics driver must not hold up logout indefinitely.
        for (int i = 0; i < 50; ++i) {
            const auto result = ::waitpid(child_, nullptr, WNOHANG);
            if (result == child_ || (result < 0 && errno == ECHILD)) return;
            ::usleep(10000);
        }
        ::kill(child_, SIGKILL);
        while (::waitpid(child_, nullptr, 0) < 0 && errno == EINTR) {}
    }
}

void Xwayland::close_listeners() {
    close_fd(local_);
    close_fd(abstract_);
    close_fd(notification_);
    if (!socket_path_.empty()) ::unlink(socket_path_.c_str());
    if (!authority_.empty()) ::unlink(authority_.c_str());
    display_.clear();
    socket_path_.clear();
    authority_.clear();
    ready_ = false;
}

bool Xwayland::prepare(const std::string& runtime) {
    struct stat info{};
    if (::geteuid() == 0 || child_ > 0 || !display_.empty() || runtime.empty() || runtime.front() != '/' ||
        ::lstat(runtime.c_str(), &info) != 0 || !S_ISDIR(info.st_mode) ||
        info.st_uid != ::geteuid() || (info.st_mode & 0077) != 0) return false;

    constexpr const char* directory = "/tmp/.X11-unix";
    if (::lstat(directory, &info) != 0 || !S_ISDIR(info.st_mode) ||
        info.st_uid != 0 || !(info.st_mode & S_ISVTX)) return false;
    for (int i = 0; i < 128; ++i) {
        const auto number = std::to_string(i);
        const auto path = std::string(directory) + "/X" + number;
        // libxcb tries the Linux abstract address first. Flatpak also
        // needs a filesystem socket that it can mount inside its sandbox.
        abstract_ = listen_on(path, true);
        if (abstract_ < 0) continue;
        local_ = listen_on(path, false);
        if (local_ < 0) {
            close_fd(abstract_);
            continue;
        }
        socket_path_ = path;
        if (!make_authority(runtime, number, authority_)) {
            close_listeners();
            return false;
        }
        display_ = ":" + number;
        return true;
    }
    return false;
}

void Xwayland::watch(pollfd& local, pollfd& abstract) const {
    local = {child_ > 0 ? notification_ : local_, POLLIN, 0};
    abstract = {child_ > 0 ? -1 : abstract_, POLLIN, 0};
}

bool Xwayland::start() {
    int pipe[2];
    if (::pipe2(pipe, O_CLOEXEC | O_NONBLOCK) != 0) return false;
    posix_spawn_file_actions_t actions;
    if (::posix_spawn_file_actions_init(&actions) != 0) {
        ::close(pipe[0]);
        ::close(pipe[1]);
        return false;
    }
    int error = 0;
    // dup2 onto the same descriptor clears CLOEXEC in the spawned process.
    for (int fd : {local_, abstract_, pipe[1]}) {
        error = ::posix_spawn_file_actions_adddup2(&actions, fd, fd);
        if (error) break;
    }
    // A rootless X server requires an X window manager integrated into
    // the compositor. Use a shared decorated window, owned by the user.
    std::string arguments[] = {"Xwayland", display_, "-listenfd", std::to_string(local_),
        "-listenfd", std::to_string(abstract_), "-displayfd", std::to_string(pipe[1]),
        "-auth", authority_, "-nolisten", "tcp", "-terminate", "-decorate"};
    char* argv[std::size(arguments) + 1]{};
    for (size_t i = 0; i < std::size(arguments); ++i) argv[i] = arguments[i].data();
    pid_t pid = -1;
    if (!error) error = ::posix_spawnp(&pid, argv[0], &actions, nullptr, argv, environ);
    ::posix_spawn_file_actions_destroy(&actions);
    ::close(pipe[1]);
    if (error) {
        ::close(pipe[0]);
        return false;
    }
    child_ = pid;
    notification_ = pipe[0];
    reply_.clear();
    // Initialising software rendering on older machines can take several
    // seconds. The session broker keeps serving requests during this wait.
    deadline_ = std::chrono::steady_clock::now() + std::chrono::seconds(30);
    return true;
}

void Xwayland::failed(const char* reason) {
    std::fprintf(stderr, "finn-session: Xwayland unavailable: %s\n", reason);
    if (child_ > 0) ::kill(child_, SIGKILL);
    // Disconnect queued clients instead of leaving them waiting or
    // respawning a broken server in a tight loop.
    close_listeners();
}

void Xwayland::dispatch(short local, short abstract) {
    if (child_ <= 0) {
        if (((local | abstract) & POLLIN) && !start()) failed("launch failed");
        return;
    }
    if (notification_ < 0) return;
    if (local & (POLLIN | POLLHUP | POLLERR | POLLNVAL)) {
        char buf[16];
        const auto n = ::read(notification_, buf, sizeof(buf));
        if (n < 0 && (errno == EINTR || errno == EAGAIN)) return;
        if (n <= 0) return failed("missing display confirmation");
        reply_.append(buf, static_cast<size_t>(n));
        const auto expected = display_.substr(1) + "\n";
        if (!expected.starts_with(reply_)) return failed("unexpected display confirmation");
        if (reply_ == expected) {
            ready_ = true;
            close_fd(notification_);
        }
    }
    if (!ready_ && std::chrono::steady_clock::now() >= deadline_) failed("startup timed out");
}

void Xwayland::reaped(pid_t pid, int status) {
    if (pid <= 0 || pid != child_) return;
    child_ = -1;
    // Short-lived tools can finish before the broker reads -displayfd.
    if (!ready_ && notification_ >= 0) {
        char buf[16];
        const auto n = ::read(notification_, buf, sizeof(buf));
        if (n > 0) reply_.append(buf, static_cast<size_t>(n));
        ready_ = reply_ == display_.substr(1) + "\n";
    }
    close_fd(notification_);
    if (!ready_ && !display_.empty()) failed("server exited before startup");
    else if (!WIFEXITED(status) || WEXITSTATUS(status) != 0)
        std::fputs("finn-session: Xwayland exited unexpectedly\n", stderr);
    ready_ = false;
}

}  // namespace finn::compat
