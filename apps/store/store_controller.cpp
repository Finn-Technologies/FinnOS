// Rewritten C++20 Qt6 StoreController for Finn Store.

#include "store_controller.hpp"

#include "common/paths.hpp"
#include "compat/android_runner.hpp"
#include "compat/app_suggest.hpp"
#include "compat/appimage_runner.hpp"
#include "compat/desktop_entry.hpp"
#include "compat/finnapp_installer.hpp"
#include "compat/flatpak_installer.hpp"
#include "compat/macos_runner.hpp"
#include "compat/ohos_runner.hpp"
#include "compat/wine_runner.hpp"
#include "providers/curated_catalog.hpp"
#include "providers/flathub_provider.hpp"
#include "providers/install_telemetry.hpp"
#include "providers/store_categories.hpp"
#include "providers/store_reviews.hpp"
#include "providers/store_search.hpp"
#include "providers/winget_provider.hpp"
#include "session/app_registry.hpp"
#include "session/client.hpp"

#include <QCoreApplication>
#include <QCryptographicHash>
#include <QDate>
#include <QDateTime>
#include <QDesktopServices>
#include <QNetworkDiskCache>
#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QFileDialog>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QNetworkReply>
#include <QNetworkRequest>
#include <QProcessEnvironment>
#include <QRegularExpression>
#include <QSet>
#include <QSocketNotifier>
#include <QStandardPaths>
#include <QTimer>
#include <QUrl>
#include <QUrlQuery>

#include <algorithm>
#include <cerrno>
#include <cstring>
#include <fcntl.h>
#include <filesystem>
#include <memory>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <termios.h>
#include <unistd.h>
#include <unordered_map>

namespace fs = std::filesystem;

