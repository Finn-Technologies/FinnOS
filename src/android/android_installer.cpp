#include "android/android_installer.hpp"

#include "android/art_bridge.hpp"
#include "android/dex_runtime.hpp"
#include "android/dex_vm.hpp"
#include "android/framework.hpp"
#include "android/jni_bridge.hpp"
#include "android/microg_provider.hpp"
#include "android/ui_bridge.hpp"

#include <sys/types.h>
#include <unistd.h>

#include <algorithm>
#include <cctype>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <sstream>

namespace fs = std::filesystem;

namespace finn::android {
namespace {

bool starts_with(std::string_view s, std::string_view prefix) {
    return s.size() >= prefix.size() && s.compare(0, prefix.size(), prefix) == 0;
}

bool ends_with_ci(std::string_view s, std::string_view suffix) {
    if (s.size() < suffix.size()) return false;
    const std::size_t off = s.size() - suffix.size();
    for (std::size_t i = 0; i < suffix.size(); ++i) {
        if (std::tolower(static_cast<unsigned char>(s[off + i])) !=
            std::tolower(static_cast<unsigned char>(suffix[i]))) {
            return false;
        }
    }
    return true;
}

std::string slugify(std::string_view s) {
    std::string out;
    bool prev_dash = false;
    for (char c : s) {
        const unsigned char uc = static_cast<unsigned char>(c);
        if (std::isalnum(uc)) {
            out.push_back(static_cast<char>(std::tolower(uc)));
            prev_dash = false;
        } else if (!prev_dash && !out.empty()) {
            out.push_back('-');
            prev_dash = true;
        }
    }
    while (!out.empty() && out.back() == '-') out.pop_back();
    return out.empty() ? "android-app" : out;
}

std::string sanitize_dirname(std::string_view s) {
    std::string out;
    for (char c : s) {
        const unsigned char uc = static_cast<unsigned char>(c);
        if (std::isalnum(uc) || c == '.' || c == '_' || c == '-') out.push_back(c);
        else out.push_back('_');
    }
    while (!out.empty() && out.front() == '.') out.erase(out.begin());
    return out.empty() ? "unknown.package" : out;
}

std::string sanitize_pipe(std::string_view s) {
    std::string out;
    for (char c : s) {
        out.push_back(c == '|' || c == '\n' || c == '\r' ? ' ' : c);
    }
    return out;
}

std::vector<std::string> split_pipe(std::string_view line) {
    std::vector<std::string> parts;
    std::size_t start = 0;
    while (start <= line.size()) {
        const std::size_t bar = line.find('|', start);
        if (bar == std::string_view::npos) {
            parts.emplace_back(line.substr(start));
            break;
        }
        parts.emplace_back(line.substr(start, bar - start));
        start = bar + 1;
    }
    return parts;
}

bool valid_image_bytes(const std::vector<std::uint8_t>& bytes, std::string* ext) {
    if (bytes.size() >= 8 && bytes[0] == 0x89u && bytes[1] == 'P' &&
        bytes[2] == 'N' && bytes[3] == 'G') {
        if (ext) *ext = ".png";
        return true;
    }
    if (bytes.size() >= 12 && std::memcmp(bytes.data(), "RIFF", 4) == 0 &&
        std::memcmp(bytes.data() + 8, "WEBP", 4) == 0) {
        if (ext) *ext = ".webp";
        return true;
    }
    return false;
}

int density_rank(std::string_view entry) {
    if (entry.find("xxxhdpi") != std::string_view::npos) return 6;
    if (entry.find("xxhdpi") != std::string_view::npos) return 5;
    if (entry.find("xhdpi") != std::string_view::npos) return 4;
    if (entry.find("hdpi") != std::string_view::npos) return 3;
    if (entry.find("mdpi") != std::string_view::npos) return 2;
    if (entry.find("ldpi") != std::string_view::npos) return 1;
    return 0;
}

std::string icon_reference(const ApkInfo& apk) {
    if (!apk.manifest.application_icon.empty()) return apk.manifest.application_icon;
    for (const auto& a : apk.manifest.activities) {
        if (a.launcher && !a.icon_ref.empty()) return a.icon_ref;
    }
    return {};
}

std::string extract_apk_icon(const ZipReader& zip, const ApkInfo& apk,
                             const std::string& icons_dir,
                             std::vector<std::string>* log) {
    const std::string reference = icon_reference(apk);
    std::string key = resolve_apk_resource_key(reference, apk.arsc);
    if (key.empty() && !reference.empty() && log) {
        log->push_back("Icon reference " + reference +
                       " could not be resolved through resources.arsc");
    }
    if (key.empty()) {
        // A conventional name to search for, not a claim that this APK has it.
        key = "ic_launcher";
        if (log) log->push_back("Searching for a conventional ic_launcher image");
    }

    struct Candidate {
        std::string entry;
        int rank = 0;
    };
    std::vector<Candidate> candidates;
    for (const auto& e : zip.entries()) {
        if (e.is_directory) continue;
        if (!starts_with(e.name, "res/mipmap") && !starts_with(e.name, "res/drawable")) {
            continue;
        }
        if (!ends_with_ci(e.name, ".png") && !ends_with_ci(e.name, ".webp") &&
            !ends_with_ci(e.name, ".xml")) {
            continue;
        }
        const fs::path p(e.name);
        std::string stem = p.stem().string();
        if (stem.empty()) continue;
        bool match = (stem == key) || (stem == key + "_foreground") ||
                     (stem == key + "_round");
        if (!match && (key == "ic_launcher" || stem.rfind("ic_launcher", 0) == 0)) {
            if (stem.rfind("ic_launcher", 0) == 0) match = true;
        }
        if (!match) continue;
        int rank = starts_with(e.name, "res/mipmap") ? 10 : 0;
        if (stem == key && !ends_with_ci(e.name, ".xml")) rank += 8;
        else if (stem == key + "_foreground") rank += 6;
        else if (stem == key + "_round") rank += 5;
        rank += density_rank(e.name);
        candidates.push_back({e.name, rank});
    }
    if (candidates.empty()) {
        if (log) log->push_back("No raster launch icon found in APK resources");
        return {};
    }
    std::stable_sort(candidates.begin(), candidates.end(),
                     [](const Candidate& a, const Candidate& b) { return a.rank > b.rank; });

    std::error_code ec;
    fs::create_directories(icons_dir, ec);
    for (const auto& c : candidates) {
        if (ends_with_ci(c.entry, ".xml")) {
            if (log) {
                log->push_back("Skipping adaptive-icon XML " + c.entry +
                               " (not a raster image)");
            }
            continue;
        }
        std::vector<std::uint8_t> bytes;
        if (!zip.read_entry(c.entry, &bytes)) continue;
        std::string ext;
        if (!valid_image_bytes(bytes, &ext)) continue;
        const fs::path dst = fs::path(icons_dir) / (slugify(apk.manifest.package_name) + ext);
        std::ofstream out(dst, std::ios::binary | std::ios::trunc);
        if (!out) continue;
        out.write(reinterpret_cast<const char*>(bytes.data()),
                  static_cast<std::streamsize>(bytes.size()));
        if (!out) continue;
        if (log) log->push_back("Extracted icon " + c.entry + " -> " + dst.string());
        return dst.string();
    }
    if (log) log->push_back("APK icon resources were not decodable raster images");
    return {};
}

bool write_registry(const std::string& path,
                    const std::vector<InstalledAndroidApp>& apps,
                    std::string* error) {
    std::error_code ec;
    const fs::path p(path);
    fs::create_directories(p.parent_path(), ec);
    const fs::path tmp = p.string() + ".tmp." + std::to_string(::getpid());
    {
        std::ofstream out(tmp, std::ios::trunc);
        if (!out) {
            if (error) *error = "failed to write Android registry: " + path;
            return false;
        }
        out << "# FinnOS Android installed app registry\n";
        for (const auto& a : apps) {
            std::string abis;
            for (std::size_t i = 0; i < a.abis.size(); ++i) {
                if (i) abis += ";";
                abis += sanitize_pipe(a.abis[i]);
            }
            std::string permissions;
            for (std::size_t i = 0; i < a.permissions.size(); ++i) {
                if (i) permissions += ";";
                std::string p = sanitize_pipe(a.permissions[i]);
                std::replace(p.begin(), p.end(), ';', '_');
                permissions += p;
            }
            std::string flags;
            if (a.microg_provider) flags += "microg-provider";
            if (a.signature_spoof_trusted) {
                if (!flags.empty()) flags += ";";
                flags += "sig-spoof";
            }
            if (!a.signer_fingerprint_sha256.empty()) {
                if (!flags.empty()) flags += ";";
                flags += "signer:" + a.signer_fingerprint_sha256;
            }
            if (!a.signer_cert_file.empty()) {
                if (!flags.empty()) flags += ";";
                flags += "cert:" + sanitize_pipe(a.signer_cert_file);
            }
            out << sanitize_pipe(a.id) << "|" << sanitize_pipe(a.name) << "|"
                << sanitize_pipe(a.package_name) << "|" << sanitize_pipe(a.version_name)
                << "|" << a.version_code << "|" << a.min_sdk << "|" << a.target_sdk
                << "|" << sanitize_pipe(a.main_activity) << "|"
                << sanitize_pipe(a.install_dir) << "|" << sanitize_pipe(a.package_path)
                << "|" << sanitize_pipe(a.icon_path) << "|" << abis << "|"
                << permissions << "|" << flags << "\n";
        }
        if (!out) {
            if (error) *error = "write error while saving Android registry";
            return false;
        }
    }
    fs::rename(tmp, p, ec);
    if (ec) {
        fs::remove(tmp, ec);
        if (error) *error = "failed to commit Android registry: " + ec.message();
        return false;
    }
    return true;
}

}  // namespace

std::string default_android_root_dir() {
    if (const char* home = std::getenv("HOME"); home && *home) {
        return std::string(home) + "/.local/share/finn/android";
    }
    return "/tmp/finn-android";
}

std::string default_android_apps_dir(const std::string& android_root) {
    const std::string root = android_root.empty() ? default_android_root_dir() : android_root;
    return (fs::path(root) / "apps").string();
}

std::string default_android_icons_dir(const std::string& android_root) {
    const std::string root = android_root.empty() ? default_android_root_dir() : android_root;
    return (fs::path(root) / "icons").string();
}

std::string default_android_registry_path(const std::string& android_root) {
    const std::string root = android_root.empty() ? default_android_root_dir() : android_root;
    return (fs::path(root) / "registry.conf").string();
}

AndroidDiagnosticReport diagnose_android_package(const std::string& path) {
    AndroidDiagnosticReport rep;
    rep.path = path;
    rep.apk = inspect_apk(path);
    if (!rep.apk.valid) {
        rep.error = rep.apk.error;
        return rep;
    }
    rep.valid = true;
    rep.api_compatible = rep.apk.api_compatible;
    rep.dex_analyzable = rep.apk.dex_valid;
    rep.native_abi_ok = rep.apk.native_abi_ok;
    rep.warnings = rep.apk.warnings;
    rep.summary = rep.apk.summary;
    rep.signature = rep.apk.signature;
    return rep;
}

AndroidInstallResult install_android_package(const std::string& path,
                                             const std::string& android_root) {
    AndroidInstallResult res;
    if (starts_with(path, "http://") || starts_with(path, "https://")) {
        res.error = "remote APK URLs are not supported; download the .apk first";
        return res;
    }
    {
        std::vector<std::string> mlog;
        std::string merr;
        const std::string root_dir =
            android_root.empty() ? default_android_root_dir() : android_root;
        if (ensure_microg_system_packages(root_dir, &mlog, &merr))
            res.log.insert(res.log.end(), mlog.begin(), mlog.end());
    }

    // Handle split-APK container bundles (.xapk / .apkm / .apks) transparently
    if (ends_with_ci(path, ".xapk") || ends_with_ci(path, ".apkm") ||
        ends_with_ci(path, ".apks")) {
        ZipReader bundle_zip;
        std::string zerr;
        if (!bundle_zip.open_file(path, &zerr)) {
            res.error = "failed to open split APK bundle: " + zerr;
            return res;
        }
        const fs::path stage = fs::temp_directory_path() /
            ("finn-android-bundle-" + std::to_string(::getpid()));
        std::error_code ec;
        fs::remove_all(stage, ec);
        fs::create_directories(stage, ec);
        if (!bundle_zip.extract_all(stage.string(), nullptr, &zerr)) {
            fs::remove_all(stage, ec);
            res.error = "failed to extract split APK bundle: " + zerr;
            return res;
        }
        std::vector<std::string> apks;
        std::vector<fs::path> obbs;
        for (const auto& entry : fs::recursive_directory_iterator(stage, ec)) {
            if (!entry.is_regular_file(ec)) continue;
            const std::string p = entry.path().string();
            if (ends_with_ci(p, ".apk")) apks.push_back(p);
            else if (ends_with_ci(p, ".obb")) obbs.push_back(entry.path());
        }
        if (apks.empty()) {
            fs::remove_all(stage, ec);
            res.error = "split APK bundle contains no .apk payloads";
            return res;
        }
        // Place base APK first (prefer base.apk or the APK containing classes.dex)
        std::stable_sort(apks.begin(), apks.end(), [](const std::string& a, const std::string& b) {
            const bool a_base = ends_with_ci(a, "base.apk");
            const bool b_base = ends_with_ci(b, "base.apk");
            if (a_base != b_base) return a_base;
            return a < b;
        });
        res = install_android_splits(apks, android_root);
        if (res.ok && !obbs.empty()) {
            const fs::path obb_dir = fs::path(res.app.install_dir) / "obb";
            fs::create_directories(obb_dir, ec);
            for (const auto& obb : obbs) {
                fs::copy_file(obb, obb_dir / obb.filename(),
                              fs::copy_options::overwrite_existing, ec);
                res.log.push_back("Installed OBB -> " + (obb_dir / obb.filename()).string());
            }
        }
        fs::remove_all(stage, ec);
        return res;
    }

    const ApkInfo apk = inspect_apk(path);
    if (!apk.valid) {
        res.error = apk.error.empty() ? "not a valid APK" : apk.error;
        return res;
    }
    if (!apk.api_compatible) {
        res.error = "APK requires minSdkVersion " + std::to_string(apk.manifest.min_sdk) +
                    ", above the modelled Android 17 / API 37 surface";
        return res;
    }
    if (!apk.dex_valid) {
        res.error = "APK contains DEX that failed header verification";
        return res;
    }
    if (apk.signature.tampered()) {
        res.error = "APK signature verification failed (" + apk.signature.scheme +
                    "): contents were changed after signing; refusing to install";
        return res;
    }
    // Non-host native libraries do not block installation: bytecode still
    // runs, and the missing libraries are reported at diagnose/run time.
    const bool abi_warned = !apk.native_abi_ok;

    ZipReader zip;
    std::string zerr;
    if (!zip.open_file(path, &zerr)) {
        res.error = zerr;
        return res;
    }

    const fs::path install_dir =
        fs::path(default_android_apps_dir(android_root)) /
        sanitize_dirname(apk.manifest.package_name);
    std::error_code ec;
    fs::create_directories(install_dir, ec);
    if (ec) {
        res.error = "failed to create install directory: " + ec.message();
        return res;
    }
    if (!zip.extract_all(install_dir.string(), nullptr, &zerr)) {
        res.error = "failed to extract APK contents: " + zerr;
        return res;
    }
    res.log.push_back("Extracted APK -> " + install_dir.string());

    const fs::path stored_pkg = install_dir / "app.apk";
    fs::copy_file(path, stored_pkg, fs::copy_options::overwrite_existing, ec);
    if (ec) {
        res.error = "failed to store APK: " + ec.message();
        return res;
    }
    const std::string icon =
        extract_apk_icon(zip, apk, default_android_icons_dir(android_root), &res.log);

    InstalledAndroidApp app;
    app.id = "android:" + slugify(apk.manifest.package_name);
    app.name = apk_display_name(apk);
    app.package_name = apk.manifest.package_name;
    app.version_name = apk.manifest.version_name;
    app.version_code = apk.manifest.version_code;
    app.min_sdk = apk.manifest.min_sdk;
    app.target_sdk = apk.manifest.target_sdk;
    app.main_activity = apk.manifest.main_activity();
    app.install_dir = install_dir.string();
    app.package_path = stored_pkg.string();
    app.icon_path = icon;
    for (const auto& lib : apk.native_libs) {
        const std::string abi = lib.abi.empty() ? std::string("unknown") : lib.abi;
        if (std::find(app.abis.begin(), app.abis.end(), abi) == app.abis.end()) {
            app.abis.push_back(abi);
        }
    }
    app.permissions = apk.manifest.permissions;
    if (!apk.signature.signer_fingerprints_sha256.empty())
        app.signer_fingerprint_sha256 =
            apk.signature.signer_fingerprints_sha256.front();
    if (!apk.signature.signer_cert_der.empty()) {
        const fs::path cert_path = fs::path(install_dir) / "signer-cert.der";
        std::ofstream cert_out(cert_path, std::ios::binary | std::ios::trunc);
        cert_out.write(reinterpret_cast<const char*>(apk.signature.signer_cert_der.data()),
                       static_cast<std::streamsize>(apk.signature.signer_cert_der.size()));
        if (cert_out) app.signer_cert_file = "signer-cert.der";
    }
    if (abi_warned) {
        res.log.push_back("Warning: native libraries do not match host ABI (" +
                          apk.host_abi +
                          "); bytecode will run but native code will not load");
    }
    if (apk.signature.v2_signature_verified) {
        res.log.push_back("Signature verified (" + apk.signature.scheme + ")");
    } else if (apk.signature.v1_digests_verified) {
        res.log.push_back(
            "v1 digest chain verified (" + apk.signature.scheme +
            "; PKCS#7 block not cryptographically checked)");
    } else if (apk.signature.scheme == "none") {
        res.log.push_back("Warning: APK is unsigned; provenance cannot be verified");
    }
    res.log.push_back("Installed " + app.name + " (" + app.package_name + ")");
    if (!apk.warnings.empty()) {
        res.log.push_back("Warnings: " + apk.warnings.front());
    }

    auto apps = discover_installed_android_apps(android_root);
    bool updated = false;
    for (auto& existing : apps) {
        if (existing.package_name == app.package_name) {
            const bool keep_spoof_trust = existing.signature_spoof_trusted;
            existing = app;
            existing.signature_spoof_trusted = keep_spoof_trust;
            updated = true;
            break;
        }
    }
    if (!updated) apps.push_back(app);
    if (!write_registry(default_android_registry_path(android_root), apps, &res.error)) {
        return res;
    }
    res.app = std::move(app);
    res.ok = true;
    return res;
}

AndroidInstallResult install_android_splits(const std::vector<std::string>& apk_paths,
                                            const std::string& android_root) {
    AndroidInstallResult res;
    if (apk_paths.empty()) {
        res.error = "no APK files provided for split install";
        return res;
    }
    // Verify every split before installing anything: splits are signed
    // APKs too, and a tampered split must not slip in beside a good base.
    for (const auto& split_path : apk_paths) {
        const ApkInfo info = inspect_apk(split_path);
        if (info.valid && info.signature.tampered()) {
            res.error = "split APK signature verification failed (" +
                        info.signature.scheme + "): " + split_path +
                        "; refusing to install";
            return res;
        }
    }
    std::size_t base_idx = 0;
    for (std::size_t i = 0; i < apk_paths.size(); ++i) {
        const ApkInfo info = inspect_apk(apk_paths[i]);
        if (info.valid && (!info.manifest.main_activity().empty() || !info.dex_files.empty())) {
            base_idx = i;
            break;
        }
    }
    res = install_android_package(apk_paths[base_idx], android_root);
    if (!res.ok) return res;

    std::error_code ec;
    const fs::path splits_dir = fs::path(res.app.install_dir) / "splits";
    for (std::size_t i = 0; i < apk_paths.size(); ++i) {
        if (i == base_idx) continue;
        fs::create_directories(splits_dir, ec);
        const fs::path src(apk_paths[i]);
        const fs::path dst = splits_dir / src.filename();
        fs::copy_file(src, dst, fs::copy_options::overwrite_existing, ec);
        if (!ec) {
            res.log.push_back("Installed split APK -> " + dst.string());
            ZipReader szip;
            if (szip.open_file(dst.string(), nullptr)) {
                szip.extract_all(res.app.install_dir, nullptr, nullptr);
                if (res.app.icon_path.empty()) {
                    const ApkInfo base_info = inspect_apk(res.app.package_path);
                    const std::string split_icon = extract_apk_icon(
                        szip, base_info, default_android_icons_dir(android_root), &res.log);
                    if (!split_icon.empty()) {
                        res.app.icon_path = split_icon;
                        auto all = discover_installed_android_apps(android_root);
                        for (auto& a : all) {
                            if (a.id == res.app.id) a.icon_path = split_icon;
                        }
                        write_registry(default_android_registry_path(android_root), all, nullptr);
                    }
                }
            }
        }
    }
    return res;
}

bool uninstall_android_app(const std::string& package_or_id,
                           const std::string& android_root,
                           std::string* error) {
    auto apps = discover_installed_android_apps(android_root);
    const auto it = std::find_if(apps.begin(), apps.end(), [&](const InstalledAndroidApp& a) {
        return a.package_name == package_or_id || a.id == package_or_id;
    });
    if (it == apps.end()) {
        if (error) *error = "Android app not installed: " + package_or_id;
        return false;
    }
    if (it->microg_provider) {
        if (error)
            *error = it->package_name +
                     " is the pre-installed FinnOS microG provider and cannot be "
                     "uninstalled; install a real microG APK (org.microg.*) to "
                     "replace it";
        return false;
    }
    std::error_code ec;
    fs::remove_all(it->install_dir, ec);
    if (!it->icon_path.empty()) fs::remove(it->icon_path, ec);
    apps.erase(it);
    if (!write_registry(default_android_registry_path(android_root), apps, error)) {
        return false;
    }
    return true;
}

std::vector<InstalledAndroidApp> discover_installed_android_apps(
    const std::string& android_root) {
    std::vector<InstalledAndroidApp> out;
    std::ifstream in(default_android_registry_path(android_root));
    if (!in) return out;
    std::string line;
    while (std::getline(in, line)) {
        while (!line.empty() && (line.back() == '\r' || line.back() == '\n')) line.pop_back();
        if (line.empty() || line.front() == '#') continue;
        const std::vector<std::string> f = split_pipe(line);
        if (f.size() < 11) continue;
        InstalledAndroidApp a;
        a.id = f[0];
        a.name = f[1];
        a.package_name = f[2];
        a.version_name = f[3];
        a.version_code = static_cast<std::uint32_t>(std::strtoul(f[4].c_str(), nullptr, 10));
        a.min_sdk = std::atoi(f[5].c_str());
        a.target_sdk = std::atoi(f[6].c_str());
        a.main_activity = f[7];
        a.install_dir = f[8];
        a.package_path = f[9];
        a.icon_path = f[10];
        if (f.size() > 11 && !f[11].empty()) {
            std::size_t start = 0;
            while (start <= f[11].size()) {
                const std::size_t semi = f[11].find(';', start);
                if (semi == std::string::npos) {
                    a.abis.push_back(f[11].substr(start));
                    break;
                }
                a.abis.push_back(f[11].substr(start, semi - start));
                start = semi + 1;
            }
        }
        if (f.size() > 12 && !f[12].empty()) {
            std::size_t start = 0;
            while (start <= f[12].size()) {
                const std::size_t semi = f[12].find(';', start);
                std::string perm = f[12].substr(
                    start, semi == std::string::npos ? std::string::npos : semi - start);
                if (!perm.empty()) a.permissions.push_back(std::move(perm));
                if (semi == std::string::npos) break;
                start = semi + 1;
            }
        }
        if (f.size() > 13 && !f[13].empty()) {
            std::size_t start = 0;
            while (start <= f[13].size()) {
                const std::size_t semi = f[13].find(';', start);
                const std::string flag = f[13].substr(
                    start, semi == std::string::npos ? std::string::npos : semi - start);
                if (flag == "microg-provider") a.microg_provider = true;
                else if (flag == "sig-spoof") a.signature_spoof_trusted = true;
                else if (flag.rfind("signer:", 0) == 0)
                    a.signer_fingerprint_sha256 = flag.substr(7);
                else if (flag.rfind("cert:", 0) == 0)
                    a.signer_cert_file = flag.substr(5);
                if (semi == std::string::npos) break;
                start = semi + 1;
            }
        }
        std::error_code ec;
        if (!fs::is_directory(a.install_dir, ec)) continue;  // stale registry row
        out.push_back(std::move(a));
    }
    return out;
}

AndroidRunReport run_android_package(const std::string& package_or_apk,
                                     bool headless,
                                     const std::string& android_root,
                                     std::string* error_out) {
    AndroidRunReport rep;
    const auto fail = [&](const std::string& msg) -> AndroidRunReport {
        rep.error = msg;
        if (error_out) *error_out = msg;
        return rep;
    };
    const std::string root =
        android_root.empty() ? default_android_root_dir() : android_root;

    // Pre-installed microG provider packages (idempotent; zero payload).
    {
        std::vector<std::string> mlog;
        std::string merr;
        if (ensure_microg_system_packages(root, &mlog, &merr)) {
            for (const auto& line : mlog) rep.lifecycle_log.push_back("microg: " + line);
        } else if (!merr.empty()) {
            rep.lifecycle_log.push_back("microg: provider registration failed: " + merr);
        }
    }

    std::string apk_path = package_or_apk;
    std::error_code ec;
    InstalledAndroidApp installed_row;
    bool have_row = false;
    if (!fs::is_regular_file(apk_path, ec)) {
        const auto apps = discover_installed_android_apps(root);
        const auto it = std::find_if(apps.begin(), apps.end(), [&](const InstalledAndroidApp& a) {
            return a.package_name == package_or_apk || a.id == package_or_apk;
        });
        if (it == apps.end()) return fail("Android app not installed: " + package_or_apk);
        if (it->microg_provider) {
            rep.ok = true;
            rep.package_name = it->package_name;
            rep.summary =
                it->package_name +
                " is a pre-installed FinnOS microG provider package (no launcher "
                "activity). Its GMS/GCM surface is served in-process by "
                "finn-android; install a real microG APK to replace it.\n";
            if (error_out) error_out->clear();
            return rep;
        }
        installed_row = *it;
        have_row = true;
        apk_path = it->package_path;
    }

    const ApkInfo apk = inspect_apk(apk_path);
    if (!apk.valid) return fail(apk.error.empty() ? "invalid APK" : apk.error);
    rep.package_name = apk.manifest.package_name;
    if (apk.signature.tampered())
        return fail("APK signature verification failed (" + apk.signature.scheme +
                    "); refusing to run modified contents");

    ZipReader zip;
    std::string zerr;
    if (!zip.open_file(apk_path, &zerr)) return fail(zerr);

    // ---- load every DEX (base + split APKs when installed) ----
    DexVm::Config vm_config;
    vm_config.package_name = apk.manifest.package_name;
    const fs::path data_root = fs::path(root) / "data" /
                               sanitize_dirname(apk.manifest.package_name);
    vm_config.data_dir = data_root.string();
    for (const char* sub : {"files", "cache", "shared_prefs", "external-storage",
                            "external-files", "app_data"})
        fs::create_directories(data_root / sub, ec);
    DexVm vm(vm_config);

    std::vector<std::string> dex_errors;
    const auto load_dexes_from_zip = [&](ZipReader& z) {
        for (const auto& e : z.entries()) {
            if (e.is_directory || !ends_with_ci(e.name, ".dex")) continue;
            std::vector<std::uint8_t> bytes;
            if (!z.read_entry(e.name, &bytes, &zerr)) continue;
            DexFile dex = parse_dex_bytes(bytes.data(), bytes.size());
            if (!dex.valid) {
                dex_errors.push_back(e.name + ": " + dex.error);
                continue;
            }
            std::string err;
            if (!vm.load_dex(std::move(dex), &err))
                dex_errors.push_back(e.name + ": " + err);
        }
    };
    load_dexes_from_zip(zip);
    if (have_row) {
        const fs::path splits_dir = fs::path(installed_row.install_dir) / "splits";
        if (fs::is_directory(splits_dir, ec)) {
            for (const auto& entry : fs::directory_iterator(splits_dir, ec)) {
                if (!entry.is_regular_file(ec) || !ends_with_ci(entry.path().string(), ".apk"))
                    continue;
                const ApkInfo split_info = inspect_apk(entry.path().string());
                if (split_info.valid && split_info.signature.tampered())
                    return fail("split APK signature verification failed (" +
                                split_info.signature.scheme + "): " +
                                entry.path().string());
                ZipReader szip;
                if (szip.open_file(entry.path().string(), &zerr))
                    load_dexes_from_zip(szip);
            }
        }
    }
    if (vm.dex_count() == 0) {
        return fail(dex_errors.empty() ? "no verifiable classes*.dex in APK"
                                       : dex_errors.front());
    }
    rep.lifecycle_log.push_back("dex: loaded " + std::to_string(vm.dex_count()) +
                                " DEX file(s), " + std::to_string(vm.class_count()) +
                                " class(es)");

    // ---- framework + JNI wiring ----
    AndroidFramework framework([&] {
        FrameworkHost host;
        host.package_name = apk.manifest.package_name;
        host.apk_path = apk_path;
        host.host_abi = apk.host_abi;
        const std::string packages_root = root;
        host.packages = [packages_root]() {
            std::vector<FrameworkPackage> out;
            for (const auto& a : discover_installed_android_apps(packages_root)) {
                FrameworkPackage fp;
                fp.name = a.name;
                fp.package_name = a.package_name;
                fp.version_name = a.version_name;
                fp.version_code = a.version_code;
                fp.main_activity = a.main_activity;
                fp.permissions = a.permissions;
                fp.signer_fingerprint_sha256 = a.signer_fingerprint_sha256;
                if (!a.signer_cert_file.empty())
                    fp.signer_cert_path =
                        (fs::path(a.install_dir) / a.signer_cert_file).string();
                fp.microg_provider = a.microg_provider;
                out.push_back(std::move(fp));
            }
            return out;
        };
        const ArscInfo arsc_copy = apk.arsc;
        host.resolve_resource = [arsc_copy](std::uint32_t id)
            -> std::optional<std::pair<std::string, std::string>> {
            for (const auto& r : arsc_copy.resources)
                if (r.id == id) return std::make_pair(r.type, r.key);
            return std::nullopt;
        };
        host.activity_theme = [&] {
            const auto descriptor = [&](const std::string& raw) {
                std::string dotted = raw;
                if (!dotted.empty() && dotted.front() == '.')
                    dotted = apk.manifest.package_name + dotted;
                for (char& c : dotted)
                    if (c == '.') c = '/';
                return "L" + dotted + ";";
            };
            const std::string main =
                descriptor(apk.manifest.main_activity());
            for (const auto& a : apk.manifest.activities) {
                const std::string cls =
                    a.target_activity.empty() ? a.name : a.target_activity;
                if (a.theme != 0u && descriptor(cls) == main) return a.theme;
            }
            return apk.manifest.application_theme;
        }();
        host.theme_attr = [arsc_copy](std::uint32_t sid, std::uint32_t aid)
            -> std::optional<std::pair<std::uint8_t, std::uint32_t>> {
            return arsc_copy.style_attr(sid, aid);
        };
        host.style_reaches_framework = [arsc_copy](std::uint32_t sid) {
            return arsc_copy.style_reaches_framework(sid);
        };
        host.read_asset = [apk_path](const std::string& asset)
            -> std::optional<std::vector<std::uint8_t>> {
            ZipReader azip;
            if (!azip.open_file(apk_path, nullptr)) return std::nullopt;
            std::vector<std::uint8_t> bytes;
            if (!azip.read_entry("assets/" + asset, &bytes, nullptr))
                return std::nullopt;
            return bytes;
        };
        return host;
    }());
    framework.seed_statics(vm);
    vm.set_framework_dispatch(
        [&framework](DexVm& dispatch_vm, const std::string& c, const std::string& n,
                     const std::string& s, const std::vector<VmValue>& a,
                     VmValue* o, std::string* e) {
            return framework.dispatch(dispatch_vm, c, n, s, a, o, e);
        });

    JniBridge jni;
    vm.set_native_dispatch(
        [&jni](DexVm& nvm, const std::string& c, const std::string& n,
               const std::string& s, const std::vector<VmValue>& a, VmValue* o,
               std::string* e) { return jni.dispatch(nvm, c, n, s, a, o, e); });

    // ---- native libraries (host ABI only, loaded directly) ----
    for (const auto& lib : apk.native_libs) {
        if (!lib.host_compatible) {
            rep.lifecycle_log.push_back("native: " + lib.entry + " [" + lib.abi +
                                        "] skipped (non-host ABI; no translation)");
            continue;
        }
        std::string lib_path;
        if (have_row) {
            lib_path = (fs::path(installed_row.install_dir) / lib.entry).string();
        } else {
            std::vector<std::uint8_t> bytes;
            if (!zip.read_entry(lib.entry, &bytes, &zerr)) continue;
            const fs::path staged = fs::path(root) / "tmp-lib" /
                                    sanitize_dirname(apk.manifest.package_name) /
                                    lib.entry;
            fs::create_directories(staged.parent_path(), ec);
            std::ofstream out(staged, std::ios::binary | std::ios::trunc);
            out.write(reinterpret_cast<const char*>(bytes.data()),
                      static_cast<std::streamsize>(bytes.size()));
            lib_path = staged.string();
        }
        std::string err;
        if (jni.load_library(lib_path, vm, &err))
            rep.lifecycle_log.push_back("native: loaded " + lib.entry);
        else
            rep.lifecycle_log.push_back("native: FAILED to load " + lib.entry + ": " + err);
    }

    // ---- activity + lifecycle ----
    const std::string activity_dotted = apk.manifest.main_activity();
    if (activity_dotted.empty()) return fail("no launcher activity declared in manifest");
    std::string activity_desc = activity_dotted;
    if (!activity_desc.empty() && activity_desc.front() == '.')
        activity_desc = apk.manifest.package_name + activity_desc;
    {
        std::string dotted = activity_desc;
        for (char& c : dotted)
            if (c == '.') c = '/';
        activity_desc = "L" + dotted + ";";
    }
    rep.activity = activity_dotted.front() == '.'
                       ? apk.manifest.package_name + activity_dotted
                       : activity_dotted;

    AndroidUiEngine ui;
    ui.set_title(apk_display_name(apk));
    bool inflated = false;
    std::vector<std::string> layout_warnings;
    vm.on_set_content_view = [&](const std::string& layout_key) {
        const std::string entry = "res/" + layout_key + ".xml";
        std::vector<std::uint8_t> bytes;
        if (zip.read_entry(entry, &bytes, &zerr) &&
            ui.inflate_binary_layout(bytes, apk.arsc, &layout_warnings, nullptr)) {
            inflated = true;
            return;
        }
        layout_warnings.push_back(entry + ": could not inflate");
    };

    // Application.onCreate runs before any activity in real Android (VLC's
    // Settings singleton, most apps' SDK init). Instantiate it first.
    if (!apk.manifest.application_name.empty()) {
        std::string app_desc = apk.manifest.application_name;
        if (!app_desc.empty() && app_desc.front() == '.')
            app_desc = apk.manifest.package_name + app_desc;
        std::string dotted = app_desc;
        for (char& c : dotted)
            if (c == '.') c = '/';
        app_desc = "L" + dotted + ";";
        if (vm.has_class(app_desc)) {
            const std::int32_t app_ref =
                vm.new_framework_object(app_desc, "application");
            vm.set_application_ref(app_ref);
            const VmCallResult init_r =
                vm.invoke_virtual(app_ref, "<init>", "()V", {});
            if (!init_r.ok && init_r.error.empty())
                rep.lifecycle_log.push_back("application <init>: threw " +
                                            init_r.exception_class + ": " +
                                            init_r.exception_message);
            else if (!init_r.ok)
                rep.lifecycle_log.push_back("application <init>: " + init_r.error);
            else
                rep.lifecycle_log.push_back("application <init>: executed");
            if (vm.method_access_flags(app_desc, "onCreate", "()V") >= 0) {
                const VmCallResult create_r =
                    vm.invoke_virtual(app_ref, "onCreate", "()V", {});
                if (create_r.ok)
                    rep.lifecycle_log.push_back("application onCreate: executed");
                else if (!create_r.error.empty())
                    rep.lifecycle_log.push_back("application onCreate VM error: " +
                                                create_r.error);
                else
                    rep.lifecycle_log.push_back("application onCreate: threw " +
                                                create_r.exception_class + ": " +
                                                create_r.exception_message);
            }
        }
    }

    const std::int32_t activity_ref = vm.new_framework_object(activity_desc, "activity");
    const std::int32_t intent_ref =
        framework_create_intent(vm, "android.intent.action.MAIN");
    framework_seed_activity_intent(vm, activity_ref, intent_ref);

    bool any_executed = false;
    bool fatal = false;
    const auto run_phase = [&](const std::string& phase, const std::string& sig,
                               const std::vector<VmValue>& call_args) {
        if (vm.method_access_flags(activity_desc, phase, sig) < 0) {
            rep.lifecycle_log.push_back(phase + ": skipped (not present in DEX)");
            return;
        }
        const VmCallResult r = vm.invoke_virtual(activity_ref, phase, sig, call_args);
        if (r.ok) {
            any_executed = true;
            rep.lifecycle_log.push_back(phase + ": executed on the FinnOS DEX VM");
        } else if (!r.error.empty()) {
            fatal = true;
            rep.lifecycle_log.push_back(phase + ": VM error: " + r.error);
        } else {
            fatal = true;
            rep.lifecycle_log.push_back(phase + ": threw " + r.exception_class +
                                        ": " + r.exception_message);
        }
    };

    {
        const VmCallResult init_r = vm.invoke_virtual(activity_ref, "<init>", "()V", {});
        if (!init_r.ok && init_r.error.empty())
            rep.lifecycle_log.push_back("<init>: threw " + init_r.exception_class +
                                        ": " + init_r.exception_message);
        else if (!init_r.ok)
            rep.lifecycle_log.push_back("<init>: " + init_r.error);
        else
            rep.lifecycle_log.push_back("<init>: executed");
    }

    {
        // Real Android calls Activity.attach(Context) between construction
        // and onCreate; androidx dispatches OnContextAvailableListeners from
        // it (FragmentActivity attaches its FragmentManager host there).
        const std::int32_t ctx_ref =
            vm.new_framework_object("Landroid/content/Context;", "context");
        const VmCallResult attach_r = vm.invoke_virtual(
            activity_ref, "attach", "(Landroid/content/Context;)V",
            {VmValue::object(ctx_ref)});
        if (attach_r.ok)
            rep.lifecycle_log.push_back("attach: executed");
        else if (!attach_r.error.empty())
            rep.lifecycle_log.push_back("attach: " + attach_r.error);
        else
            rep.lifecycle_log.push_back("attach: threw " +
                                        attach_r.exception_class + ": " +
                                        attach_r.exception_message);
    }

    const std::int32_t bundle_ref =
        vm.new_framework_object("Landroid/os/Bundle;", "bundle");
    run_phase("onCreate", "(Landroid/os/Bundle;)V", {VmValue::object(bundle_ref)});
    if (!fatal) run_phase("onStart", "()V", {});
    if (!fatal) run_phase("onResume", "()V", {});

    if (!inflated && !headless) {
        // First inflatable layout in the APK (existing preview behaviour).
        std::vector<std::string> layouts;
        for (const auto& e : zip.entries())
            if (!e.is_directory && starts_with(e.name, "res/layout/") &&
                ends_with_ci(e.name, ".xml"))
                layouts.push_back(e.name);
        std::sort(layouts.begin(), layouts.end());
        for (const auto& entry : layouts) {
            std::vector<std::uint8_t> bytes;
            if (!zip.read_entry(entry, &bytes, &zerr)) continue;
            if (ui.inflate_binary_layout(bytes, apk.arsc, &layout_warnings, nullptr)) {
                inflated = true;
                break;
            }
        }
        if (!inflated) {
            auto esc = [](const std::string& s) {
                std::string o;
                for (char c : s) {
                    if (c == '"' || c == '\\') o.push_back('\\');
                    if (c != '\n' && c != '\r') o.push_back(c);
                }
                return o;
            };
            const std::string fallback_json =
                "{\"type\":\"LinearLayout\",\"orientation\":\"vertical\",\"children\":["
                "{\"type\":\"TextView\",\"text\":\"" + esc(apk_display_name(apk)) + "\"},"
                "{\"type\":\"TextView\",\"text\":\"Package: " + esc(apk.manifest.package_name) + " (v" + esc(apk.manifest.version_name) + ")\"},"
                "{\"type\":\"TextView\",\"text\":\"Activity: " + esc(rep.activity) + "\"},"
                "{\"type\":\"TextView\",\"text\":\"Executed on the FinnOS DEX VM; UI is not AXML-inflatable (compiled/Compose UI).\"}"
                "]}";
            ui.inflate_json(fallback_json, nullptr);
        }
    }
    for (const auto& warning : layout_warnings)
        rep.lifecycle_log.push_back("layout: " + warning);
    for (const auto& line : vm.log()) rep.lifecycle_log.push_back("vm: " + line);

    // Stats line: what actually ran, and what was defaulted (not hidden).
    {
        const VmStats& stats = vm.stats();
        std::vector<std::pair<std::string, std::uint64_t>> defs(
            stats.defaulted_framework.begin(), stats.defaulted_framework.end());
        std::sort(defs.begin(), defs.end(),
                  [](const auto& a, const auto& b) { return a.second > b.second; });
        std::string summary = "executed " + std::to_string(stats.instructions) +
                              " instruction(s), " +
                              std::to_string(stats.invocations) + " invocation(s), " +
                              std::to_string(stats.native_calls) +
                              " native call(s); framework calls: " +
                              std::to_string(stats.framework_calls);
        if (!defs.empty()) {
            summary += "; defaulted framework classes (top): ";
            for (std::size_t i = 0; i < defs.size() && i < 5u; ++i) {
                if (i) summary += ", ";
                summary += defs[i].first + " x" + std::to_string(defs[i].second);
            }
        }
        summary += ".";
        if (any_executed)
            summary += " Lifecycle executed on the FinnOS DEX VM.";
        else
            summary += " No lifecycle bytecode was present to execute (preview).";
        rep.summary = summary + "\n";
    }

    if (fatal) {
        rep.ok = false;
        if (error_out) *error_out = "activity execution failed; see lifecycle log";
        rep.error = "activity execution failed; see lifecycle log";
        return rep;
    }
    if (headless) {
        rep.summary += ui.render_headless_summary();
    } else {
        ui.run_window(0, nullptr, false);
        rep.summary += "Qt6/Wayland window exited.\n";
    }
    rep.ok = true;
    if (error_out) error_out->clear();
    return rep;
}

bool mark_package_sig_spoof(const std::string& package_or_id,
                            const std::string& android_root, std::string* error) {
    auto apps = discover_installed_android_apps(android_root);
    bool found = false;
    for (auto& a : apps) {
        if (a.package_name == package_or_id || a.id == package_or_id) {
            a.signature_spoof_trusted = true;
            found = true;
            break;
        }
    }
    if (!found) {
        if (error) *error = "Android app not installed: " + package_or_id;
        return false;
    }
    return write_registry(default_android_registry_path(android_root), apps, error);
}

}  // namespace finn::android
