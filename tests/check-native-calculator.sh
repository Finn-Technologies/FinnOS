#!/usr/bin/env bash
# Keep clipboard transfers inside a dedicated headless seat.
set -euo pipefail
bin=$(realpath "${1:?path to calculator binary}")
dest=${2:?capture directory}
settings=${3:-}
if [[ -n $settings ]]; then settings=$(realpath "$settings"); fi
fixtures="$(dirname "$0")/check-native-wayland.py"
if [[ -n $settings && ! -r $fixtures ]]; then
    echo "Missing Settings fixtures at $fixtures" >&2
    exit 1
fi
mkdir -p "$dest"
for tool in sway swaymsg wtype wl-paste grim timeout; do command -v "$tool" >/dev/null; done
runtime=$(mktemp -d)
primary_owner=
peer_field=
export XDG_RUNTIME_DIR="$runtime" HOME="$runtime" WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
export XDG_CONFIG_HOME="$runtime/.config" XDG_CACHE_HOME="$runtime/.cache"
unset SWAYSOCK WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY
cleanup() {
    if [[ -n ${client:-} ]]; then kill "$client" 2>/dev/null || true; fi
    if [[ -n $peer_field ]]; then kill "$peer_field" 2>/dev/null || true; fi
    if [[ -n ${primary_owner:-} ]]; then kill "$primary_owner" 2>/dev/null || true; fi
    if [[ -n ${pointer:-} ]]; then kill "$pointer" 2>/dev/null || true; fi
    if [[ -n ${server:-} ]]; then kill "$server" 2>/dev/null || true; fi
    if [[ -n ${keyboard:-} ]]; then kill "$keyboard" 2>/dev/null || true; fi
    wait || true
    rm -rf "$runtime"
}
trap cleanup EXIT
printf '%s\n' 'xwayland disable' 'output * resolution 1280x832' 'default_border none' 'for_window [app_id="^finn-(calculator|settings)-native$"] floating enable, move position center' > "$runtime/config"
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
# Sway without input devices otherwise advertises a keyboard-only seat,
# even when it accepts requests for pointer events through swaymsg.
"${CC:-cc}" -std=c11 -Wall -Wextra -Werror "$(dirname "$0")/clipboard-reader.c" -o "$runtime/seat"
coproc POINTER { exec "$runtime/seat" --headless-pointer; }
pointer=$POINTER_PID
read -r -t 10 -u "${POINTER[0]}" ready
[[ $ready == READY ]]
input_step() {
    local status
    echo "ime $1" >&"${POINTER[1]}"
    read -r -t 5 -u "${POINTER[0]}" status
    [[ $status == "$2" ]] || { echo "Input method $1 returned $status" >&2; exit 1; }
}
wait_for_input_method() {
    local status
    # A focus change reaches the seat after the next Settings paint.
    # Query readiness without sending any previews or commits twice.
    for _ in {1..100}; do
        echo 'ime status' >&"${POINTER[1]}"
        read -r -t 5 -u "${POINTER[0]}" status
        if [[ $status == "$1" ]]; then return 0; fi
        [[ $status == ACTIVE || $status == INACTIVE ]] || break
        sleep .05
    done
    echo "Input method stayed $status, expected $1" >&2
    exit 1
}
if [[ ${FINN_TEST_IME:-0} == 1 ]]; then
    [[ -n $settings ]] || { echo 'Input test needs Settings' >&2; exit 1; }
    # Bind before any client enables its first text input on this seat.
    input_step status INACTIVE
fi
if [[ ${FINN_TEST_OUTPUT:-0} == 1 && -z $settings ]]; then
    echo 'Output test needs the integrated Settings binary' >&2
    exit 1
fi
if [[ ${FINN_TEST_PRIMARY:-0} == 1 ]]; then
    [[ -n $settings ]] || { echo 'Primary selection test needs Settings' >&2; exit 1; }
    command -v wl-copy >/dev/null
fi
if [[ ${FINN_TEST_GTK3:-0} == 1 ]]; then
    [[ -n $settings ]] || { echo 'GTK 3 clipboard test needs Settings' >&2; exit 1; }
    "${FINN_GTK3_PYTHON:-python3}" -B -c 'import gi; gi.require_version("Gtk", "3.0")'
fi
if [[ ${FINN_TEST_GTK4:-0} == 1 ]]; then
    [[ -n $settings ]] || { echo 'GTK 4 clipboard test needs Settings' >&2; exit 1; }
    "${FINN_GTK4_PYTHON:-python3}" -B -c 'import gi; gi.require_version("Gtk", "4.0")'
fi
if [[ ${FINN_TEST_QT:-0} == 1 ]]; then
    [[ -n $settings ]] || { echo 'Qt clipboard test needs Settings' >&2; exit 1; }
    command -v "${CXX:-c++}" >/dev/null || { echo 'Qt clipboard test needs a C++20 compiler' >&2; exit 1; }
    pkg-config --print-errors --exists Qt6Widgets
fi
# Read the whole list before matching. An early grep exit can break
# the producer's pipe under pipefail. Reject requests for integrated
# features before starting any unrelated Calculator or paging checks.
pages=
if [[ -n $settings ]]; then
    pages=$("$settings" --list-native-pages)
fi
if [[ ${FINN_TEST_NOTO:-0} == 1 || ${FINN_TEST_IME:-0} == 1 ||
      ${FINN_TEST_PRIMARY:-0} == 1 || ${FINN_TEST_OUTPUT:-0} == 1 ||
      ${FINN_TEST_GTK3:-0} == 1 || ${FINN_TEST_GTK4:-0} == 1 ||
      ${FINN_TEST_QT:-0} == 1 ]] && ! grep -qx mouse <<<"$pages"; then
    echo 'The requested Settings checks require the integrated Settings review build' >&2
    exit 1
fi
# Advertise a keyboard before the client binds its seats. On a slow
# start the clipboard listener can see a newly added keyboard before
# the window does, dropping the first expression. Keep the device for
# the whole test, including the longer emulated input checks.
wtype -s 600000 &
keyboard=$!
python3 -B - <<'PY'
import json
import subprocess
import time

until = time.monotonic() + 10
while time.monotonic() < until:
    seats = json.loads(subprocess.check_output(["swaymsg", "-rt", "get_seats"], timeout=5))
    if any(s["name"] == "seat0" and s["capabilities"] & 2 for s in seats):
        break
    time.sleep(.1)
else:
    raise SystemExit("No keyboard on the headless seat")
