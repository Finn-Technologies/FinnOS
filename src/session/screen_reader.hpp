#pragma once

#include <signal.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

#include <chrono>
#include <cstdlib>
#include <filesystem>
#include <string>

namespace finn {

// Only the reader launched for this login may be stopped. Orca started
// manually or by another session has its own lifecycle.
class ScreenReader {
public:
    using Clock = std::chrono::steady_clock;
    using Time = Clock::time_point;

    template<class Start>
    void update(bool requested, Time now, Start start) {
        if (!requested) {
            attempted_ = false;
            retries_ = 0;
            retry_after_ = {};
            if (pid_ > 0 && !stopping_) {
                ::kill(pid_, SIGTERM);
                stopping_ = true;
                deadline_ = now + std::chrono::seconds(6);
            }
        }
        if (stopping_ && now >= deadline_) {
            ::kill(pid_, SIGKILL);
            deadline_ = Time::max();
        }
        if (!requested || pid_ > 0 || attempted_ || now < retry_after_) return;
        pid_ = start();
        // Zero means the private speech socket is still starting.
        attempted_ = pid_ != 0;
    }

    bool running() const { return pid_ > 0; }

    void force_stop() const {
        if (pid_ > 0) ::kill(pid_, SIGKILL);
    }

    bool reaped(pid_t pid, int status, Time now) {
        if (pid <= 0 || pid != pid_) return false;
        pid_ = -1;
        // Honour a deliberate quit. Limit recovery from crashes to avoid
        // repeatedly speaking the welcome message on broken installations.
        if (!stopping_ && !(WIFEXITED(status) && WEXITSTATUS(status) == 0) && retries_ < 2) {
            attempted_ = false;
            retry_after_ = now + std::chrono::seconds(++retries_ * 5);
        }
        stopping_ = false;
        return true;
    }

private:
    pid_t pid_ = -1;
    bool stopping_ = false;
    bool attempted_ = false;
    int retries_ = 0;
    Time deadline_{};
    Time retry_after_{};
};

// A shared Speech Dispatcher can stall after Orca disconnects while
// speaking its shutdown announcement. Give the managed reader a private
// instance, without restarting or signalling anyone else's synthesizer.
class ReaderSpeech {
public:
    using Time = ScreenReader::Time;

    template<class Start>
    bool prepare(const std::string& runtime, Time now, Start start) {
        if (stopping_) return false;
        if (pid_ <= 0) {
            if (failed_ || runtime.empty() || runtime.front() != '/') return true;
            auto dir = runtime + "/reader-XXXXXX";
            if (!::mkdtemp(dir.data())) return true;
            dir_ = dir;
            pid_ = start(dir);
            if (pid_ <= 0) {
                cleanup();
                return true;
            }
            deadline_ = now + std::chrono::seconds(5);
        }
        std::error_code ec;
        if (std::filesystem::is_socket(socket(), ec)) return true;
        if (now < deadline_) return false;
        stop(now);
        failed_ = true;
        return true;
    }

    std::string address() const {
        return pid_ > 0 && !stopping_ ? "unix_socket:" + socket() : "";
    }

    void stop(Time now) {
        failed_ = false;
        if (pid_ <= 0 || stopping_) return;
        ::kill(pid_, SIGTERM);
        stopping_ = true;
        deadline_ = now + std::chrono::seconds(3);
    }

    void tick(Time now) {
        if (stopping_ && now >= deadline_) {
            force_stop();
            deadline_ = Time::max();
        }
    }

    bool running() const { return pid_ > 0; }

    void force_stop() const {
        // The launcher gives each child a private session. A wedged
        // dispatcher may otherwise leave synthesizers holding audio open.
        if (pid_ > 0) ::kill(::getpgid(pid_) == pid_ ? -pid_ : pid_, SIGKILL);
    }

    void reaped(pid_t pid) {
        if (pid <= 0 || pid != pid_) return;
        if (!stopping_) failed_ = true;
        pid_ = -1;
        stopping_ = false;
        cleanup();
    }

private:
    std::string socket() const { return dir_ + "/speech.sock"; }
    void cleanup() {
        std::error_code ec;
        std::filesystem::remove_all(dir_, ec);
        dir_.clear();
    }
    std::string dir_;
    pid_t pid_ = -1;
    bool stopping_ = false;
    bool failed_ = false;
    Time deadline_{};
};

}  // namespace finn
