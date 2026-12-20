// C++20 Qt6 StoreController for the rewritten macOS App Store-inspired Finn Store.
// Integrates clearly separated Native FinnOS, Linux (Flatpak / Flathub API v2),
// Android (Aurora Play FDFE Protobuf -> finn-android), and Windows (winget-pkgs
// -> finn-win) catalogs, live async downloads/installs/updates, and --install
// local package sideloading.

#ifndef FINN_APPS_STORE_CONTROLLER_HPP
#define FINN_APPS_STORE_CONTROLLER_HPP

#include "compat/app_suggest.hpp"
#include "providers/aurora_play_provider.hpp"
#include "providers/store_types.hpp"

#include <QAbstractListModel>
#include <QHash>
#include <QNetworkAccessManager>
#include <QObject>
#include <QProcess>
#include <QSet>
#include <QString>
#include <QStringList>
#include <QTimer>
#include <QVariantList>
#include <QVariantMap>

#include <memory>
#include <vector>

namespace finn::apps {

class StoreController : public QAbstractListModel {
    Q_OBJECT

    Q_PROPERTY(QString activeTab READ activeTab WRITE setActiveTab NOTIFY filterChanged)
    Q_PROPERTY(QString searchQuery READ searchQuery WRITE setSearchQuery NOTIFY filterChanged)
    Q_PROPERTY(int totalCount READ totalCount NOTIFY catalogChanged)
    Q_PROPERTY(int installedCount READ installedCount NOTIFY catalogChanged)
    Q_PROPERTY(int updatesCount READ updatesCount NOTIFY catalogChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(QString busyMessage READ busyMessage NOTIFY busyChanged)
    Q_PROPERTY(QVariantMap runtimeStatus READ runtimeStatus NOTIFY runtimeChanged)
    Q_PROPERTY(QVariantList heroItems READ heroItems NOTIFY catalogChanged)
    Q_PROPERTY(QVariantList discoverShelves READ discoverShelves NOTIFY catalogChanged)
    Q_PROPERTY(QVariantMap taskStates READ taskStates NOTIFY taskStatesChanged)
    Q_PROPERTY(QVariantMap selectedApp READ selectedApp NOTIFY selectedAppChanged)
    Q_PROPERTY(bool detailOpen READ detailOpen NOTIFY selectedAppChanged)
    Q_PROPERTY(QVariantMap localPackage READ localPackage NOTIFY localPackageChanged)
    Q_PROPERTY(bool localPackageOpen READ localPackageOpen NOTIFY localPackageChanged)
    Q_PROPERTY(QVariantMap windowsInstaller READ windowsInstaller NOTIFY windowsInstallerChanged)
    Q_PROPERTY(bool windowsInstallerOpen READ windowsInstallerOpen NOTIFY windowsInstallerChanged)
    Q_PROPERTY(QString flathubCollection READ flathubCollection WRITE setFlathubCollection NOTIFY flathubBrowseChanged)
    Q_PROPERTY(bool flathubHasMore READ flathubHasMore NOTIFY flathubBrowseChanged)
    Q_PROPERTY(int flathubTotalHits READ flathubTotalHits NOTIFY flathubBrowseChanged)
    Q_PROPERTY(QString androidCollection READ androidCollection WRITE setAndroidCollection NOTIFY flathubBrowseChanged)
    Q_PROPERTY(QString wingetCollection READ wingetCollection WRITE setWingetCollection NOTIFY flathubBrowseChanged)
    Q_PROPERTY(QVariantList categories READ categories NOTIFY categoriesChanged)
    Q_PROPERTY(QString selectedCategory READ selectedCategory WRITE setSelectedCategory NOTIFY categoriesChanged)
    Q_PROPERTY(QString sortMode READ sortMode WRITE setSortMode NOTIFY filterChanged)
    Q_PROPERTY(QString loadingKind READ loadingKind NOTIFY busyChanged)
    Q_PROPERTY(bool hasMoreResults READ hasMoreResults NOTIFY flathubBrowseChanged)
    Q_PROPERTY(int searchTotalHits READ searchTotalHits NOTIFY flathubBrowseChanged)
    // Which downloads exist, apart from how far each one has got.
    Q_PROPERTY(QStringList activeDownloadIds READ activeDownloadIds NOTIFY activeDownloadsChanged)

public:
    enum Roles {
        IdRole = Qt::UserRole + 1,
        NameRole,
        SubtitleRole,
        DescriptionRole,
        DeveloperRole,
        VersionRole,
        CategoryRole,
        EcosystemIdRole,
        EcosystemLabelRole,
        IconRole,
        RatingRole,
        SizeLabelRole,
        VerifiedRole,
        VerifiedSourceRole,
        InstalledRole,
        UpdateAvailableRole,
        EditorialTagRole,
        AccentHexRole,
        InstallRefRole,
        ReviewCountRole,
        CanonicalCategoryRole,
        ProgressRole,
        TaskStateRole,
    };

    explicit StoreController(QObject* parent = nullptr);

    int rowCount(const QModelIndex& parent = QModelIndex()) const override;
    QVariant data(const QModelIndex& index, int role) const override;
    QHash<int, QByteArray> roleNames() const override;

    QString activeTab() const { return active_tab_; }
    void setActiveTab(const QString& tab);

    QString searchQuery() const { return search_query_; }
    void setSearchQuery(const QString& q);

    int totalCount() const { return static_cast<int>(filtered_.size()); }
    int installedCount() const { return installed_count_; }
    int updatesCount() const { return updates_count_; }
    bool busy() const { return busy_; }
    QString busyMessage() const { return busy_message_; }
    QVariantMap runtimeStatus() const { return runtime_status_; }
    QVariantList heroItems() const { return hero_items_; }
    QVariantList discoverShelves() const { return discover_shelves_; }
    QVariantMap selectedApp() const { return selected_app_; }
    bool detailOpen() const { return !selected_app_id_.isEmpty(); }
    QVariantMap localPackage() const { return local_package_; }
    bool localPackageOpen() const { return local_package_open_; }
    QVariantMap windowsInstaller() const { return windows_installer_; }
    bool windowsInstallerOpen() const { return windows_installer_open_; }
    QString flathubCollection() const { return flathub_collection_; }
    void setFlathubCollection(const QString& col);
    bool flathubHasMore() const { return flathub_page_ < flathub_total_pages_; }
    int flathubTotalHits() const { return flathub_total_hits_; }
    QString androidCollection() const { return android_collection_; }
    void setAndroidCollection(const QString& col);
    QString wingetCollection() const { return winget_collection_; }
    void setWingetCollection(const QString& col);
    QVariantList categories() const { return categories_; }
    QString selectedCategory() const { return selected_category_; }
    void setSelectedCategory(const QString& id);
    QString sortMode() const { return sort_mode_; }
    void setSortMode(const QString& mode);
    QString loadingKind() const { return loading_kind_; }
    bool hasMoreResults() const;
    int searchTotalHits() const { return search_total_hits_; }
    QStringList activeDownloadIds() const;

    void refreshLanguage();
    Q_INVOKABLE void reload();
    Q_INVOKABLE void loadMoreFlathub();
    Q_INVOKABLE void searchOnline(const QString& query);
    Q_INVOKABLE void openAppDetail(const QString& appId);
    Q_INVOKABLE void closeAppDetail();
    Q_INVOKABLE void installApp(const QString& appId);
    Q_INVOKABLE void launchApp(const QString& appId);
    Q_INVOKABLE void uninstallApp(const QString& appId);
    Q_INVOKABLE void checkForUpdates();
    Q_INVOKABLE void updateAll();
    Q_INVOKABLE void browseLocalPackage();
    Q_INVOKABLE int showWindowsInstaller(const QString& path);
    Q_INVOKABLE void closeWindowsInstaller();
    Q_INVOKABLE void installWindowsSuggestion();
    Q_INVOKABLE void openWindowsSuggestion();
    Q_INVOKABLE bool runWindowsInstaller();
    Q_INVOKABLE void inspectLocalPackage(const QString& path);
    Q_INVOKABLE void closeLocalPackage();
    Q_INVOKABLE void confirmInstallLocalPackage();
    Q_INVOKABLE void loadMore();
    Q_INVOKABLE void cancelTask(const QString& appId);

    QVariantMap taskStates() const;

signals:
    void filterChanged();
    void catalogChanged();
    void busyChanged();
    void taskStatesChanged();
    void activeDownloadsChanged();
    void runtimeChanged();
    void selectedAppChanged();
    void localPackageChanged();
    void windowsInstallerChanged();
    void flathubBrowseChanged();
    void categoriesChanged();
    void toastRequested(const QString& message, const QString& severity);

private:
    struct ActiveTask {
        double progress = -1.0;  // <0 means no measured percentage
        QString state;           // Empty when there is no active operation.
        QString speed;           // Live download speed (e.g. "12.4 MB/s"), empty when unavailable.
        QString eta;             // Live estimated time remaining (e.g. "14s"), empty when unavailable.
    };

    void probeRuntimes();
    void rebuildCatalog();
    void rebuildFiltered();
    void rebuildDiscoverShelves();
    void refreshSelectedDetail();
    QVariantMap itemToMap(const finn::store::StoreAppItem& item, bool includeSimilar = false) const;
    const finn::store::StoreAppItem* findItem(const QString& id) const;

    void setTaskState(const QString& appId, double progress, const QString& state,
                      const QString& speed = {}, const QString& eta = {});
    void clearTaskState(const QString& appId);
    void failTask(const QString& appId, const QString& message);
    void notifyTaskChanged(const QString& appId);
    void downloadFileFast(const QString& appId, const QString& url, const QString& destPath,
                          double progressStart, double progressSpan,
                          std::function<void(bool ok, const QString& err)> onDone,
                          const QHash<QString, QString>& headers = {});
    void runProcessInstall(const QString& appId, const QString& program,
                           const QStringList& args, const QString& successMsg,
                           std::function<void()> onSuccess = nullptr,
                           const QString& phase = QStringLiteral("Installing"));

    void setBusy(bool busy, const QString& message = {}, const QString& kind = {});
    void rebuildCategories();
    QVariantList reviewsForItem(const finn::store::StoreAppItem& item) const;
    bool taskCancelled(const QString& appId) const;

    // Live network providers
    void fetchFlathubCollection(const QString& collection, int page, bool append);
    void queryFlathub(const QString& query, int page = 1, bool append = false);
    void fetchFlathubDetails(const QString& appId, const QString& flatpakId);
    void fetchAndroidCollection(const QString& collection);
    void queryAndroidFDroid(const QString& query);
    void ensureAuroraAuth(std::function<void(bool)> callback);
    void queryAuroraPlay(const QString& query);
    void installFDroidAndroidApp(const finn::store::StoreAppItem& item);
    void installAuroraAndroidApp(const finn::store::StoreAppItem& item);
    void fetchWingetCollection(const QString& collection);
    void queryWinget(const QString& query);
    void installWingetApp(const finn::store::StoreAppItem& item);
    void installNativeDownload(const finn::store::StoreAppItem& item);
    void fetchWingetYamlForVersion(const QString& appId, const QString& wgid,
                                   const QString& name, const QString& relDir,
                                   const QString& version, const QString& runner,
                                   bool allowGithubFallback = true);
    void downloadAndRunWingetManifest(const QString& appId, const QString& wgid,
                                      const QString& name, const QByteArray& yamlBytes,
                                      const QString& runner);

    QNetworkAccessManager* nam_ = nullptr;
    QString active_tab_ = QStringLiteral("discover");
    QString search_query_;
    bool busy_ = false;
    QString busy_message_;

    QVariantMap runtime_status_;
    finn::store::AuroraAuthSession aurora_session_;
    bool aurora_auth_in_flight_ = false;
    std::vector<std::function<void(bool)>> aurora_waiters_;

    std::vector<finn::store::StoreAppItem> curated_;
    std::vector<finn::store::StoreAppItem> remote_flathub_;
    std::vector<finn::store::StoreAppItem> remote_android_;
    std::vector<finn::store::StoreAppItem> remote_winget_;
    std::vector<finn::store::StoreAppItem> all_items_;
    std::vector<finn::store::StoreAppItem> filtered_;
    QHash<QString, ActiveTask> tasks_;
    QHash<QString, QString> task_errors_;
    QStringList updatable_flatpaks_;

    int installed_count_ = 0;
    int updates_count_ = 0;
    QVariantList hero_items_;
    QVariantList discover_shelves_;

    QString selected_app_id_;
    QVariantMap selected_app_;

    finn::store::LocalPackagePreview local_preview_;
    QVariantMap local_package_;
    bool local_package_open_ = false;

    finn::compat::AppSuggestion windows_suggestion_;
    QString windows_installer_path_;
    QVariantMap windows_installer_;
    bool windows_installer_open_ = false;

    QString flathub_collection_ = QStringLiteral("popular");
    int flathub_page_ = 0;
    int flathub_total_pages_ = 1;
    int flathub_total_hits_ = 0;
    QString android_collection_ = QStringLiteral("popular");
    QString winget_collection_ = QStringLiteral("popular");
    QTimer* search_debounce_ = nullptr;

    // Redesign state: canonical categories, sorting, paged+cancelled
    // network loads with in-session caches (stale results stay on
    // screen while the next page/collection loads).
    QVariantList categories_;
    QString selected_category_ = QStringLiteral("all");
    QString sort_mode_ = QStringLiteral("relevance");
    QString loading_kind_;
    int search_page_ = 1;
    int search_total_pages_ = 1;
    int search_total_hits_ = 0;
    std::vector<finn::store::StoreAppItem> remote_search_;
    int browse_generation_ = 0;
    int search_generation_ = 0;
    QNetworkReply* browse_reply_ = nullptr;
    QNetworkReply* search_reply_ = nullptr;
    QHash<QString, std::vector<finn::store::StoreAppItem>> browse_cache_;
    QHash<QString, std::vector<finn::store::StoreAppItem>> search_cache_;
    bool flathub_remote_ready_ = false;

    // Live install/download processes so a task can be cancelled, plus
    // the ids the user cancelled (their finish handlers must not turn
    // a deliberate cancel into an error toast / reload).
    QHash<QString, QProcess*> active_processes_;
    QHash<QString, QNetworkReply*> active_download_replies_;
    QSet<QString> cancelled_tasks_;
    QHash<QString, qint64> last_task_emit_ms_;

};

}  // namespace finn::apps

#endif  // FINN_APPS_STORE_CONTROLLER_HPP