namespace finn::apps {
namespace {

using finn::store::StoreAppItem;
using finn::store::StoreEcosystem;

QString qstr(const std::string& s) { return QString::fromStdString(s); }

QString item_text(const StoreAppItem& item, const std::string& text) {
    if (item.ecosystem == StoreEcosystem::Native && item.curated) {
        return QCoreApplication::translate("FinnOS", text.c_str());
    }
    return qstr(text);
}

// Provider descriptions arrive with HTML-era whitespace (non-breaking
// spaces, runs of blanks) that made the About text render with glued
// words and huge word gaps. Collapse horizontal whitespace runs to one
// space and turn non-breaking spaces into ordinary ones for display.
QString display_description(const StoreAppItem& item, const std::string& text) {
    QString out = item_text(item, text);
    out.replace(QChar(0x00A0), QLatin1Char(' '));
    static const QRegularExpression kRuns(QStringLiteral("[ \\t\\r]+"));
    out.replace(kRuns, QStringLiteral(" "));
    return out.trimmed();
}

// The one canonical category for an item, from every category string
// its provider reported (falling back to the primary category field).
QString canonical_for_item(const StoreAppItem& item) {
    std::vector<std::string> cats = item.categories;
    if (cats.empty() && !item.category.empty()) cats.push_back(item.category);
    return qstr(finn::store::primary_canonical_category(cats));
}

StoreEcosystem map_app_source(const finn::App& app) {
    switch (app.source) {
        case finn::AppSource::kNative:  return StoreEcosystem::Native;
        case finn::AppSource::kFlatpak: return StoreEcosystem::Flatpak;
        case finn::AppSource::kAndroid: return StoreEcosystem::Android;
        case finn::AppSource::kWindows:
        case finn::AppSource::kWinget:  return StoreEcosystem::Windows;
        case finn::AppSource::kMacos:   return StoreEcosystem::Macos;
        case finn::AppSource::kOhos:    return StoreEcosystem::Ohos;
        case finn::AppSource::kDesktop: {
            const std::string& cmd = app.command;
            if (cmd.find("finn-win") != std::string::npos ||
                cmd.find("wine") != std::string::npos ||
                cmd.find(".exe") != std::string::npos) {
                return StoreEcosystem::Windows;
            }
            if (cmd.find("finn-android") != std::string::npos) {
                return StoreEcosystem::Android;
            }
            return StoreEcosystem::Flatpak;
        }
        default:                        return StoreEcosystem::Native;
    }
}

bool ends_with_ci(const QString& s, const char* suffix) {
    return s.endsWith(QLatin1String(suffix), Qt::CaseInsensitive);
}

QString accent_for_ecosystem(StoreEcosystem eco) {
    switch (eco) {
        case StoreEcosystem::Native:  return QStringLiteral("#3b82f6");
        case StoreEcosystem::Flatpak: return QStringLiteral("#0ea5e9");
        case StoreEcosystem::Android: return QStringLiteral("#10b981");
        case StoreEcosystem::Windows: return QStringLiteral("#6366f1");
        case StoreEcosystem::Macos:   return QStringLiteral("#8b5cf6");
        case StoreEcosystem::Ohos:    return QStringLiteral("#f59e0b");
    }
    return QStringLiteral("#3b82f6");
}

QString mime_for_extension(const QString& rawExt) {
    const QString e = rawExt.trimmed().toLower().remove(QLatin1Char('.'));
    if (e == QLatin1String("7z")) return QStringLiteral("application/x-7z-compressed");
    if (e == QLatin1String("zip")) return QStringLiteral("application/zip");
    if (e == QLatin1String("rar")) return QStringLiteral("application/vnd.rar");
    if (e == QLatin1String("tar")) return QStringLiteral("application/x-tar");
    if (e == QLatin1String("gz") || e == QLatin1String("gzip")) return QStringLiteral("application/gzip");
    if (e == QLatin1String("xz")) return QStringLiteral("application/x-xz");
    if (e == QLatin1String("bz2")) return QStringLiteral("application/x-bzip2");
    if (e == QLatin1String("iso")) return QStringLiteral("application/x-cd-image");
    if (e == QLatin1String("pdf")) return QStringLiteral("application/pdf");
    if (e == QLatin1String("epub")) return QStringLiteral("application/epub+zip");
    if (e == QLatin1String("cbz")) return QStringLiteral("application/vnd.comicbook+zip");
    if (e == QLatin1String("cbr")) return QStringLiteral("application/vnd.comicbook-rar");
    if (e == QLatin1String("kdbx")) return QStringLiteral("application/x-keepass2");
    if (e == QLatin1String("txt") || e == QLatin1String("log") || e == QLatin1String("ini") || e == QLatin1String("cfg")) return QStringLiteral("text/plain");
    if (e == QLatin1String("md")) return QStringLiteral("text/markdown");
    if (e == QLatin1String("json")) return QStringLiteral("application/json");
    if (e == QLatin1String("xml")) return QStringLiteral("application/xml");
    if (e == QLatin1String("html") || e == QLatin1String("htm")) return QStringLiteral("text/html");
    if (e == QLatin1String("c") || e == QLatin1String("cpp") || e == QLatin1String("h") || e == QLatin1String("hpp")) return QStringLiteral("text/x-c++src");
    if (e == QLatin1String("py")) return QStringLiteral("text/x-python");
    if (e == QLatin1String("js")) return QStringLiteral("application/javascript");
    if (e == QLatin1String("mp4")) return QStringLiteral("video/mp4");
    if (e == QLatin1String("mkv")) return QStringLiteral("video/x-matroska");
    if (e == QLatin1String("mp3")) return QStringLiteral("audio/mpeg");
    if (e == QLatin1String("flac")) return QStringLiteral("audio/flac");
    if (e == QLatin1String("png")) return QStringLiteral("image/png");
    if (e == QLatin1String("jpg") || e == QLatin1String("jpeg")) return QStringLiteral("image/jpeg");
    return {};
}

QSet<QString> snapshot_wine_exes(const QString& prefix) {
    QSet<QString> out;
    std::error_code ec;
    for (const char* sub : {"drive_c/Program Files", "drive_c/Program Files (x86)"}) {
        const fs::path root = fs::path(prefix.toStdString()) / sub;
        if (!fs::is_directory(root, ec)) continue;
        for (const auto& entry : fs::recursive_directory_iterator(root, fs::directory_options::skip_permission_denied, ec)) {
            if (!entry.is_regular_file(ec)) continue;
            const QString p = QString::fromStdString(entry.path().string());
            if (p.endsWith(QLatin1String(".exe"), Qt::CaseInsensitive)) {
                out.insert(p);
            }
        }
    }
    return out;
}

QString find_best_windows_exe(const QString& prefix, const QSet<QString>& before, const QString& appName) {
    const QSet<QString> after = snapshot_wine_exes(prefix);
    QStringList candidates;
    for (const QString& p : after) {
        if (!before.contains(p)) candidates.append(p);
    }
    // If app was already installed (reinstall), search matching folder in after
    const QString needle = appName.toLower().remove(QLatin1Char(' ')).remove(QLatin1Char('-'));
    if (candidates.isEmpty()) {
        for (const QString& p : after) {
            QString low = p.toLower();
            low.remove(QLatin1Char(' ')).remove(QLatin1Char('-'));
            if (!needle.isEmpty() && low.contains(needle)) candidates.append(p);
        }
    }
    QString best;
    int best_score = -1000;
    for (const QString& p : candidates) {
        const QString base = QFileInfo(p).fileName().toLower();
        if (base.contains(QLatin1String("unins")) || base.contains(QLatin1String("uninstall")) ||
            base.contains(QLatin1String("setup")) || base.contains(QLatin1String("update")) ||
            base.contains(QLatin1String("crash")) || base.contains(QLatin1String("helper"))) {
            continue;
        }
        int score = 0;
        const auto pe = finn::compat::inspect_pe_file(p.toStdString());
        if (pe.valid && pe.is_gui) score += 50;
        if (base.contains(QLatin1String("fm.exe"))) score += 20;  // e.g. 7zFM.exe
        if (!needle.isEmpty() && base.contains(needle.left(4))) score += 25;
        if (score > best_score) {
            best_score = score;
            best = p;
        }
    }
    return best;
}

void register_windows_app_and_mimes(const QString& appId, const QString& wgid,
                                    const QString& name, const QString& exePath,
                                    const std::vector<std::string>& fileExts) {
    if (exePath.isEmpty()) return;
    const QString home = QDir::homePath();
    const QString conf = home + QStringLiteral("/") + QString::fromLatin1(finn::kUserWindowsConfRel);
    finn::compat::WindowsAppEntry entry;
    entry.id = appId.toStdString();
    entry.name = name.toStdString();
    entry.exe_path = exePath.toStdString();
    entry.icon = "windows";
    finn::compat::save_windows_app(conf.toStdString(), entry, nullptr);

    // Register Freedesktop .desktop entry with MimeType associations for file extensions
    QStringList mimes;
    for (const std::string& ext : fileExts) {
        const QString m = mime_for_extension(qstr(ext));
        if (!m.isEmpty() && !mimes.contains(m)) mimes.append(m);
    }
    QString slug = wgid.toLower();
    slug.replace(QRegularExpression(QStringLiteral("[^a-z0-9]+")), QStringLiteral("-"));
    const QString apps_dir = home + QStringLiteral("/.local/share/applications");
    QDir().mkpath(apps_dir);
    QFile df(apps_dir + QStringLiteral("/finn-win-") + slug + QStringLiteral(".desktop"));
    if (df.open(QIODevice::WriteOnly | QIODevice::Truncate | QIODevice::Text)) {
        QByteArray content;
        content.append("[Desktop Entry]\nType=Application\n");
        content.append("Name=" + name.toUtf8() + "\n");
        content.append("Exec=/usr/local/bin/finn-win \"" + exePath.toUtf8() + "\" %f\n");
        content.append("Icon=windows\n");
        content.append("Categories=Utility;\n");
        if (!mimes.isEmpty()) {
            content.append("MimeType=" + mimes.join(QLatin1Char(';')).toUtf8() + ";\n");
        }
        df.write(content);
        df.close();
        QProcess::startDetached(QStringLiteral("update-desktop-database"), {apps_dir});
    }
}

}  // namespace

StoreController::StoreController(QObject* parent)
    : QAbstractListModel(parent),
      nam_(new QNetworkAccessManager(this)),
      search_debounce_(new QTimer(this)) {
    search_debounce_->setSingleShot(true);
    search_debounce_->setInterval(250);
    connect(search_debounce_, &QTimer::timeout, this, [this]() {
        const QString q = search_query_.trimmed();
        if (q.size() >= 2) searchOnline(q);
    });

    // On-disk HTTP cache: repeat category/search visits and icon
    // downloads stay instant across launches instead of re-fetching.
    auto* disk_cache = new QNetworkDiskCache(this);
    const QString cache_dir = QDir::homePath() + QStringLiteral("/.cache/finn/store/http");
    QDir().mkpath(cache_dir);
    disk_cache->setCacheDirectory(cache_dir);
    disk_cache->setMaximumCacheSize(64 * 1024 * 1024);
    nam_->setCache(disk_cache);

    curated_ = finn::store::build_curated_catalog();
    probeRuntimes();
    rebuildCatalog();
    fetchFlathubCollection(flathub_collection_, 1, false);
}

int StoreController::rowCount(const QModelIndex& parent) const {
    return parent.isValid() ? 0 : static_cast<int>(filtered_.size());
}

QVariant StoreController::data(const QModelIndex& index, int role) const {
    if (!index.isValid() || index.row() < 0 ||
        index.row() >= static_cast<int>(filtered_.size())) {
        return {};
    }
    const auto& a = filtered_[static_cast<std::size_t>(index.row())];
    const QString id = qstr(a.id);
    const auto task = tasks_.value(id);

    switch (role) {
        case IdRole:             return id;
        case NameRole:           return item_text(a, a.name);
        case SubtitleRole:       return item_text(a, a.subtitle);
        case DescriptionRole:    return display_description(a, a.description);
        case DeveloperRole:      return qstr(a.developer);
        case VersionRole:        return qstr(a.version);
        case CategoryRole:       return qstr(a.category);
        case EcosystemIdRole:    return QString::fromLatin1(finn::store::ecosystem_id(a.ecosystem));
        case EcosystemLabelRole: return QString::fromLatin1(finn::store::ecosystem_label(a.ecosystem));
        case IconRole:           return qstr(a.icon);
        case RatingRole:         return a.rating;
        case SizeLabelRole:      return qstr(a.size_label);
        case VerifiedRole:       return a.verified;
        case VerifiedSourceRole: return qstr(a.verified_source);
        case InstalledRole:      return a.installed;
        case UpdateAvailableRole:return a.update_available;
        case EditorialTagRole:   return item_text(a, a.editorial_tag);
        case AccentHexRole:      return qstr(a.accent_hex);
        case InstallRefRole:     return qstr(a.install_ref);
        case ReviewCountRole:    return a.review_count;
        case CanonicalCategoryRole: return canonical_for_item(a);
        case ProgressRole:       return task.progress;
        case TaskStateRole:      return task.state;
        default:                 return {};
    }
}

QHash<int, QByteArray> StoreController::roleNames() const {
    return {
        {IdRole, "appId"},
        {NameRole, "name"},
        {SubtitleRole, "subtitle"},
        {DescriptionRole, "description"},
        {DeveloperRole, "developer"},
        {VersionRole, "version"},
        {CategoryRole, "category"},
        {EcosystemIdRole, "ecosystemId"},
        {EcosystemLabelRole, "ecosystemLabel"},
        {IconRole, "iconName"},
        {RatingRole, "rating"},
        {SizeLabelRole, "sizeLabel"},
        {VerifiedRole, "verified"},
        {VerifiedSourceRole, "verifiedSource"},
        {InstalledRole, "installed"},
        {UpdateAvailableRole, "updateAvailable"},
        {EditorialTagRole, "editorialTag"},
        {AccentHexRole, "accentHex"},
        {InstallRefRole, "installRef"},
        {ReviewCountRole, "reviewCount"},
        {CanonicalCategoryRole, "categoryId"},
        {ProgressRole, "taskProgress"},
        {TaskStateRole, "taskState"},
    };
}

void StoreController::setActiveTab(const QString& tab) {
    const QString clean = tab.trimmed().toLower();
    if (clean.isEmpty() || clean == active_tab_) return;
    active_tab_ = clean;
    emit filterChanged();
    rebuildFiltered();
}

void StoreController::setSearchQuery(const QString& q) {
    if (q == search_query_) return;
    search_query_ = q;
    emit filterChanged();
    rebuildFiltered();

    const QString needle = search_query_.trimmed();
    if (needle.size() >= 2) {
        // Local results are already on screen (ranked). Debounce the
        // online query behind them; a newer keystroke supersedes any
        // in-flight search instead of queueing behind it.
        search_debounce_->start();
    } else {
        search_debounce_->stop();
        if (!remote_search_.empty()) {
            // Clearing the query restores the browse catalog that the
            // search results had been merged over.
            remote_search_.clear();
            search_total_hits_ = 0;
            rebuildCatalog();
            emit flathubBrowseChanged();
        }
    }
}

void StoreController::setBusy(bool busy, const QString& message, const QString& kind) {
    busy_ = busy;
    busy_message_ = busy ? message : QString();
    loading_kind_ = busy ? kind : QString();
    emit busyChanged();
}

bool StoreController::hasMoreResults() const {
    if (!search_query_.trimmed().isEmpty() && search_total_hits_ > 0) {
        return search_page_ < search_total_pages_;
    }
    return flathubHasMore();
}

void StoreController::loadMore() {
    if (busy_) return;
    if (!search_query_.trimmed().isEmpty() && search_page_ < search_total_pages_) {
        queryFlathub(search_query_.trimmed(), search_page_ + 1, true);
        return;
    }
    loadMoreFlathub();
}

void StoreController::setSortMode(const QString& mode) {
    const QString clean = mode.trimmed().toLower();
    if (clean.isEmpty() || clean == sort_mode_) return;
    if (clean != QLatin1String("relevance") && clean != QLatin1String("rating") &&
        clean != QLatin1String("name")) {
        return;
    }
    sort_mode_ = clean;
    emit filterChanged();
    rebuildFiltered();
}

void StoreController::setSelectedCategory(const QString& id) {
    const QString clean = id.trimmed().toLower();
    if (clean.isEmpty() || clean == selected_category_) return;
    selected_category_ = clean;
    emit categoriesChanged();
    rebuildFiltered();
    if (active_tab_ == QLatin1String("discover")) return;
    if (clean == QLatin1String("all")) {
        // Back to the last special collection (Popular by default).
        const QString endpoint = finn::store::is_special_collection(
                                     flathub_collection_.toLatin1())
                                     ? flathub_collection_
                                     : QStringLiteral("popular");
        if (endpoint != flathub_collection_ || remote_flathub_.empty()) {
            fetchFlathubCollection(endpoint, 1, false);
        } else {
            flathub_collection_ = endpoint;
            emit flathubBrowseChanged();
        }
        return;
    }
    const QString endpoint =
        qstr(finn::store::flathub_collection_for_category(clean.toStdString()));
    if (!endpoint.isEmpty() && endpoint != flathub_collection_) {
        fetchFlathubCollection(endpoint, 1, false);
    }
}

void StoreController::setFlathubCollection(const QString& col) {
    const QString clean = col.trimmed();
    if (clean.isEmpty()) return;
    // A special collection (Popular/Trending/...) clears any category
    // filter; a category endpoint leaves selectedCategory to its setter.
    if (finn::store::is_special_collection(clean.toLatin1()) &&
        selected_category_ != QLatin1String("all")) {
        selected_category_ = QStringLiteral("all");
        emit categoriesChanged();
    }
    if (clean == flathub_collection_) return;
    flathub_collection_ = clean;
    emit flathubBrowseChanged();
    fetchFlathubCollection(flathub_collection_, 1, false);
}

void StoreController::setAndroidCollection(const QString& col) {
    const QString clean = col.trimmed();
    if (clean.isEmpty() || clean == android_collection_) return;
    android_collection_ = clean;
    emit flathubBrowseChanged();
    fetchAndroidCollection(android_collection_);
}

void StoreController::setWingetCollection(const QString& col) {
    const QString clean = col.trimmed();
    if (clean.isEmpty() || clean == winget_collection_) return;
    winget_collection_ = clean;
    emit flathubBrowseChanged();
    fetchWingetCollection(winget_collection_);
}

void StoreController::loadMoreFlathub() {
    if (busy_ || !flathubHasMore()) return;
    fetchFlathubCollection(flathub_collection_, flathub_page_ + 1, true);
}

void StoreController::refreshLanguage() {
    rebuildDiscoverShelves();
    rebuildFiltered();
    refreshSelectedDetail();
}

void StoreController::reload() {
    probeRuntimes();
    // Session caches are stale after an install/reload; the on-disk
    // HTTP cache still serves repeat visits instantly.
    browse_cache_.clear();
    search_cache_.clear();
    remote_search_.clear();
    rebuildCatalog();
    // Only the catalog this UI displays (Native + Flathub) is fetched.
    // Android/Windows providers keep their install paths below for
    // sideloaded/local items, but their remote catalogs are not pulled
    // into a grid that then discards them.
    fetchFlathubCollection(flathub_collection_, 1, false);
}

void StoreController::probeRuntimes() {
    const bool has_flatpak = finn::compat::executable_exists("flatpak");
    const auto android = finn::compat::probe_android_runtime();
    const auto wine = finn::compat::probe_wine_runtime();
    const auto macos = finn::compat::probe_macos_runtime();
    const auto ohos = finn::compat::probe_ohos_runtime();

    QVariantMap m;
    m.insert(QStringLiteral("flatpakReady"), has_flatpak);
    m.insert(QStringLiteral("androidReady"), android.ready);
    m.insert(QStringLiteral("androidSummary"), qstr(android.summary));
    m.insert(QStringLiteral("windowsReady"), wine.ready);
    m.insert(QStringLiteral("windowsSummary"), qstr(wine.summary));
    m.insert(QStringLiteral("macosReady"), macos.gui_ready);
    m.insert(QStringLiteral("ohosReady"), ohos.ready);
    m.insert(QStringLiteral("auroraAuthenticated"), aurora_session_.authenticated);
    runtime_status_ = std::move(m);
    emit runtimeChanged();
}

void StoreController::rebuildCatalog() {
    const auto reg = finn::AppRegistry::load_all(finn::kCataloguePath, finn::kInstalledPath);

    std::vector<StoreAppItem> merged;
    std::unordered_map<std::string, std::size_t> by_id;

    // Seed with curated FinnOS + Linux items; when live Flathub hits are loaded,
    // lead with live Flathub results so official icons and fresh metadata shine.
    const bool have_live_flathub = !remote_flathub_.empty();
    for (const auto& c : curated_) {
        if (c.ecosystem != StoreEcosystem::Native && c.ecosystem != StoreEcosystem::Flatpak) continue;
        if (have_live_flathub && c.ecosystem == StoreEcosystem::Flatpak) continue;
        by_id[c.id] = merged.size();
        merged.push_back(c);
    }

    auto upsert_remote = [&](const std::vector<StoreAppItem>& src) {
        for (const auto& r : src) {
            if (r.ecosystem != StoreEcosystem::Native && r.ecosystem != StoreEcosystem::Flatpak) continue;
            const auto it = by_id.find(r.id);
            if (it == by_id.end()) {
                by_id[r.id] = merged.size();
                merged.push_back(r);
            } else if (r.icon.rfind("https://", 0) == 0) {
                merged[it->second].icon = r.icon;
                if (!r.developer.empty()) merged[it->second].developer = r.developer;
                if (!r.subtitle.empty()) merged[it->second].subtitle = r.subtitle;
            }
        }
    };
    upsert_remote(remote_flathub_);
    // Search hits overlay the browse catalog by id (fresh metadata
    // wins) without destroying it, so clearing a search restores the
    // browse results exactly as they were.
    upsert_remote(remote_search_);

    // Collection and search refreshes can omit an item with an open page or an
    // active install. Keep it addressable until the page or task closes.
    for (const auto& previous : all_items_) {
        const QString id = qstr(previous.id);
        if (id != selected_app_id_ && !tasks_.contains(id)) continue;
        if (!by_id.try_emplace(previous.id, merged.size()).second) continue;
        merged.push_back(previous);
        merged.back().installed = false;
    }

    // Reconcile with real installed FinnOS & Linux apps from AppRegistry
    for (const auto& inst : reg.apps()) {
        const StoreEcosystem eco = map_app_source(inst);
        if (eco != StoreEcosystem::Native && eco != StoreEcosystem::Flatpak) continue;
        bool matched = false;
        for (auto& item : merged) {
            const bool id_match = (item.id == inst.id || item.session_app_id == inst.id ||
                                   ("flatpak:" + item.install_ref) == inst.id ||
                                   item.install_ref == inst.command);
            if (id_match) {
                item.installed = inst.installed;
                item.session_app_id = inst.id;
                if (!inst.icon.empty() && item.icon.find('.') != std::string::npos &&
                    inst.icon[0] == '/') {
                    item.icon = inst.icon;
                }
                matched = true;
                break;
            }
        }
        if (!matched && inst.installed) {
            StoreAppItem item;
            item.id = inst.id;
            item.session_app_id = inst.id;
            item.install_ref = inst.command.empty() ? inst.id : inst.command;
            item.name = inst.name;
            item.subtitle = inst.note.empty() ? std::string(finn::store::ecosystem_label(eco))
                                              : inst.note;
            item.description = item.subtitle;
            item.developer = (eco == StoreEcosystem::Native) ? "FinnOS" : "Installed App";
            item.category = inst.category.empty() ? "Utilities" : inst.category;
            item.ecosystem = eco;
            item.icon = inst.icon.empty() ? "app-grid.svg" : inst.icon;
            item.installed = true;
            item.verified = (eco == StoreEcosystem::Native);
            item.verified_source = (eco == StoreEcosystem::Native) ? "FinnOS Core" : "";
            item.accent_hex = accent_for_ecosystem(eco).toStdString();
            by_id[item.id] = merged.size();
            merged.push_back(std::move(item));
        }
    }

    installed_count_ = 0;
    updates_count_ = 0;
    for (auto& item : merged) {
        if (item.ecosystem == StoreEcosystem::Flatpak &&
            updatable_flatpaks_.contains(qstr(item.install_ref))) {
            item.update_available = true;
        }
        if (item.installed) ++installed_count_;
        if (item.update_available) ++updates_count_;
    }

    all_items_ = std::move(merged);
    rebuildCategories();
    rebuildDiscoverShelves();
    rebuildFiltered();
    refreshSelectedDetail();
    emit catalogChanged();
}

void StoreController::rebuildCategories() {
    // Counts describe the catalog currently loaded (curated + the
    // browse/search page on screen) — the UI labels them as such and
    // never presents them as Flathub-wide totals.
    QHash<QString, int> counts;
    for (const auto& a : all_items_) {
        if (a.ecosystem != StoreEcosystem::Native && a.ecosystem != StoreEcosystem::Flatpak) {
            continue;
        }
        counts[canonical_for_item(a)] += 1;
    }

    QVariantList out;
    QVariantMap all_entry;
    all_entry.insert(QStringLiteral("id"), QStringLiteral("all"));
    all_entry.insert(QStringLiteral("label"),
                     QCoreApplication::translate("FinnOS", "All Apps"));
    all_entry.insert(QStringLiteral("icon"), QStringLiteral("grid"));
    all_entry.insert(QStringLiteral("count"), static_cast<int>(all_items_.size()));
    out.append(all_entry);

    for (const auto& def : finn::store::store_categories()) {
        QVariantMap m;
        m.insert(QStringLiteral("id"), qstr(def.id));
        m.insert(QStringLiteral("label"), QCoreApplication::translate("FinnOS", def.label));
        m.insert(QStringLiteral("icon"), qstr(def.icon));
        m.insert(QStringLiteral("count"), counts.value(qstr(def.id), 0));
        out.append(m);
    }
    categories_ = std::move(out);
    emit categoriesChanged();
}

void StoreController::rebuildDiscoverShelves() {
    QVariantList heroes;
    QVariantList essentials_list, popular_list, creative_list;

    for (const auto& a : all_items_) {
        if (a.ecosystem != StoreEcosystem::Native && a.ecosystem != StoreEcosystem::Flatpak) {
            continue;
        }
        const QVariantMap m = itemToMap(a);
        if (a.featured_hero) heroes.append(m);
        if (a.ecosystem == StoreEcosystem::Native && (a.curated || a.installed)) {
            if (essentials_list.size() < 8) essentials_list.append(m);
        } else if (a.ecosystem == StoreEcosystem::Flatpak) {
            if (popular_list.size() < 8) popular_list.append(m);
        }
        const QString canon = canonical_for_item(a);
        if ((canon == QLatin1String("development") || canon == QLatin1String("graphics") ||
             canon == QLatin1String("audio-video")) &&
            creative_list.size() < 8) {
            creative_list.append(m);
        }
    }
    hero_items_ = std::move(heroes);
    QVariantList shelves;
    auto push_shelf = [&](const QString& title, const QString& subtitle,
                          const QString& tabId, const QString& categoryId,
                          const QVariantList& items) {
        if (items.isEmpty()) return;
        QVariantMap s;
        s.insert(QStringLiteral("title"), title);
        s.insert(QStringLiteral("subtitle"), subtitle);
        s.insert(QStringLiteral("tabId"), tabId);
        s.insert(QStringLiteral("categoryId"), categoryId);
        s.insert(QStringLiteral("items"), items);
        shelves.append(s);
    };
    push_shelf(QCoreApplication::translate("FinnOS", "Popular Now"),
               QCoreApplication::translate("FinnOS", "Most loved desktop apps ready to install in one click"),
               QStringLiteral("apps"), QStringLiteral("all"), popular_list);
    push_shelf(QCoreApplication::translate("FinnOS", "Essentials"),
               QCoreApplication::translate("FinnOS", "Built-in everyday tools crafted for speed and clarity"),
               QStringLiteral("apps"), QStringLiteral("all"), essentials_list);
    push_shelf(QCoreApplication::translate("FinnOS", "Create & Code"),
               QCoreApplication::translate("FinnOS", "Design, video, audio, and development studios"),
               QStringLiteral("apps"), QStringLiteral("graphics"), creative_list);
    discover_shelves_ = std::move(shelves);
}

void StoreController::rebuildFiltered() {
    const std::vector<std::string> tokens =
        finn::store::search_tokens(search_query_.trimmed().toStdString());
    const QString needle = search_query_.trimmed().toLower();
    const bool has_query = !tokens.empty();
    const bool browsing = active_tab_ == QLatin1String("apps") ||
                          active_tab_ == QLatin1String("discover") ||
                          active_tab_ == QLatin1String("flatpak");

    struct Scored {
        int score = 0;
        const StoreAppItem* item = nullptr;
    };
    std::vector<Scored> scored;
    scored.reserve(all_items_.size());

    for (const auto& a : all_items_) {
        if (a.ecosystem != StoreEcosystem::Native && a.ecosystem != StoreEcosystem::Flatpak) {
            continue;
        }
        bool tab_ok = true;
        if (browsing) {
            tab_ok = true;
        } else if (active_tab_ == QLatin1String("native")) {
            tab_ok = (a.ecosystem == StoreEcosystem::Native);
        } else if (active_tab_ == QLatin1String("updates")) {
            tab_ok = a.update_available;
        } else if (active_tab_ == QLatin1String("installed")) {
            tab_ok = a.installed;
        }
        if (!tab_ok) continue;

        // Category filter applies to browsing (not while searching,
        // where the query already narrows the field).
        if (browsing && needle.isEmpty() &&
            selected_category_ != QLatin1String("all") &&
            canonical_for_item(a) != selected_category_) {
            continue;
        }

        int score = 0;
        if (has_query) {
            const std::string name = item_text(a, a.name).toStdString();
            const std::string sub = item_text(a, a.subtitle).toStdString();
            score = finn::store::search_score(tokens, name, sub, a.developer, a.category,
                                              a.keywords, a.install_ref);
            // Translated curated text is covered above via item_text;
            // raw provider text still counts for untranslated fields.
            if (score < 0) {
                score = finn::store::search_score(tokens, a.name, a.subtitle, a.developer,
                                                  a.category, a.keywords, a.install_ref);
            }
            if (score < 0) continue;
        }
        scored.push_back(Scored{score, &a});
    }

    const auto by_name = [](const Scored& x, const Scored& y) {
        return qstr(x.item->name).toLower() < qstr(y.item->name).toLower();
    };
    if (sort_mode_ == QLatin1String("name")) {
        std::stable_sort(scored.begin(), scored.end(), by_name);
    } else if (sort_mode_ == QLatin1String("rating")) {
        std::stable_sort(scored.begin(), scored.end(), [](const Scored& x, const Scored& y) {
            if (x.item->rating != y.item->rating) return x.item->rating > y.item->rating;
            return qstr(x.item->name).toLower() < qstr(y.item->name).toLower();
        });
    } else if (has_query) {
        // Relevance first, then rating, then name — deterministic.
        std::stable_sort(scored.begin(), scored.end(), [](const Scored& x, const Scored& y) {
            if (x.score != y.score) return x.score > y.score;
            if (x.item->rating != y.item->rating) return x.item->rating > y.item->rating;
            return qstr(x.item->name).toLower() < qstr(y.item->name).toLower();
        });
    }

    std::vector<StoreAppItem> next;
    next.reserve(scored.size());
    for (const auto& s : scored) next.push_back(*s.item);

    beginResetModel();
    filtered_ = std::move(next);
    endResetModel();
    emit catalogChanged();
}

QVariantMap StoreController::itemToMap(const StoreAppItem& a, bool includeSimilar) const {
    const QString id = qstr(a.id);
    const auto task = tasks_.value(id);
    QVariantMap m;
    m.insert(QStringLiteral("appId"), id);
    m.insert(QStringLiteral("name"), item_text(a, a.name));
    m.insert(QStringLiteral("subtitle"), item_text(a, a.subtitle));
    m.insert(QStringLiteral("description"), display_description(a, a.description));
    m.insert(QStringLiteral("developer"), qstr(a.developer));
    m.insert(QStringLiteral("version"), qstr(a.version));
    m.insert(QStringLiteral("category"), qstr(a.category));
    m.insert(QStringLiteral("categoryId"), canonical_for_item(a));
    m.insert(QStringLiteral("keywords"), qstr(a.keywords));
    m.insert(QStringLiteral("contentRating"), qstr(a.content_rating));
    m.insert(QStringLiteral("ecosystemId"), QString::fromLatin1(finn::store::ecosystem_id(a.ecosystem)));
    m.insert(QStringLiteral("ecosystemLabel"), QString::fromLatin1(finn::store::ecosystem_label(a.ecosystem)));
    m.insert(QStringLiteral("iconName"), qstr(a.icon));
    m.insert(QStringLiteral("rating"), a.rating);
    m.insert(QStringLiteral("reviewCount"), a.review_count);
    m.insert(QStringLiteral("sizeLabel"), qstr(a.size_label));
    m.insert(QStringLiteral("verified"), a.verified);
    m.insert(QStringLiteral("verifiedSource"), qstr(a.verified_source));
    m.insert(QStringLiteral("installed"), a.installed);
    m.insert(QStringLiteral("updateAvailable"), a.update_available);
    m.insert(QStringLiteral("editorialTag"), item_text(a, a.editorial_tag));
    m.insert(QStringLiteral("accentHex"), qstr(a.accent_hex));
    m.insert(QStringLiteral("installRef"), qstr(a.install_ref));
    m.insert(QStringLiteral("taskProgress"), task.progress);
    m.insert(QStringLiteral("taskState"), task.state);
    m.insert(QStringLiteral("taskSpeed"), task.speed);
    m.insert(QStringLiteral("taskEta"), task.eta);
    m.insert(QStringLiteral("taskError"), task_errors_.value(qstr(a.id)));

    QStringList perms;
    for (const auto& p : a.permissions) perms.append(item_text(a, p));
    m.insert(QStringLiteral("permissions"), perms);

    QStringList shots;
    for (const auto& s : a.screenshots) shots.append(qstr(s));
    m.insert(QStringLiteral("screenshots"), shots);

    // Reviews: provider-reported entries verbatim. Nothing is
    // synthesised when a provider reports none.
    const QVariantList reviews = reviewsForItem(a);
    m.insert(QStringLiteral("reviews"), reviews);
    QVariantList distribution;
    {
        std::vector<finn::store::StoreReview> all;
        for (const auto& r : a.reviews) all.push_back(r);
        for (const int c : finn::store::star_distribution(all)) distribution.append(c);
    }
    m.insert(QStringLiteral("ratingDistribution"), distribution);

    if (includeSimilar) {
        const QString canon = canonical_for_item(a);
        std::vector<const StoreAppItem*> similar;
        for (const auto& other : all_items_) {
            if (other.id == a.id) continue;
            if (other.ecosystem != StoreEcosystem::Native &&
                other.ecosystem != StoreEcosystem::Flatpak) {
                continue;
            }
            if (canonical_for_item(other) == canon) similar.push_back(&other);
        }
        std::stable_sort(similar.begin(), similar.end(),
                         [](const StoreAppItem* x, const StoreAppItem* y) {
                             if (x->rating != y->rating) return x->rating > y->rating;
                             return x->name < y->name;
                         });
        QVariantList similar_maps;
        for (const auto* s : similar) {
            if (similar_maps.size() >= 8) break;
            similar_maps.append(itemToMap(*s, false));
        }
        m.insert(QStringLiteral("similarApps"), similar_maps);
    }
    return m;
}

QVariantList StoreController::reviewsForItem(const StoreAppItem& item) const {
    QVariantList out;
    for (const auto& r : item.reviews) {
        QVariantMap m;
        m.insert(QStringLiteral("id"), qstr(r.id));
        m.insert(QStringLiteral("author"), qstr(r.author));
        m.insert(QStringLiteral("rating"), r.rating);
        m.insert(QStringLiteral("text"), qstr(r.text));
        m.insert(QStringLiteral("date"), qstr(r.date));
        m.insert(QStringLiteral("source"), qstr(r.source));
        m.insert(QStringLiteral("local"), false);
        out.append(m);
    }
    return out;
}

const StoreAppItem* StoreController::findItem(const QString& id) const {
    const std::string key = id.toStdString();
    for (const auto& a : all_items_) {
        if (a.id == key) return &a;
    }
    return nullptr;
}

void StoreController::refreshSelectedDetail() {
    if (selected_app_id_.isEmpty()) return;
    if (const auto* item = findItem(selected_app_id_)) {
        selected_app_ = itemToMap(*item, true);
        emit selectedAppChanged();
    }
}

void StoreController::openAppDetail(const QString& appId) {
    const auto* item = findItem(appId);
    if (!item) return;
    selected_app_id_ = appId;
    selected_app_ = itemToMap(*item, true);
    emit selectedAppChanged();

    // Enrich Flathub details lazily with real screenshots & version
    if (item->ecosystem == StoreEcosystem::Flatpak && item->screenshots.empty()) {
        fetchFlathubDetails(appId, qstr(item->install_ref));
    }
}

void StoreController::closeAppDetail() {
    if (selected_app_id_.isEmpty()) return;
    selected_app_id_.clear();
    selected_app_.clear();
    emit selectedAppChanged();
}

QVariantMap StoreController::taskStates() const {
    QVariantMap states;
    for (auto it = tasks_.cbegin(); it != tasks_.cend(); ++it) {
        const StoreAppItem* item = findItem(it.key());
        states.insert(it.key(), QVariantMap{
            {QStringLiteral("name"), item ? item_text(*item, item->name) : it.key()},
            {QStringLiteral("progress"), it->progress},
            {QStringLiteral("state"), it->state},
            {QStringLiteral("speed"), it->speed},
            {QStringLiteral("eta"), it->eta},
        });
    }
    return states;
}

QStringList StoreController::activeDownloadIds() const {
    QStringList ids = tasks_.keys();
    const auto displayName = [this](const QString& id) {
        const StoreAppItem* item = findItem(id);
        return item ? item_text(*item, item->name) : id;
    };
    std::sort(ids.begin(), ids.end(), [&displayName](const QString& a, const QString& b) {
        const QString left = displayName(a);
        const QString right = displayName(b);
        return left == right ? a < b : left < right;
    });
    return ids;
}

bool StoreController::taskCancelled(const QString& appId) const {
    return cancelled_tasks_.contains(appId);
}

void StoreController::cancelTask(const QString& appId) {
    if (!tasks_.contains(appId)) return;
    cancelled_tasks_.insert(appId);
    if (auto* proc = active_processes_.value(appId)) {
        proc->kill();
    }
    if (auto* reply = active_download_replies_.value(appId)) {
        reply->abort();
    }
    if (!active_processes_.contains(appId) && !active_download_replies_.contains(appId)) {
        // Nothing owns the task any more (e.g. a resolve step); clear
        // it directly instead of leaving a stuck spinner.
        cancelled_tasks_.remove(appId);
        clearTaskState(appId);
        emit toastRequested(QCoreApplication::translate("FinnOS", "Cancelled"),
                            QStringLiteral("info"));
    }
}

void StoreController::setTaskState(const QString& appId, double progress, const QString& state,
                                   const QString& speed, const QString& eta) {
    task_errors_.remove(appId);
    const bool added = !tasks_.contains(appId);
    tasks_[appId] = ActiveTask{progress, state, speed, eta};
    notifyTaskChanged(appId);
    if (added) emit activeDownloadsChanged();
}

void StoreController::clearTaskState(const QString& appId) {
    const bool removed = tasks_.remove(appId);
    notifyTaskChanged(appId);
    if (removed) emit activeDownloadsChanged();
}

void StoreController::failTask(const QString& appId, const QString& message) {
    if (findItem(appId)) task_errors_[appId] = message;
    clearTaskState(appId);
    emit toastRequested(message, QStringLiteral("error"));
}

void StoreController::notifyTaskChanged(const QString& appId) {
    for (int i = 0; i < static_cast<int>(filtered_.size()); ++i) {
        if (qstr(filtered_[static_cast<std::size_t>(i)].id) == appId) {
            const QModelIndex idx = index(i);
            emit dataChanged(idx, idx, {ProgressRole, TaskStateRole});
            break;
        }
    }
    if (selected_app_id_ == appId) refreshSelectedDetail();
    emit taskStatesChanged();
}

void StoreController::downloadFileFast(const QString& appId, const QString& url,
                                       const QString& destPath,
                                       double progressStart, double progressSpan,
                                       std::function<void(bool ok, const QString& err)> onDone,
                                       const QHash<QString, QString>& headers) {
    const QFileInfo fi(destPath);
    QDir().mkpath(fi.absolutePath());
    // A partial file from an earlier attempt is resumed, not deleted:
    // aria2c --continue and the HTTP Range fallback both pick up where
    // the last transfer stopped.
    const qint64 existing_bytes =
        QFileInfo::exists(destPath) ? QFileInfo(destPath).size() : 0;

    // Prefer 16-connection parallel aria2c for 5x-10x faster downloads + live speed telemetry
    if (finn::compat::executable_exists("aria2c")) {
        setTaskState(appId, progressStart, QStringLiteral("Connecting (16x parallel)..."));
        auto* proc = new QProcess(this);
        proc->setProcessChannelMode(QProcess::MergedChannels);
        auto last_err = std::make_shared<QString>();
        auto last_emit_ms = std::make_shared<qint64>(0);
        connect(proc, &QProcess::readyReadStandardOutput, this,
                [this, proc, appId, progressStart, progressSpan, last_err, last_emit_ms]() {
                    const QString chunk = QString::fromUtf8(proc->readAllStandardOutput());
                    const auto sample = finn::store::parse_aria2_progress(chunk.toStdString());
                    if (sample.matched) {
                        const qint64 now = QDateTime::currentMSecsSinceEpoch();
                        if (now - *last_emit_ms < 200) return;
                        *last_emit_ms = now;
                        const auto current = tasks_.value(appId);
                        const double p = sample.has_percent
                            ? (progressStart + progressSpan * (sample.percent / 100.0))
                            : current.progress;
                        const QString speed = sample.speed.empty() ? current.speed : qstr(sample.speed);
                        const QString eta = sample.eta.empty() ? current.eta : qstr(sample.eta);
                        setTaskState(appId, p, QCoreApplication::translate("FinnOS", "Downloading"),
                                     speed, eta);
                    }
                    if (chunk.contains(QLatin1String("errorCode=")) ||
                        chunk.contains(QLatin1String("Exception:"))) {
                        *last_err = chunk.trimmed().section(QLatin1Char('\n'), -1);
                    }
                });
        connect(proc, QOverload<int, QProcess::ExitStatus>::of(&QProcess::finished), this,
                [this, proc, appId, destPath, onDone, last_err](int code, QProcess::ExitStatus status) {
                    proc->deleteLater();
                    active_processes_.remove(appId);
                    if (taskCancelled(appId)) {
                        cancelled_tasks_.remove(appId);
                        clearTaskState(appId);
                        emit toastRequested(QCoreApplication::translate("FinnOS", "Cancelled"),
                                            QStringLiteral("info"));
                        return;
                    }
                    const bool ok = (status == QProcess::NormalExit && code == 0 &&
                                     QFileInfo::exists(destPath) && QFileInfo(destPath).size() > 0);
                    onDone(ok, ok ? QString() : (last_err->isEmpty() ? QStringLiteral("aria2c download failed (code %1)").arg(code) : *last_err));
                });
        QStringList args = {
            QStringLiteral("-x16"),
            QStringLiteral("-s16"),
            QStringLiteral("-k1M"),
            QStringLiteral("--min-split-size=1M"),
            QStringLiteral("--file-allocation=none"),
            QStringLiteral("--continue=true"),
            QStringLiteral("--allow-overwrite=true"),
            QStringLiteral("--auto-file-renaming=false"),
            QStringLiteral("--max-tries=5"),
            QStringLiteral("--retry-wait=2"),
            QStringLiteral("--timeout=30"),
            QStringLiteral("--connect-timeout=15"),
            QStringLiteral("--enable-http-keep-alive=true"),
            QStringLiteral("--summary-interval=1"),
            QStringLiteral("--console-log-level=notice"),
            QStringLiteral("--user-agent=FinnStore/1.0"),
            QStringLiteral("-d"), fi.absolutePath(),
            QStringLiteral("-o"), fi.fileName(),
        };
        for (auto it = headers.constBegin(); it != headers.constEnd(); ++it) {
            args.append(QStringLiteral("--header=%1: %2").arg(it.key(), it.value()));
        }
        args.append(url);
        active_processes_.insert(appId, proc);
        proc->start(QStringLiteral("aria2c"), args);
        if (proc->waitForStarted(3000)) return;
        active_processes_.remove(appId);
        proc->deleteLater();
    }

    // Fallback: streamed QNetworkAccessManager download (never buffered
    // whole in RAM), resuming with Range when a partial file exists,
    // with interval-smoothed speed/ETA telemetry.
    setTaskState(appId, progressStart, QStringLiteral("Downloading..."));
    QNetworkRequest dlreq{QUrl(url)};
    dlreq.setRawHeader("User-Agent", "FinnStore/1.0");
    dlreq.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                       QNetworkRequest::NoLessSafeRedirectPolicy);
    for (auto it = headers.constBegin(); it != headers.constEnd(); ++it) {
        dlreq.setRawHeader(it.key().toLatin1(), it.value().toLatin1());
    }
    if (existing_bytes > 0) {
        const std::string range_header = finn::store::resume_range_header(existing_bytes);
        if (!range_header.empty()) {
            dlreq.setRawHeader("Range", QByteArray(range_header.data(), static_cast<qsizetype>(range_header.size())));
        }
    }
    QNetworkReply* dl = nam_->get(dlreq);
    active_download_replies_.insert(appId, dl);

