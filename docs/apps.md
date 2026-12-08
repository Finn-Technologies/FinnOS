# Writing Apps for FinnOS

FinnOS supports two first-party native Qt 6 / C++20 app paths via `FinnSDK`, plus seamless integration for Linux, Windows, macOS, OpenHarmony, and Android packages.

## Quickstart with `finn-sdk`

```sh
finn-sdk new hello --name "Hello Finn"
finn-sdk validate hello/finn-app.json
finn-sdk build hello
finn-sdk run hello
finn-sdk register hello
```

See [docs/sdk/getting-started.md](sdk/getting-started.md) and [sdk/template](../sdk/template).

## Option 1: Qt Quick / QML (`FinnSDK::FinnUIQml`, recommended)

Everyday FinnOS apps (Settings, Finn Files, Finn Terminal, Finn Notes, Finn Store, Finn Viewer, Finn Monitor, Finn Calculator, Finn Archive, Finn Capture, Flourish) use `FinnSDK::FinnUIQml` (`import FinnUI 1.0`) with C++20 `QObject` / `QAbstractListModel` controllers:

```cmake
cmake_minimum_required(VERSION 3.22)
project(hello-finn LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 20)

find_package(FinnSDK REQUIRED)

add_executable(hello-finn main.cpp)
target_link_libraries(hello-finn PRIVATE FinnSDK::FinnUIQml)
```

In QML, `FinnApplicationWindow` adapts automatically across `Desktop`, `Tablet`, `Mobile`, and `TV` (`AdaptiveFormFactor` in `src/ui/finn/form_factor.hpp`) and exposes all 19 AOT-compiled `FinnUI 1.0` controls (`FinnButton`, `FinnCard`, `FinnGlassPanel`, `FinnNavItem`, `FinnSettingRow`, `FinnSearchField`, `FinnSlider`, `FinnToggle`, `FinnStatCard`, `FinnHeroCard`, `FinnBadge`, `FinnEmptyState`, `FinnToast`, etc.) plus `FinnTheme` and `image://finn-icon/<name>`.

## Option 2: C++20 Widgets (`FinnSDK::FinnUI`)

Pure C++20 widget apps (such as `finn-oobe`, `recovery-mode`, and `finn-wallpaper`) link `FinnSDK::FinnUI` and include `<FinnSDK/FinnSDK.hpp>`:

```cpp
#include <FinnSDK/FinnSDK.hpp>

int main(int argc, char** argv) {
    finn::ui::FinnApplication app(argc, argv, QStringLiteral("hello"),
                                  QStringLiteral("Hello"));
    finn::ui::FinnWindow win(QStringLiteral("Hello, FinnOS"),
                             QStringLiteral("app-grid"));
    win.setContentWidget(new finn::ui::FinnEmptyState(
        QStringLiteral("info"),
        QStringLiteral("Hello, FinnOS"),
        QStringLiteral("Built with FinnSDK (Qt 6 + C++20).")));
    win.show();
    return app.exec();
}
```

## Store

### Finding apps

Discover leads with an editorial hero, browsable category tiles and horizontal shelves (Popular Now, Essentials, Create & Code). Categories are canonical (`providers/store_categories.hpp`): every provider string — Flathub's Freedesktop categories, curated storefront words, registry categories — folds into one taxonomy (Productivity, Developer, Graphics, Audio & Video, Games, Internet, Utilities, System, Education, Science), so tiles, chips, counts and detail pages agree. Counts describe the catalogue currently loaded, never Flathub-wide totals.

The Apps grid is virtualised (`GridView`, reused delegates, display-sized icon decode) and pages itself: scrolling to the end loads the next Flathub page, with a **Load More Apps** fallback. Browse and search responses are kept in a session cache and served stale-while-revalidate — revisiting a collection or search is instant, the previous results stay on screen while the next page loads (with skeleton cards only when nothing is shown yet), and a superseded request is aborted so a slow earlier query can never overwrite newer results. Clearing a search restores the browse catalogue exactly as it was. Search is ranked locally first (every word must match; name matches outrank summary mentions — `providers/store_search.hpp`) and refined by the online Flathub query behind it; results can be sorted by relevance or name.

