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

## Store installation feedback

Store shows **Preparing** while setting up the Flatpak remote and **Installing** while the installer runs. Progress fills directly inside the action pill (**Get** / **Update**) with a percentage when the installer reports one. While an app's detail page is open during an install, the metrics strip also displays measured **Download Speed** and **ETA** whenever reported by the transfer backend. If the installer fails, its message stays on the app detail page and **Retry** starts the installation again.

## App catalogue & registration

- **First-party apps** live in `apps/<id>/`, are declared in `assets/apps.registry` (`/usr/share/finn/apps.registry`), and are listed in `/var/lib/finn/installed`.
- **Third-party `FinnSDK` apps** register in `~/.local/share/finn/apps/` (directly via `finn-sdk register` or by installing a signed `.finnapp` bundle via `Finn Store` or `src/compat/finnapp_installer`).
- **Foreign ecosystems** are discovered automatically by `finn-session` from Freedesktop `.desktop` files, Flatpak exports, verified AppImages, Wine prefixes/`windows.conf`, `~/.local/share/finn/macos/Applications`, `~/.local/share/finn/ohos/`, and `~/.local/share/finn/android/`.
- **The Start Menu and Spotlight update live.** `finn-shell` watches every catalogue, `.desktop`, Flatpak, AppImage, Wine, Android, OpenHarmony, and macOS location and reloads the in-process `AppCatalogModel` after a 200 ms debounce; the `catalogVersion` property makes the Home Menu and Spotlight bindings re-evaluate in the same frame. Installing an app makes it appear without a shell restart, a language change, or a re-login. Watch paths whose directory does not exist yet (for example `~/.local/share/flatpak/exports`, `~/Applications`, or a Wine prefix that is created on first install) are attached to their nearest existing ancestor, so the first install into a fresh location is also noticed.

In Store, the **Back** button with a left chevron returns from an app detail page to the current catalogue view.

See [docs/sdk/api-overview.md](sdk/api-overview.md) and [docs/sdk/publishing.md](sdk/publishing.md) for full API and packaging details.