    struct StreamState {
        QFile file;
        bool opened = false;
        qint64 base_bytes = 0;     // bytes already on disk before this transfer
        qint64 written = 0;        // bytes written by this transfer
        qint64 total = -1;         // full object size when known
        double smoothed_bps = 0.0;
        qint64 sample_bytes = 0;
        qint64 sample_ms = 0;
        qint64 last_emit_ms = 0;
    };
    auto stream = std::make_shared<StreamState>();
    const auto ensure_open = [stream, dl, destPath, existing_bytes]() {
        if (stream->opened) return;
        const int status = dl->attribute(QNetworkRequest::HttpStatusCodeAttribute).toInt();
        const qint64 content_length = dl->header(QNetworkRequest::ContentLengthHeader).toLongLong();
        if (existing_bytes > 0 && status == 206) {
            stream->base_bytes = existing_bytes;
            stream->file.setFileName(destPath);
            stream->opened = stream->file.open(QIODevice::WriteOnly | QIODevice::Append);
            stream->total = content_length > 0 ? existing_bytes + content_length : -1;
        } else {
            stream->base_bytes = 0;
            stream->file.setFileName(destPath);
            stream->opened = stream->file.open(QIODevice::WriteOnly | QIODevice::Truncate);
            stream->total = content_length > 0 ? content_length : -1;
        }
        stream->sample_ms = QDateTime::currentMSecsSinceEpoch();
    };
    const auto emit_progress = [this, appId, progressStart, progressSpan, stream]() {
        const qint64 received = stream->base_bytes + stream->written;
        const QString spd = qstr(finn::store::format_speed_bps(stream->smoothed_bps));
        QString eta;
        if (stream->total > received && stream->smoothed_bps > 0.0) {
            const double secs_left = static_cast<double>(stream->total - received) / stream->smoothed_bps;
            eta = qstr(finn::store::format_eta_seconds(
                static_cast<int>(std::llround(secs_left))));
        }
        // Without a Content-Length there is no measured fraction: stay
        // indeterminate (-1) like the flatpak path instead of inventing 30%.
        double p = -1.0;
        if (stream->total > 0) {
            p = progressStart + progressSpan *
                (static_cast<double>(received) / static_cast<double>(stream->total));
        }
        setTaskState(appId, p, QCoreApplication::translate("FinnOS", "Downloading"), spd, eta);
    };
    connect(dl, &QNetworkReply::readyRead, this, [dl, stream, ensure_open, emit_progress]() {
        ensure_open();
        if (!stream->opened) return;
        const QByteArray chunk = dl->readAll();
        stream->file.write(chunk);
        stream->written += chunk.size();
        const qint64 now = QDateTime::currentMSecsSinceEpoch();
        const qint64 dt_ms = now - stream->sample_ms;
        if (dt_ms >= 250) {
            const double instant = static_cast<double>(stream->written - stream->sample_bytes) /
                                   (static_cast<double>(dt_ms) / 1000.0);
            stream->smoothed_bps = finn::store::ema_speed_bps(stream->smoothed_bps, instant);
            stream->sample_bytes = stream->written;
            stream->sample_ms = now;
        }
        if (now - stream->last_emit_ms >= 200) {
            stream->last_emit_ms = now;
            emit_progress();
        }
    });
    connect(dl, &QNetworkReply::finished, this,
            [this, dl, appId, destPath, onDone, stream, ensure_open]() {
        ensure_open();
        if (stream->opened) {
            const QByteArray tail = dl->readAll();
            if (!tail.isEmpty()) stream->file.write(tail);
            stream->file.close();
        }
        active_download_replies_.remove(appId);
        const QString err = dl->errorString();
        const bool ok_error = (dl->error() == QNetworkReply::NoError);
        dl->deleteLater();
        if (taskCancelled(appId)) {
            cancelled_tasks_.remove(appId);
            clearTaskState(appId);
            emit toastRequested(QCoreApplication::translate("FinnOS", "Cancelled"),
                                QStringLiteral("info"));
            return;
        }
        const bool ok = ok_error && QFileInfo::exists(destPath) && QFileInfo(destPath).size() > 0;
        onDone(ok, ok ? QString() : (err.isEmpty() ? QStringLiteral("Download failed") : err));
    });
}

