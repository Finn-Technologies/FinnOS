#!/usr/bin/env bash
# Keep clipboard transfers inside a dedicated headless seat.
set -euo pipefail
bin=$(realpath "${1:?path to calculator binary}")
dest=${2:?capture directory}
mkdir -p "$dest"
for tool in sway swaymsg wtype wl-paste grim timeout; do command -v "$tool" >/dev/null; done
runtime=$(mktemp -d)
export XDG_RUNTIME_DIR="$runtime" HOME="$runtime" WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
unset SWAYSOCK WAYLAND_DISPLAY DISPLAY
cleanup() {
    if [[ -n ${client:-} ]]; then kill "$client" 2>/dev/null || true; fi
    if [[ -n ${server:-} ]]; then kill "$server" 2>/dev/null || true; fi
    if [[ -n ${keyboard:-} ]]; then kill "$keyboard" 2>/dev/null || true; fi
    wait || true
    rm -rf "$runtime"
}
trap cleanup EXIT
printf '%s\n' 'xwayland disable' 'output * resolution 1280x832' 'default_border none' 'for_window [title="^Calculator$"] floating enable, move position center' > "$runtime/config"
sway -c "$runtime/config" >"$dest/sway.log" 2>&1 &
server=$!
for _ in {1..100}; do
    wayland=("$runtime"/wayland-*)
    ipc=("$runtime"/sway-ipc*.sock)
    if [[ -S ${wayland[0]} && -S ${ipc[0]} ]]; then break; fi
    sleep .1
done
[[ -S ${wayland[0]} && -S ${ipc[0]} ]]
export WAYLAND_DISPLAY="${wayland[0]}" SWAYSOCK="${ipc[0]}"
"$bin" >"$dest/client.log" 2>&1 &
client=$!
wait_for_width() {
    for _ in {1..100}; do
        if swaymsg -rt get_tree | python3 -c '
import json,sys
def matches(n):
    if n.get("pid") == int(sys.argv[1]) and n.get("focused") and n["rect"]["width"] == int(sys.argv[2]):
        return True
    return any(matches(c) for c in n["nodes"] + n["floating_nodes"])
sys.exit(not matches(json.load(sys.stdin)))' "$client" "$1"; then return; fi
        sleep .1
    done
    echo "Missing focused calculator of width $1" >&2
    exit 1
}
expect_copy() {
    wtype -M ctrl -k c -m ctrl -s 250
    for _ in {1..30}; do
        if [[ $(timeout 1 wl-paste -n) == "$1" ]]; then return; fi
        sleep .1
    done
    echo "Clipboard did not receive $1" >&2
    exit 1
}
wait_for_width 380
# Keep a keyboard on the headless seat between input batches.
wtype -s 60000 &
keyboard=$!
sleep .4
wtype '2+3*4' -k Return
expect_copy 14
wtype -M ctrl -k s -m ctrl
wait_for_width 560
wtype 'pow(3,4)' -k Return
expect_copy 81
wtype -M ctrl -k h -m ctrl
sleep .5
grim "$dest/scientific.png"
wtype -M ctrl -k s -m ctrl
wait_for_width 380
wtype '1/0' -k Return
expect_copy 'Cannot divide by zero'
grim "$dest/error.png"
wtype '9-2' -k Return
expect_copy 7
wtype -k Return
expect_copy 5
wtype -k Escape '12345' -k Left -M shift -k Left -k Left -m shift
expect_copy 34
grim "$dest/selection.png"
wtype '9' -k Return
expect_copy 1295
wtype -M ctrl -k a -m ctrl -M ctrl -k x -m ctrl
expect_copy 0
echo 'Verified keyboard selection, replacement and cut'
echo 'Verified arithmetic, copy, scientific resize, recovery after error and repeated equals'