PY
# Only this isolated Calculator receives the synthetic expressions. Keep
# its protocol trace so resize gestures can wait for the compositor grab.
copy_log="$dest/client.log"
WAYLAND_DEBUG=client "$bin" >"$copy_log" 2>&1 &
client=$!
wait_for_size() {
    for _ in {1..100}; do
        if read -r origin_x origin_y < <(swaymsg -rt get_tree | python3 -c '
import json,sys
def visit(n):
    if (n.get("pid") == int(sys.argv[1]) and n.get("focused")
            and n["rect"]["width"] == int(sys.argv[2])
            and (len(sys.argv) == 3 or n["rect"]["height"] == int(sys.argv[3]))):
        print(n["rect"]["x"], n["rect"]["y"])
    for child in n["nodes"] + n["floating_nodes"]:
        visit(child)
visit(json.load(sys.stdin))' "$client" "$@"); then return; fi
        sleep .1
    done
    echo "Missing focused client of size $*" >&2
    exit 1
}
wait_for_event() {
    local trace=$1 pattern=$2 missing=$3
    for _ in {1..100}; do
        if grep -Eq "$pattern" "$trace"; then return; fi
        kill -0 "$client" 2>/dev/null || break
        sleep .1
    done
    echo "$missing" >&2
    exit 1
}
wait_for_keyboard() {
    wait_for_event "$1" 'wl_keyboard[#@][0-9]+\.enter\(' 'Calculator did not receive keyboard focus'
}
# These traces contain only the fixtures on the private seat. Wayland can
# reuse object IDs. Count an offer and its reads only after the new action.
require_read() {
    if ! tail -c "+$1" "$copy_log" | grep -F "$2.send(" >/dev/null; then
        echo "$copy_log did not serve $3 from $2" >&2
        exit 1
    fi
}
expect_copy() {
    expect_transfer Ctrl+C "$1" wtype -M ctrl -k c -m ctrl
}
expect_transfer() {
    local action=$1 expected=$2 start
    shift 2
    start=$(( $(wc -c <"$copy_log") + 1 ))
    "$@"
    for _ in {1..100}; do
        copy_source=$(tail -c "+$start" "$copy_log" |
            sed -nE 's/.*wl_data_device[#@][0-9]+\.set_selection\((wl_data_source[#@][0-9]+),.*/\1/p' |
            tail -n 1)
        if [[ -n $copy_source ]]; then break; fi
        kill -0 "$client" 2>/dev/null || break
        sleep .05
    done
    if [[ -z $copy_source ]]; then
        echo "$copy_log has no new clipboard offer after $action" >&2
        exit 1
    fi
    expect_offer "$expected" "$copy_source"
}
expect_offer() {
    local read_start
    # Command substitution drops trailing newlines from the pasted data.
    printf '%s' "$1" >"$runtime/expected"
    for _ in {1..30}; do
        # Only the request that returned the right bytes counts. A client
        # may have served a different value before ownership changed.
        if [[ -n ${2:-} ]]; then read_start=$(( $(wc -c <"$copy_log") + 1 )); fi
        if timeout 1 wl-paste -n >"$runtime/pasted" && cmp -s "$runtime/expected" "$runtime/pasted"; then
            if [[ -n ${2:-} ]]; then require_read "$read_start" "$2" wl-paste; fi
            return
        fi
        sleep .1
    done
    echo "Clipboard did not receive $1" >&2
    exit 1
}
# A clipboard keyboard created after the first buffer can miss Enter.
# A lucky run still copies successfully if Sway maps the window late.
# Check the keyboard on the actual source seat before switching focus.
check_copy_focus() {
    python3 -B - "$copy_log" <<'PY'
from pathlib import Path
import re
import sys

trace = Path(sys.argv[1]).read_text()


def event(pattern):
    match = re.search(pattern, trace)
    if not match:
        raise SystemExit(f"Missing first Copy event in {sys.argv[1]}: {pattern}")
    return match


offer = event(r"(wl_data_device[#@]\d+)\.set_selection\(wl_data_source")
device = re.escape(offer[1])
seat = event(r"\.get_data_device\(new id " + device + r", (wl_seat[#@]\d+)\)")[1]
request = event(re.escape(seat) + r"\.get_keyboard\(new id (wl_keyboard[#@]\d+)\)")
focus = event(re.escape(request[1]) + r"\.enter\(\d+, (wl_surface[#@]\d+),")
attach = event(re.escape(focus[1]) + r"\.attach\(wl_buffer")
if not request.start() < attach.start() < focus.start() < offer.start():
    raise SystemExit(f"Clipboard keyboard missed startup order in {sys.argv[1]}")
PY
}
capture_calculation() {
    # A clipboard request can complete while Sway still presents the
    # previous calculation. Keep the exact frame that passes the check.
    python3 -B - "$dest" "$1" "$origin_x" "$origin_y" <<'PY'
import io
from pathlib import Path
import subprocess
import sys
import time

from PIL import Image


def centered_equals(fill):
    # The 2× light fixture has two centered horizontal bars. A floating
    # frame can still show the right edge of a different button here.
    ink = fill.convert("L").point(lambda v: 255 if v < 128 else 0)
    bounds = ink.getbbox()
    if not bounds:
        return False
    left, top, right, bottom = bounds
    if abs(left + right - fill.width) > 4 or abs(top + bottom - fill.height) > 4:
        return False
    center = fill.width // 2
    bars = [y for y in range(top, bottom)
            if all(ink.getpixel((x, y)) for x in range(center - 4, center + 5))]
    return sum(y - 1 not in bars for y in bars) == 2


def tiled_calculator(frame):
    if frame.size != (800, 700):
        return False
    # At 2× the centered keypad can already line up in the 380-wide
    # floating window. Each side then has 20 pixels of desktop. Check
    # that the light canvas reaches both edges with no seam.
    for x in (0, 768):
        strip = frame.crop((x, 346, x + 32, 354)).convert("RGB")
        if any(low < 220 or low != high for low, high in strip.getextrema()):
            return False
    return True


def presented(frame, state, x, y):
    if state in ("fitted-idle", "fitted-calculator") and not tiled_calculator(frame):
        return False
    if state == "fitted-idle":
        fill = frame.crop((498, 630, 536, 666)).convert("RGB")
        if not centered_equals(fill):
            return False
        fill.save(Path(folder) / "fitted-equals-idle.png")
        return True
    if state == "fitted-calculator":
        # At 2× an idle equals key can also mean Sway is still showing
        # the previous operation. Require focus on equals and the idle
        # fill in the same frame as the completed readout.
        button = frame.crop((478, 608, 558, 688)).convert("RGB")
        colors = button.getcolors(button.width * button.height)
        if sum(n for n, (r, g, b) in colors if b > r + 50 and b > g + 22) < 150:
            return False
        # Focus can reach equals while 3 still has its previous hover
        # fill. Wait for the rows used by 7 × 3 to lose that feedback.
        keys = (244, 376, 556, 606)
        with Image.open(Path(folder) / "fitted-idle.png") as initial:
            if frame.crop(keys).convert("RGB").tobytes() != initial.crop(keys).convert("RGB").tobytes():
                return False
        with Image.open(Path(folder) / "fitted-equals-idle.png") as idle:
            fill = frame.crop((498, 630, 536, 666)).convert("RGB")
            if fill.tobytes() != idle.convert("RGB").tobytes():
                return False
            fill.save(Path(folder) / "fitted-equals-restored.png")
        return True
    # Relative to the reported window position, check the active History
    # button at 560 px, then the primary readout at 380 px.
    if frame.size != (1280, 832):
        raise ValueError(f"Unexpected headless output size {frame.size}")
    if state == "scientific":
        box = (x + 150, y + 44, x + 274, y + 68)
    else:
        box = (x + 20, y + 105, x + 365, y + 158)
    region = frame.crop(box).convert("RGB")
    colors = region.getcolors(region.width * region.height)
    if state == "scientific":
        return sum(n for n, (r, g, b) in colors if b > max(r, g) + 50) > 1500
    if state == "error":
        return sum(n for n, (r, g, b) in colors if r > max(g, b) + 75) > 80
    if state == "selection":
        return sum(n for n, (r, g, b) in colors if b > r + 38 and b > g + 18) > 200
    raise ValueError(state)


folder, label, left, top = sys.argv[1:]
deadline = time.monotonic() + 10
while time.monotonic() < deadline:
    png = subprocess.check_output(["grim", "-"], timeout=5)
    with Image.open(io.BytesIO(png)) as image:
        if presented(image, label, int(left), int(top)):
            (Path(folder) / f"{label}.png").write_bytes(png)
            break
    time.sleep(.1)
else:
    raise SystemExit(f"Calculator did not present {label}")
PY
}
wait_for_size 380
wait_for_keyboard "$copy_log"
wtype '2+3*4' -k Return
expect_copy 14
check_copy_focus
wtype -M ctrl -k s -m ctrl
wait_for_size 560
wtype 'pow(3,4)' -k Return
expect_copy 81
wtype -M ctrl -k h -m ctrl
capture_calculation scientific
wtype -M ctrl -k s -m ctrl
wait_for_size 380
wtype '1/0' -k Return
expect_copy 'Cannot divide by zero'
capture_calculation error
# Holding Return evaluates once. A separate press still repeats the operation.
wtype '9-2' -P Return -s 1400 -p Return
expect_copy 7
wtype -k Return
expect_copy 5
wtype -k Escape '12'
expect_copy 12
# Require at least one repeat without assuming a particular repeat rate.
wtype -P BackSpace -s 1800 -p BackSpace
expect_copy 0
echo 'Verified one activation per held Return and repeated Backspace'
wtype -k Escape '12345' -k Left -M shift -k Left -k Left -m shift
expect_copy 34
capture_calculation selection
wtype '9' -k Return
expect_copy 1295
# Cut and the next Copy each publish an offer. On a slower client
# the Cut can still be in flight when the clipboard already reads 1295.
expect_transfer Ctrl+X 1295 wtype -M ctrl -k a -m ctrl -M ctrl -k x -m ctrl
expect_copy 0
echo 'Verified keyboard selection, replacement and cut'
echo 'Verified arithmetic, copy, scientific resize, recovery after error and repeated equals'

# Compare only the history text. Keep the cursor between the paging
# buttons so pointer feedback and the blinking caret stay out of the crop.
swaymsg -q seat seat0 cursor set "$((origin_x + 329))" "$((origin_y + 260))"
region="$((origin_x + 18)),$((origin_y + 212)) 272x96"
wait_region() {
    local capture="$dest/$1.png" baseline="$dest/$2.png" comparison="$3"
    for _ in {1..35}; do
        grim -g "$region" "$capture"
        if cmp -s "$capture" "$baseline"; then
            if [[ $comparison == same ]]; then return; fi
        elif [[ $comparison == different ]]; then
            return
        elif [[ $comparison == rows ]] && titles_changed "$baseline" "$capture"; then
            return
        elif [[ $comparison == shifted ]] && rows_shifted "$baseline" "$capture" "$4" "$5"; then
            return
        fi
        sleep .1
    done
    echo "Unexpected page after $1" >&2
    exit 1
}
wtype -k Page_Up -s 350
grim -g "$region" "$dest/newest.png"
wtype -k Page_Down
wait_region older newest different
echo up >&"${POINTER[1]}"
wait_region wheel-up newest same
echo down >&"${POINTER[1]}"
wait_region wheel-down older same
echo finger >&"${POINTER[1]}"
wait_region finger-up newest same
echo 'Verified wheel and touchpad pages match keyboard history'

# Use a floating size with room to shrink from any side. The same relative
# motion must move only the grabbed edges and keep their opposites fixed.
wait_resize_event() {
    for _ in {1..100}; do
        if awk -v start="$1" -v step="$2" '
            NR <= start { next }
            /xdg_toplevel/ && index($0, ".configure(" step ",") { configured = 1 }
            configured && /wl_surface[#@][0-9]+\.commit\(/ { committed = 1 }
            committed && /wl_callback.*\.done\(/ { ok = 1; exit }
            step == "grab" && /xdg_toplevel.*\.resize\(/ { requested = 1 }
            requested && /wl_pointer.*\.leave\(/ { ok = 1; exit }
            END { exit !ok }
        ' "$dest/client.log"; then return; fi
        sleep .05
    done
    echo "No resize $2 after line $1" >&2
    exit 1
}
resize_from() {
    local x y moved line
    swaymsg -q seat seat0 cursor set 1 1
    line=$(wc -l <"$dest/client.log")
    swaymsg -q 'resize set width 600 px height 580 px, move position center'
    wait_for_size 600 580
    x=$origin_x
    y=$origin_y
    wait_resize_event "$line" "600, 580"
    line=$(wc -l <"$dest/client.log")
    swaymsg -q seat seat0 cursor set "$((x + $1))" "$((y + $2))"
    swaymsg -q seat seat0 cursor press button1
    # On slow clients even the first motion can arrive before the press
    # has been handled. Wait for Sway to take over the pointer.
    wait_resize_event "$line" grab
    echo resize >&"${POINTER[1]}"
    read -r -t 5 -u "${POINTER[0]}" moved
    [[ $moved == MOVED ]]
    swaymsg -q seat seat0 cursor release button1
    # get_tree can expose the requested size before the frame is accepted.
    # Starting the next resize then can discard its first configure.
    wait_resize_event "$line" "$5, $6"
    wait_for_size "$5" "$6"
    echo "$1 $2 $((origin_x - x)) $((origin_y - y)) $5 $6" >>"$dest/resize.txt"
    [[ $origin_x == "$((x + $3))" && $origin_y == "$((y + $4))" ]]
}
# Grab x, y. Expected origin shift x, y. Expected width, height.
resize_from   3   3   28 18   572 562
resize_from 300   3    0 18   600 562
resize_from 597   3    0 18   628 562
resize_from 597 290    0  0   628 580
resize_from 597 577    0  0   628 598
resize_from 300 577    0  0   600 598
resize_from   3 577   28  0   572 598
resize_from   3 290   28  0   572 580
swaymsg -q seat seat0 cursor set 1 1
echo 'Verified all eight resize directions and their fixed opposite edges'

# Test the fallback surface without a background blur protocol. Fullscreen
# is a compositor state, separate from requesting a maximized window.
line=$(wc -l <"$dest/client.log")
swaymsg -q fullscreen enable
wait_resize_event "$line" "1280, 832"
wait_for_size 1280 832
grim "$dest/fullscreen.png"
python3 -B - "$dest/fullscreen.png" <<'PY'
from PIL import Image
import sys

with Image.open(sys.argv[1]) as image:
    width, height = image.size
    for x, inside in ((0, 24), (width - 1, width - 25)):
        for y in (0, height - 1):
            if image.getpixel((x, y)) != image.getpixel((inside, y)):
                raise SystemExit(f"Unfilled fullscreen corner at {(x, y)}")
PY
line=$(wc -l <"$dest/client.log")
swaymsg -q seat seat0 cursor set 1200 20
swaymsg -q 'seat seat0 cursor press button1; seat seat0 cursor release button1'
wait_resize_event "$line" "572, 580"
wait_for_size 572 580
swaymsg -q seat seat0 cursor set 1 1
echo 'Verified fullscreen corners and restoration from the window controls'

if [[ -n $settings ]]; then
    kill "$client"
    wait "$client" || true
    if grep -qx mouse <<<"$pages"; then
        # F1 offers the samples and F2 requests a paste on the private seat.
        # Each read must come from the new native offer, even when a
        # clipboard manager could have retained the same bytes.
        check_clipboard_field() {
            local toolkit=$1 prefix=$2 peer_log=$3 seed
            peer_field=$4
            client=$peer_field
            wait_for_size 1280
            wtype -s 250 -k F1
            seed='İzmir é مرحبا 🪿'
            expect_offer "$seed"
            [[ $(timeout 4 wl-paste -np) == 'Göl' ]]

            peer_read() {
                local wanted read_start
                read_start=$(( $(wc -c <"$copy_log") + 1 ))
                wanted=$(python3 -c 'import sys; print(sys.argv[1].encode().hex())' "$1")
                swaymsg -q "[pid=$peer_field] focus"
                (client=$peer_field; wait_for_size 1280)
                wtype -s 200 -k F2
                for _ in {1..100}; do
                    if grep -qxF "PASTE $wanted" "$peer_log"; then
                        require_read "$read_start" "$copy_source" "$toolkit"
                        return
                    fi
                    kill -0 "$peer_field" 2>/dev/null || break
                    sleep .1
                done
                echo "$toolkit did not paste the expected text" >&2
                exit 1
            }
            # Confirm that Settings actually requested the intended offer.
            peer_receive() {
                wait_for_event "$dest/$prefix-settings.log" "$1[#@][0-9]+\.receive\(" "Settings did not request $1"
            }

            copy_log="$dest/$prefix-settings.log"
            WAYLAND_DEBUG=client "$settings" --page=appearance >"$copy_log" 2>&1 &
            client=$!
            wait_for_size 800 500
            wtype -s 350 -M ctrl -k f -m ctrl -s 200 -M ctrl -k v -m ctrl
            peer_receive wl_data_offer
            # A new suffix distinguishes the copy from the original offer.
            wtype -s 400 '!' -s 180 -M ctrl -k a -m ctrl
            expect_copy "$seed!"
            peer_read "$seed!"

            swaymsg -q "[pid=$client] focus"
            wait_for_size 800 500
            [[ $(timeout 4 wl-paste -np) == 'Göl' ]]
            wtype -s 200 -M ctrl -k f -m ctrl -k BackSpace -s 250
            swaymsg -q 'seat seat0 cursor set 304 245; seat seat0 cursor press button2;
                        seat seat0 cursor release button2; seat seat0 cursor set 1 1'
            peer_receive zwp_primary_selection_offer_v1
            expect_offer "$seed!"
            wtype -s 380 -M ctrl -k a -m ctrl
            expect_copy 'Göl'
            peer_read 'Göl'
            kill "$client"
            wait "$client" || true

            # The previous owner could be offering the expected value.
            # Check the source and both transfers on this private seat.
            copy_log="$dest/$prefix-calculator.log"
            WAYLAND_DEBUG=client "$bin" >"$copy_log" 2>&1 &
            client=$!
            wait_for_size 380 540
            wait_for_keyboard "$copy_log"
            wtype '6*7' -k Return
            expect_copy 42
            peer_read 42
            kill "$client" "$peer_field"
            wait "$client" || true
            wait "$peer_field" || true
            client=
            peer_field=
            echo "Verified $toolkit and Settings UTF-8, primary middle click and Calculator to $toolkit"
        }
        gtk_field() {
            local version=$1 python=$2
            cat >"$runtime/gtk-field.py" <<'PY'
import os
import sys
import gi

major = sys.argv[1]
gi.require_version("Gtk", major + ".0")
gi.require_version("Gdk", major + ".0")
from gi.repository import Gdk, GLib, Gtk

Gtk.init()
display = Gdk.Display.get_default()
if not display or display.get_name() != os.environ["WAYLAND_DISPLAY"]:
    raise SystemExit(f"GTK {major} needs the private Wayland display")

window = Gtk.Window()
field = Gtk.Entry()


def pasted(entry):
    if entry.get_text():
        print("PASTE", entry.get_text().encode().hex(), flush=True)


def handle_key(keyval):
    if keyval == Gdk.KEY_F1:
        seed = "İzmir é مرحبا 🪿"
        if major == "3":
            clipboard.set_text(seed, -1)
            primary.set_text("Göl", -1)
        else:
            clipboard.set(seed)
            primary.set("Göl")
    elif keyval == Gdk.KEY_F2:
        if major == "3":
            field.set_text("")
            field.paste_clipboard()
        elif clipboard.is_local():
            print("Still owns the clipboard", flush=True)
        else:
            field.set_text("")
            field.get_delegate().emit("paste-clipboard")
    else:
        return False
    return True


if major == "3":
    clipboard = Gtk.Clipboard.get_for_display(display, Gdk.SELECTION_CLIPBOARD)
    primary = Gtk.Clipboard.get_for_display(display, Gdk.SELECTION_PRIMARY)
    window.add(field)
    window.connect("key-press-event", lambda _w, event: handle_key(event.keyval))
    window.show_all()
else:
    clipboard = display.get_clipboard()
    primary = display.get_primary_clipboard()
    window.set_child(field)
    keys = Gtk.EventControllerKey()
    keys.set_propagation_phase(Gtk.PropagationPhase.CAPTURE)
    keys.connect("key-pressed", lambda _c, key, _code, _state: handle_key(key))
    window.add_controller(keys)
field.connect("changed", pasted)
window.present()
field.grab_focus()
print(f"GTK {Gtk.get_major_version()}.{Gtk.get_minor_version()}.{Gtk.get_micro_version()} wayland", flush=True)
GLib.MainLoop().run()
PY
            GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none NO_AT_BRIDGE=1 GSETTINGS_BACKEND=memory \
                DBUS_SESSION_BUS_ADDRESS="unix:path=$runtime/absent" \
                "$python" -B "$runtime/gtk-field.py" "$version" >"$dest/gtk$version-field.log" 2>&1 &
            check_clipboard_field "GTK $version" "gtk$version" "$dest/gtk$version-field.log" "$!"
        }
        if [[ ${FINN_TEST_GTK3:-0} == 1 ]]; then
            gtk_field 3 "${FINN_GTK3_PYTHON:-python3}"
        fi
        if [[ ${FINN_TEST_GTK4:-0} == 1 ]]; then
            gtk_field 4 "${FINN_GTK4_PYTHON:-python3}"
        fi
        if [[ ${FINN_TEST_QT:-0} == 1 ]]; then
            # Use an independent Qt widget only on this isolated seat.
            # The review clients and default checks need no Qt libraries.
            qt_log="$dest/qt-field.log"
            cat >"$runtime/field.cpp" <<'CPP'
#include <QApplication>
#include <QClipboard>
#include <QKeyEvent>
#include <QLineEdit>
#include <cstdio>
#include <QDrag>
#include <QMimeData>
#include <QMouseEvent>
#include <QUrl>

class Photo final : public QWidget {
    bool pressed = false;
    void mousePressEvent(QMouseEvent *event) override {
        pressed = event->button() == Qt::LeftButton;
    }
    void mouseMoveEvent(QMouseEvent *event) override {
        if (!pressed || !(event->buttons() & Qt::LeftButton)) return;
        pressed = false;
        auto *data = new QMimeData;
        data->setUrls({QUrl::fromLocalFile(QApplication::arguments().at(1))});
        auto *drag = new QDrag(this);
        drag->setMimeData(data);
        std::puts("START");
        std::fflush(stdout);
        auto result = drag->exec(Qt::CopyAction);
        std::puts(result == Qt::CopyAction ? "COPY" : "CANCEL");
        std::fflush(stdout);
    }
};

class Field final : public QLineEdit {
    void keyPressEvent(QKeyEvent *event) override {
        auto *clipboard = QApplication::clipboard();
        if (event->key() == Qt::Key_F1) {
            setText(QString::fromUtf8("İzmir é مرحبا 🪿"));
            selectAll();
            copy();
            deselect();
            if (clipboard->supportsSelection())
                clipboard->setText(QString::fromUtf8("Göl"), QClipboard::Selection);
        } else if (event->key() == Qt::Key_F2) {
            // Reading our own offer would not exercise another client.
            if (clipboard->ownsClipboard()) {
                std::puts("Still owns the clipboard");
            } else {
                clear();
                paste();
                std::printf("PASTE %s\n", text().toUtf8().toHex().constData());
            }
            std::fflush(stdout);
        } else {
            QLineEdit::keyPressEvent(event);
        }
    }
};

int main(int argc, char **argv) {
    QApplication app(argc, argv);
    if (app.platformName() != QStringLiteral("wayland")) return 2;
    std::printf("Qt %s wayland\n", qVersion());
    std::fflush(stdout);
    if (argc == 2) {
        Photo source;
        source.setWindowTitle("Photo fixture");
        source.setFixedSize(144, 128);
        source.show();
        return app.exec();
    }
    Field input;
    input.show();
    return app.exec();
}
CPP
            qt_flags=$(pkg-config --cflags --libs Qt6Widgets)
            # pkg-config emits separate compiler and linker options.
            # shellcheck disable=SC2086
            "${CXX:-c++}" -std=c++20 -Wall -Wextra -Werror -fPIC "$runtime/field.cpp" $qt_flags -o "$runtime/field"
            QT_QPA_PLATFORM=wayland QT_WAYLAND_DISABLE_WINDOWDECORATION=1 \
                "$runtime/field" >"$qt_log" 2>&1 &
            check_clipboard_field Qt qt "$qt_log" "$!"
        fi
        # The private Pictures folder is independent of installed wallpapers.
        # Use native BMP previews so no external decoder is needed.
        gallery_home="$runtime/gallery"
        python3 -B - "$gallery_home" <<'PY'
from pathlib import Path
import os
import sys
from PIL import Image

home = Path(sys.argv[1])
prefs = home / ".config" / "finn"
prefs.mkdir(parents=True)
(prefs / "settings").write_text("reduced_motion=1\ncustom=retained\ndark=0\ndark_schedule=0\n")
(home / ".config/user-dirs.dirs").write_text('XDG_PICTURES_DIR="$HOME/Pictures"\n')
pictures = home / "Pictures"
pictures.mkdir()
for n, color in enumerate(("pink", "orange", "teal", "gold", "green", "slateblue")):
    path = pictures / f"{n}.bmp"
    Image.new("RGB", (140, 95), color).save(path)
    os.utime(path, (100, 100))
PY
        cp "$gallery_home/.config/finn/settings" "$runtime/initial-gallery"
        HOME="$gallery_home" XDG_CONFIG_HOME="$gallery_home/.config" \
            "$settings" --page=appearance >"$dest/gallery.log" 2>&1 &
        client=$!
        wait_for_size 800
        cat >"$runtime/gallery.py" <<'PY'
import io
import os
from pathlib import Path
import select
import subprocess
import sys
import time
from PIL import Image, ImageColor

# Only virtual motion commands go to the headless pointer. Report
# progress and failures through the regular diagnostic stream.
pointer, sys.stdout = sys.stdout, sys.stderr

dest = Path(sys.argv[1])

def cursor(*actions):
    command = "; ".join("seat seat0 cursor " + action for action in actions)
    subprocess.run(["swaymsg", "-q", command], check=True, timeout=5)

def motion(step):
    # Resize and select reply on the same pipe as later input method
    # checks. Consume each reply here so the next command gets its own.
    print(step, file=pointer, flush=True)
    if step != "drag":
        if not select.select([sys.stdin], [], [], 5)[0] or sys.stdin.readline() != "MOVED\n":
            raise RuntimeError(f"Missing virtual pointer reply for {step}")

def click(x, y):
    cursor(f"set {x} {y}", "press button1", "release button1", "set 1 1")

def key(name):
    subprocess.run(["wtype", "-k", name], check=True, timeout=5)

def frame(name, ready, *, steady=False):
    previous = None
    until = time.monotonic() + 12
    while time.monotonic() < until:
        data = subprocess.check_output(["grim", "-g", "240,166 800x500", "-"], timeout=5)
        with Image.open(io.BytesIO(data)) as im:
            image = im.convert("RGB")
        visible = ready(image)
        if visible and (not steady or image == previous):
            (dest / f"gallery-{name}.png").write_bytes(data)
            return image
        previous = image if visible and steady else None
        time.sleep(.12)
    (dest / f"gallery-{name}-last.png").write_bytes(data)
    raise RuntimeError(f"Missing photo picker state {name}")

def preview(name, x=485):
    return lambda image: image.getpixel((x, 194)) == ImageColor.getrgb(name)

def ink(image, x, y):
    low, high = image.crop((x, y, x + 85, y + 24)).convert("L").getextrema()
    return high - low > 85

def side(button):
    cursor("set 700 400", f"press {button}", f"release {button}", "set 1 1")

def detail(image):
    return image.crop((260, 60, 790, 448)).tobytes()

appearance = frame("appearance", lambda image: ink(image, 648, 418) and image.getpixel((305, 120))[0] < 60)
click(318, 436)
general = frame("general", lambda image: image.getpixel((305, 120))[0] > 200 and
                image.getpixel((191, 270)) != appearance.getpixel((191, 270)))
side("button8")
frame("side-back", lambda image: detail(image) == detail(appearance))
side("button9")
frame("side-forward", lambda image: detail(image) == detail(general))
side("button8")
frame("side-return", lambda image: detail(image) == detail(appearance))
# Give Light focus, then hold Standard while navigating between schemes.
# Releasing over Standard must not change the saved motion preference.
click(555, 286)
light = frame("light", lambda image: image.getpixel((272, 121))[0] < 60 and ink(image, 648, 418))
cursor("set 550 386", "press button1")
frame("motion-held", lambda image: image.getpixel((290, 220)) != light.getpixel((290, 220)))
cursor("press button9", "release button9")
key("Right")
frame("dark-focus", lambda image: image.getpixel((527, 121))[0] < 60)
cursor("release button1", "set 1 1")
key("Left")
frame("motion-kept", lambda image: image.tobytes() == light.tobytes())
click(934, 596)
frame("library", lambda image: ink(image, 588, 65) and image.getpixel((305, 120))[0] > 200)
side("button9")
click(861, 244)
frame("picker", preview("orange"))
print("Verified mouse Back and Forward, held controls and gallery navigation")
key("Page_Down")
page = frame("page", preview("green"))
key("Tab")

def thumb(image, slot):
    left = 262 + slot * 177
    return image.crop((left, 168, left + 172, 266)).tobytes()

clean = frame("focus", lambda image: thumb(image, 1) != thumb(page, 1))
# Arrow navigation belongs to the gallery. Tab is handled by the SDK.
# Both cancel a held press before it can change the draft.
def fill(image):
    # The compositor can put an arrow or hand over the preview
    # before the client repaints. Sample the caption away from it.
    return image.getpixel((311, 241))

for movement, prefix in [("Right", ""), ("Tab", "tab-")]:
    cursor("set 585 360")
    over = frame(prefix + "over-first", lambda image: fill(image) != fill(clean) and
                 thumb(image, 1) == thumb(clean, 1))
    cursor("press button1")
    frame(prefix + "held-first", lambda image: fill(image) not in (fill(clean), fill(over)) and
          thumb(image, 1) == thumb(clean, 1))
    key(movement)
    frame(prefix + "right", lambda image: thumb(image, 1) == thumb(page, 1) and
          thumb(image, 2) != thumb(page, 2))
    cursor("release button1", "set 1 1")
    key("Left")
    frame(prefix + "left", lambda image: image.tobytes() == clean.tobytes())
key("space")
by_key = frame("space", lambda image: preview("green")(image) and
               image.crop((540, 416, 575, 440)).tobytes() != clean.crop((540, 416, 575, 440)).tobytes())
key("Page_Up")
original_page = frame("return", preview("orange"))

def swipe(step, amount, color, expected):
    cursor("set 765 360", "press button1")
    motion(f"move 0 {amount}")
    # The upward drag ends over Downloads. The new thumbnails can
    # arrive a frame before that button picks up the hover.
    visible = preview(color)
    frame("pan-" + step, lambda image: visible(image) and (
        step != "next" or image.getpixel((450, 110)) != page.getpixel((450, 110))))
    # Return the pointer to the same slot on the new page without
    # releasing it. This must neither page again nor select that tile.
    motion(f"move 0 {-amount}")
    cursor("release button1", "set 1 1")
    key("Tab")
    frame("pan-" + step + "-released", lambda image: image.tobytes() == expected.tobytes())

key("Tab")
first = frame("return-tab", lambda image: thumb(image, 1) != thumb(original_page, 1))
swipe("next", -80, "green", clean)
swipe("previous", 80, "orange", first)
print("Verified one gallery page per vertical drag and no selection on release")

cursor("set 765 360", "press button1")
key("Page_Down")
# The cursor stays over the middle tile. Wait for hit testing to
# restore its hover feedback before releasing the button.
frame("held", lambda image: preview("slateblue", 703)(image) and
      image.getpixel((540, 241)) != page.getpixel((540, 241)))
cursor("release button1", "set 1 1")
# A subsequent Tab confirms input was processed. Waiting for the bare
# grid could match an older frame captured before the release arrived.
key("Tab")
frame("released", lambda image: image.tobytes() == clean.tobytes())
click(765, 360)
frame("selected", lambda image: image.tobytes() == by_key.tobytes())

home = Path(sys.argv[2])
prefs = home / ".config/finn/settings"
original = (home.parent / "initial-gallery").read_bytes()
assert prefs.read_bytes() == original

if os.getenv("FINN_TEST_QT") == "1":
    # Only use the temporary home and the private Sway socket above.
    # A cursor warp alone does not deliver motion during the grab.
    library = home / ".local/share/finn/wallpapers"
    source = home / "A Göl #1.png"
    blue = (42, 100, 193)
    Image.new("RGB", (164, 99), blue).save(source)
    data = source.read_bytes()
    key("Escape")

    def gallery(image):
        return ink(image, 588, 65) and image.getpixel((305, 120))[0] > 200 and not chosen(image)

    def hover(image):
        r, _, b = image.getpixel((261, 167))
        return b - r > 12

    def chosen(image):
        return image.getpixel((321, 196)) == blue and image.getpixel((562, 430))[0] < 65

    frame("drop-start", gallery)
    log = dest / "qt-drag.log"
    env = dict(os.environ, QT_QPA_PLATFORM="wayland", QT_WAYLAND_DISABLE_WINDOWDECORATION="1")
    with log.open("wb") as out:
        peer = subprocess.Popen([sys.argv[3], source], env=env, stdout=out, stderr=subprocess.STDOUT)

    def wait_drag(state, count):
        until = time.monotonic() + 10
        while peer.poll() is None and time.monotonic() < until:
            if log.read_bytes().splitlines().count(state) == count:
                return
            time.sleep(.05)
        raise RuntimeError(f"Qt drag did not report {state!r} {count} times")

    def send(n, outside=False):
        cursor("set 130 278")
        time.sleep(.15)
        cursor("press button1")
        time.sleep(.15)
        motion("resize")
        wait_drag(b"START", n)
        for step in ("drag", "drag", "resize"):
            time.sleep(.12)
            motion(step)
        frame(f"drop-over-{n}", hover)
        if outside:
            motion("select")
            frame("drop-outside", lambda im: gallery(im) and not hover(im))
        cursor("release button1", "set 1 1")
        wait_drag(b"CANCEL" if outside else b"COPY", 1 if outside else n - 1)
        if not outside:
            frame(f"drop-picked-{n}", chosen)
        assert prefs.read_bytes() == original
        assert source.read_bytes() == data and not library.exists()

    try:
        until = time.monotonic() + 12
        while b"Photo fixture" not in subprocess.check_output(["swaymsg", "-rt", "get_tree"], timeout=5):
            if peer.poll() is not None or time.monotonic() >= until:
                raise RuntimeError("Missing Qt photo source")
            time.sleep(.1)
        subprocess.run(["swaymsg", "-q", f"[pid={peer.pid}] floating enable, move position 16 245"],
                       check=True, timeout=5)
        send(1, outside=True)
        send(2)
        click(625, 595)
        frame("drop-cancel", gallery)
        send(3)
        click(893, 595)
        until = time.monotonic() + 12
        copy = library / source.name
        while time.monotonic() < until:
            if f"wallpaper={copy}" in prefs.read_text().splitlines():
                break
            time.sleep(.08)
        else:
            raise RuntimeError("No confirmed photo import")
        assert list(library.iterdir()) == [copy] and not source.samefile(copy)
        assert source.read_bytes() == data == copy.read_bytes()
        assert b"custom=retained" in prefs.read_bytes().splitlines()
        # Appearance can return before its save notice, or mid-fade.
        # Check two equal frames with readable text below the buttons,
        # then wait for that strip to return to its original background.
        def on_appearance(im):
            return ink(im, 648, 418) and im.getpixel((305, 120))[0] < 60

        def strip(im):
            return im.crop((305, 455, 495, 474))

        def saved(im):
            low, high = strip(im).convert("L").getextrema()
            return on_appearance(im) and high - low > 120

        frame("drop-saved", saved, steady=True)
        empty = strip(appearance)
        frame("drop-dismissed", lambda im: on_appearance(im) and strip(im) == empty)
        print("Verified Qt photo drag, leaving the target, cancellation and explicit import")
    finally:
        peer.terminate()
        peer.wait(timeout=6)
PY
        python3 -B "$runtime/gallery.py" "$dest" "$gallery_home" "$runtime/field" \
            <&"${POINTER[0]}" >&"${POINTER[1]}"
        kill "$client"
        wait "$client" || true
        echo 'Verified photo focus, keyboard selection and cancellation of a held thumbnail press'
    fi
    if [[ ${FINN_TEST_IME:-0} == 1 ]]; then
        # Compose four digits without a separator in the first schedule
        # field. The mask supplies the colon between the two components.
        clock_home="$runtime/schedule"
        clock_config="$clock_home/.config"
        mkdir -p "$clock_config/finn"
        # 19:23 distinguishes this home from the system fallback.
        printf 'eye_start=1163\neye_end=420\nreduced_motion=1\ndark=0\ndark_schedule=0\n' > "$runtime/daily"
        cp "$runtime/daily" "$clock_config/finn/settings"
        swaymsg -q seat seat0 cursor set 1 1
        # The focused window can already be in the Sway tree while
        # the output still shows the empty desktop. Wait for its first
        # presentation and then a pointer response on the opening button.
        region="518,586 12x20"
        grim -g "$region" "$dest/time-empty.png"
        copy_log="$dest/schedule.log"
        WAYLAND_DEBUG=client HOME="$clock_home" XDG_CONFIG_HOME="$clock_config" \
            "$settings" --page=appearance >"$copy_log" 2>&1 &
        client=$!
        wait_for_size 800 500
        wait_region time-idle time-empty different
        header="502,226 160x34"
        grim -g "$header" "$dest/appearance-header.png"
        swaymsg -q seat seat0 cursor set 732 596
        wait_region time-hover time-idle different
        swaymsg -q 'seat seat0 cursor press button1; seat seat0 cursor release button1;
                    seat seat0 cursor set 1 1'
        # Schedules load on a worker. An early click can land on a
        # placeholder while the input method still has no target.
        python3 -B - "$fixtures" <<'PY'
import runpy
import subprocess
import sys

checks = runpy.run_path(sys.argv[1])
checks["wait_until"](
    lambda: checks["schedule_fields_visible"](subprocess.check_output(["grim", "-"], timeout=5)),
    "Schedule fields did not appear")
PY
        # A click supplies the reference for Space on Schedules.
        # Escape returns focus to the opener, just before Wallpaper.
        times="680,390 332x132"
        grim -g "$times" "$dest/schedule-click.png"
        region=$header
        wtype -k Escape
        wait_region schedule-back appearance-header same
        wtype -k Tab -k space
        wait_region wallpaper-space appearance-header different
        # The title can shift when photos arrive. Compare the fixed
        # Cancel button and wait for the overview in between.
        cancel="530,584 200x24"
        grim -g "$cancel" "$dest/wallpaper-cancel.png"
        wtype -k Escape
        wait_region wallpaper-back appearance-header same
        wtype -k Return
        region=$cancel
        wait_region wallpaper-return wallpaper-cancel same
        region=$header
        wtype -k Escape
        wait_region wallpaper-restored appearance-header same
        wtype -M shift -k Tab -m shift -k space
        region=$times
        wait_region schedule-space schedule-click same
        cmp "$runtime/daily" "$clock_config/finn/settings"
        echo 'Verified Space opens Wallpaper and Schedules like Return and a click'
        swaymsg -q 'seat seat0 cursor set 714 406; seat seat0 cursor press button1;
                    seat seat0 cursor release button1; seat seat0 cursor set 1 1'
        wait_for_input_method ACTIVE
        region="686,394 56x24"
        grim -g "$region" "$dest/time-caret.png"
        wtype -M ctrl -k a -m ctrl
        expect_copy '19:23'
        wait_region time-selected time-caret different
        input_step clock ACTIVE
        wait_region time-preview time-selected different
        input_step clear ACTIVE
        wait_region time-cancel time-selected same
        input_step clock ACTIVE
        wait_region time-repeat time-preview same
        input_step setclock ACTIVE
        wait_region time-commit time-preview different
        wtype -M ctrl -k a -m ctrl
        expect_copy '06:25'
        wtype -M ctrl -k z -m ctrl
        expect_copy '19:23'
        wait_region time-undo time-selected same
        cmp "$runtime/daily" "$clock_config/finn/settings"
        kill "$client"
        wait "$client" || true
        wait_for_input_method INACTIVE
        echo 'Verified schedule composition, cancellation, clipboard and undo before Save'
    fi
    if [[ ${FINN_TEST_OUTPUT:-0} == 1 ]]; then
        # Change only the private headless output. Do not resize, click or
        # refresh Settings between mode changes. A new refresh rate need
        # not cause a configure event.
        swaymsg -q 'output * mode --custom 1280x832@60Hz'
        swaymsg -q seat seat0 cursor set 1 1
        "$settings" --page=displays >"$dest/display.log" 2>&1 &
        client=$!
        wait_for_size 800
        python3 -B - "$dest" "$origin_x" "$origin_y" <<'PY'
import io
import json
from pathlib import Path
import subprocess
import sys
import time

from PIL import Image

dest = Path(sys.argv[1])
area = f"{sys.argv[2]},{sys.argv[3]} 800x500"

def capture(name, rate, ready):
    until = time.monotonic() + 12
    while time.monotonic() < until:
        [output] = json.loads(subprocess.check_output(["swaymsg", "-rt", "get_outputs"], timeout=5))
        mode = output["current_mode"]
        if (mode["width"], mode["height"], mode["refresh"]) != (1280, 832, rate):
            raise RuntimeError(f"Headless output did not apply {name}: {mode}")
        png = subprocess.check_output(["grim", "-g", area, "-"], timeout=5)
        with Image.open(io.BytesIO(png)) as frame:
            values = [frame.crop(box).convert("L")
                      for box in ((270, 99, 392, 119), (539, 99, 661, 119))]
        if all(hi - lo > 85 for lo, hi in (value.getextrema() for value in values)):
            pair = tuple(value.tobytes() for value in values)
            if ready(pair):
                (dest / f"output-{name}.png").write_bytes(png)
                print(name, mode, flush=True)
                return pair
        time.sleep(.12)
    raise RuntimeError(f"No matching Settings output frame for {name}")

time.sleep(1.4)
normal = capture("normal", 60000, lambda pair: True)
subprocess.run(["swaymsg", "-q", "output * mode --custom 1280x832@59.94Hz"], check=True)
capture("fractional", 59940, lambda pair: pair[0] == normal[0] and pair[1] != normal[1])
subprocess.run(["swaymsg", "-q", "output * mode --custom 1280x832@60Hz"], check=True)
capture("restored", 60000, lambda pair: pair == normal)
PY
        kill "$client"
        wait "$client" || true
        echo 'Verified live output refresh without a window resize'
    fi
    # Absolute cursor warps may stop at the compositor during a grab.
    drag_by() {
        local moved
        printf 'move 0 %d\n' "$1" >&"${POINTER[1]}"
        read -r -t 5 -u "${POINTER[0]}" moved
        [[ $moved == MOVED ]]
    }
    if grep -qx language <<<"$pages"; then
        # Use a fixed number of entries independent of the host's locales.
        # Keep the test inside the picker. Never save a language change.
        mkdir "$runtime/languages"
        cat >"$runtime/languages/locale" <<'SH'
#!/bin/sh
[ "$*" = -a ] || exit 1
printf '%s.utf8\n' en_US en_GB es_ES fr_FR de_DE it_IT pt_BR pt_PT nl_NL
SH
        chmod +x "$runtime/languages/locale"
        swaymsg -q seat seat0 cursor set 1 1
        PATH="$runtime/languages:$PATH" "$settings" --page=language >"$dest/languages.log" 2>&1 &
        client=$!
        wait_for_size 800 500
        # Wait for row labels on the language pane and in all four slots
        # after opening the picker. Exclude the pointer and filter caret.
        wait_language_rows() {
            python3 -B - "$dest/$1.png" "$region" "$2" <<'PY'
from pathlib import Path
import io
import subprocess
import sys
import time
from PIL import Image

target, region, stride = sys.argv[1:]
until = time.monotonic() + 12
while time.monotonic() < until:
    data = subprocess.check_output(["grim", "-g", region, "-"], timeout=5)
    with Image.open(io.BytesIO(data)) as im:
        gray = im.convert("L")
        if all(gray.crop((10, y + 5, 140, y + 30)).getextrema()[0] < 155
               for y in range(0, gray.height, int(stride))):
            Path(target).write_bytes(data)
            break
    time.sleep(.1)
else:
    raise SystemExit(f"No complete language rows for {target}")
PY
        }
        region="502,230 190x174"
        wait_language_rows languages-pane 60
        region="502,298 240x160"
        grim -g "$region" "$dest/languages-closed.png"
        swaymsg -q 'seat seat0 cursor set 700 257; seat seat0 cursor press button1; seat seat0 cursor release button1; seat seat0 cursor set 700 472'
        # On a slower seat the controls behind the picker can also fill
        # all four samples. First require a change from that initial frame.
        wait_region languages-open languages-closed different
        wait_language_rows languages-first 40
        swaymsg -q 'seat seat0 cursor set 1031 320; seat seat0 cursor press button1'
        drag_by 140
        wait_region languages-end languages-first different
        drag_by -140
        wait_region languages-home languages-first same
        swaymsg -q 'seat seat0 cursor release button1; seat seat0 cursor set 700 472'
        wtype -k Page_Down
        wait_region languages-second languages-first different
        wtype -k Page_Down
        wait_region languages-last languages-second different
        swaymsg -q 'seat seat0 cursor set 1031 440; seat seat0 cursor press button1'
        drag_by -28
        wait_region languages-partway languages-last different
        drag_by 28
        wait_region languages-return languages-last same
        drag_by -145
        wait_region languages-top languages-first same
        swaymsg -q seat seat0 cursor release button1
        python3 -B - "$dest" <<'PY'
from pathlib import Path
import sys
from PIL import Image

def row(name, slot):
    with Image.open(Path(sys.argv[1]) / f"languages-{name}.png") as frame:
        top = slot * 40
        return frame.crop((10, top + 4, 230, top + 36)).convert("RGB").tobytes()

for slot in range(4):
    expected = row("second", slot + 1) if slot < 3 else row("last", 0)
    if row("end", slot) != expected:
        raise SystemExit(f"Unexpected language in slot {slot + 1}")
PY
        kill "$client"
        wait "$client" || true
        [[ ! -e "$runtime/.config/finn/locale.conf" ]]
        echo 'Verified language scrollbar reaches four full rows and returns from the ninth choice'
    fi
    copy_log="$dest/settings.log"
    WAYLAND_DEBUG=client python3 -B - "$fixtures" "$settings" >"$copy_log" 2>&1 <<'PY' &
import os, runpy, sys
from pathlib import Path
fixture = runpy.run_path(sys.argv[1])["radio_fixtures"]
env, _ = fixture(Path(os.environ["HOME"]), os.environ, many=True)
os.execve(sys.argv[2], [sys.argv[2], "--page=wifi"], env)
PY
    client=$!
    wait_for_size 800
    for _ in {1..100}; do
        if grep -qs -- '--rescan no' "$runtime/fixtures/calls"; then break; fi
        sleep .1
    done
    grep -q -- '--rescan no' "$runtime/fixtures/calls"
    # Sway centers the 800×500 Settings window at (240,166). Keep
    # the cursor in the list but below the displacement sample.
    swaymsg -q seat seat0 cursor set 700 459
    region="502,230 526x236"
    wtype -s 1400 -k Page_Up -s 350
    grim -g "$region" "$dest/wifi-first.png"
    grim -g "502,230 526x54" "$dest/wifi-radio.png"
    # The previous drag can still highlight Open or Scan after the
    # release. On the next fixture page every 60 px row has a new title.
    titles_changed() {
        python3 -B - "$1" "$2" <<'PY'
import sys
from PIL import Image

with Image.open(sys.argv[1]) as first, Image.open(sys.argv[2]) as second:
    if first.size != second.size:
        sys.exit(1)
    for y in range(0, first.height, 60):
        area = (8, y + 6, 110, y + 24)
        old = first.crop(area).convert("L")
        new = second.crop(area).convert("L")
        if (old.getextrema()[0] >= 160 or new.getextrema()[0] >= 160
                or old.tobytes() == new.tobytes()):
            sys.exit(1)
PY
    }
    # A delayed hover or release can change a frame before the scroll
    # arrives. Match the moving interior, excluding the end caps and
    # sidebar indicator. Do not send the gesture again while waiting.
    rows_shifted() {
        python3 -B - "$@" <<'PY'
import sys
from PIL import Image

pane, delta = sys.argv[3], int(sys.argv[4])
with Image.open(sys.argv[1]) as first, Image.open(sys.argv[2]) as second:
    if first.size != second.size:
        sys.exit(1)
    left = 0 if pane == "sidebar" else 10
    right, bottom = first.width - 10, first.height - delta - 16
    area = (left, 20, right, bottom)
    moved = (left, 20 + delta, right, bottom + delta)
    rows = second.crop(area).convert("RGB").tobytes()
    if (rows != first.crop(moved).convert("RGB").tobytes()
            or rows == first.crop(area).convert("RGB").tobytes()):
        sys.exit(1)
PY
    }
    check_finger_step() {
        local pane=$1
        echo finger-down >&"${POINTER[1]}"
        wait_region "$pane-finger" "$pane-first" shifted "$pane" 24
        echo finger-up >&"${POINTER[1]}"
        wait_region "$pane-finger-back" "$pane-first" same
    }
    check_mouse_step() {
        local pane=$1 sample=$2 press=$3 rest=$4 full=$region
        # Sample the upper left, away from the pointer and the button
        # under it. A hover or press alone cannot satisfy the comparison.
        region=$sample
        grim -g "$region" "$dest/$pane-pan-start.png"
        swaymsg -q "seat seat0 cursor set $press; seat seat0 cursor press button1"
        drag_by -24
        wait_region "$pane-pan-up" "$pane-pan-start" different
        python3 -B - "$dest" "$pane" <<'PY'
from pathlib import Path
from PIL import Image
import sys

folder, pane = Path(sys.argv[1]), sys.argv[2]
with Image.open(folder / f"{pane}-pan-up.png") as drag, Image.open(folder / f"{pane}-finger.png") as finger:
    if drag.convert("RGB").tobytes() != finger.crop((0, 0, *drag.size)).convert("RGB").tobytes():
        raise SystemExit(f"{pane} drag did not match the touchpad displacement")
PY
        drag_by 24
        wait_region "$pane-pan-back" "$pane-pan-start" same
        # Release over the original control. It must not activate.
        swaymsg -q "seat seat0 cursor release button1; seat seat0 cursor set $rest"
        region=$full
        wait_region "$pane-pan-release" "$pane-first" same
        echo "Verified reversible $pane mouse drag without row activation"
    }
    if grep -qx mouse <<<"$pages"; then
        check_finger_step wifi
        check_mouse_step wifi "502,230 360x146" "960 437" "700 459"
    fi
    wtype -k Page_Down
    wait_region wifi-second wifi-first rows
    if grep -qx mouse <<<"$pages"; then
        echo up >&"${POINTER[1]}"
        wait_region wifi-up wifi-first same
        echo down >&"${POINTER[1]}"
        wait_region wifi-down wifi-second same
        echo 'Verified Settings wheel pages match keyboard pages on fixture Wi-Fi'
    else
        # The pinned standalone SDK has no mouse wheel event handler.
        wtype -k Page_Up
        wait_region wifi-key-up wifi-first same
        wtype -k Page_Down
        wait_region wifi-key-down wifi-second same
        echo 'Verified Settings keyboard paging on fixture Wi-Fi'
        echo 'SKIP Settings wheel paging requires the integrated SDK'
    fi

    # The second row changes from wlan4 to wlan0 under the held pointer.
    # Wait for the radio header before releasing over the new Scan button.
    swaymsg -q seat seat0 cursor set 960 317
    swaymsg -q seat seat0 cursor press button1
    wtype -k Page_Up
    region="502,230 526x54"
    wait_region wifi-held wifi-radio same
    swaymsg -q seat seat0 cursor release button1
    swaymsg -q seat seat0 cursor set 700 459
    region="502,230 526x236"
    wait_region wifi-released wifi-first same
    wtype -k Page_Down
    wait_region wifi-return wifi-second same
    cp "$runtime/fixtures/calls" "$dest/wifi-calls.txt"
    # Sampling can begin another read while the gestures run. Accept the
    # initial snapshot and only repetitions of the same passive queries.
    if ! awk '
        BEGIN {
            read[0] = "nmcli -t -f DEVICE,TYPE,STATE,CONNECTION dev status"
            read[1] = "nmcli -t -f WIFI-HW,WIFI general"
            read[2] = "nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY dev wifi list --rescan no"
        }
        $0 != read[(NR - 1) % 3] { bad = 1 }
        END { exit bad || NR < 3 }
    ' "$dest/wifi-calls.txt"; then
        echo 'Unexpected Wi-Fi command during page changes' >&2
        exit 1
    fi
    echo 'Verified that a pending Scan press does not follow a page change'

    if grep -qx mouse <<<"$pages"; then
        # A logged query can precede both the loading card and the list.
        # Check the expected row labels before sampling motion.
        wait_fixture_rows() {
            python3 -B - "$dest" "$runtime/fixtures/calls" "$1" <<'PY'
import io
from pathlib import Path
import subprocess
import sys
import time
from PIL import Image

dest, calls = map(Path, sys.argv[1:3])
pane = sys.argv[3]
if pane == "saved":
    command = "nmcli -t -f NAME,UUID,TYPE,AUTOCONNECT,ACTIVE connection show"
    # The previous list has four short wlanN names. Look for the end
    # of each longer Example N title, independent of the cursor shape.
    points = [(55, 8 + n * 60) for n in range(4)]
    area = "502,230 526x236"
    output = dest / "saved-first.png"
else:
    command = "ip -brief address show"
    points = [(11, 38), (279, 38), (10, 114), (10, 174)]
    area = "502,230 526x198"
    output = dest / "network-loaded.png"
until = time.monotonic() + 12
while time.monotonic() < until:
    if command in calls.read_text().splitlines():
        data = subprocess.check_output(["grim", "-g", area, "-"], timeout=5)
        with Image.open(io.BytesIO(data)) as image:
            light = image.convert("L")
            if all(light.crop((x, y, x + 32, y + 16)).getextrema()[0] < 160
                   for x, y in points):
                output.write_bytes(data)
                break
    time.sleep(.1)
else:
    raise SystemExit(f"No complete {pane} rows")
PY
        }
        swaymsg -q seat seat0 cursor set 790 584
        swaymsg -q 'seat seat0 cursor press button1; seat seat0 cursor release button1'
        swaymsg -q seat seat0 cursor set 700 459
        wait_fixture_rows saved
        check_finger_step saved
        check_mouse_step saved "502,230 360x146" "960 437" "700 459"
        wtype -k Page_Down
        wait_region saved-second saved-first rows
        echo up >&"${POINTER[1]}"
        wait_region saved-up saved-first same
        wtype -k Escape
        wait_region saved-back wifi-second same
        grep ' connection show' "$runtime/fixtures/calls" >"$dest/saved-calls.txt"
        [[ $(cat "$dest/saved-calls.txt") == "nmcli -t -f NAME,UUID,TYPE,AUTOCONNECT,ACTIVE connection show" ]]
        echo 'Verified scrolling saved Wi-Fi profiles and returning to the previous scan page'

        # The idle split view leaves the scrollbar gutter clear.
        # Cross between two empty areas so no button hover is needed.
        detail_region=$region
        swaymsg -q seat seat0 cursor set 491 400
        grim -g "480,294 3x50" "$dest/sidebar-gutter.png"
        region="484,294 3x50"
        wait_region sidebar-idle sidebar-gutter same
        swaymsg -q seat seat0 cursor set 345 405
        wait_region sidebar-over sidebar-idle different
        swaymsg -q seat seat0 cursor set 491 400
        wait_region sidebar-away sidebar-idle same
        region=$detail_region
        echo 'Verified sidebar scrollbar appears on entry and hides on exit'

        # The last sidebar pixel is outside the thumb hit area. Park
        # there so the grab cursor cannot cover the moving rows. A
        # wheel at the top must not turn the Wi-Fi page.
        swaymsg -q seat seat0 cursor set 489 400
        sleep .6
        grim -g "$region" "$dest/sidebar-detail.png"
        echo up >&"${POINTER[1]}"
        sleep .65
        wait_region sidebar-top-detail sidebar-detail same
        region="252,280 236x360"
        grim -g "$region" "$dest/sidebar-first.png"
        # Save the narrower thumb comparison before pressing a row.
        # After release a delayed hover can briefly shade Appearance
        # even after the list has returned to the top.
        thumb_region="252,280 204x360"
        grim -g "$thumb_region" "$dest/scrollbar-start.png"
        check_finger_step sidebar
        check_mouse_step sidebar "252,280 192x110" "376 479" "489 400"
        # The scroll thumb is 216 px tall on a 378 px track in this
        # 800 x 500 window. Drag past the bottom, then reverse without
        # crossing the limit yet. Keep the captured pointer out of
        # the sample, including its grab cursor.
        region=$thumb_region
        wait_region scrollbar-ready scrollbar-start same
        swaymsg -q 'seat seat0 cursor set 485 400; seat seat0 cursor press button1'
        drag_by 220
        # Grabbing the thumb can paint a hover before the drag arrives.
        # Wait for the full 241 px of row movement in this fixture.
        wait_region scrollbar-bottom scrollbar-start shifted sidebar 241
        drag_by -28
        wait_region scrollbar-beyond scrollbar-bottom same
        drag_by -111
        wait_region scrollbar-half scrollbar-bottom different
        drag_by -81
        wait_region scrollbar-back scrollbar-start same
        swaymsg -q 'seat seat0 cursor release button1; seat seat0 cursor set 489 400'
        wait_region scrollbar-release scrollbar-start same
        echo 'Verified scroll thumb drag past the bottom, reversal and return'
        region="252,280 236x360"
        echo down >&"${POINTER[1]}"
        # The next sidebar badge starts one 36px row and a 5px gap below Wi-Fi.
        wait_region sidebar-next sidebar-first shifted sidebar 41
        echo finger >&"${POINTER[1]}"
        wait_region sidebar-return sidebar-first same
        region="502,230 526x236"
        wait_region sidebar-end-detail sidebar-detail same
        # Home and End must expose the corresponding focused row, even
        # though the search field itself keeps its normal editing keys.
        region="252,280 236x360"
        # The first focused frame can arrive late on a software seat.
        # An unfocused baseline would count the focus ring as the End scroll.
        wtype -M ctrl -k f -m ctrl -k Down
        wait_region sidebar-home sidebar-first different
        wtype -k End
        wait_region sidebar-end sidebar-home different
        # End should reveal the very same content as reaching the
        # bottom with the thumb. Stay above the focused final row.
        python3 -B - "$dest" <<'PY'
from pathlib import Path
from PIL import Image
import sys

folder = Path(sys.argv[1])
def upper(name):
    with Image.open(folder / f"{name}.png") as frame:
        return frame.crop((0, 0, 204, 236)).convert("RGB").tobytes()
first, half, last = map(upper, ("scrollbar-start", "scrollbar-half", "scrollbar-bottom"))
if len({first, half, last}) != 3 or upper("sidebar-end") != last:
    raise SystemExit("Scrollbar did not move through a distinct midpoint to the End rows")
PY
        wtype -k Home
        wait_region sidebar-restore sidebar-home same
        echo 'Verified independent sidebar wheel, 24-pixel touchpad motion and keyboard navigation'

        # Two page steps reach the End rows without selecting them.
        # Page Up must use the new focus even before the next redraw.
        wtype -k Page_Down
        wait_region sidebar-page sidebar-home different
        wtype -k Page_Down
        wait_region sidebar-page-last sidebar-end same
        wtype -k Page_Up -k Page_Up
        wait_region sidebar-page-first sidebar-home same
        region="502,230 526x236"
        wait_region sidebar-page-detail sidebar-detail same

        # At this size the first eight rows fit, through About. Match
        # Page Down and Space against eight Down keys and Return.
        # Sample headings because the About storage value can change.
        region="502,196 230x26"
        grim -g "$region" "$dest/sidebar-wifi-title.png"
        wtype -k Page_Down -k space
        wait_region sidebar-about-title sidebar-wifi-title different
        wtype -M ctrl -k f -m ctrl -k Down -k Down -k Down -k Down -k Return
        wait_region sidebar-general-title sidebar-about-title different
        wtype -M ctrl -k f -m ctrl -k Down -k Down -k Down -k Down \
            -k Down -k Down -k Down -k Down -k Return
        wait_region sidebar-return-title sidebar-about-title same
        echo 'Verified sidebar page keys and matching destinations with Space and Return'

        # Unlike Ctrl+F, Tab reaches Search without opening the compact
        # menu. Keep the focused General row when only one pane fits.
        # Its left edge, badge and label stay in window coordinates.
        swaymsg -q seat seat0 cursor set 10 10
        region="252,418 180x36"
        grim -g "$region" "$dest/resize-idle.png"
        wtype -k Tab -k Down -k Down -k Down -k Down
        wait_region resize-wide resize-idle different
        swaymsg -q 'resize set width 360 px height 480 px, move position center'
        wait_for_size 360 480
        region="$((origin_x + 12)),$((origin_y + 252)) 180x36"
        wait_region resize-compact resize-wide same
        wtype -k space
        wait_region resize-open resize-compact different

        # Compare the compact headings independently of the device name,
        # asynchronous status and focus ring. Search has a separate Clear
        # button only while there is text in the field.
        heading="$((origin_x + 12)),$((origin_y + 39)) 220x20"
        region=$heading
        grim -g "$region" "$dest/page-general.png"
        wtype -k Tab -k space
        wait_region page-sidebar page-general different
        region="$((origin_x + 315)),$((origin_y + 67)) 28x24"
        grim -g "$region" "$dest/page-empty.png"
        wtype ge
        wait_region page-clear page-empty different
        wtype -k Tab -k space
        wait_region page-cleared page-empty same
        region=$heading
        wtype -k Escape
        wait_region page-restored page-general same

        # Menu, Back, System, Details, Language & Keyboard. Going back
        # from Language & Keyboard also enables Forward.
        wtype -k Tab -k Tab -k Tab -k Tab -k Tab -k space
        wait_region page-language page-general different
        wtype -k Tab -k Tab -k space
        wait_region page-back page-general same
        wtype -k Tab -k Tab -k Tab -k space
        wait_region page-forward page-language same
        wtype -k Tab -k Tab -k Return
        wait_region page-return page-general same
        echo 'Verified Space on Settings, Clear, a General link, Back and Forward'

        swaymsg -q 'resize set width 800 px height 500 px, move position center'
        wait_for_size 800 500
        region="502,196 230x26"
        wait_region resize-title sidebar-general-title same
        echo 'Verified focused Settings row across a resize and activation in compact mode'

        # Network fits two rows under a pair of summary cards. Wait for
        # both counts and both addresses, not just a change of page.
        network_open=$(python3 -c 'import time; print(time.monotonic())')
        swaymsg -q seat seat0 cursor set 320 380
        swaymsg -q 'seat seat0 cursor press button1; seat seat0 cursor release button1'
        swaymsg -q seat seat0 cursor set 700 422
        wait_fixture_rows network
        grim -g "502,230 526x72" "$dest/network-summary.png"
        region="502,314 526x114"
        grim -g "$region" "$dest/network-first.png"
        check_finger_step network
        check_mouse_step network "502,314 360x63" "700 422" "700 422"
        wtype -k Page_Down
        wait_region network-second network-first rows
        echo up >&"${POINTER[1]}"
        wait_region network-up network-first same
        # Nine addresses, two cards at a time. Drag to the last full
        # viewport and back. Keep the pointer out of the sample so that
        # a cursor change by itself cannot satisfy the comparison.
        region="502,314 180x114"
        grim -g "$region" "$dest/address-start.png"
        swaymsg -q 'seat seat0 cursor set 1031 326; seat seat0 cursor press button1'
        drag_by 111
        wait_region address-bottom address-start rows
        drag_by -12
        wait_region address-beyond address-bottom same
        drag_by -99
        wait_region address-back address-start same
        swaymsg -q 'seat seat0 cursor release button1; seat seat0 cursor set 700 422'
        # Page Down can show the ninth card on its own. Pull back from
        # there, then reverse. The last row must return to the same spot.
        previous=address-start
        for page in 2 3 4; do
            wtype -k Page_Down
            wait_region "address-$page" "$previous" rows
            previous="address-$page"
        done
        wtype -k Page_Down
        wait_region address-last address-4 different
        python3 -B - "$dest" <<'PY'
from pathlib import Path
import sys
from PIL import Image

def row(name, y):
    with Image.open(Path(sys.argv[1]) / f"address-{name}.png") as frame:
        return frame.crop((8, y + 6, 146, y + 48)).convert("RGB").tobytes()

# The last full viewport contains row eight from page four followed
# by the only row from page five.
if row("bottom", 0) != row("4", 60) or row("bottom", 60) != row("last", 0):
    raise SystemExit("Dragging the Network scrollbar skipped a fixture address")
PY
        swaymsg -q 'seat seat0 cursor set 1031 416; seat seat0 cursor press button1'
        drag_by -35
        wait_region address-partway address-last different
        drag_by 35
        wait_region address-return address-last same
        drag_by -125
        wait_region address-top address-start same
        swaymsg -q 'seat seat0 cursor release button1; seat seat0 cursor set 700 422'
        echo 'Verified Network scrollbar at both ends and a round trip from a short last page'
        region="502,314 526x114"
        grim -g "502,230 526x72" "$dest/network-restored.png"
        cmp "$dest/network-summary.png" "$dest/network-restored.png"
        grep '^ip ' "$runtime/fixtures/calls" >"$dest/network-calls.txt"
        python3 - "$network_open" "$dest/network-calls.txt" <<'PY'
from pathlib import Path
import sys
import time

calls = Path(sys.argv[2]).read_text().splitlines()
limit = 1 + int((time.monotonic() - float(sys.argv[1])) / 3)
if calls != ["ip -brief address show"] * len(calls) or not 1 <= len(calls) <= limit:
    raise SystemExit(f"Unexpected Network queries while scrolling: {calls}")
PY
        echo 'Verified touchpad and wheel movement under the Network summary'

        # Focus Next by clicking through to the second pair. Compare
        # each Space press with the address titles from Page Down and
        # the unscrolled list. The middle pages have all three buttons.
        region="502,314 180x114"
        swaymsg -q 'seat seat0 cursor set 760 493; seat seat0 cursor press button1; seat seat0 cursor release button1'
        swaymsg -q seat seat0 cursor set 700 422
        wait_region list-second address-2 same
        wtype -k space
        wait_region list-next address-3 same
        wtype -M shift -k Tab -m shift -k space
        wait_region list-previous address-2 same
        wtype -k Tab -k Tab -k space
        wait_region list-refresh address-start same
        echo 'Verified Space on Next, Previous and Refresh with Network addresses'

        mkdir -p "$runtime/.config/finn"
        prefs="$runtime/.config/finn/settings"
        printf 'pointer_speed=1.00\ncustom=retained\n' >"$prefs"
        # Search can return before Appearance has presented its switch.
        # After the click, the file can also change before the switch
        # accepts the opposite action. Wait for its track and knob.
        wait_control() {
            python3 -B - "$dest" "$1" <<'PY'
import io
from pathlib import Path
import subprocess
import sys
import time
from PIL import Image

folder, state = Path(sys.argv[1]), sys.argv[2]
previous = None
stable = 0
if state == "drag-held":
    # Sway can report the new window title before presenting the new
    # percentage. English, German and Turkish format 300% differently.
    with Image.open(folder / "drag-conflict.png") as prior:
        previous = prior.convert("RGB").tobytes()
until = time.monotonic() + 20
while time.monotonic() < until:
    data = subprocess.check_output(["grim", "-g", "502,230 526x90", "-"], timeout=5)
    with Image.open(io.BytesIO(data)) as image:
        card = image.convert("RGB")
    if state == "pointer-conflict":
        # The conflict page replaces the track with a red heading.
        alert = card.crop((0, 44, 260, 70))
        pixels = (alert.getpixel((x, y)) for y in range(alert.height) for x in range(alert.width))
        if sum(r > max(g, b) + 45 for r, g, b in pixels) > 40:
            (folder / "pointer-conflict.png").write_bytes(data)
            break
        time.sleep(0.12)
        continue
    if state.startswith("drag-"):
        # Entry can still show search or a pending read. Wait for the
        # enabled track, its position and the percentage in one frame.
        start, middle, end = (card.getpixel((x, 56)) for x in (268, 320, 415))
        half = state in ("drag-start", "drag-reverted", "drag-restored")
        if half:
            ready = min(middle) > 225 and max(end) < 175 and max(end) - min(end) < 20
        elif state == "drag-reloaded":
            # At 65% the center is gray and the thumb is left of center.
            ready = min(card.getpixel((282, 56))) > 225 and max(middle) < 175
        else:
            ready = middle[2] - middle[0] > 90 and end[2] - end[0] > 90
        value = card.crop((476, 45, 518, 67))
        low, high = value.convert("L").getextrema()
        if (start[2] - start[0] > 90 and ready and high - low > 85
                and value.tobytes() != previous):
            value.save(folder / f"{state}.png")
            break
        time.sleep(0.12)
        continue
    left, right = (card.getpixel((x, 20)) for x in (482, 504))
    off = min(left) > 225 and max(right) < 175 and max(right) - min(right) < 20
    on = left[2] - left[0] > 90 and max(right) - min(right) < 20
    # The track can already be on while the pointer highlight is
    # fading. Sample the whole card until three successive frames
    # agree. Losing the requested position starts the count over.
    if (state == "on" and on) or (state == "off" and off):
        pixels = card.tobytes()
        stable = stable + 1 if pixels == previous else 1
        previous = pixels
        if stable >= 3:
            (folder / f"switch-{state}.png").write_bytes(data)
            break
    else:
        previous = None
        stable = 0
    time.sleep(0.12)
else:
    name = state if state.startswith(("drag-", "pointer-")) else f"switch-{state}"
    (folder / f"{name}-last.png").write_bytes(data)
    raise RuntimeError(f"Missing Settings control in state {state}")
PY
        }
        swaymsg -q seat seat0 cursor set 160 120
        wtype -M ctrl -k f -m ctrl -s 250 appearance -k Return
        wait_control off
        swaymsg -q seat seat0 cursor set 990 250
        swaymsg -q seat seat0 cursor press button1
        swaymsg -q seat seat0 cursor release button1
        swaymsg -q seat seat0 cursor set 160 120
        for _ in {1..60}; do
            if grep -qx 'high_contrast=1' "$prefs"; then break; fi
            sleep .1
        done
        grep -qx 'high_contrast=1' "$prefs"
        wait_control on
        wtype -P space -s 1800 -p space &
        held=$!
        for _ in {1..60}; do
            if grep -qx 'high_contrast=0' "$prefs"; then break; fi
            sleep .05
        done
        # Keep the first replacement inode open to detect further saves,
        # including an even number of accidental toggles.
        exec {saved}<"$prefs"
        grep -qx 'high_contrast=0' <&"$saved"
        wait "$held"
        sleep .8
        [[ $prefs -ef /proc/$$/fd/$saved ]] || { echo 'Switch repeated while held' >&2; exit 1; }
        exec {saved}<&-
        echo 'Verified a held Space saves the Settings switch exactly once'
        cp "$prefs" "$runtime/before"
        wtype -M ctrl -k f -m ctrl -s 150 mouse -k Return
        # Keep the pointer off the thumb until its frame is visible.
        wait_control drag-start
        settings_title() {
            swaymsg -rt get_tree | python3 -c '
import json, sys
def visit(node):
    if node.get("app_id") == "finn-settings-native" and node.get("focused"):
        print(node["name"])
    for child in node["nodes"] + node["floating_nodes"]:
        visit(child)
visit(json.load(sys.stdin))'
        }
        wait_settings_title() {
            for _ in {1..100}; do
                if [[ $(settings_title) == "$1" ]]; then return; fi
                sleep .1
            done
            echo "Missing focused Settings title $1" >&2
            exit 1
        }
        for action in cancel conflict apply; do
            swaymsg -q seat seat0 cursor set 826 286
            swaymsg -q seat seat0 cursor press button1
            # Keep the cursor out of the percentage crop.
            echo drag >&"${POINTER[1]}"
            wait_control "drag-$action"
            if cmp -s "$dest/drag-$action.png" "$dest/drag-start.png"; then
                echo "Speed preview did not change for $action" >&2
                exit 1
            fi
            cmp "$prefs" "$runtime/before"
            if [[ $action == cancel ]]; then
                wtype -k Escape
                wait_control drag-reverted
                cmp "$dest/drag-reverted.png" "$dest/drag-start.png"
            elif [[ $action == conflict ]]; then
                # A single MCP click cannot straddle an external edit.
                # Keep the press down until a new title proves a preference
                # check ran with the replacement file in place.
                sed 's/^pointer_speed=1\.00$/pointer_speed=0.65/' "$runtime/before" >"$runtime/other"
                grep -qx 'pointer_speed=0\.65' "$runtime/other"
                cp "$runtime/other" "$prefs"
                locale_file="$runtime/.config/finn/locale.conf"
                title=$(settings_title)
                [[ -n $title && ! -e $locale_file ]]
                if [[ $title == Einstellungen ]]; then
                    printf 'LANG=tr_TR.UTF-8\n' >"$locale_file"
                    wait_settings_title Ayarlar
                else
                    printf 'LANG=de_DE.UTF-8\n' >"$locale_file"
                    wait_settings_title Einstellungen
                fi
                wait_control drag-held
                cmp "$prefs" "$runtime/other"
            else
                cmp "$dest/drag-apply.png" "$dest/drag-cancel.png"
            fi
            swaymsg -q seat seat0 cursor release button1
            if [[ $action == cancel ]]; then
                sleep .3
                cmp "$prefs" "$runtime/before"
            elif [[ $action == conflict ]]; then
                wait_control pointer-conflict
                cmp "$prefs" "$runtime/other"
                rm "$locale_file"
                wait_settings_title "$title"
                wtype -k F5
                wait_control drag-reloaded
                cmp "$prefs" "$runtime/other"
                cp "$runtime/before" "$prefs"
                wait_control drag-restored
                cmp "$dest/drag-restored.png" "$dest/drag-start.png"
                echo 'Verified held pointer conflict, refresh and external restoration'
            fi
        done
        for _ in {1..50}; do
            if grep -qx 'pointer_speed=3\.00' "$prefs"; then break; fi
            sleep .1
        done
        grep -qx 'pointer_speed=3\.00' "$prefs"
        grep -qx 'custom=retained' "$prefs"
        echo 'Verified slider preview, cancellation and clamped save on release'

        # The sidebar field starts its text at x=287 on this output.
        region="456,236 16x16"
        grim -g "$region" "$dest/search-empty.png"
        wtype -M ctrl -k f -m ctrl -s 300 'café nord 42' -s 600 -M ctrl -k a -m ctrl
        # Verify the entire line before the double click. Under emulation
        # a delayed frame can otherwise leave the old hit map in place.
        expect_copy 'café nord 42'
        check_copy_focus
        wait_region search-loaded search-empty different
        # A clipboard transfer can finish while the previous selection
        # is still on screen. Wait for the field to settle before keeping
        # a frame, including on slower emulated clients.
        region="252,230 226x30"
        expected_frame() {
            python3 -B - "$1" "$2" <<'PY'
from PIL import Image
import sys

with Image.open(sys.argv[1]) as frame:
    if sys.argv[2] == "preedit":
        # The field at (252,230) has a blue underline below its draft.
        # A bare caret or the earlier selection can also be stable.
        text = frame.convert("RGB")
        row = (text.getpixel((x, 23)) for x in range(35, 135))
        sys.exit(sum(r < 100 and g >= r + 30 and b >= g + 40 for r, g, b in row) < 4)
    if sys.argv[2] in ("switch-on", "switch-off"):
        # Geometry can change before Settings redraws. A busy switch
        # also dims before its thumb moves. Check the actual thumb.
        light = frame.convert("L")
        x, y = light.width // 4, light.height // 2
        delta = light.getpixel((x, y)) - light.getpixel((3 * x, y))
        sys.exit(delta < 80 if sys.argv[2] == "switch-off" else delta > -80)
    if sys.argv[2] in ("typed-left", "typed-right", "inner-word"):
        # Check the top of the highlight, above the glyphs. A previous
        # selection can remain stable well after Copy reaches the reader.
        line = frame.convert("RGB")
        row = (line.getpixel((x, 8)) for x in range(35, 194))
        blue = [x for x, (r, g, b) in enumerate(row, 35) if g >= r + 14 and b >= g + 16]

        def ink(start, end):
            return any(max(line.getpixel((x, y))) < 140
                       for x in range(start, end) for y in range(8, 23))

        if sys.argv[2] == "inner-word":
            # The word is one span with unselected text on both sides.
            # A stable split highlight can still be the previous Shift+Home.
            sys.exit(not (len(blue) >= 18 and blue[-1] - blue[0] + 1 == len(blue)
                          and ink(35, blue[0]) and ink(blue[-1] + 1, 194)))
        # Only the caret should remain blue. Arabic and Hebrew
        # start on the right, CJK and Latin on the left.
        start = ink(35, 51) if sys.argv[2] == "typed-left" else ink(172, 190)
        sys.exit(not (1 <= len(blue) <= 3 and start))
    # A stationary caret can precede the selection for several samples.
    # Exclude the blue border and icons when checking the selection fill.
    text = frame.crop((35, 6, 170, 24)).convert("RGB")
    colors = text.getcolors(text.width * text.height)
    selected = sum(n for n, (r, g, b) in colors
                   if r >= 150 and g >= r + 14 and b >= g + 16)
    if sys.argv[2] == "full-line":
        # The prior short Hebrew selection only fills the right edge.
        sys.exit(selected < 1500)
    sys.exit(selected < 40)
PY
        }
        capture_change() {
            local capture="$dest/$1.png" baseline=${2:-} stable=0 kind=${3:-selection}
            local sample="$runtime/sample.png"
            grim -g "$region" "$capture"
            for _ in {1..35}; do
                sleep .2
                grim -g "$region" "$sample"
                if cmp -s "$capture" "$sample"; then
                    stable=$((stable + 1))
                    if ((stable >= 3)) && { [[ -z $baseline ]] || ! cmp -s "$capture" "$dest/$baseline.png"; }; then
                        if [[ $kind == surface ]] || expected_frame "$capture" "$kind"; then
                            return
                        fi
                        stable=0
                    fi
                else
                    stable=0
                    mv "$sample" "$capture"
                fi
            done
            echo "Region did not settle after $1" >&2
            exit 1
        }
        capture_change search-all
        # Save the empty results behind the area the edit menu will cover.
        grim -g '333,321 108x55' "$dest/edit-filtered.png"
        click_text() {
            swaymsg -q seat seat0 cursor press button1
            swaymsg -q seat seat0 cursor release button1
        }
        double_click_text() {
            # A loaded compositor can take longer than the 400 ms
            # double-click interval to process four separate IPC calls.
            # Keep two distinct presses and releases in a single request.
            local click='seat seat0 cursor press button1; seat seat0 cursor release button1'
            swaymsg -q "$click; $click"
        }
        swaymsg -q seat seat0 cursor set 298 245
        double_click_text
        expect_copy 'café'
        capture_change word search-all
        wtype 'ice'
        # The drag must use the shorter replacement's hit map. A fixed
        # delay can leave the pointer over the previous UTF-8 offsets.
        capture_change replacement word surface
        swaymsg -q seat seat0 cursor set 414 245
        swaymsg -q seat seat0 cursor press button1
        echo select >&"${POINTER[1]}"
        read -r -t 5 -u "${POINTER[0]}" moved
        [[ $moved == MOVED ]]
        swaymsg -q seat seat0 cursor release button1
        expect_copy 'ice nord 42'
        capture_change line word
        click_text
        wtype 'a' -k End -M ctrl -M shift -k Left -m shift -m ctrl
        expect_copy '42'
        wtype -M ctrl -k BackSpace -k a -m ctrl
        expect_copy 'aice nord '
        grep -qx 'custom=retained' "$prefs"
        echo 'Verified pointer word selection, reverse drag, insertion and keyboard word editing'

        # Check the exact offer, including both trailing spaces. Separators
        # in a proxy URL form a separate step from the following hostname.
        wtype -M ctrl -k a -m ctrl -s 200 'red  green blue' -k Home -M ctrl -M shift -k Right -m shift -m ctrl
        expect_copy 'red  '
        wtype -k Home -M ctrl -k Delete -k a -m ctrl
        expect_copy 'green blue'
        wtype -M ctrl -k a -m ctrl -s 200 'proxy_2://host.io' -k Home -M ctrl -k Right -M shift -k Right -m shift -m ctrl
        expect_copy '://'
        wtype -M ctrl -k BackSpace -k a -m ctrl
        expect_copy 'proxy_2host.io'
        echo 'Verified word navigation, trailing spaces and protocol separators'

        wtype -M ctrl -k a -m ctrl -s 200 'I’m here'
        capture_change apostrophe line typed-left
        swaymsg -q seat seat0 cursor set 290 245
        double_click_text
        expect_copy 'I’m'
        # Return to the left of the glyphs so the pointer does not
        # obscure the first selected letter or the next typed sample.
        swaymsg -q seat seat0 cursor set 277 245
        capture_change apostrophe-word apostrophe
        wtype -k BackSpace -M ctrl -k a -m ctrl
        expect_copy ' here'
        echo 'Verified double-click and deletion across a curly apostrophe'

        if [[ ${FINN_TEST_NOTO:-0} == 1 ]]; then
            wtype -M ctrl -k a -m ctrl -s 200 '漢字日本語 Café'
            capture_change cjk line typed-left
            # Two full-width glyphs at the 12px label size after x=287.
            swaymsg -q seat seat0 cursor set 311 245
            click_text
            wtype -M shift -k Home -m shift
            expect_copy '漢字'
            wtype -M ctrl -k a -m ctrl -s 200 'مرحبا بالعالم'
            capture_change arabic cjk typed-right
            # The right edge of an RTL line maps to logical Home.
            swaymsg -q seat seat0 cursor set 447 245
            click_text
            wtype -M shift -k End -m shift
            expect_copy 'مرحبا بالعالم'
            echo 'Verified CJK glyph advances and Arabic caret direction'

            split_highlight() {
                # Sample the upper edge of the fill away from glyphs and the border.
                # Both selected regions must be visible with unselected text in between.
                python3 -B - "$1" <<'PY'
from itertools import groupby
from PIL import Image
import sys

with Image.open(sys.argv[1]) as frame:
    row = frame.convert("RGB").crop((35, 8, 194, 9))
    colors = (row.getpixel((x, 0)) for x in range(row.width))
    selected = (g >= r + 14 and b >= g + 16 for r, g, b in colors)
    pieces = [(on, len(list(group))) for on, group in groupby(selected)]
    widths = [n for on, n in pieces if on and n >= 4]
    if len(widths) != 2 or not any(not on and n >= 6 for on, n in pieces[1:-1]):
        raise SystemExit(f"Expected two selection regions, got {pieces}")
PY
            }
            wtype -M ctrl -k a -m ctrl -s 250 'ABC אבג XYZ'
            capture_change mixed arabic typed-left
            # Hit the two interior boundaries of the reversed Hebrew run.
            # The first logical letter is on the right of the other two.
            swaymsg -q seat seat0 cursor set 325 245
            click_text
            wtype -M shift -k Home -m shift
            expect_copy 'ABC א'
            swaymsg -q seat seat0 cursor set 1 1
            capture_change mixed-selection mixed
            split_highlight "$dest/mixed-selection.png"
            swaymsg -q seat seat0 cursor set 318 245
            click_text
            wtype -M shift -k Home -m shift
            expect_copy 'ABC אב'
            sleep .5
            swaymsg -q seat seat0 cursor set 321 245
            double_click_text
            # Verify the new word highlight is on screen before sending
            # the copy shortcut from a separate virtual input device.
            swaymsg -q seat seat0 cursor set 1 1
            capture_change mixed-word mixed-selection inner-word
            expect_copy 'אבג'
            wtype -M ctrl -k a -m ctrl -s 250 'אבג ABC 12'
            capture_change mixed-rtl mixed-word typed-right
            # The Latin word remains left-to-right inside the right-aligned paragraph.
            swaymsg -q seat seat0 cursor set 393 245
            click_text
            wtype -M shift -k Home -m shift
            expect_copy 'אבג A'
            swaymsg -q seat seat0 cursor set 1 1
            capture_change mixed-rtl-selection mixed-rtl
            split_highlight "$dest/mixed-rtl-selection.png"
            echo 'Verified mixed-direction selection, word boundaries and logical clipboard order'

            # A hidden leading Hebrew word still determines the direction.
            # Home and End should restore the same full numeric run without a jump.
            wtype -M ctrl -k a -m ctrl -s 250 'שלום' -s 650 -k Home -k Left -M shift -k End -m shift
            expect_copy 'לום'
            wtype -M ctrl -k a -m ctrl -s 200 -k Right -M shift -k End -m shift
            expect_copy 'שלום'
            # Key delivery and presentation are independent. A timed capture
            # can end at 16 and mistake the last four numbers for Home.
            rtl_line='אבג 01 02 03 04 05 06 07 08 09 10 11 12 13 14 15 16 17 18 19 20'
            wtype -M ctrl -k a -m ctrl -s 250 "$rtl_line" -M ctrl -k a -m ctrl
            expect_copy "$rtl_line"
            capture_change rtl-selected mixed-rtl-selection full-line
            wtype -k End
            capture_change rtl-end rtl-selected surface
            wtype -k Home
            wait_region rtl-home rtl-end different
            wtype -k End
            wait_region rtl-restored rtl-end same
            swaymsg -q seat seat0 cursor set 294 245
            click_text
            wtype -M shift -k End -m shift
            expect_copy '0'
            swaymsg -q seat seat0 cursor set 1 1
            capture_change rtl-final-digit rtl-restored
            echo 'Verified RTL arrows, scroll restoration and final number selection'
        fi

        # The popup is a layer within the Settings window. Wait for it to
        # reach the output before clicking. Avoid the blinking field caret.
        edit_popup() {
            region='333,321 108x55'
            if [[ $2 == select-and-open ]]; then
                wait_region "$1-base" edit-filtered same
            else
                grim -g "$region" "$dest/$1-base.png"
            fi
            if [[ $2 == pointer ]]; then
                swaymsg -q seat seat0 cursor set 310 245
                swaymsg -q seat seat0 cursor press button3
                swaymsg -q seat seat0 cursor release button3
                swaymsg -q seat seat0 cursor set 1 1
            elif [[ $2 == select-and-open ]]; then
                # The selection and menu request can precede the same paint.
                wtype -M ctrl -k a -m ctrl -M shift -k F10 -m shift
            else
                wtype -M shift -k F10 -m shift
            fi
            capture_change "$1" "$1-base" surface
        }
        edit_click() {
            swaymsg -q seat seat0 cursor set "$1" "$2"
            click_text
            swaymsg -q seat seat0 cursor set 1 1
        }
        # A slow client can still show matches for the first letter after
        # wtype finishes. Wait for the edited field and its results before
        # taking the menu dismissal baseline.
        wtype -M ctrl -k a -m ctrl -s 250 'café 86'
        region="252,230 226x30"
        capture_change edit-text '' typed-left
        edit_popup edit-copy select-and-open
        # Space invokes Copy. Repeats after dismissal must leave the
        # selected text intact for the edit and independent Cut below.
        expect_transfer Copy 'café 86' wtype -k Down -k Down -P space -s 1400 -p space
        wait_region edit-copied edit-copy-base same
        wtype -k End -s 150 Z
        edit_popup edit-select pointer
        edit_click 360 373
        wait_region edit-selected edit-select-base same
        edit_popup edit-cut pointer
        expect_transfer Cut 'café 86Z' edit_click 360 266
        # Paste into a different value so a missing Cut or a stale offer
        # cannot satisfy the independent reader's final assertion.
        wtype -s 350 X
        # Cut briefly restores the unfiltered sidebar. Wait until the new
        # query has cleared the rows behind the popup before taking its
        # baseline. The clipboard offer alone cannot confirm presentation.
        wait_region edit-query edit-cut-base same
        edit_popup edit-paste pointer
        edit_click 360 330
        wait_region edit-pasted edit-paste-base same
        wtype -s 550 -k End -s 150 Q -s 550
        edit_popup edit-dismiss keyboard
        edit_click 462 245 # The click over Clear only dismisses the popup.
        wait_region edit-dismissed edit-dismiss-base same
        wtype -M ctrl -k a -m ctrl -s 250
        expect_copy 'Xcafé 86ZQ'
        echo 'Verified edit menu focus, dismissal, Select All, Cut, Paste and keyboard Copy'

        # The final keystroke, the menu paste and the preceding typing
        # are separate edits. Each copy must replace a different offer.
        wtype -M ctrl -k z -m ctrl -s 200 -M ctrl -k a -m ctrl
        expect_copy 'Xcafé 86Z'
        wtype -M ctrl -k z -m ctrl -s 200 -M ctrl -k a -m ctrl
        expect_copy X
        wtype -M ctrl -M shift -k z -m shift -m ctrl -s 200 -M ctrl -k a -m ctrl
        expect_copy 'Xcafé 86Z'
        wtype -M ctrl -k y -m ctrl -s 200 -M ctrl -k a -m ctrl
        expect_copy 'Xcafé 86ZQ'
        region="252,230 226x30"
        wtype 'aBirdZ' -k Left -M shift -k Left -k Left -k Left -k Left -m shift
        capture_change undo-before line inner-word
        wtype 'sea' -s 200 -M ctrl -k z -m ctrl
        expect_copy Bird
        wait_region undo-selection undo-before same
        wtype 'sky' -M ctrl -k y -k a -m ctrl
        expect_copy askyZ
        echo 'Verified grouped typing, selection recovery, paste, redo and branching after undo'

        # Holding a paste chord must not insert copies or cancel the
        # transfer. A repeating Cut must not consume the trailing Z.
        expect_transfer Ctrl+Insert abc wtype 'abc' -M ctrl -k a -k Insert -m ctrl
        wtype 'XZ' -k Left -M shift -P Insert -s 1400 -p Insert -m shift
        wtype -M ctrl -k a -m ctrl
        expect_copy XabcZ
        # Release Shift first. The rest of the same press is still Cut.
        expect_transfer Shift+Delete abc wtype -k End -k Left -M shift -k Left -k Left -k Left \
            -P Delete -s 750 -m shift -s 850 -p Delete
        wtype -M ctrl -k a -m ctrl
        expect_copy XZ
        wtype -k End -k Left -M shift -k Delete -m shift
        expect_offer XZ
        wtype -M ctrl -k a -m ctrl
        expect_copy X
        echo 'Verified held Insert and Delete shortcuts and unselected forward deletion'

        # Keep one clipboard transfer open across key repeats. The source
        # writes its payload but withholds EOF until after key release.
        (
            coproc OWNER { exec "$runtime/seat"; }
            owner=$OWNER_PID
            trap 'kill "$owner" 2>/dev/null || true; wait "$owner" || true' EXIT
            reply() {
                local line
                if [[ -n $1 ]]; then echo "$1" >&"${OWNER[1]}"; fi
                read -r -t 5 -u "${OWNER[0]}" line
                if [[ ! $line =~ ^$2$ ]]; then
                    echo "Delayed paste expected $2, received $line" >&2
                    exit 1
                fi
            }
            reply '' READY
            reply STATUS 'STATUS focused=1 .*'
            reply 'CLAIM 44756e65' 'CLAIMED .*'
            swaymsg -q "[pid=$client] focus"
            wait_for_size 800
            expect_offer Dune
            # The readiness check above reads the source once.
            reply STATUS 'STATUS focused=0 .* sends=1 .*'
            reply HOLD_NEXT HOLDING
            wtype -k End -s 200 -M ctrl -P v -s 1000 -p v -m ctrl
            reply HELD OPEN
            reply STATUS 'STATUS .* sends=2 .*'
            # Sample the inserted suffix, clear of both caret positions.
            region="$((origin_x + 60)),$((origin_y + 70)) 20x16"
            grim -g "$region" "$dest/paste-waiting.png"
            reply RELEASE RELEASED
            wait_region paste-complete paste-waiting different
            wtype -M ctrl -k a -m ctrl
            expect_copy XDune
        )
        wtype -M ctrl -k z -k a -m ctrl
        # Undo leaves X selected and XDune on the clipboard. Extra
        # command modifiers must preserve both. Keep Backspace down
        # while releasing its modifiers to exercise key repeat too.
        wtype -M ctrl -M alt -k x -m alt -M logo -k v -m ctrl \
            -M alt -P BackSpace -s 250 -m alt -m logo -s 950 -p BackSpace
        expect_offer XDune
        expect_copy X
        echo 'Verified one delayed paste across Ctrl+V repeats and one undo'
        echo 'Verified mixed shortcuts preserve the clipboard, selection and text'

        if [[ ${FINN_TEST_PRIMARY:-0} == 1 ]]; then
            # The regular clipboard still contains X. Supply a distinct
            # primary value on this private seat and leave both offers live.
            wl-copy -p -f 'MIDDLE' &
            primary_owner=$!
            for _ in {1..30}; do
                if [[ $(timeout 1 wl-paste -np) == MIDDLE ]]; then break; fi
                sleep .1
            done
            [[ $(timeout 1 wl-paste -np) == MIDDLE ]]
            region="252,230 226x30"
            wtype -M ctrl -k a -m ctrl -s 200 'test abc' -M shift -k Left -k Left -k Left -m shift
            capture_change primary-selected line
            middle_click() {
                swaymsg -q seat seat0 cursor set "$1" 245
                swaymsg -q seat seat0 cursor press button2
                swaymsg -q seat seat0 cursor release button2
                swaymsg -q seat seat0 cursor set 1 1
            }
            middle_click 267 # Search icon
            sleep .5
            wait_region primary-icon primary-selected same
            middle_click 304 # Between the s and t, outside the selected abc
            capture_change primary-inserted primary-selected surface
            expect_offer X
            [[ $(timeout 1 wl-paste -np) == MIDDLE ]]
            wtype -M ctrl -k a -m ctrl
            expect_copy 'tesMIDDLEt abc'
            wtype -M ctrl -k z -m ctrl
            expect_copy abc
            wait_region primary-undo primary-selected same
            kill "$primary_owner"
            wait "$primary_owner" || true
            primary_owner=
            echo 'Verified primary insertion at the click, clipboard isolation and undo'
        fi

        if [[ ${FINN_TEST_IME:-0} == 1 ]]; then
            # Space can finish a dead-key sequence or be the first symbol
            # after Compose. Only the completed sequence inserts text.
            wtype -M ctrl -k a -m ctrl -s 120 'A' -k dead_circumflex -k space \
                -k space -k dead_acute -k e -k Multi_key -k space -k minus 'Z' \
                -s 220 -M ctrl -k a -m ctrl
            expect_copy 'A^ é~Z'
            echo 'Verified dead keys, Compose and plain Space'

            region="252,230 226x30"
            wtype -M ctrl -k a -m ctrl -s 200 'aBirdZ' -k Left -M shift -k Left -k Left -k Left -k Left -m shift -s 850
            expect_copy Bird
            capture_change ime-selected line
            wait_for_input_method ACTIVE
            input_step preview ACTIVE
            wait_region ime-preview ime-selected different
            input_step clear ACTIVE
            wait_region ime-cancel ime-selected same
            input_step hide ACTIVE
            wait_region ime-hidden ime-selected different
            wtype -k Escape
            wait_region ime-escape ime-selected same
            # Opening the popup clears the draft and disconnects the field.
            # An input method must not be able to commit into a menu.
            input_step preview ACTIVE
            wait_region ime-before-menu ime-preview same
            edit_popup edit-composing pointer
            wait_for_input_method INACTIVE
            input_step commit INACTIVE
            wtype -k Escape
            wait_region edit-closed edit-composing-base same
            region="252,230 226x30"
            wait_region ime-after-menu ime-selected same
            wait_for_input_method ACTIVE
            input_step preview ACTIVE
            wait_region ime-retry ime-preview same
            input_step commit ACTIVE
            wait_region ime-commit ime-preview different
            wtype -M ctrl -k a -m ctrl -s 300
            expect_copy 'a東京Z'
            wtype -M ctrl -k z -m ctrl
            expect_copy Bird
            wait_region ime-undo ime-selected same
            wtype -M ctrl -M shift -k z -m shift -m ctrl -s 200 -M ctrl -k a -m ctrl
            expect_copy 'a東京Z'
            input_step invalid ACTIVE
            # Change the selection so a stale clipboard offer cannot pass.
            wtype -s 400 -k End -M shift -k Left -k Left -k Left -m shift
            expect_copy '東京Z'
            input_step preview ACTIVE
            wtype -s 450 -k Tab
            wait_for_input_method INACTIVE
            input_step commit INACTIVE
            wtype -M ctrl -k f -m ctrl
            wait_for_input_method ACTIVE
            expect_copy 'a東京Z'
            echo 'Verified input method preview, cancellation, replacement, validation and focus loss'
            input_step clusters ACTIVE
            wtype -s 950 -k Left -M shift -k Left -m shift
            expect_copy '👩🏽‍💻'
            capture_change grapheme-joined ime-commit
            wtype -k BackSpace -M shift -k Left -m shift
            expect_copy '🇹🇷'
            capture_change grapheme-flag grapheme-joined
            wtype -k Left -k Delete -M shift -k Left -m shift
            expect_copy $'e\u0301'
            capture_change grapheme-accent grapheme-flag
            wtype -k Right -k BackSpace -M ctrl -k a -m ctrl
            expect_copy 'aZ'
            echo 'Verified grapheme selection and deletion of joined emoji, flags and accents'

            # Fcitx can commit the previous syllable and immediately
            # start another draft. Space then arrives as a normal key.
            wtype 'sf' -k Left -M shift -k Left -m shift
            expect_copy s
            capture_change hangul-selected
            input_step han-draft ACTIVE
            capture_change hangul-first hangul-selected preedit
            input_step clear ACTIVE
            wait_region hangul-cancel hangul-selected same
            input_step han-draft ACTIVE
            wait_region hangul-again hangul-first same
            input_step han ACTIVE
            input_step geul-draft ACTIVE
            capture_change hangul-next hangul-first preedit
            expect_offer s "$copy_source"
            input_step geul ACTIVE
            wtype -k space -M ctrl -k a -m ctrl
            expect_copy '한글 f'
            for previous in '한글f' '한f'; do
                wtype -M ctrl -k z -k a -m ctrl
                expect_copy "$previous"
            done
            wtype -M ctrl -k z -m ctrl
            expect_copy s
            wait_region hangul-undo hangul-selected same
            for revised in '한f' '한글f' '한글 f'; do
                wtype -M ctrl -M shift -k z -m shift -k a -m ctrl
                expect_copy "$revised"
            done
            echo 'Verified consecutive Hangul commits, cancellation, selection and separate undo steps'
        fi

        # A small tiled output can configure clients below the requested
        # minimum. Match the 400×350 logical size seen at 2× on offscreen Qt.
        # Resizing with an outstanding search can open the compact
        # results panel instead of the Mouse & Touchpad page.
        wtype -k Escape
        region="456,236 16x16"
        wait_region search-dismissed search-empty same
        swaymsg -q 'output * resolution 800x700 scale 2'
        swaymsg -q 'floating disable'
        wait_for_size 400
        swaymsg -q seat seat0 cursor set 140 130
        region="353,263 27x11"
        capture_change fitted-switch-on "" switch-on
        grim "$dest/fitted-before.png"
        grim -g '20,300 45x15' "$dest/fitted-refresh.png"
        swaymsg -q seat seat0 cursor set 364 268
        click_text
        swaymsg -q seat seat0 cursor set 140 130
        for _ in {1..60}; do
            if grep -qx 'natural_scroll=0' "$prefs"; then break; fi
            sleep .1
        done
        grep -qx 'natural_scroll=0' "$prefs" || { echo 'Fitted switch missed' >&2; exit 1; }
        grep -qx 'pointer_speed=3\.00' "$prefs"
        grep -qx 'custom=retained' "$prefs"
        # The file can be visible before Settings has presented the new
        # position. Wait for the track to change and Refresh to return.
        capture_change fitted-switch-off fitted-switch-on switch-off
        region="20,300 45x15"
        wait_region fitted-ready fitted-refresh same
        grim "$dest/fitted-mouse.png"
        kill "$client"
        wait "$client" || true
        # The previous pointer position is over MR in the tiled calculator.
        # Park it beside the keypad before launch, as for the result below.
        swaymsg -q seat seat0 cursor set 100 250
        copy_log="$dest/fitted-client.log"
        WAYLAND_DEBUG=client "$bin" >"$copy_log" 2>&1 &
        client=$!
        wait_for_size 380
        swaymsg -q 'floating disable'
        wait_for_size 400
        # Wait for the whole tiled frame, including its centered keypad.
        capture_calculation fitted-idle
        # Click 7 × 3 = using surface coordinates and read the result back.
        for xy in '141 206' '259 206' '220 285' '259 324'; do
            read -r key_x key_y <<< "$xy"
            swaymsg -q seat seat0 cursor set "$key_x" "$key_y"
            click_text
            sleep .2
        done
        expect_copy '21'
        swaymsg -q seat seat0 cursor set 100 250
        capture_calculation fitted-calculator
        echo 'Verified Settings and Calculator hit targets in a 400×350 tiled window'
    fi
fi
