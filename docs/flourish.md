# Flourish

Flourish uses Qt WebEngine Quick and FinnUI. The first tab opens the requested address directly. With no address it opens DuckDuckGo. A loading label appears early in navigation while the page has no title. A screenshot delay is a timer and does not guarantee that a network page has finished loading.

## Navigation

- Ctrl+L focuses the address field. Enter a URL or a search query.
- Ctrl+T opens the command bar. Ctrl+W closes the active tab.
- Ctrl+S toggles the sidebar. Ctrl+F opens Find and Ctrl+J opens Downloads.

## Software rendering

With `QT_QUICK_BACKEND=software`, Flourish defaults to software compositing and video decoding. Explicit `QTWEBENGINE_CHROMIUM_FLAGS` override these defaults. A VM without video acceleration can still log a failed VA-API probe during startup. Check playback separately.

Run `python3 -m unittest tests.test_flourish` from the repository root. The rendering test needs an installed browser and ffmpeg and runs as an ordinary user.

## Building with FinnSDK

Flourish builds both standalone via `finn-sdk` and inside the FinnOS CMake tree when `qt6-webengine` (`Qt6::WebEngineQuick`) is installed:

```sh
finn-sdk build apps/flourish
finn-sdk run apps/flourish
```

Or with `make` inside `apps/flourish/`:

```sh
make -C apps/flourish
make -C apps/flourish register
```