void StoreController::runProcessInstall(const QString& appId, const QString& program,
                                        const QStringList& args, const QString& successMsg,
                                        std::function<void()> onSuccess, const QString& phase) {
    setTaskState(appId, -1.0, QCoreApplication::translate("FinnOS", "Preparing"));
    auto* proc = new QProcess(this);
    proc->setProcessChannelMode(QProcess::MergedChannels);
    proc->setStandardInputFile(QProcess::nullDevice());
    const bool flatpak = program == QLatin1String("flatpak");

    struct PtyState {
        int master_fd = -1;
        int slave_fd = -1;
        QSocketNotifier* notifier = nullptr;
        ~PtyState() {
            if (notifier) notifier->setEnabled(false);
            if (slave_fd >= 0) ::close(slave_fd);
            if (master_fd >= 0) ::close(master_fd);
        }
    };
    auto pty = std::make_shared<PtyState>();

    if (flatpak) {
        // Keep CLI progress records stable across the desktop languages, and
        // ensure a UTF-8 locale so GLib's g_format_size() does not turn NBSP
        // into '?' in g_print().
        auto environment = QProcessEnvironment::systemEnvironment();
        environment.insert(QStringLiteral("LC_MESSAGES"), QStringLiteral("C"));
        const QString lc_all = environment.value(QStringLiteral("LC_ALL"));
        if (!lc_all.isEmpty()) {
            environment.insert(QStringLiteral("LANG"), lc_all);
            environment.remove(QStringLiteral("LC_ALL"));
        }
        if (environment.value(QStringLiteral("LANG")).isEmpty()) {
            environment.insert(QStringLiteral("LANG"), QStringLiteral("C.UTF-8"));
        }
        environment.remove(QStringLiteral("LANGUAGE"));
        proc->setProcessEnvironment(environment);

        // Flatpak suppresses live transfer speed (MB/s) and ETA when stdout is a
        // plain pipe. Attach a non-interactive PTY to stdout/stderr so Flatpak
        // reports real speed and ETA while stdin stays /dev/null.
        const int master_fd = ::posix_openpt(O_RDWR | O_NOCTTY);
        if (master_fd >= 0) {
            bool pty_ready = false;
            if (::grantpt(master_fd) == 0 && ::unlockpt(master_fd) == 0) {
                char slave_name[128] = {};
#ifdef __linux__
                const bool got_slave = (::ptsname_r(master_fd, slave_name, sizeof(slave_name)) == 0);
#else
                const char* sn = ::ptsname(master_fd);
                const bool got_slave = (sn != nullptr);
                if (got_slave) std::strncpy(slave_name, sn, sizeof(slave_name) - 1);
#endif
                if (got_slave) {
                    const int slave_fd = ::open(slave_name, O_WRONLY | O_NOCTTY | O_CLOEXEC);
                    if (slave_fd >= 0) {
                        ::fcntl(master_fd, F_SETFD, FD_CLOEXEC);
                        const int flags = ::fcntl(master_fd, F_GETFL, 0);
                        if (flags >= 0) ::fcntl(master_fd, F_SETFL, flags | O_NONBLOCK);
                        struct winsize ws{};
                        ws.ws_col = 120;
                        ws.ws_row = 24;
                        ::ioctl(slave_fd, TIOCSWINSZ, &ws);
                        struct termios tio{};
                        if (::tcgetattr(slave_fd, &tio) == 0) {
                            tio.c_lflag &= ~static_cast<tcflag_t>(ECHO);
                            ::tcsetattr(slave_fd, TCSANOW, &tio);
                        }
                        pty->master_fd = master_fd;
                        pty->slave_fd = slave_fd;
                        proc->setChildProcessModifier([slave_fd]() {
                            ::dup2(slave_fd, STDOUT_FILENO);
                            ::dup2(slave_fd, STDERR_FILENO);
                        });
                        pty_ready = true;
                    }
                }
            }
            if (!pty_ready) ::close(master_fd);
        }
    }

    auto output_tail = std::make_shared<QString>();
    const auto handle_chunk = [this, appId, phase, flatpak, output_tail](const QByteArray& raw) {
        if (raw.isEmpty()) return;
        *output_tail = (*output_tail + QString::fromUtf8(raw)).right(4096);

        static const QRegularExpression pctRe(QStringLiteral("(?<!\\d)(100|[0-9]{1,2})%"));
        const auto current = tasks_.value(appId);
        double progress = current.progress;
        QString state = QCoreApplication::translate("FinnOS", phase.toUtf8().constData());
        QString speed = current.speed;
        QString eta = current.eta;

        if (flatpak) {
            const auto sample = finn::store::parse_flatpak_progress(output_tail->toStdString());
            if (sample.matched) {
                const double fraction = sample.percent / 100.0;
                progress = std::max(progress, (sample.step - 1 + fraction) / sample.total);
                state = QCoreApplication::translate("FinnOS", "%1 · step %2 of %3")
                            .arg(state).arg(sample.step).arg(sample.total);
                if (!sample.speed.empty()) speed = qstr(sample.speed);
                if (!sample.eta.empty()) eta = qstr(sample.eta);
                else if (sample.percent >= 100) eta.clear();
            } else if (progress >= 0) {
                state = current.state;
            }
        } else {
            auto matches = pctRe.globalMatch(*output_tail);
            while (matches.hasNext()) progress = matches.next().captured(1).toDouble() / 100.0;
        }
        if (progress != current.progress || state != current.state ||
            speed != current.speed || eta != current.eta) {
            setTaskState(appId, progress, state, speed, eta);
        }
    };

    const auto drain_pty = [pty, handle_chunk]() {
        if (pty->master_fd < 0) return;
        char buf[2048];
        QByteArray acc;
        for (;;) {
            const ssize_t n = ::read(pty->master_fd, buf, sizeof(buf));
            if (n > 0) {
                acc.append(buf, static_cast<qsizetype>(n));
            } else if (n == 0) {
                if (pty->notifier) pty->notifier->setEnabled(false);
                break;
            } else {
                if (errno == EINTR) continue;
                if (errno != EAGAIN && errno != EWOULDBLOCK && pty->notifier) {
                    pty->notifier->setEnabled(false);
                }
                break;
            }
        }
        if (!acc.isEmpty()) handle_chunk(acc);
    };

    connect(proc, &QProcess::started, this, [this, appId, phase]() {
        setTaskState(appId, -1.0, QCoreApplication::translate("FinnOS", phase.toUtf8().constData()));
    });
    connect(proc, &QProcess::readyReadStandardOutput, this, [proc, handle_chunk]() {
        handle_chunk(proc->readAllStandardOutput());
    });
    connect(proc, &QProcess::errorOccurred, this, [this, proc, appId, program, pty](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart) return;
        if (pty->notifier) pty->notifier->setEnabled(false);
        active_processes_.remove(appId);
        proc->deleteLater();
        if (taskCancelled(appId)) {
            cancelled_tasks_.remove(appId);
            clearTaskState(appId);
            return;
        }
        failTask(appId, QCoreApplication::translate("FinnOS", "Could not start %1").arg(program));
    });
    connect(proc, QOverload<int, QProcess::ExitStatus>::of(&QProcess::finished),
            this, [this, proc, appId, successMsg, onSuccess, output_tail, pty, drain_pty](int code, QProcess::ExitStatus status) {
                drain_pty();
                if (pty->notifier) pty->notifier->setEnabled(false);
                *output_tail = (*output_tail + QString::fromUtf8(proc->readAllStandardOutput())).right(4096);
                active_processes_.remove(appId);
                proc->deleteLater();
                if (taskCancelled(appId)) {
                    cancelled_tasks_.remove(appId);
                    clearTaskState(appId);
                    emit toastRequested(QCoreApplication::translate("FinnOS", "Cancelled"),
                                        QStringLiteral("info"));
                    return;
                }
                if (status == QProcess::NormalExit && code == 0) {
                    if (onSuccess) onSuccess();
                    if (!successMsg.isEmpty()) {
                        clearTaskState(appId);
                        emit toastRequested(successMsg, QStringLiteral("success"));
                        reload();
                    }
                    return;
                }

                const QString clean_tail = qstr(finn::store::strip_ansi_and_nbsp(output_tail->toStdString()));
                QString msg;
                for (const QString& line : clean_tail.trimmed().split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
                    if (line.contains(QLatin1String("error:"), Qt::CaseInsensitive)) msg = line.trimmed();
                }
                if (msg.isEmpty()) msg = clean_tail.trimmed().section(QLatin1Char('\n'), -1).trimmed();
                if (msg.isEmpty()) msg = QCoreApplication::translate("FinnOS", "Operation failed (exit code %1)").arg(code);
                failTask(appId, msg);
            });
    active_processes_.insert(appId, proc);
    proc->start(program, args);
    if (pty->slave_fd >= 0) {
        ::close(pty->slave_fd);
        pty->slave_fd = -1;
    }
    if (pty->master_fd >= 0) {
        pty->notifier = new QSocketNotifier(pty->master_fd, QSocketNotifier::Read, proc);
        connect(pty->notifier, &QSocketNotifier::activated, proc, [drain_pty]() {
            drain_pty();
        });
    }
}

void StoreController::searchOnline(const QString& query) {
    const QString q = query.trimmed();
    if (q != search_query_) setSearchQuery(q);
    if (q.size() < 2) return;
    queryFlathub(q, 1, false);
}

void StoreController::fetchFlathubCollection(const QString& collection, int page, bool append) {
    const bool is_special =
        collection == QLatin1String("popular") ||
        collection == QLatin1String("trending") ||
        collection == QLatin1String("recently-updated") ||
        collection == QLatin1String("recently-added");
    const QString endpoint = is_special
        ? (QString::fromLatin1(finn::store::kFlathubApiBase) + QStringLiteral("/collection/") +
           collection + QStringLiteral("?page=%1&per_page=48").arg(page))
        : (QString::fromLatin1(finn::store::kFlathubApiBase) + QStringLiteral("/collection/category/") +
           collection + QStringLiteral("?page=%1&per_page=48").arg(page));

    // Any new browse supersedes an in-flight one, cache hit or not.
    if (browse_reply_) browse_reply_->abort();
    const int generation = ++browse_generation_;

    const QString cache_key = collection + QLatin1Char('#') + QString::number(page);
    if (auto cached = browse_cache_.constFind(cache_key); cached != browse_cache_.constEnd()) {
        // Instant stale-while-revalidate: the previous page stays on
        // screen and is served from the session cache immediately.
        if (loading_kind_ == QLatin1String("browse") || loading_kind_ == QLatin1String("more")) {
            setBusy(false);
        }
        if (append) {
            QSet<QString> seen;
            for (const auto& a : remote_flathub_) seen.insert(qstr(a.id));
            for (const auto& a : cached.value()) {
                if (!seen.contains(qstr(a.id))) remote_flathub_.push_back(a);
            }
        } else {
            remote_flathub_ = cached.value();
        }
        flathub_page_ = page;
        rebuildCatalog();
        emit flathubBrowseChanged();
        return;
    }

    setBusy(true,
            append ? QStringLiteral("Loading more apps...")
                   : QStringLiteral("Loading apps..."),
            append ? QStringLiteral("more") : QStringLiteral("browse"));

    QNetworkRequest req{QUrl(endpoint)};
    req.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                     QNetworkRequest::NoLessSafeRedirectPolicy);
    QNetworkReply* reply = nam_->get(req);
    browse_reply_ = reply;
    connect(reply, &QNetworkReply::finished, this,
            [this, reply, collection, page, append, generation, cache_key]() {
        if (browse_reply_ == reply) browse_reply_ = nullptr;
        const QByteArray raw = reply->readAll();
        const bool ok = (reply->error() == QNetworkReply::NoError);
        reply->deleteLater();
        if (generation != browse_generation_) return;  // superseded
        setBusy(false);
        if (!ok || raw.isEmpty() || collection != flathub_collection_) {
            emit flathubBrowseChanged();
            return;
        }

        auto parsed = finn::store::parse_flathub_hits_json(
            std::string_view(raw.constData(), static_cast<std::size_t>(raw.size())));

        static const QRegularExpression tpRe(QStringLiteral("\"totalPages\"\\s*:\\s*(\\d+)"));
        static const QRegularExpression thRe(QStringLiteral("\"totalHits\"\\s*:\\s*(\\d+)"));
        const QString text = QString::fromUtf8(raw);
        const auto tpm = tpRe.match(text);
        const auto thm = thRe.match(text);
        flathub_page_ = page;
        flathub_total_pages_ = tpm.hasMatch() ? std::max(1, tpm.captured(1).toInt()) : page;
        flathub_total_hits_ = thm.hasMatch() ? thm.captured(1).toInt()
                                             : static_cast<int>(parsed.size());

        if (browse_cache_.size() > 24) browse_cache_.clear();
        browse_cache_.insert(cache_key, parsed);

        if (append) {
            QSet<QString> seen;
            for (const auto& a : remote_flathub_) seen.insert(qstr(a.id));
            for (auto& a : parsed) {
                if (!seen.contains(qstr(a.id))) remote_flathub_.push_back(std::move(a));
            }
        } else {
            remote_flathub_ = std::move(parsed);
        }
        rebuildCatalog();
        emit flathubBrowseChanged();
    });
}

