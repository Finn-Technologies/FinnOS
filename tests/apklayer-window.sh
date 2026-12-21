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
export FINN_APKLAYER_CACHE=/opt/cache
if ! finn-apklayer-setup; then
    tail -n 40 "$HOME"/.local/state/apklayer/default/convert.log 2>/dev/null || true
    echo RETRY_APKLAYER_SETUP
    if ! finn-apklayer-setup; then
        tail -n 80 "$HOME"/.local/state/apklayer/default/convert.log 2>/dev/null || true
        exit 1
    fi
fi
test -s "$HOME/.local/share/apklayer/setup-done"
python3 -u /opt/apps-test.py
