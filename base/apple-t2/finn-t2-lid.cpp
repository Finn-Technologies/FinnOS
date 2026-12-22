// SPDX-License-Identifier: MIT
// The desktop runs as a system service. A logind lock request to an
// interactive login session can therefore miss the signed-in FinnOS shell.
#include "common/paths.hpp"

#include <systemd/sd-bus.h>

#include <cerrno>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <fcntl.h>
#include <unistd.h>

namespace {
constexpr auto login = "org.freedesktop.login1";
constexpr auto manager = "org.freedesktop.login1.Manager";
constexpr auto path = "/org/freedesktop/login1";

bool multiple_displays() {
    std::error_code error;
    int connected = 0;
    std::filesystem::directory_iterator it(finn::kDrmClassPath, error);
    for (; !error && it != std::filesystem::directory_iterator{}; it.increment(error)) {
        std::string state;
        std::ifstream(it->path() / "status") >> state;
        if (state == "connected" && ++connected > 1) return true;
    }
    return false;
}

int request_lock(sd_bus* bus) {
    if (::access(finn::kLoginMarkerPath, F_OK) != 0) return 0;
    int docked = 0;
    sd_bus_get_property_trivial(bus, login, path, manager, "Docked", nullptr, 'b', &docked);
    if (docked || multiple_displays()) return 0;

    // Only the shell can authenticate an unlock. Leave any pending request
    // intact and never write through an existing file in the shared directory.
    int fd = ::open(finn::kLockRequestPath, O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC | O_WRONLY, 0640);
    if (fd < 0) return errno == EEXIST ? 0 : -errno;
    ::close(fd);
    return 0;
}

int changed(sd_bus_message* message, void*, sd_bus_error*) {
    const char* iface = nullptr;
    if (sd_bus_message_read(message, "s", &iface) <= 0 || std::strcmp(iface, manager) != 0) return 0;
    if (sd_bus_message_enter_container(message, 'a', "{sv}") <= 0) return 0;
    while (sd_bus_message_enter_container(message, 'e', "sv") > 0) {
        const char* key = nullptr;
        if (sd_bus_message_read(message, "s", &key) <= 0) return 0;
        if (std::strcmp(key, "LidClosed") == 0) {
            // Read the edge from the event. Querying current state here
            // can lose a close followed immediately by an open.
            int closed = 0;
            if (sd_bus_message_read(message, "v", "b", &closed) > 0 && closed) {
                int rc = request_lock(sd_bus_message_get_bus(message));
                if (rc < 0) std::fprintf(stderr, "Cannot request a lid lock: %s\n", std::strerror(-rc));
            }
            return 0;
        }
        if (sd_bus_message_skip(message, "v") < 0 || sd_bus_message_exit_container(message) < 0) break;
    }
    return 0;
}

int watch(sd_bus* bus) {
    int rc = sd_bus_match_signal(bus, nullptr, login, path, "org.freedesktop.DBus.Properties",
                                 "PropertiesChanged", changed, nullptr);
    if (rc < 0) return rc;
    int closed = 0;
    rc = sd_bus_get_property_trivial(bus, login, path, manager, "LidClosed", nullptr, 'b', &closed);
    if (rc < 0) return rc;
    if (closed && (rc = request_lock(bus)) < 0) return rc;
    for (;;) {
        rc = sd_bus_process(bus, nullptr);
        if (rc < 0) return rc;
        if (!rc && (rc = sd_bus_wait(bus, UINT64_MAX)) < 0) return rc;
    }
}
}  // namespace

int main() {
    sd_bus* bus = nullptr;
    int rc = sd_bus_open_system(&bus);
    if (rc >= 0) rc = watch(bus);
    sd_bus_unref(bus);
    std::fprintf(stderr, "T2 lid monitor: %s\n", std::strerror(-rc));
    return 1;
}
