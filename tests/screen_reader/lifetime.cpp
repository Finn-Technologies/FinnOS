#include "session/screen_reader.hpp"

#include <cassert>
#include <cstring>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

using namespace std::chrono_literals;

int main() {
    finn::ScreenReader reader;
    auto now = finn::ScreenReader::Clock::now();
    pid_t pid = -1;
    int launches = 0;
    auto start = [&] {
        ++launches;
        pid = fork();
        assert(pid >= 0);
        if (!pid) {
            alarm(6);
            for (;;) pause();
        }
        return pid;
    };
    auto collect = [&](int signal) {
        int status;
        assert(waitpid(pid, &status, 0) == pid);
        assert(WIFSIGNALED(status) && WTERMSIG(status) == signal);
        reader.reaped(pid, status, now);
    };

    reader.update(false, now, start);
    assert(!launches);
    for (int count = 0; count < 10; ++count) reader.update(true, now, start);
    reader.reaped(getpid(), 0, now);
    reader.update(true, now, start);
    assert(launches == 1);
    reader.update(false, now, start);
    reader.update(true, now, start);
    assert(launches == 1);
    collect(SIGTERM);

    for (int retry = 0; retry <= 2; ++retry) {
        reader.update(true, now, start);
        assert(launches == retry + 2);
        kill(pid, SIGKILL);
        collect(SIGKILL);
        now += 1s;
        reader.update(true, now, start);
        assert(launches == retry + 2);
        now += 12s;
    }
    reader.update(true, now, start);
    assert(launches == 4);
    reader.update(false, now, start);
    auto quit = [&] {
        ++launches;
        pid = fork();
        assert(pid >= 0);
        if (!pid) _exit(0);
        return pid;
    };
    reader.update(true, now, quit);
    int status;
    assert(waitpid(pid, &status, 0) == pid && status == 0);
    reader.reaped(pid, status, now);
    reader.update(true, now + 1h, start);
    assert(launches == 5);

    reader.update(false, now, start);
    auto missing = [&] { ++launches; return -1; };
    reader.update(true, now, missing);
    reader.update(true, now + 1h, missing);
    assert(launches == 6);

    finn::ReaderSpeech output;
    std::string working;
    auto dispatcher = [&](const std::string& dir) {
        working = dir;
        return start();
    };
    assert(!output.prepare("/tmp", now, dispatcher));
    assert(launches == 7);
    sockaddr_un addr{};
    addr.sun_family = AF_UNIX;
    auto socket = working + "/speech.sock";
    assert(socket.size() < sizeof(addr.sun_path));
    std::strcpy(addr.sun_path, socket.c_str());
    int fd = ::socket(AF_UNIX, SOCK_STREAM, 0);
    assert(fd >= 0 && ::bind(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) == 0);
    assert(output.prepare("/tmp", now, dispatcher));
    assert(output.address() == "unix_socket:" + socket && launches == 7);
    output.stop(now);
    assert(output.address().empty() && !output.prepare("/tmp", now, dispatcher));
    collect(SIGTERM);
    output.reaped(pid);
    ::close(fd);
    assert(!std::filesystem::exists(working));

    assert(!output.prepare("/tmp", now, dispatcher));
    assert(output.prepare("/tmp", now + 6s, dispatcher));
    assert(output.address().empty());
    collect(SIGTERM);
    output.reaped(pid);
    assert(!std::filesystem::exists(working));
    assert(output.prepare("/tmp", now + 7s, dispatcher) && launches == 8);

    output.stop(now);
    assert(!output.prepare("/tmp", now, dispatcher));
    assert(output.running());
    output.force_stop();
    collect(SIGKILL);
    output.reaped(pid);
    assert(!output.running() && !std::filesystem::exists(working));

    reader.update(false, now, start);
    reader.update(true, now, start);
    assert(reader.running());
    reader.force_stop();
    collect(SIGKILL);
    assert(!reader.running());
}
