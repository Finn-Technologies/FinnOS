#pragma once

#include <poll.h>
#include <sys/types.h>

#include <chrono>
#include <string>

namespace finn::compat {

// The broker owns the listeners for the lifetime of the login. Xwayland
// borrows them while X11 apps are running and owns the Wayland window.
class Xwayland {
public:
    Xwayland() = default;
    ~Xwayland();
    Xwayland(const Xwayland&) = delete;
    Xwayland& operator=(const Xwayland&) = delete;

    bool prepare(const std::string& runtime);
    void watch(pollfd& local, pollfd& abstract) const;
    void dispatch(short local, short abstract);
    void reaped(pid_t pid, int status);

    const std::string& display() const { return display_; }
    const std::string& authority() const { return authority_; }
    bool ready() const { return ready_; }

private:
    bool start();
    void close_listeners();
    void failed(const char* reason);

    int local_ = -1;
    int abstract_ = -1;
    int notification_ = -1;
    pid_t child_ = -1;
    std::string display_;
    std::string authority_;
    std::string socket_path_;
    std::string reply_;
    bool ready_ = false;
    std::chrono::steady_clock::time_point deadline_;
};

}  // namespace finn::compat