void StoreController::queryFlathub(const QString& query, int page, bool append) {
    // Supersede any in-flight search first, cache hit or not, so a
    // slow older reply can never overwrite these results.
    if (search_reply_) search_reply_->abort();
    const int generation = ++search_generation_;

    const QString cache_key =
        QStringLiteral("q:") + query.toLower() + QLatin1Char('#') + QString::number(page);
    if (auto cached = search_cache_.constFind(cache_key);
        cached != search_cache_.constEnd()) {
        if (loading_kind_ == QLatin1String("search") || loading_kind_ == QLatin1String("more")) {
            setBusy(false);
        }
        if (append) {
            QSet<QString> seen;
            for (const auto& a : remote_search_) seen.insert(qstr(a.id));
            for (const auto& a : cached.value()) {
                if (!seen.contains(qstr(a.id))) remote_search_.push_back(a);
            }
        } else {
            remote_search_ = cached.value();
        }
        search_page_ = page;
        rebuildCatalog();
        emit flathubBrowseChanged();
        return;
    }

    setBusy(true,
            append ? QStringLiteral("Loading more results...")
                   : QStringLiteral("Searching for \"%1\"...").arg(query),
            append ? QStringLiteral("more") : QStringLiteral("search"));

    QJsonObject body_obj;
    body_obj.insert(QStringLiteral("query"), query);
    body_obj.insert(QStringLiteral("hits_per_page"), 48);
    body_obj.insert(QStringLiteral("page"), page);
    const QByteArray body = QJsonDocument(body_obj).toJson(QJsonDocument::Compact);

    QNetworkRequest req(QUrl(QString::fromLatin1(finn::store::kFlathubApiBase) + QStringLiteral("/search")));
    req.setHeader(QNetworkRequest::ContentTypeHeader, QStringLiteral("application/json"));
    req.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                     QNetworkRequest::NoLessSafeRedirectPolicy);
    QNetworkReply* reply = nam_->post(req, body);
    search_reply_ = reply;
    connect(reply, &QNetworkReply::finished, this,
            [this, reply, page, append, generation, cache_key]() {
        if (search_reply_ == reply) search_reply_ = nullptr;
        const QByteArray raw = reply->readAll();
        const bool ok = (reply->error() == QNetworkReply::NoError);
        reply->deleteLater();
        if (generation != search_generation_) return;  // superseded
        setBusy(false);
        if (!ok || raw.isEmpty()) {
            emit flathubBrowseChanged();
            return;
        }
        auto parsed = finn::store::parse_flathub_hits_json(
            std::string_view(raw.constData(), static_cast<std::size_t>(raw.size())));

        static const QRegularExpression tpRe(QStringLiteral("\"totalPages\"\\s*:\\s*(\\d+)"));
        static const QRegularExpression thRe(QStringLiteral("\"totalHits\"\\s*:\\s*(\\d+)"));
        const QString text = QString::fromUtf8(raw);
        const auto tpm = tpRe.match(text);
        const auto thm = thRe.match(text);
        search_page_ = page;
        search_total_pages_ = tpm.hasMatch() ? std::max(1, tpm.captured(1).toInt()) : page;
        search_total_hits_ = thm.hasMatch() ? thm.captured(1).toInt()
                                            : static_cast<int>(parsed.size());

        if (search_cache_.size() > 24) search_cache_.clear();
        search_cache_.insert(cache_key, parsed);

        if (append) {
            QSet<QString> seen;
            for (const auto& a : remote_search_) seen.insert(qstr(a.id));
            for (auto& a : parsed) {
                if (!seen.contains(qstr(a.id))) remote_search_.push_back(std::move(a));
            }
        } else {
            remote_search_ = std::move(parsed);
        }
        rebuildCatalog();
        emit flathubBrowseChanged();
    });
}

void StoreController::fetchFlathubDetails(const QString& appId, const QString& flatpakId) {
    QNetworkRequest req(QUrl(QString::fromLatin1(finn::store::kFlathubApiBase) +
                             QStringLiteral("/appstream/") + flatpakId));
    req.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                     QNetworkRequest::NoLessSafeRedirectPolicy);
    QNetworkReply* reply = nam_->get(req);
    connect(reply, &QNetworkReply::finished, this, [this, reply, appId]() {
        const QByteArray raw = reply->readAll();
        const bool ok = (reply->error() == QNetworkReply::NoError);
        reply->deleteLater();
        if (!ok || raw.isEmpty()) return;
        const std::string key = appId.toStdString();
        for (auto& a : all_items_) {
            if (a.id == key) {
                finn::store::enrich_flathub_appstream_json(
                    std::string_view(raw.constData(), static_cast<std::size_t>(raw.size())), &a);
                break;
            }
        }
        refreshSelectedDetail();
    });
}

void StoreController::fetchAndroidCollection(const QString& collection) {
    QString q = QStringLiteral("browser");
    if (collection == QLatin1String("popular")) q = QStringLiteral("open");
    else if (collection == QLatin1String("internet")) q = QStringLiteral("browser");
    else if (collection == QLatin1String("messaging")) q = QStringLiteral("chat");
    else if (collection == QLatin1String("media")) q = QStringLiteral("music");
    else if (collection == QLatin1String("games")) q = QStringLiteral("game");
    else if (collection == QLatin1String("maps")) q = QStringLiteral("map");
    else if (collection == QLatin1String("office")) q = QStringLiteral("notes");
    else if (collection == QLatin1String("utilities")) q = QStringLiteral("file");
    queryAndroidFDroid(q);
}

void StoreController::queryAndroidFDroid(const QString& query) {
    QUrl url(QStringLiteral("https://search.f-droid.org/api/search_apps"));
    QUrlQuery uq;
    uq.addQueryItem(QStringLiteral("q"), query);
    url.setQuery(uq);
    QNetworkRequest req(url);
    req.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                     QNetworkRequest::NoLessSafeRedirectPolicy);
    QNetworkReply* reply = nam_->get(req);
    connect(reply, &QNetworkReply::finished, this, [this, reply]() {
        const QByteArray raw = reply->readAll();
        const bool ok = (reply->error() == QNetworkReply::NoError);
        reply->deleteLater();
        if (!ok || raw.isEmpty()) return;

        const QJsonDocument doc = QJsonDocument::fromJson(raw);
        const QJsonArray arr = doc.object().value(QStringLiteral("apps")).toArray();
        std::vector<StoreAppItem> with_icons, fallback_icons;
        for (const QJsonValue& v : arr) {
            const QJsonObject obj = v.toObject();
            const QString name = obj.value(QStringLiteral("name")).toString().trimmed();
            const QString url_str = obj.value(QStringLiteral("url")).toString().trimmed();
            if (name.isEmpty()) continue;
            QString pkg = url_str.section(QLatin1Char('/'), -1);
            if (pkg.isEmpty()) pkg = name.toLower().replace(QLatin1Char(' '), QLatin1Char('.'));
            const QString icon = obj.value(QStringLiteral("icon")).toString().trimmed();
            const bool is_default_icon = icon.isEmpty() || icon.contains(QLatin1String("ic_repo_app_default"));

            StoreAppItem item;
            item.id = "android:" + pkg.toStdString();
            item.install_ref = pkg.toStdString();
            item.name = name.toStdString();
            item.subtitle = obj.value(QStringLiteral("summary")).toString().trimmed().toStdString();
            if (item.subtitle.empty()) item.subtitle = "Open-source Android app";
            item.description = item.subtitle;
            item.developer = "F-Droid / Android";
            item.ecosystem = StoreEcosystem::Android;
            if (android_collection_ == QLatin1String("internet")) item.category = "Internet";
            else if (android_collection_ == QLatin1String("messaging")) item.category = "Messaging";
            else if (android_collection_ == QLatin1String("media")) item.category = "Media";
            else if (android_collection_ == QLatin1String("games")) item.category = "Games";
            else if (android_collection_ == QLatin1String("maps")) item.category = "Navigation";
            else if (android_collection_ == QLatin1String("office")) item.category = "Office";
            else if (android_collection_ == QLatin1String("utilities")) item.category = "Utilities";
            else item.category = "Apps";
            item.icon = is_default_icon ? "android" : icon.toStdString();
            item.verified = true;
            item.verified_source = "F-Droid";
            item.accent_hex = "#10b981";
            item.permissions = {"Android Runtime (finn-android)", "APK Package"};

            if (!is_default_icon) with_icons.push_back(std::move(item));
            else fallback_icons.push_back(std::move(item));
            if (with_icons.size() + fallback_icons.size() >= 48) break;
        }
        std::vector<StoreAppItem> parsed = std::move(with_icons);
        parsed.insert(parsed.end(), std::make_move_iterator(fallback_icons.begin()),
                      std::make_move_iterator(fallback_icons.end()));
        if (!parsed.empty()) {
            remote_android_ = std::move(parsed);
            rebuildCatalog();
        }
    });
}

void StoreController::ensureAuroraAuth(std::function<void(bool)> callback) {
    if (aurora_session_.authenticated) {
        callback(true);
        return;
    }
    aurora_waiters_.push_back(std::move(callback));
    if (aurora_auth_in_flight_) return;
    aurora_auth_in_flight_ = true;

    const auto android = finn::compat::probe_android_runtime();
    const std::string props = finn::store::build_aurora_device_properties_json(android.host_android_abi);
    QNetworkRequest req(QUrl(QString::fromLatin1(finn::store::kDefaultAuroraDispenserUrl)));
    req.setHeader(QNetworkRequest::ContentTypeHeader, QStringLiteral("application/json"));
    QNetworkReply* reply = nam_->post(req, QByteArray(props.data(), static_cast<qsizetype>(props.size())));
    connect(reply, &QNetworkReply::finished, this, [this, reply]() {
        const QByteArray raw = reply->readAll();
        const bool ok = (reply->error() == QNetworkReply::NoError);
        const QString err_str = reply->errorString();
        reply->deleteLater();
        aurora_auth_in_flight_ = false;
        if (ok && !raw.isEmpty()) {
            aurora_session_ = finn::store::parse_aurora_dispenser_json(
                std::string_view(raw.constData(), static_cast<std::size_t>(raw.size())));
        } else {
            aurora_session_.authenticated = false;
            aurora_session_.error = err_str.toStdString();
        }
        probeRuntimes();
        auto waiters = std::move(aurora_waiters_);
        aurora_waiters_.clear();
        for (auto& cb : waiters) cb(aurora_session_.authenticated);
    });
}

void StoreController::queryAuroraPlay(const QString& query) {
    ensureAuroraAuth([this, query](bool ok) {
        if (!ok) return;
        QUrl url(QString::fromLatin1(finn::store::kGooglePlayFdfeBaseUrl) + QStringLiteral("/search"));
        QUrlQuery uq;
        uq.addQueryItem(QStringLiteral("c"), QStringLiteral("3"));
        uq.addQueryItem(QStringLiteral("q"), query);
        url.setQuery(uq);
        QNetworkRequest req(url);
        for (const auto& [k, v] : finn::store::build_play_fdfe_headers(aurora_session_)) {
            req.setRawHeader(QByteArray::fromStdString(k), QByteArray::fromStdString(v));
        }
        QNetworkReply* reply = nam_->get(req);
        connect(reply, &QNetworkReply::finished, this, [this, reply]() {
            const QByteArray raw = reply->readAll();
            const bool net_ok = (reply->error() == QNetworkReply::NoError);
            reply->deleteLater();
            if (net_ok && !raw.isEmpty()) {
                remote_android_ = finn::store::parse_play_fdfe_items_protobuf(
                    std::string_view(raw.constData(), static_cast<std::size_t>(raw.size())));
                rebuildCatalog();
            }
        });
    });
}

void StoreController::fetchWingetCollection(const QString& collection) {
    QString q = QStringLiteral("app");
    if (collection == QLatin1String("popular")) q = QStringLiteral("app");
    else if (collection == QLatin1String("developer")) q = QStringLiteral("code");
    else if (collection == QLatin1String("browsers")) q = QStringLiteral("browser");
    else if (collection == QLatin1String("media")) q = QStringLiteral("player");
    else if (collection == QLatin1String("graphics")) q = QStringLiteral("editor");
    else if (collection == QLatin1String("gaming")) q = QStringLiteral("game");
    else if (collection == QLatin1String("utilities")) q = QStringLiteral("tool");
    else if (collection == QLatin1String("security")) q = QStringLiteral("password");
    queryWinget(q);
}

void StoreController::queryWinget(const QString& query) {
    QUrl url(QString::fromLatin1(finn::store::kWingetRunApiBase) + QStringLiteral("/packages"));
    QUrlQuery uq;
    uq.addQueryItem(QStringLiteral("query"), query);
    uq.addQueryItem(QStringLiteral("take"), QStringLiteral("48"));
    url.setQuery(uq);
    QNetworkRequest req(url);
    req.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                     QNetworkRequest::NoLessSafeRedirectPolicy);
    QNetworkReply* reply = nam_->get(req);
    connect(reply, &QNetworkReply::finished, this, [this, reply]() {
        const QByteArray raw = reply->readAll();
        const bool ok = (reply->error() == QNetworkReply::NoError);
        reply->deleteLater();
        if (ok && !raw.isEmpty()) {
            auto parsed = finn::store::parse_winget_search_json(
                std::string_view(raw.constData(), static_cast<std::size_t>(raw.size())));
            std::string col_cat = "Apps";
            if (winget_collection_ == QLatin1String("developer")) col_cat = "Developer";
            else if (winget_collection_ == QLatin1String("browsers")) col_cat = "Browsers";
            else if (winget_collection_ == QLatin1String("media")) col_cat = "Media";
            else if (winget_collection_ == QLatin1String("graphics")) col_cat = "Graphics";
            else if (winget_collection_ == QLatin1String("gaming")) col_cat = "Gaming";
            else if (winget_collection_ == QLatin1String("utilities")) col_cat = "Utilities";
            else if (winget_collection_ == QLatin1String("security")) col_cat = "Security";
            for (auto& a : parsed) {
                if (a.category == "Apps" || a.category.empty()) a.category = col_cat;
            }
            // Sort packages with real brand icons ahead of fallback icons
            std::stable_partition(parsed.begin(), parsed.end(), [](const StoreAppItem& a) {
                return a.icon.rfind("https://", 0) == 0 || a.icon.rfind("http://", 0) == 0;
            });
            if (!parsed.empty()) {
                remote_winget_ = std::move(parsed);
                rebuildCatalog();
            }
        }
    });
}

void StoreController::installApp(const QString& appId) {
    if (tasks_.contains(appId)) return;
    const auto* item = findItem(appId);
    if (!item) return;

    if (item->ecosystem == StoreEcosystem::Flatpak) {
        if (!finn::compat::executable_exists("flatpak")) {
            failTask(appId, QCoreApplication::translate("FinnOS", "Flatpak is not installed on this system"));
            return;
        }
        const QString fpid = qstr(item->install_ref);
        const QString success = QCoreApplication::translate("FinnOS", "Installed %1").arg(qstr(item->name));
        const auto install = [this, appId, fpid, success]() {
            flathub_remote_ready_ = true;
            // --no-related skips locale/separate related refs (often the
            // majority of a first-download payload); required runtime
            // and app refs still install, OSTree deltas still apply,
            // and apps fall back to the default locale.
            runProcessInstall(appId, QStringLiteral("flatpak"),
                              {QStringLiteral("install"), QStringLiteral("-y"), QStringLiteral("--user"),
                               QStringLiteral("--no-related"),
                               QStringLiteral("flathub"), fpid}, success);
        };

        if (flathub_remote_ready_) {
            // Remote already verified this session — start the real
            // (parallel, delta-aware) download immediately.
            install();
            return;
        }

        setTaskState(appId, -1, QCoreApplication::translate("FinnOS", "Preparing"));
        auto* remotes = new QProcess(this);
        connect(remotes, &QProcess::errorOccurred, this, [this, appId, remotes](QProcess::ProcessError error) {
            if (error != QProcess::FailedToStart) return;
            remotes->deleteLater();
            failTask(appId, QCoreApplication::translate("FinnOS", "Could not start %1")
                                .arg(QStringLiteral("Flatpak")));
        });
        connect(remotes, &QProcess::finished, this, [this, appId, install, remotes](
                    int code, QProcess::ExitStatus status) {
            const auto remotes_output = remotes->readAllStandardOutput().split('\n');
            const QString error = QString::fromUtf8(remotes->readAllStandardError()).trimmed();
            remotes->deleteLater();
            if (status != QProcess::NormalExit || code != 0) {
                failTask(appId, error.isEmpty()
                    ? QCoreApplication::translate("FinnOS", "Could not list Flatpak repositories") : error);
                return;
            }
            if (std::any_of(remotes_output.cbegin(), remotes_output.cend(), [](const QByteArray& name) {
                    return name.trimmed() == "flathub";
                })) {
                install();
                return;
            }
            // Flatpak downloads the repository descriptor even with --if-not-exists.
            runProcessInstall(appId, QStringLiteral("flatpak"),
                              {QStringLiteral("remote-add"), QStringLiteral("--if-not-exists"),
                               QStringLiteral("--user"), QStringLiteral("flathub"),
                               QStringLiteral("https://flathub.org/repo/flathub.flatpakrepo")},
                              {}, install, QStringLiteral("Preparing"));
        });
        remotes->start(QStringLiteral("flatpak"),
                       {QStringLiteral("remotes"), QStringLiteral("--user"), QStringLiteral("--columns=name")});
        return;
    }

    if (item->ecosystem == StoreEcosystem::Android) {
        installFDroidAndroidApp(*item);
        return;
    }

    if (item->ecosystem == StoreEcosystem::Windows) {
        installWingetApp(*item);
        return;
    }

    if (item->ecosystem == StoreEcosystem::Native) {
        if (!item->download_url.empty()) {
            installNativeDownload(*item);
            return;
        }
        if (finn::compat::is_finnapp_bundle(item->install_ref)) {
            const auto res = finn::compat::install_finnapp(item->install_ref);
            if (res.ok) {
                emit toastRequested(QStringLiteral("Installed %1").arg(qstr(item->name)), QStringLiteral("success"));
                reload();
            } else {
                emit toastRequested(qstr(res.error), QStringLiteral("error"));
            }
        } else if (finn::compat::is_finnapp_archive(item->install_ref)) {
            const auto res = finn::compat::install_finnapp_archive(item->install_ref);
            if (res.ok) {
                emit toastRequested(QStringLiteral("Installed %1").arg(qstr(item->name)), QStringLiteral("success"));
                reload();
            } else {
                emit toastRequested(qstr(res.error), QStringLiteral("error"));
            }
        } else {
            emit toastRequested(QStringLiteral("%1 is a pre-installed FinnOS core app").arg(qstr(item->name)),
                                QStringLiteral("info"));
        }
    }
}