### No ratings or reviews shown

Store shows no star ratings or review counts anywhere: no provider in the current catalogue reports them (Flathub's API reports none), and the curated catalogue carries no ratings either — the previously fabricated curated numbers were removed. The detail page therefore has no Ratings & Reviews section; screenshots are a scrollable carousel (press one to view it full size), followed by About and Information.

### Downloads & installation feedback

Downloads go through one fast path (`downloadFileFast`): parallel `aria2c` (16 connections, 1 MiB splits, no pre-allocation, `--continue` resume, retries) when present, otherwise a streamed `QNetworkAccessManager` transfer that writes chunks to disk as they arrive (never buffers the whole file in RAM), resumes partial files with an HTTP `Range` request, and reports interval-smoothed speed and ETA. Catalog and icon traffic uses a 64 MiB on-disk HTTP cache. Flatpak installs skip locale/separate related refs (`--no-related`; required runtime/app refs and OSTree deltas still apply) and verify the Flathub remote once per session instead of spawning `flatpak remotes` on every install.

Store shows **Preparing** while setting up the Flatpak remote and **Installing** while the installer runs. Progress fills directly inside the action pill (**Get** / **Update**) with a percentage when the installer reports one, and every active task also appears in the floating **Downloads** panel with its measured speed, ETA and a working **Cancel** (cancelling stops the transfer/installer process; partial downloads resume on retry). If the installer fails, its message stays on the app detail page and **Retry** starts the installation again. Each Downloads row keeps its controls while progress, speed and time remaining change. The Updates tab lists only apps with an update available.

## App catalogue & registration

- **First-party apps** live in `apps/<id>/`, are declared in `assets/apps.registry` (`/usr/share/finn/apps.registry`), and are listed in `/var/lib/finn/installed`.
- **Third-party `FinnSDK` apps** register in `~/.local/share/finn/apps/` (directly via `finn-sdk register` or by installing a signed `.finnapp` bundle via `Finn Store` or `src/compat/finnapp_installer`).
- **Foreign ecosystems** are discovered automatically by `finn-session` from Freedesktop `.desktop` files, Flatpak exports, verified AppImages, Wine prefixes/`windows.conf`, `~/.local/share/finn/macos/Applications`, `~/.local/share/finn/ohos/`, and `~/.local/share/finn/android/`.
- **The Start Menu and Spotlight update live.** `finn-shell` watches every catalogue, `.desktop`, Flatpak, AppImage, Wine, Android, OpenHarmony, and macOS location and reloads the in-process `AppCatalogModel` after a 200 ms debounce; the `catalogVersion` property makes the Home Menu and Spotlight bindings re-evaluate in the same frame. Installing an app makes it appear without a shell restart, a language change, or a re-login. Watch paths whose directory does not exist yet (for example `~/.local/share/flatpak/exports`, `~/Applications`, or a Wine prefix that is created on first install) are attached to their nearest existing ancestor, so the first install into a fresh location is also noticed.

In Store, the **Back** button with a left chevron returns from an app detail page to the current catalogue view.

See [docs/sdk/api-overview.md](sdk/api-overview.md) and [docs/sdk/publishing.md](sdk/publishing.md) for full API and packaging details.

### Wi-Fi connection feedback

Settings, setup and recovery show association results on the network page. Secured networks prompt for a passphrase. Discovery and association run asynchronously with 15-second and 30-second watchdogs. Setup and recovery also offer offline installation.

### Viewer

Open a PDF from Files to read it in Viewer. If Viewer has been removed, Files
uses the installed browser fallback. Scroll through the pages, select a
thumbnail or enter a page number. Fit the page or its width, search with Ctrl+F,
copy selected text with Ctrl+C, and toggle fullscreen with F11. The document
details show its file size, page count and any title or author in the PDF.
Viewer prompts before loading a PDF of 128 MiB or larger. A protected file asks for its document password. Image folders keep
their gallery, zoom and rotation controls.

![Viewer reading a PDF in light appearance](images/viewer-pdf-light.png)

![Viewer reading the same PDF in dark appearance](images/viewer-pdf-dark.png)
