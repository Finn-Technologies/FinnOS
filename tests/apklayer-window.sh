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
export JAVA_TOOL_OPTIONS='-XX:TieredStopAtLevel=1 -XX:UseAVX=0'
FINN_APKLAYER_CACHE=/opt/cache finn-apklayer-setup
test -s "$HOME/.local/share/apklayer/setup-done"
python3 -u /opt/apps-test.py