// Curated native third-party app: the catalogue pins the release archive
// SHA-256, so a changed download is rejected before anything is unpacked.
void StoreController::installNativeDownload(const finn::store::StoreAppItem& item) {
    const QString appId = qstr(item.id);
    const QString name = qstr(item.name);
    const QString url = qstr(item.download_url);
    const QString expected_sha = qstr(item.sha256).toLower();
    if (url.isEmpty()) {
        failTask(appId, QCoreApplication::translate("FinnOS", "No download address for %1").arg(name));
        return;
    }
    if (expected_sha.size() != 64) {
        failTask(appId, QCoreApplication::translate(
                            "FinnOS", "The catalogue has no valid checksum for %1, refusing to install").arg(name));
        return;
    }
    QString filename = QFileInfo(QUrl(url).path()).fileName();
    if (filename.isEmpty()) filename = appId + QStringLiteral(".finnapp");
    const QString dest_dir = QDir::homePath() + QStringLiteral("/.cache/finn-store/native");
    const QString dest = QDir(dest_dir).filePath(filename);

    const auto verify = [](const QString& path, const QString& sha) {
        QFile file(path);
        if (!file.open(QIODevice::ReadOnly)) return false;
        QCryptographicHash hasher(QCryptographicHash::Sha256);
        hasher.addData(&file);
        return QString::fromLatin1(hasher.result().toHex()) == sha;
    };
    const auto install_from = [this, appId, name, dest]() {
        setTaskState(appId, 0.82, QCoreApplication::translate("FinnOS", "Installing"));
        const auto res = finn::compat::install_finnapp_archive(dest.toStdString());
        if (!res.ok) {
            failTask(appId, qstr(res.error));
            return;
        }
        clearTaskState(appId);
        emit toastRequested(QStringLiteral("Installed %1").arg(name), QStringLiteral("success"));
        reload();
    };

    if (QFileInfo::exists(dest) && verify(dest, expected_sha)) {
        install_from();
        return;
    }
    setTaskState(appId, 0.02, QCoreApplication::translate("FinnOS", "Downloading"));
    downloadFileFast(appId, url, dest, 0.05, 0.65,
                     [this, appId, name, dest, expected_sha, verify, install_from](
                         bool ok, const QString& err) {
                         if (!ok) {
                             clearTaskState(appId);
                             emit toastRequested(
                                 QStringLiteral("Download failed: %1").arg(err),
                                 QStringLiteral("error"));
                             return;
                         }
                         setTaskState(appId, 0.72, QCoreApplication::translate("FinnOS", "Verifying SHA-256..."));
                         if (!verify(dest, expected_sha)) {
                             clearTaskState(appId);
                             emit toastRequested(
                                 QStringLiteral("SHA-256 checksum mismatch for %1, aborted").arg(name),
                                 QStringLiteral("error"));
                             QFile::remove(dest);
                             return;
                         }
                         install_from();
                     });
}

void StoreController::installFDroidAndroidApp(const StoreAppItem& item) {
    const auto rt = finn::compat::probe_android_runtime();
    if (!rt.finn_android_installed) {
        emit toastRequested(qstr(rt.summary), QStringLiteral("warning"));
        return;
    }
    const QString appId = qstr(item.id);
    const QString pkg = qstr(item.install_ref);
    const QString name = qstr(item.name);
    setTaskState(appId, 0.12, QStringLiteral("Resolving Android package..."));

    QNetworkRequest req(QUrl(QStringLiteral("https://f-droid.org/api/v1/packages/") + pkg));
    req.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                     QNetworkRequest::NoLessSafeRedirectPolicy);
    QNetworkReply* reply = nam_->get(req);
    connect(reply, &QNetworkReply::finished, this, [this, reply, item, appId, pkg, name, rt]() {
        const QByteArray raw = reply->readAll();
        const bool ok = (reply->error() == QNetworkReply::NoError);
        reply->deleteLater();

        qint64 ver_code = 0;
        if (ok && !raw.isEmpty()) {
            const QJsonObject obj = QJsonDocument::fromJson(raw).object();
            ver_code = obj.value(QStringLiteral("suggestedVersionCode")).toVariant().toLongLong();
            if (ver_code <= 0) {
                const QJsonArray pkgs = obj.value(QStringLiteral("packages")).toArray();
                if (!pkgs.isEmpty()) {
                    ver_code = pkgs.first().toObject().value(QStringLiteral("versionCode")).toVariant().toLongLong();
                }
            }
        }
        if (ver_code <= 0) {
            // Package is not on F-Droid; fall back to Aurora Play delivery
            installAuroraAndroidApp(item);
            return;
        }

        const QString apk_url = QStringLiteral("https://f-droid.org/repo/%1_%2.apk").arg(pkg).arg(ver_code);
        const QString stage = QDir::temp().filePath(QStringLiteral("finn-fdroid-") + pkg);
        QDir().mkpath(stage);
        const QString apk_path = stage + QStringLiteral("/base.apk");
        downloadFileFast(appId, apk_url, apk_path, 0.18, 0.65,
                         [this, appId, apk_path, name, rt](bool dl_ok, const QString& err_str) {
                             if (!dl_ok) {
                                 clearTaskState(appId);
                                 emit toastRequested(QStringLiteral("APK download failed: %1").arg(err_str),
                                                     QStringLiteral("error"));
                                 return;
                             }
                             setTaskState(appId, 0.88, QStringLiteral("Installing APK..."));
                             runProcessInstall(appId, qstr(rt.finn_android_bin),
                                               {QStringLiteral("install"), apk_path},
                                               QStringLiteral("Installed %1").arg(name));
                         });
    });
}

void StoreController::installAuroraAndroidApp(const StoreAppItem& item) {
    const auto rt = finn::compat::probe_android_runtime();
    if (!rt.finn_android_installed) {
        emit toastRequested(qstr(rt.summary), QStringLiteral("warning"));
        return;
    }
    const QString appId = qstr(item.id);
    const QString pkg = qstr(item.install_ref);
    const QString name = qstr(item.name);
    setTaskState(appId, 0.1, QStringLiteral("Contacting Aurora dispenser..."));

    ensureAuroraAuth([this, appId, pkg, name, rt](bool ok) {
        if (!ok) {
            clearTaskState(appId);
            emit toastRequested(
                QStringLiteral("Aurora anonymous auth unavailable (%1). You can still sideload local .apk/.xapk files.")
                    .arg(qstr(aurora_session_.error)),
                QStringLiteral("warning"));
            return;
        }
        setTaskState(appId, 0.25, QStringLiteral("Requesting Play delivery..."));
        QUrl url(QString::fromLatin1(finn::store::kGooglePlayFdfeBaseUrl) + QStringLiteral("/delivery"));
        QUrlQuery uq;
        uq.addQueryItem(QStringLiteral("doc"), pkg);
        uq.addQueryItem(QStringLiteral("ot"), QStringLiteral("1"));
        url.setQuery(uq);
        QNetworkRequest req(url);
        for (const auto& [k, v] : finn::store::build_play_fdfe_headers(aurora_session_)) {
            req.setRawHeader(QByteArray::fromStdString(k), QByteArray::fromStdString(v));
        }
        QNetworkReply* reply = nam_->get(req);
        connect(reply, &QNetworkReply::finished, this, [this, reply, appId, pkg, name, rt]() {
            const QByteArray raw = reply->readAll();
            const bool net_ok = (reply->error() == QNetworkReply::NoError);
            const QString err_str = reply->errorString();
            reply->deleteLater();
            if (!net_ok || raw.isEmpty()) {
                clearTaskState(appId);
                emit toastRequested(QStringLiteral("Google Play delivery failed: %1").arg(err_str),
                                    QStringLiteral("error"));
                return;
            }
            const auto bundle = finn::store::parse_play_delivery_protobuf(
                std::string_view(raw.constData(), static_cast<std::size_t>(raw.size())),
                pkg.toStdString());
            if (!bundle.ok) {
                clearTaskState(appId);
                emit toastRequested(qstr(bundle.error), QStringLiteral("error"));
                return;
            }

            // Download base.apk (and splits if present) then invoke finn-android install
            const QString stage = QDir::temp().filePath(QStringLiteral("finn-aurora-") + pkg);
            QDir().mkpath(stage);
            const QString base_path = stage + QStringLiteral("/base.apk");
            setTaskState(appId, 0.45, QStringLiteral("Downloading APK..."));

            // Same fast path as every other download: parallel aria2c
            // when present, streamed + resumable otherwise (this used
            // to buffer the whole APK in RAM first).
            QHash<QString, QString> dl_headers;
            if (!bundle.cookie_name.empty()) {
                dl_headers.insert(QStringLiteral("Cookie"),
                                  qstr(bundle.cookie_name + "=" + bundle.cookie_value));
            }
            downloadFileFast(appId, qstr(bundle.base_apk.download_url), base_path, 0.45, 0.45,
                             [this, appId, base_path, name, rt](bool dl_ok, const QString&) {
                                 if (!dl_ok) {
                                     clearTaskState(appId);
                                     emit toastRequested(QStringLiteral("APK download failed"),
                                                         QStringLiteral("error"));
                                     return;
                                 }
                                 runProcessInstall(appId, qstr(rt.finn_android_bin),
                                                   {QStringLiteral("install"), base_path},
                                                   QStringLiteral("Installed %1").arg(name));
                             },
                             dl_headers);
        });
    });
}

void StoreController::installWingetApp(const StoreAppItem& item) {
    const auto wine = finn::compat::probe_wine_runtime();
    if (!wine.ready) {
        emit toastRequested(qstr(wine.summary), QStringLiteral("warning"));
        return;
    }
    const QString appId = qstr(item.id);
    const QString wgid = qstr(item.install_ref);
    const QString name = qstr(item.name);
    const QString runner = wine.finn_win_installed
        ? qstr(wine.finn_win_bin)
        : qstr(wine.proton_installed ? wine.proton_bin : wine.wine_bin);

    const QStringList parts = wgid.split(QLatin1Char('.'), Qt::SkipEmptyParts);
    if (parts.size() < 2) {
        emit toastRequested(QStringLiteral("Invalid Windows package ID: %1").arg(wgid), QStringLiteral("error"));
        return;
    }
    const QString first_ch = parts.first().left(1).toLower();
    const QString rel_dir = QStringLiteral("manifests/%1/%2").arg(first_ch, parts.join(QLatin1Char('/')));

    // Primary version lookup: winget.run /v2/packages/<Publisher>/<Rest> (no GitHub 60/hr API rate limit)
    const QString publisher = parts.first();
    const QString pkg_rest = parts.mid(1).join(QLatin1Char('.'));
    const QString wr_url = QString::fromLatin1(finn::store::kWingetRunApiBase) +
                           QStringLiteral("/packages/") + QUrl::toPercentEncoding(publisher) +
                           QLatin1Char('/') + QUrl::toPercentEncoding(pkg_rest);

    setTaskState(appId, 0.08, QStringLiteral("Resolving Windows package..."));
    QNetworkRequest req{QUrl(wr_url)};
    req.setRawHeader("User-Agent", "FinnStore/1.0");
    req.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                     QNetworkRequest::NoLessSafeRedirectPolicy);
    QNetworkReply* reply = nam_->get(req);
    connect(reply, &QNetworkReply::finished, this, [this, reply, appId, wgid, name, rel_dir, runner]() {
        const QByteArray raw = reply->readAll();
        const bool ok = (reply->error() == QNetworkReply::NoError);
        reply->deleteLater();
        QString latest_ver;
        if (ok && !raw.isEmpty()) {
            const QJsonObject pkg = QJsonDocument::fromJson(raw).object().value(QStringLiteral("Package")).toObject();
            const QJsonArray vers = pkg.value(QStringLiteral("Versions")).toArray();
            if (!vers.isEmpty()) {
                latest_ver = vers.first().toString();
            }
        }
        if (!latest_ver.isEmpty()) {
            fetchWingetYamlForVersion(appId, wgid, name, rel_dir, latest_ver, runner, true);
            return;
        }
        // Fallback: GitHub contents API for microsoft/winget-pkgs
        const QString list_url = QStringLiteral("https://api.github.com/repos/microsoft/winget-pkgs/contents/") + rel_dir;
        QNetworkRequest greq{QUrl(list_url)};
        greq.setRawHeader("User-Agent", "FinnStore/1.0");
        QNetworkReply* grep = nam_->get(greq);
        connect(grep, &QNetworkReply::finished, this, [this, grep, appId, wgid, name, rel_dir, runner]() {
            const QByteArray graw = grep->readAll();
            const bool gok = (grep->error() == QNetworkReply::NoError);
            const QString gerr = grep->errorString();
            grep->deleteLater();
            if (!gok || graw.isEmpty()) {
                clearTaskState(appId);
                emit toastRequested(QStringLiteral("Could not resolve winget versions for %1 (%2)").arg(name, gerr),
                                    QStringLiteral("error"));
                return;
            }
            const QJsonArray entries = QJsonDocument::fromJson(graw).array();
            QString ver_found;
            for (const QJsonValue& v : entries) {
                const QJsonObject obj = v.toObject();
                if (obj.value(QStringLiteral("type")).toString() != QLatin1String("dir")) continue;
                const QString ver = obj.value(QStringLiteral("name")).toString();
                if (ver.isEmpty() || ver.startsWith(QLatin1Char('.'))) continue;
                ver_found = ver;
            }
            if (ver_found.isEmpty()) {
                clearTaskState(appId);
                emit toastRequested(QStringLiteral("No release version found in winget-pkgs for %1").arg(name),
                                    QStringLiteral("error"));
                return;
            }
            fetchWingetYamlForVersion(appId, wgid, name, rel_dir, ver_found, runner, false);
        });
    });
}

