#include "compat/xwayland.hpp"

#include <X11/Xauth.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

#include <cassert>
#include <csignal>
#include <cstddef>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string_view>

using finn::compat::Xwayland;

// Use the real inherited descriptors. This helper needs no graphics device.
int child(int argc, char** argv) {
    assert(argc == 14);
    assert(std::string_view(argv[2]) == "-listenfd");
    assert(std::string_view(argv[4]) == "-listenfd");
    assert(std::string_view(argv[6]) == "-displayfd");
    assert(std::string_view(argv[8]) == "-auth");
    assert(std::string_view(argv[10]) == "-nolisten");
    assert(std::string_view(argv[11]) == "tcp");
    assert(std::string_view(argv[12]) == "-terminate");
    assert(std::string_view(argv[13]) == "-decorate");
    const int notify = std::atoi(argv[7]);
    const std::string mode = std::getenv("TEST_MODE");
    if (mode == "closed") return 1;
    if (mode == "bad") {
        assert(::write(notify, "wrong\n", 6) == 6);
        return 0;
    }
    if (mode == "timeout") {
        ::sleep(60);
        return 1;
    }
    if (mode == "slow") ::sleep(6);
    FILE* fp = std::fopen(argv[9], "rb");
    assert(fp);
    Xauth* auth = XauReadAuth(fp);
    assert(auth && auth->family == FamilyLocal && auth->data_length == 16);
    assert(std::string_view(auth->name, auth->name_length) == "MIT-MAGIC-COOKIE-1");
    assert(std::string_view(auth->number, auth->number_length) == argv[1] + 1);
    XauDisposeAuth(auth);
    std::fclose(fp);
    pollfd sockets[] = {{std::atoi(argv[3]), POLLIN, 0}, {std::atoi(argv[5]), POLLIN, 0}};
    assert(::poll(sockets, 2, 1000) == 1);
    const int peer = ::accept(sockets[mode == "abstract"].fd, nullptr, nullptr);
    assert(peer >= 0);
    const auto number = std::string_view(argv[1] + 1);
    assert(::write(notify, number.data(), number.size()) == static_cast<ssize_t>(number.size()));
    assert(::write(notify, "\n", 1) == 1);
    ::close(notify);
    char byte;
    assert(::read(peer, &byte, 1) == 0);
    ::close(peer);
    return 0;
}

int connect_client(const std::string& path, bool abstract) {
    const int fd = ::socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    assert(fd >= 0);
    sockaddr_un addr{};
    addr.sun_family = AF_UNIX;
    std::memcpy(addr.sun_path + abstract, path.data(), path.size());
    assert(::connect(fd, reinterpret_cast<sockaddr*>(&addr),
                     offsetof(sockaddr_un, sun_path) + path.size() + 1) == 0);
    return fd;
}

void dispatch(Xwayland& x) {
    pollfd fds[2];
    x.watch(fds[0], fds[1]);
    assert(::poll(fds, 2, 200) >= 0);
    x.dispatch(fds[0].revents, fds[1].revents);
}

void check_private(const std::string& path) {
    struct stat st{};
    assert(::lstat(path.c_str(), &st) == 0);
    assert(st.st_uid == ::geteuid() && (st.st_mode & 0777) == 0600);
}

int main(int argc, char** argv) {
    if (argc > 2) return child(argc, argv);
    const std::string runtime = argv[1];
    std::string socket, cookie;
    {
        Xwayland x;
        assert(!x.prepare(""));
        assert(!x.prepare("/tmp"));
        if (::geteuid() == 0) {
            assert(!x.prepare(runtime));
            return 0;
        }
        assert(::chmod(runtime.c_str(), 0755) == 0);
        assert(!x.prepare(runtime));
        assert(::chmod(runtime.c_str(), 0700) == 0);
        assert(x.prepare(runtime));
        assert(!x.prepare(runtime));
        cookie = x.authority();
        socket = "/tmp/.X11-unix/X" + x.display().substr(1);
        check_private(socket);
        check_private(cookie);
        {
            Xwayland other;
            assert(other.prepare(runtime) && other.display() != x.display());
            assert(other.authority() != cookie);
        }
        for (const std::string mode : {"abstract", "slow", "local"}) {
            ::setenv("TEST_MODE", mode.c_str(), 1);
            assert(!x.ready());
            const int fd = connect_client(socket, mode == "abstract");
            for (int i = 0; i < 60 && !x.ready() && !x.display().empty(); ++i) dispatch(x);
            assert(x.ready());
            x.reaped(-1, 0);
            assert(x.ready());
            ::close(fd);
            int status;
            const auto pid = ::wait(&status);
            assert(pid > 0 && WIFEXITED(status) && WEXITSTATUS(status) == 0);
            x.reaped(pid, status);
            assert(!x.ready() && x.authority() == cookie);
        }
    }
    assert(::access(cookie.c_str(), F_OK) < 0 && ::access(socket.c_str(), F_OK) < 0);
    for (const std::string mode : {"closed", "bad", "timeout", "missing"}) {
        Xwayland x;
        assert(x.prepare(runtime));
        ::setenv("TEST_MODE", mode.c_str(), 1);
        if (mode == "missing") ::setenv("PATH", "/nonexistent", 1);
        cookie = x.authority();
        socket = "/tmp/.X11-unix/X" + x.display().substr(1);
        const int fd = connect_client(socket, false);
        for (int i = 0; i < 180 && !x.display().empty(); ++i) dispatch(x);
        assert(!x.ready() && x.display().empty());
        if (mode == "timeout") {
            int status;
            const auto pid = ::wait(&status);
            assert(pid > 0 && WIFSIGNALED(status) && WTERMSIG(status) == SIGKILL);
            x.reaped(pid, status);
        }
        assert(::access(cookie.c_str(), F_OK) < 0 && ::access(socket.c_str(), F_OK) < 0);
        ::close(fd);
    }
}
