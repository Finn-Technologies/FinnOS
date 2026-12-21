#!/usr/bin/env bash
set -euo pipefail
export XDG_RUNTIME_DIR=/tmp/finn-runtime WAYLAND_DISPLAY=/run/finn/wayland-0
export PATH=/usr/local/bin:/usr/bin LIBGL_ALWAYS_SOFTWARE=1
export QT_QUICK_BACKEND=software
export FINN_DISABLE_XWAYLAND=1
QT_QPA_PLATFORM=offscreen finn-comp --socket "$WAYLAND_DISPLAY" &
comp=$!
trap 'kill "$comp" 2>/dev/null || true' EXIT
for i in {1..60}; do [[ -S $WAYLAND_DISPLAY ]] && break; sleep 1; done
test -S "$WAYLAND_DISPLAY"
export QT_QPA_PLATFORM=wayland
finn-session &
export JAVA_TOOL_OPTIONS='-Xint -XX:+UseSerialGC -XX:ActiveProcessorCount=2 -XX:UseAVX=0'
trap 'tail -n 12 "$HOME"/.local/state/apklayer/default/*.log 2>/dev/null || true; kill "$comp" 2>/dev/null || true' EXIT
FINN_APKLAYER_CACHE=/opt/cache finn-apklayer-setup
test -s "$HOME/.local/share/apklayer/setup-done"
apklayer install /tmp/finn-smoke.apk || { tail -60 "$HOME/.local/state/apklayer/default/convert.log"; exit 1; }
finn-open android:org.finnos.windowsmoke
for i in {1..600}; do
    if awk -F '\t' '$2 ~ /^(apklayer-)?org[.]finnos[.]windowsmoke$/ && $6 > 0 && $7 > 0 {print; found=1} END {exit !found}' /run/finn/state/windows.tsv; then
        sleep 5
        /opt/apklayer-capture packaged-apk-window
        finn-store --tab installed --search 'FinnOS Window Smoke' &
        for _ in {1..80}; do
            if awk -F '	' '$2 ~ /^(finn-)?store$/ && $6 > 0 && $7 > 0 {found=1} END {exit !found}' /run/finn/state/windows.tsv; then
                sleep 5
                /opt/apklayer-capture store-installed-library
                exit 0
            fi
            sleep 1
        done
        tail -n 25 /run/finn/state/windows.tsv
        exit 1
    fi
    sleep 1
done
apklayer logs org.finnos.windowsmoke || true
exit 1