void StoreController::fetchWingetYamlForVersion(const QString& appId, const QString& wgid,
                                                const QString& name, const QString& relDir,
                                                const QString& version, const QString& runner,
                                                bool allowGithubFallback) {
    const QString yaml_url =
        QStringLiteral("https://raw.githubusercontent.com/microsoft/winget-pkgs/master/%1/%2/%3.installer.yaml")
            .arg(relDir, version, wgid);
    setTaskState(appId, 0.15, QStringLiteral("Fetching manifest (%1)...").arg(version));

    QNetworkRequest yreq{QUrl(yaml_url)};
    yreq.setRawHeader("User-Agent", "FinnStore/1.0");
    yreq.setAttribute(QNetworkRequest::RedirectPolicyAttribute,
                      QNetworkRequest::NoLessSafeRedirectPolicy);
    QNetworkReply* yrep = nam_->get(yreq);
    connect(yrep, &QNetworkReply::finished, this,
            [this, yrep, appId, wgid, name, relDir, version, runner, allowGithubFallback]() {
                const QByteArray yraw = yrep->readAll();
                const bool yok = (yrep->error() == QNetworkReply::NoError);
                yrep->deleteLater();
                if (yok && !yraw.isEmpty()) {
                    downloadAndRunWingetManifest(appId, wgid, name, yraw, runner);
                    return;
                }
                const QString single_url =
                    QStringLiteral("https://raw.githubusercontent.com/microsoft/winget-pkgs/master/%1/%2/%3.yaml")
                        .arg(relDir, version, wgid);
                QNetworkRequest sreq{QUrl(single_url)};
                sreq.setRawHeader("User-Agent", "FinnStore/1.0");
                QNetworkReply* srep = nam_->get(sreq);
                connect(srep, &QNetworkReply::finished, this,
                        [this, srep, appId, wgid, name, relDir, runner, allowGithubFallback]() {
                            const QByteArray sraw = srep->readAll();
                            const bool sok = (srep->error() == QNetworkReply::NoError);
                            srep->deleteLater();
                            if (sok && !sraw.isEmpty()) {
                                downloadAndRunWingetManifest(appId, wgid, name, sraw, runner);
                                return;
                            }
                            if (allowGithubFallback) {
                                // winget.run version may be stale/delisted; query GitHub contents API for current version
                                const QString list_url = QStringLiteral("https://api.github.com/repos/microsoft/winget-pkgs/contents/") + relDir;
                                QNetworkRequest greq{QUrl(list_url)};
                                greq.setRawHeader("User-Agent", "FinnStore/1.0");
                                QNetworkReply* grep = nam_->get(greq);
                                connect(grep, &QNetworkReply::finished, this,
                                        [this, grep, appId, wgid, name, relDir, runner]() {
                                            const QByteArray graw = grep->readAll();
                                            const bool gok = (grep->error() == QNetworkReply::NoError);
                                            grep->deleteLater();
                                            QString ver_found;
                                            if (gok && !graw.isEmpty()) {
                                                for (const QJsonValue& v : QJsonDocument::fromJson(graw).array()) {
                                                    const QJsonObject obj = v.toObject();
                                                    if (obj.value(QStringLiteral("type")).toString() != QLatin1String("dir")) continue;
                                                    const QString ver = obj.value(QStringLiteral("name")).toString();
                                                    if (!ver.isEmpty() && !ver.startsWith(QLatin1Char('.'))) ver_found = ver;
                                                }
                                            }
                                            if (!ver_found.isEmpty()) {
                                                fetchWingetYamlForVersion(appId, wgid, name, relDir, ver_found, runner, false);
                                                return;
                                            }
                                            clearTaskState(appId);
                                            emit toastRequested(QStringLiteral("Could not fetch winget manifest for %1").arg(name),
                                                                QStringLiteral("error"));
                                        });
                                return;
                            }
                            clearTaskState(appId);
                            emit toastRequested(QStringLiteral("Could not fetch winget manifest for %1").arg(name),
                                                QStringLiteral("error"));
                        });
            });
}

void StoreController::downloadAndRunWingetManifest(const QString& appId, const QString& wgid,
                                                   const QString& name, const QByteArray& yamlBytes,
                                                   const QString& runner) {
    const auto manifest = finn::store::parse_winget_installer_yaml(
        std::string_view(yamlBytes.constData(), static_cast<std::size_t>(yamlBytes.size())));
    if (!manifest.valid || manifest.installer_url.empty()) {
        clearTaskState(appId);
        emit toastRequested(QStringLiteral("No downloadable Windows installer URL in winget manifest for %1").arg(name),
                            QStringLiteral("error"));
        return;
    }

    const QString dl_url = qstr(manifest.installer_url);
    const QString expected_sha = qstr(manifest.sha256).toLower();
    const QString url_fname = QFileInfo(QUrl(dl_url).path()).fileName();
    const QString ext = dl_url.endsWith(QStringLiteral(".msi"), Qt::CaseInsensitive)
                            ? QStringLiteral(".msi")
                            : QStringLiteral(".exe");
    const QString safe_name = url_fname.isEmpty() ? (QStringLiteral("setup") + ext)
                                                  : (url_fname.endsWith(ext, Qt::CaseInsensitive) ? url_fname : (url_fname + ext));
    const QString dest = QDir::temp().filePath(QStringLiteral("finn-winget-") + safe_name);
    const QString silent = qstr(manifest.silent_switches).trimmed();
    const QString inst_type = qstr(manifest.installer_type).toLower();
    const auto file_exts = manifest.file_extensions;

    downloadFileFast(appId, dl_url, dest, 0.20, 0.58,
                     [this, appId, wgid, dest, expected_sha, name, runner, silent, inst_type, file_exts](
                         bool dl_ok, const QString& err_str) {
                         if (!dl_ok) {
                             clearTaskState(appId);
                             emit toastRequested(QStringLiteral("Windows installer download failed: %1").arg(err_str),
                                                 QStringLiteral("error"));
                             return;
                         }
                         if (!expected_sha.isEmpty()) {
                             setTaskState(appId, 0.80, QStringLiteral("Verifying SHA-256..."));
                             QFile f(dest);
                             if (!f.open(QIODevice::ReadOnly)) {
                                 clearTaskState(appId);
                                 emit toastRequested(QStringLiteral("Cannot read downloaded installer"), QStringLiteral("error"));
                                 return;
                             }
                             QCryptographicHash hasher(QCryptographicHash::Sha256);
                             hasher.addData(&f);
                             const QString got = QString::fromLatin1(hasher.result().toHex());
                             if (got != expected_sha) {
                                 clearTaskState(appId);
                                 emit toastRequested(
                                     QStringLiteral("SHA-256 checksum mismatch for %1 — aborted").arg(name),
                                     QStringLiteral("error"));
                                 return;
                             }
                         }

                         const auto wine_rt = finn::compat::probe_wine_runtime();
                         const QString prefix = qstr(wine_rt.default_prefix);
                         const QSet<QString> before_exes = snapshot_wine_exes(prefix);

                         QStringList args{dest};
                         if (!silent.isEmpty()) {
                             args.append(silent.split(QLatin1Char(' '), Qt::SkipEmptyParts));
                         } else if (inst_type == QLatin1String("nullsoft") || inst_type == QLatin1String("nsis")) {
                             args.append(QStringLiteral("/S"));
                         } else if (inst_type == QLatin1String("inno")) {
                             args.append({QStringLiteral("/VERYSILENT"), QStringLiteral("/NORESTART")});
                         }
                         setTaskState(appId, 0.86, QStringLiteral("Installing via finn-win..."));
                         runProcessInstall(
                             appId, runner, args,
                             QStringLiteral("Installed %1").arg(name),
                             [appId, wgid, name, prefix, before_exes, file_exts]() {
                                 const QString exe = find_best_windows_exe(prefix, before_exes, name);
                                 if (!exe.isEmpty()) {
                                     register_windows_app_and_mimes(appId, wgid, name, exe, file_exts);
                                 }
                             });
                     });
}

void StoreController::launchApp(const QString& appId) {
    const auto* item = findItem(appId);
    if (!item) return;

    // Primary path: launch via finn-session broker (respects all 6 OS ecosystems + Wayland env)
    const std::string target_id = item->session_app_id.empty() ? item->id : item->session_app_id;
    finn::SessionClient client;
    std::string err;
    if (client.connect(&err) && client.launch(target_id, &err)) {
        emit toastRequested(QStringLiteral("Launched %1").arg(qstr(item->name)), QStringLiteral("success"));
        return;
    }

    // Fallback when finn-session is not running (e.g. host dev testing)
    bool ok = false;
    if (item->ecosystem == StoreEcosystem::Flatpak) {
        ok = QProcess::startDetached(QStringLiteral("flatpak"),
                                     {QStringLiteral("run"), qstr(item->install_ref)});
    } else if (item->ecosystem == StoreEcosystem::Android) {
        const auto rt = finn::compat::probe_android_runtime();
        if (rt.finn_android_installed) {
            ok = QProcess::startDetached(qstr(rt.finn_android_bin),
                                         {QStringLiteral("run"), qstr(item->install_ref)});
        }
    } else if (item->ecosystem == StoreEcosystem::Windows) {
        const auto wine = finn::compat::probe_wine_runtime();
        const QString conf = QDir::homePath() + QStringLiteral("/") + QString::fromLatin1(finn::kUserWindowsConfRel);
        const auto entries = finn::compat::load_windows_apps(conf.toStdString());
        for (const auto& e : entries) {
            if (e.id == item->id || e.id == item->session_app_id) {
                const QString runner = wine.finn_win_installed ? qstr(wine.finn_win_bin) : qstr(wine.wine_bin);
                ok = QProcess::startDetached(runner, {qstr(e.exe_path)});
                break;
            }
        }
    } else if (item->ecosystem == StoreEcosystem::Macos) {
        const auto rt = finn::compat::probe_macos_runtime();
        if (rt.finn_darwin_installed) {
            ok = QProcess::startDetached(qstr(rt.finn_darwin_bin),
                                         {QStringLiteral("run"), qstr(item->install_ref)});
        }
    } else if (item->ecosystem == StoreEcosystem::Ohos) {
        const auto rt = finn::compat::probe_ohos_runtime();
        if (rt.finn_ohos_installed) {
            ok = QProcess::startDetached(qstr(rt.finn_ohos_bin),
                                         {QStringLiteral("run"), qstr(item->install_ref)});
        }
    } else {
        ok = QProcess::startDetached(qstr(item->install_ref), {});
    }
    if (ok) {
        emit toastRequested(QStringLiteral("Launched %1").arg(qstr(item->name)), QStringLiteral("success"));
    } else {
        emit toastRequested(QStringLiteral("Could not launch %1").arg(qstr(item->name)), QStringLiteral("error"));
    }
}

void StoreController::uninstallApp(const QString& appId) {
    if (tasks_.contains(appId)) return;
    const auto* item = findItem(appId);
    if (!item) return;

    if (item->ecosystem == StoreEcosystem::Flatpak) {
        runProcessInstall(appId, QStringLiteral("flatpak"),
                          {QStringLiteral("uninstall"), QStringLiteral("-y"),
                           QStringLiteral("--user"),
                           qstr(item->install_ref)},
                          QCoreApplication::translate("FinnOS", "Removed %1").arg(qstr(item->name)), {},
                              QStringLiteral("Removing"));
        return;
    }
    if (item->ecosystem == StoreEcosystem::Android) {
        const auto rt = finn::compat::probe_android_runtime();
        if (rt.finn_android_installed) {
            runProcessInstall(appId, qstr(rt.finn_android_bin),
                              {QStringLiteral("uninstall"), qstr(item->install_ref)},
                              QStringLiteral("Removed %1").arg(qstr(item->name)), {},
                              QStringLiteral("Removing"));
            return;
        }
    }
    if (item->ecosystem == StoreEcosystem::Macos) {
        const auto rt = finn::compat::probe_macos_runtime();
        if (rt.finn_darwin_installed) {
            runProcessInstall(appId, qstr(rt.finn_darwin_bin),
                              {QStringLiteral("uninstall"), qstr(item->install_ref)},
                              QStringLiteral("Removed %1").arg(qstr(item->name)), {},
                              QStringLiteral("Removing"));
            return;
        }
    }
    if (item->ecosystem == StoreEcosystem::Ohos) {
        const auto rt = finn::compat::probe_ohos_runtime();
        if (rt.finn_ohos_installed) {
            runProcessInstall(appId, qstr(rt.finn_ohos_bin),
                              {QStringLiteral("uninstall"), qstr(item->install_ref)},
                              QStringLiteral("Removed %1").arg(qstr(item->name)), {},
                              QStringLiteral("Removing"));
            return;
        }
    }

    // Try finn-session APP.UNINSTALL for native .finnapp / Windows / AppImage
    finn::SessionClient client;
    std::string err;
    const std::string target_id = item->session_app_id.empty() ? item->id : item->session_app_id;
    if (client.connect(&err) && client.uninstall(target_id, &err)) {
        emit toastRequested(QStringLiteral("Removed %1").arg(qstr(item->name)), QStringLiteral("success"));
        reload();
        return;
    }
    emit toastRequested(
        QStringLiteral("Cannot uninstall %1: %2")
            .arg(qstr(item->name), err.empty() ? QStringLiteral("protected system app") : qstr(err)),
        QStringLiteral("warning"));
}

void StoreController::checkForUpdates() {
    if (!finn::compat::executable_exists("flatpak")) {
        emit toastRequested(QStringLiteral("All installed apps are up to date"), QStringLiteral("info"));
        return;
    }
    setBusy(true, QStringLiteral("Checking for Flatpak updates..."), QStringLiteral("updates"));

    auto* proc = new QProcess(this);
    connect(proc, QOverload<int, QProcess::ExitStatus>::of(&QProcess::finished),
            this, [this, proc](int code, QProcess::ExitStatus) {
                const QByteArray out = proc->readAllStandardOutput();
                proc->deleteLater();
                setBusy(false);
                updatable_flatpaks_.clear();
                if (code == 0) {
                    for (const auto& id : finn::store::parse_flatpak_updates_output(
                             std::string_view(out.constData(), static_cast<std::size_t>(out.size())))) {
                        updatable_flatpaks_.append(qstr(id));
                    }
                }
                rebuildCatalog();
                emit toastRequested(
                    updatable_flatpaks_.isEmpty()
                        ? QStringLiteral("Everything is up to date")
                        : QStringLiteral("%1 update(s) available").arg(updatable_flatpaks_.size()),
                    QStringLiteral("info"));
            });
    proc->start(QStringLiteral("flatpak"),
                {QStringLiteral("remote-ls"), QStringLiteral("--updates"),
                 QStringLiteral("--columns=application,version")});
}

void StoreController::updateAll() {
    if (tasks_.contains(QStringLiteral("__updates__")) || !finn::compat::executable_exists("flatpak")) return;
    runProcessInstall(QStringLiteral("__updates__"), QStringLiteral("flatpak"),
                      {QStringLiteral("update"), QStringLiteral("-y"),
                       QStringLiteral("--user")},
                      QCoreApplication::translate("FinnOS", "All Flatpak apps updated"), {}, QStringLiteral("Updating"));
}

void StoreController::browseLocalPackage() {
    const QString path = QFileDialog::getOpenFileName(
        nullptr,
        QStringLiteral("Install Package File"),
        QStandardPaths::writableLocation(QStandardPaths::DownloadLocation),
        QStringLiteral("Installable Packages (*.apk *.xapk *.apkm *.apks *.flatpak *.flatpakref *.flatpakrepo *.appimage *.finnapp);;All Files (*)"));
    if (path.isEmpty()) return;

    // Inspect and confirm every local package (.apk, .flatpak, .AppImage, .finnapp)
    // in Store's unified Install Package sheet. Windows .exe/.msi files are
    // deliberately absent: they open directly in finn-win / Wine (double-click
    // in Files, or finn-open) and are never installed through Store.
    inspectLocalPackage(path);
}

