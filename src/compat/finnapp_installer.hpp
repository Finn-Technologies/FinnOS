// Native .finnapp bundle inspector, per-user installer and uninstaller.
// Pure C++20: installs a .finnapp directory bundle into ~/.local/share/finn/apps/
// with a .manifest entry and Freedesktop .desktop file, and removes both cleanly.

#ifndef FINN_COMPAT_FINNAPP_INSTALLER_HPP
#define FINN_COMPAT_FINNAPP_INSTALLER_HPP

#include <string>
#include <vector>

namespace finn::compat {

struct FinnAppMeta {
    bool valid = false;
    std::string id;
    std::string name;
    std::string version;
    std::string exec_rel;
    std::string icon_rel;
    std::string category = "System";
    std::string note;
    std::string bundle_path;
    std::string error;
};

struct FinnAppInstallResult {
    bool ok = false;
    FinnAppMeta meta;
    std::string install_dir;
    std::string manifest_path;
    std::string desktop_path;
    std::string error;
};

bool is_finnapp_bundle(const std::string& path);
FinnAppMeta inspect_finnapp(const std::string& bundle_path);

FinnAppInstallResult install_finnapp(const std::string& bundle_path,
                                     const std::string& apps_root = {},
                                     const std::string& desktop_dir = {});

// finnapp-v1 archive: one USTAR tar holding manifest.json, manifest.sig and
// payload.tar.zst (bin/<exe>, share/icons/<icon>, share/finn/apps/<id>/*).
// The Store pins the archive SHA-256 in the curated catalogue; the archive
// itself is unpacked here into a legacy directory bundle and installed with
// install_finnapp().
bool is_finnapp_archive(const std::string& path);
FinnAppMeta inspect_finnapp_archive(const std::string& archive_path);
FinnAppInstallResult install_finnapp_archive(const std::string& archive_path,
                                             const std::string& apps_root = {},
                                             const std::string& desktop_dir = {});

bool uninstall_finnapp(const std::string& app_id,
                       const std::string& apps_root = {},
                       const std::string& desktop_dir = {},
                       std::string* error = nullptr);

}  // namespace finn::compat

#endif  // FINN_COMPAT_FINNAPP_INSTALLER_HPP