void StoreController::inspectLocalPackage(const QString& path) {
    const QFileInfo fi(path);
    const std::string p = fi.absoluteFilePath().toStdString();
    finn::store::LocalPackagePreview pv;
    pv.path = p;
    pv.filename = fi.fileName().toStdString();

    if (!fi.exists()) {
        pv.error = "File does not exist: " + p;
    } else if (finn::compat::is_finnapp_bundle(p)) {
        const auto m = finn::compat::inspect_finnapp(p);
        pv.valid = m.valid;
        pv.format_label = "FinnOS Native Bundle (.finnapp)";
        pv.ecosystem = StoreEcosystem::Native;
        pv.app_name = m.name;
        pv.app_id = m.id;
        pv.version = m.version;
        pv.summary = m.note.empty() ? "Native FinnOS application bundle" : m.note;
        pv.runtime_ready = true;
        pv.runtime_note = "Native Wayland — installs directly into ~/.local/share/finn/apps";
        pv.error = m.error;
    } else if (finn::compat::detect_flatpak_file_kind(p) != finn::compat::FlatpakFileKind::Unknown) {
        pv.valid = true;
        pv.format_label = "Linux Flatpak Package";
        pv.ecosystem = StoreEcosystem::Flatpak;
        pv.app_name = fi.completeBaseName().toStdString();
        pv.summary = "Installs into your user Flatpak repository";
        pv.runtime_ready = finn::compat::executable_exists("flatpak");
        pv.runtime_note = pv.runtime_ready ? "Flatpak ready" : "Install flatpak to proceed";
    } else if (ends_with_ci(fi.fileName(), ".appimage")) {
        const auto info = finn::compat::inspect_appimage_file(p);
        pv.valid = info.valid;
        pv.format_label = "Linux AppImage";
        pv.ecosystem = StoreEcosystem::Flatpak;
        pv.app_name = fi.completeBaseName().toStdString();
        pv.summary = info.summary;
        pv.runtime_ready = info.valid && info.arch_compatible;
        pv.runtime_note = "Integrates into ~/.local/share/finn/appimages with +x";
        pv.error = info.error;
    } else if (finn::compat::is_apk_package_path(p) || ends_with_ci(fi.fileName(), ".apk") ||
               ends_with_ci(fi.fileName(), ".xapk") || ends_with_ci(fi.fileName(), ".apkm") ||
               ends_with_ci(fi.fileName(), ".apks")) {
        const auto rt = finn::compat::probe_android_runtime();
        pv.valid = true;
        pv.format_label = ends_with_ci(fi.fileName(), ".apk")
                              ? "Android Package (.apk)"
                              : "Android Split Bundle (.xapk/.apkm)";
        pv.ecosystem = StoreEcosystem::Android;
        pv.app_name = fi.completeBaseName().toStdString();
        pv.summary = "Installs into FinnOS's clean-room finn-android runtime";
        pv.runtime_ready = rt.finn_android_installed;
        pv.runtime_note = rt.summary;
    } else if (ends_with_ci(fi.fileName(), ".exe") || ends_with_ci(fi.fileName(), ".msi")) {
        // Not installable through Store, by design: a local Windows installer
        // opens directly in finn-win / Wine. Leave pv.valid false so the
        // Install Package sheet refuses it and says where to run it instead.
        pv.format_label = ends_with_ci(fi.fileName(), ".msi")
                              ? "Windows MSI Installer (.msi)"
                              : "Windows Executable (.exe)";
        pv.ecosystem = StoreEcosystem::Windows;
        pv.app_name = fi.completeBaseName().toStdString();
        pv.summary = "Opens directly in the finn-win Windows installer";
        pv.runtime_ready = false;
        pv.error = "Windows installers open directly — double-click the file in "
                   "Files (or run finn-open on it) instead of installing it through Store";
    } else if (fi.isDir() && ends_with_ci(fi.fileName(), ".app")) {
        const auto app = finn::compat::inspect_macos_app_bundle(p);
        const auto rt = finn::compat::probe_macos_runtime();
        pv.valid = app.valid;
        pv.format_label = "macOS Application Bundle (.app)";
        pv.ecosystem = StoreEcosystem::Macos;
        pv.app_name = app.name.empty() ? fi.completeBaseName().toStdString() : app.name;
        pv.app_id = app.bundle_id;
        pv.version = app.version;
        pv.summary = "Installs into ~/Applications via finn-darwin";
        pv.runtime_ready = rt.finn_darwin_installed;
        pv.runtime_note = rt.summary;
        pv.error = app.error;
    } else if (ends_with_ci(fi.fileName(), ".dmg") || ends_with_ci(fi.fileName(), ".pkg") ||
               ends_with_ci(fi.fileName(), ".mpkg")) {
        const auto info = finn::compat::inspect_macos_installer(p);
        const auto rt = finn::compat::probe_macos_runtime();
        pv.valid = info.valid;
        pv.format_label = info.format_detail.empty() ? "macOS Installer" : info.format_detail;
        pv.ecosystem = StoreEcosystem::Macos;
        pv.app_name = fi.completeBaseName().toStdString();
        pv.summary = "Extracts and installs macOS application via finn-darwin";
        pv.runtime_ready = rt.finn_darwin_installed;
        pv.runtime_note = rt.summary;
        pv.error = info.error;
    } else if (finn::compat::is_ohos_package_path(p)) {
        const auto rt = finn::compat::probe_ohos_runtime();
        pv.valid = true;
        pv.format_label = "OpenHarmony Package (.hap/.hsp/.app)";
        pv.ecosystem = StoreEcosystem::Ohos;
        pv.app_name = fi.completeBaseName().toStdString();
        pv.summary = "Installs via finn-ohos (OpenHarmony 6.1 LTS runtime)";
        pv.runtime_ready = rt.finn_ohos_installed;
        pv.runtime_note = rt.summary;
    } else {
        pv.error = "Unsupported package format: " + pv.filename;
    }

    local_preview_ = pv;
    QVariantMap m;
    m.insert(QStringLiteral("valid"), pv.valid);
    m.insert(QStringLiteral("path"), qstr(pv.path));
    m.insert(QStringLiteral("filename"), qstr(pv.filename));
    m.insert(QStringLiteral("formatLabel"), qstr(pv.format_label));
    m.insert(QStringLiteral("ecosystemLabel"), QString::fromLatin1(finn::store::ecosystem_label(pv.ecosystem)));
    m.insert(QStringLiteral("appName"), qstr(pv.app_name));
    m.insert(QStringLiteral("version"), qstr(pv.version));
    m.insert(QStringLiteral("summary"), qstr(pv.summary));
    m.insert(QStringLiteral("runtimeReady"), pv.runtime_ready);
    m.insert(QStringLiteral("runtimeNote"), qstr(pv.runtime_note));
    m.insert(QStringLiteral("error"), qstr(pv.error));
    local_package_ = std::move(m);
    local_package_open_ = true;
    emit localPackageChanged();
}

void StoreController::closeLocalPackage() {
    local_package_open_ = false;
    emit localPackageChanged();
}

int StoreController::showWindowsInstaller(const QString& path) {
    const QFileInfo fi(path);
    windows_installer_path_ = fi.absoluteFilePath();
    windows_suggestion_ = finn::compat::suggest_for_path(windows_installer_path_.toStdString());

    // Unknown installers keep the pre-existing behaviour: run them directly.
    // 1 = suggestion shown, 0 = unknown installer handed to Wine, -1 = failed.
    if (!windows_suggestion_.matched()) {
        return runWindowsInstaller() ? 0 : -1;
    }

    const QString cls = qstr(finn::compat::app_suggestion_class_name(windows_suggestion_.cls));
    const QString replacement = qstr(windows_suggestion_.replacement_name);
    QString banner_title;
    QString banner_text = qstr(windows_suggestion_.note);
    QString action_label;
    QString action_kind = QStringLiteral("none");
    bool finn_installed = false;

    switch (windows_suggestion_.cls) {
    case finn::compat::AppSuggestionClass::Native:
        banner_title = QCoreApplication::translate("FinnOS", "Available for Linux");
        if (banner_text.isEmpty()) banner_text = QCoreApplication::translate("FinnOS", "The original app runs natively on your system.");
        action_label = QCoreApplication::translate("FinnOS", "Install");
        action_kind = QStringLiteral("install");
        break;
    case finn::compat::AppSuggestionClass::Alternative:
        banner_title = QCoreApplication::translate("FinnOS", "Alternative to %1")
                           .arg(qstr(windows_suggestion_.windows_name));
        if (banner_text.isEmpty()) banner_text = QCoreApplication::translate("FinnOS", "A Linux app with the same purpose is available.");
        action_label = QCoreApplication::translate("FinnOS", "Install");
        action_kind = QStringLiteral("install");
        break;
    case finn::compat::AppSuggestionClass::Finn: {
        banner_title = QCoreApplication::translate("FinnOS", "Built into FinnOS");
        if (banner_text.isEmpty()) banner_text = QCoreApplication::translate("FinnOS", "FinnOS already includes an app for this.");
        if (!windows_suggestion_.target.empty()) {
            const auto reg = finn::AppRegistry::load_all(finn::kCataloguePath, finn::kInstalledPath);
            if (const finn::App* app = reg.find(windows_suggestion_.target)) finn_installed = app->installed;
        }
        if (finn_installed) {
            action_label = replacement.isEmpty()
                               ? QCoreApplication::translate("FinnOS", "Open")
                               : QCoreApplication::translate("FinnOS", "Open %1").arg(replacement);
        } else {
            action_label = QCoreApplication::translate("FinnOS", "Install");
        }
        action_kind = QStringLiteral("open");
        break;
    }
    case finn::compat::AppSuggestionClass::Web:
        banner_title = QCoreApplication::translate("FinnOS", "Web version available");
        if (banner_text.isEmpty()) banner_text = QCoreApplication::translate("FinnOS", "The official web version runs in your browser.");
        action_label = QCoreApplication::translate("FinnOS", "Open website");
        action_kind = QStringLiteral("website");
        break;
    case finn::compat::AppSuggestionClass::Skip:
        banner_title = QCoreApplication::translate("FinnOS", "Not needed on Linux");
        if (banner_text.isEmpty()) banner_text = QCoreApplication::translate("FinnOS", "This Windows-only utility has no equivalent on Linux.");
        break;
    case finn::compat::AppSuggestionClass::None:
        break;
    }

    QVariantMap m;
    m.insert(QStringLiteral("open"), true);
    m.insert(QStringLiteral("path"), windows_installer_path_);
    m.insert(QStringLiteral("filename"), fi.fileName());
    m.insert(QStringLiteral("class"), cls);
    m.insert(QStringLiteral("target"), qstr(windows_suggestion_.target));
    m.insert(QStringLiteral("windowsName"), qstr(windows_suggestion_.windows_name));
    m.insert(QStringLiteral("replacementName"), replacement);
    m.insert(QStringLiteral("note"), banner_text);
    m.insert(QStringLiteral("source"), qstr(windows_suggestion_.source));
    m.insert(QStringLiteral("bannerTitle"), banner_title);
    m.insert(QStringLiteral("bannerText"), banner_text);
    m.insert(QStringLiteral("actionLabel"), action_label);
    m.insert(QStringLiteral("actionKind"), action_kind);
    m.insert(QStringLiteral("finnInstalled"), finn_installed);
    // The "Run Windows version anyway" button is only live when a Windows
    // runtime actually exists to run it; otherwise the dialog says so.
    const bool can_run_windows = finn::compat::executable_exists("finn-win") ||
                                 finn::compat::executable_exists("wine");
    m.insert(QStringLiteral("canRunWindows"), can_run_windows);
    m.insert(QStringLiteral("runWindowsNote"),
             can_run_windows ? QString()
                             : QCoreApplication::translate(
                                   "FinnOS", "Windows runtime not installed"));
    windows_installer_ = std::move(m);
    windows_installer_open_ = true;
    emit windowsInstallerChanged();
    return 1;
}

void StoreController::closeWindowsInstaller() {
    windows_installer_open_ = false;
    windows_installer_ = {};
    emit windowsInstallerChanged();
}

void StoreController::installWindowsSuggestion() {
    if (!windows_suggestion_.matched()) return;
    if (windows_suggestion_.cls == finn::compat::AppSuggestionClass::Finn) {
        openWindowsSuggestion();
        return;
    }
    if (windows_suggestion_.cls != finn::compat::AppSuggestionClass::Native &&
        windows_suggestion_.cls != finn::compat::AppSuggestionClass::Alternative) {
        return;
    }
    if (!finn::compat::executable_exists("flatpak")) {
        emit toastRequested(QCoreApplication::translate("FinnOS", "Flatpak is not installed on this system"),
                            QStringLiteral("error"));
        return;
    }
    const QString target = qstr(windows_suggestion_.target);
    const QString success = QCoreApplication::translate("FinnOS", "Installed %1")
                                .arg(qstr(windows_suggestion_.replacement_name));
    runProcessInstall(QStringLiteral("__windows_installer__"), QStringLiteral("flatpak"),
                      {QStringLiteral("install"), QStringLiteral("-y"), QStringLiteral("--user"),
                       QStringLiteral("--no-related"), QStringLiteral("flathub"), target},
                      success, [this]() { closeWindowsInstaller(); },
                      QCoreApplication::translate("FinnOS", "Installing"));
}

void StoreController::openWindowsSuggestion() {
    if (!windows_suggestion_.matched()) return;
    if (windows_suggestion_.cls == finn::compat::AppSuggestionClass::Web) {
        QDesktopServices::openUrl(QUrl(qstr(windows_suggestion_.target)));
        closeWindowsInstaller();
        return;
    }
    if (windows_suggestion_.cls != finn::compat::AppSuggestionClass::Finn) return;

    const QString target = qstr(windows_suggestion_.target);
    finn::SessionClient client;
    std::string err;
    if (client.connect(&err) && client.launch(target.toStdString(), &err)) {
        closeWindowsInstaller();
        return;
    }
    // A core app that is not shipped in this image still has a Store page.
    openAppDetail(target);
    if (selected_app_id_.isEmpty()) setActiveTab(QStringLiteral("native"));
    closeWindowsInstaller();
}

bool StoreController::runWindowsInstaller() {
    const QString path = windows_installer_path_;
    if (path.isEmpty()) return false;

    finn::SessionClient client;
    std::string err;
    if (client.connect(&err) && client.run_windows(path.toStdString(), {}, &err)) {
        closeWindowsInstaller();
        return true;
    }

    QString win_bin = QStandardPaths::findExecutable(QStringLiteral("finn-win"));
    if (win_bin.isEmpty()) win_bin = QStringLiteral("/usr/local/bin/finn-win");
    if (QProcess::startDetached(win_bin, {path})) {
        closeWindowsInstaller();
        return true;
    }
    const QString wine_bin = QStandardPaths::findExecutable(QStringLiteral("wine"));
    if (!wine_bin.isEmpty()) {
        const QStringList args = path.endsWith(QStringLiteral(".msi"), Qt::CaseInsensitive)
                                     ? QStringList{QStringLiteral("msiexec"), QStringLiteral("/i"), path}
                                     : QStringList{path};
        if (QProcess::startDetached(wine_bin, args)) {
            closeWindowsInstaller();
            return true;
        }
    }
    emit toastRequested(QCoreApplication::translate("FinnOS", "Windows runtime (finn-win / Wine) is not available"),
                        QStringLiteral("error"));
    return false;
}

void StoreController::confirmInstallLocalPackage() {
    if (!local_preview_.valid) return;
    const std::string p = local_preview_.path;
    const QString qp = qstr(p);
    const QString name = qstr(local_preview_.app_name);
    closeLocalPackage();

    if (finn::compat::is_finnapp_bundle(p)) {
        const auto res = finn::compat::install_finnapp(p);
        emit toastRequested(res.ok ? QStringLiteral("Installed %1").arg(name) : qstr(res.error),
                            res.ok ? QStringLiteral("success") : QStringLiteral("error"));
        if (res.ok) reload();
        return;
    }
    if (ends_with_ci(qp, ".appimage")) {
        std::string err;
        const std::string dst = finn::compat::integrate_appimage(p, {}, &err);
        emit toastRequested(dst.empty() ? qstr(err) : QStringLiteral("Integrated %1").arg(name),
                            dst.empty() ? QStringLiteral("error") : QStringLiteral("success"));
        if (!dst.empty()) reload();
        return;
    }
    if (local_preview_.ecosystem == StoreEcosystem::Flatpak) {
        const auto plan = finn::compat::build_flatpak_install_plan(p);
        if (!plan.ok) {
            emit toastRequested(qstr(plan.error), QStringLiteral("error"));
            return;
        }
        QStringList args;
        for (std::size_t i = 1; i < plan.argv.size(); ++i) args.append(qstr(plan.argv[i]));
        runProcessInstall(qp, qstr(plan.argv[0]), args, QStringLiteral("Installed %1").arg(name));
        return;
    }
    if (local_preview_.ecosystem == StoreEcosystem::Android) {
        const auto rt = finn::compat::probe_android_runtime();
        if (!rt.finn_android_installed) {
            emit toastRequested(qstr(rt.summary), QStringLiteral("warning"));
            return;
        }
        runProcessInstall(qp, qstr(rt.finn_android_bin), {QStringLiteral("install"), qp},
                          QStringLiteral("Installed %1").arg(name));
        return;
    }
    if (local_preview_.ecosystem == StoreEcosystem::Macos) {
        const auto plan = finn::compat::build_macos_install_plan(p);
        if (!plan.ok) {
            emit toastRequested(qstr(plan.error), QStringLiteral("error"));
            return;
        }
        QStringList args;
        for (std::size_t i = 1; i < plan.argv.size(); ++i) args.append(qstr(plan.argv[i]));
        runProcessInstall(qp, qstr(plan.argv[0]), args, QStringLiteral("Installed %1").arg(name));
        return;
    }
    if (local_preview_.ecosystem == StoreEcosystem::Ohos) {
        const auto plan = finn::compat::build_ohos_install_plan(p);
        if (!plan.ok) {
            emit toastRequested(qstr(plan.error), QStringLiteral("error"));
            return;
        }
        QStringList args;
        for (std::size_t i = 1; i < plan.argv.size(); ++i) args.append(qstr(plan.argv[i]));
        runProcessInstall(qp, qstr(plan.argv[0]), args, QStringLiteral("Installed %1").arg(name));
        return;
    }
    // No Windows branch: local .exe/.msi previews are invalid (see
    // inspectLocalPackage) and confirmInstallLocalPackage returns above on
    // !valid. Windows installers run directly via finn-win / Wine, never
    // through Store's local-package install.
}

}  // namespace finn::apps
