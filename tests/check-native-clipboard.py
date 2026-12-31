#!/usr/bin/env python3
"""End-to-end Wayland clipboard transfer and ownership cleanup regression on Linux."""
import argparse
import contextlib
import os
from pathlib import Path
import re
import runpy
import select
import shutil
import subprocess
import sys
import tempfile
import time

WAYLAND_HARNESS = runpy.run_path(str(Path(__file__).with_name("check-native-wayland.py")))
TERMINAL_HARNESS = runpy.run_path(str(Path(__file__).with_name("check-native-terminal.py")))

process = WAYLAND_HARNESS["process"]
wait_until = WAYLAND_HARNESS["wait_until"]
connected = WAYLAND_HARNESS["connected"]
Desktop = WAYLAND_HARNESS["Desktop"]
click = WAYLAND_HARNESS["click"]
verify_trace = TERMINAL_HARNESS["verify_trace"]

UTF8_MIME = "text/plain;charset=utf-8"
READER_TITLE = "Clipboard Reader"
READER_SOURCE = Path(__file__).with_name("clipboard-reader.c")


def resolve_compiler(explicit):
    if explicit:
        return explicit
    env_cc = os.environ.get("CC")
    if env_cc:
        return env_cc
    for candidate in ("cc", "gcc", "clang"):
        found = shutil.which(candidate)
        if found:
            return found
    raise RuntimeError("No C compiler found to build tests/clipboard-reader.c")


def build_reader(compiler, dest):
    if not READER_SOURCE.is_file():
        raise RuntimeError(f"Missing clipboard reader source: {READER_SOURCE}")
    cmd = [
        compiler,
        "-std=c11",
        "-O2",
        "-Wall",
        "-Wextra",
        "-Werror",
        str(READER_SOURCE),
        "-o",
        str(dest),
    ]
    result = subprocess.run(cmd, capture_output=True, text=True)
    if result.returncode != 0:
        raise RuntimeError(
            f"Failed to compile {READER_SOURCE} with {compiler}:\n"
            f"{result.stdout}{result.stderr}"
        )
    return dest


def count_in(log_path, needle):
    if not log_path.exists():
        return 0
    return log_path.read_text(errors="replace").count(needle)


def wait_source_offer(log, previous, wait, missing):
    # A client logs set_selection before the compositor processes it.
    # Keep focus until the review compositor returns an offer to this
    # source. A previous offer, even with identical text, does not count.
    wait(lambda: count_in(log, ".set_selection(") > previous, missing)
    wait(lambda: ".selection(wl_data_offer" in
         log.read_text(errors="replace").rsplit(".set_selection(", 1)[-1],
         "The focused source did not receive the compositor's offer")


class ClipboardReader:
    def __init__(self, proc, diag):
        self.proc = proc
        self.diag = diag
        ready = self._readline("startup")
        if ready != "READY":
            raise RuntimeError(f"Unexpected clipboard-reader startup line '{ready}'\n{self.diag()}")

    def _readline(self, context):
        if not select.select([self.proc.stdout], [], [], 20)[0]:
            raise RuntimeError(f"Timed out waiting for clipboard-reader ({context})\n{self.diag()}")
        line = self.proc.stdout.readline()
        if not line:
            rc = self.proc.poll()
            raise RuntimeError(
                f"clipboard-reader closed stdout during {context} (rc={rc})\n{self.diag()}"
            )
        return line.rstrip("\r\n")

    def cmd(self, text):
        if self.proc.poll() is not None:
            raise RuntimeError(
                f"clipboard-reader exited before '{text}' (rc={self.proc.returncode})\n{self.diag()}"
            )
        print(text, file=self.proc.stdin, flush=True)
        return self._readline(text)

    def status(self):
        line = self.cmd("STATUS")
        if not line.startswith("STATUS "):
            raise RuntimeError(f"Malformed STATUS reply '{line}'\n{self.diag()}")
        fields = {}
        for token in line[7:].split():
            key, _, val = token.partition("=")
            fields[key] = val
        mimes = [] if fields.get("mimes", "-") == "-" else fields["mimes"].split(",")
        return dict(
            focused=fields["focused"] == "1",
            offer=int(fields["offer"]),
            has_source=fields["has_source"] == "1",
            cancelled=int(fields["cancelled"]),
            sends=int(fields["sends"]),
            mimes=mimes,
        )

    def read(self, mime=UTF8_MIME):
        line = self.cmd(f"READ {mime}")
        if line == "NO_OFFER":
            return None
        if line == "TIMEOUT":
            raise RuntimeError(f"Clipboard transfer timed out for {mime}\n{self.diag()}")
        if not line.startswith("DATA "):
            raise RuntimeError(f"Unexpected READ reply '{line}'\n{self.diag()}")
        payload = line[5:]
        return b"" if payload == "-" else bytes.fromhex(payload)

    def claim(self, text):
        encoded = text.encode("utf-8").hex() if text else "-"
        line = self.cmd(f"CLAIM {encoded}")
        if not line.startswith("CLAIMED "):
            raise RuntimeError(f"Unexpected CLAIM reply '{line}'\n{self.diag()}")
        return int(line.split()[1])

    def destroy_source(self):
        line = self.cmd("DESTROY_SOURCE")
        if line != "DESTROYED":
            raise RuntimeError(f"Unexpected DESTROY_SOURCE reply '{line}'\n{self.diag()}")

    def quit(self):
        line = self.cmd("QUIT")
        if line != "BYE":
            raise RuntimeError(f"Unexpected QUIT reply '{line}'\n{self.diag()}")
        rc = self.proc.wait(timeout=10)
        if rc != 0:
            raise RuntimeError(f"clipboard-reader exited with {rc}\n{self.diag()}")


def verify_tab_order(root, output, run, pointer, rect, settle, first):
    """Drag the active tab, then verify actual foreground input in visible order."""
    (root / "tab.py").write_text(r"""
import os, sys, tty
from pathlib import Path
tty.setraw(0)
number = sys.argv[1]
os.write(1, f'\x1b]2;Pane {number}\aPane {number}'.encode())
with (Path.home() / f'tab-{number}').open('xb', buffering=0) as out:
    while data := os.read(0, 1024):
        out.write(data)
        if b"!" in data:
            os.write(1, f'\x1b]2;Sync {number}\a'.encode())
""")
    x, y = rect["x"], rect["y"]

    def key(name, shift=False):
        modifiers = ["-M", "shift"] if shift else []
        run("wtype", "-M", "ctrl", *modifiers, "-k", name)
        time.sleep(max(settle, .5))

    def capture(name):
        run("grim", "-g", f'{x},{y} {rect["width"]}x{rect["height"]}', output / f"{name}.png")

    for index in (2, 3):
        key("t", True)
        run("wtype", f'exec python3 -B "$HOME/tab.py" {index}', "-k", "Return")
        wait_until((root / f"tab-{index}").exists, f"Missing foreground reader {index}")
    time.sleep(max(settle, .5))
    capture("before-drag")
    cursor = ("swaymsg", "-q", "seat", "seat0", "cursor")
    run(*cursor, "set", str(x + 341), str(y + 80))
    run(*cursor, "press", "button1")
    # Warping the cursor alone doesn't deliver motion during a grab.
    for _ in range(2):
        if pointer.cmd("select") != "MOVED":
            raise RuntimeError("Virtual pointer did not move during drag")
        time.sleep(.25)
    run(*cursor, "release", "button1")
    run(*cursor, "set", "1", "1")
    time.sleep(max(settle, .5))
    capture("reordered")

    # Visible order is now 3, 1, 2. Keep checking the original readers
    # even after their positions change or a neighbor is closed.
    run("wtype", "a")
    key("Tab")
    run("wtype", "b")
    key("Tab", True)
    run("wtype", "c")
    key("Page_Up")
    run("wtype", "d")
    # Closing the tab hangs up its PTY. Let the reader record the key
    # before that happens, then check the exact bytes after the close.
    wait_until(lambda: (root / "tab-2").stat().st_size, "No input in tab 2 before close")
    key("w", True)
    run("wtype", "e")
    time.sleep(max(settle, .5))
    capture("after-close")
    for path, expected in [("received", first + b"be"), ("tab-2", b"d"), ("tab-3", b"ac")]:
        data = (root / path).read_bytes()
        (output / f"order-{path}.bin").write_bytes(data)
        if data != expected:
            raise RuntimeError(f"{path} received {data!r}, expected {expected!r}")
    print("Verified tab drag, focus, cycling, wraparound and close on three PTYs")

    def edit(expected, name):
        run(*cursor, "set", str(x + 53), str(y + 80))
        # Keep process startup and IPC delays out of GTK's double-click
        # interval. These are still two complete clicks on the tab.
        click = "seat seat0 cursor press button1; seat seat0 cursor release button1"
        run("swaymsg", "-q", f"{click}; {click}")
        run(*cursor, "set", "1", "1")
        time.sleep(max(settle, .5))
        capture(name)
        # The name field selects its contents when opened. Read that
        # selection on the private seat without disturbing focus.
        selected = run("wl-paste", "-n", "-p")
        if selected != expected:
            raise RuntimeError(f"{name} selected {selected!r}, expected {expected!r}")

    # Start on the neighboring tab so the first click switches pages.
    # Deferred focus from that switch must not steal the text field.
    edit(b"Pane 3", "title-original")
    run("wtype", "Build 3", "-k", "Return")
    time.sleep(max(settle, .5))
    run("wtype", "!")
    time.sleep(max(settle, .5))
    edit(b"Build 3", "title-pinned")
    run("wtype", "-k", "BackSpace", "-k", "Return")
    time.sleep(max(settle, .5))
    edit(b"Sync 3", "title-automatic")
    run("wtype", "-k", "Escape", "z")
    time.sleep(max(settle, .5))
    if (root / "tab-3").read_bytes() != b"ac!z":
        raise RuntimeError("Title editing affected foreground input")
    print("Verified double-click rename and restoring the latest shell title after a drag")

    # The foreground is still a raw reader. One press may move focus
    # twice, from the menu to a dialog and then back to the terminal.
    run("swaymsg", "-q", "input", "type:keyboard", "repeat_delay", "330")
    run("swaymsg", "-q", "input", "type:keyboard", "repeat_rate", "16")

    def hold(name, shot):
        run("wtype", "-P", name, "-s", "1100", "-p", name)
        time.sleep(max(settle, .5))
        capture(shot)
        data = (root / "tab-3").read_bytes()
        (output / f"{shot}.bin").write_bytes(data)
        if data != b"ac!z":
            raise RuntimeError(f"{shot} passed a held key to the job, got {data!r}")

    key("f", True)
    run("wtype", "Pane")
    hold("Escape", "find-dismissed")
    for action in ("Escape", "Return", "KP_Enter"):
        run("wtype", "-M", "shift", "-k", "F10", "-m", "shift")
        time.sleep(max(settle, .5))
        if action != "Escape":
            # End selects Search. Two steps back is Rename Tab.
            run("wtype", "-k", "End", "-k", "Up", "-k", "Up")
            time.sleep(max(settle, .5))
        hold(action, f"menu-{action}")
        if action != "Escape":
            if run("wl-paste", "-n", "-p") != b"Sync 3":
                raise RuntimeError("Holding Enter did not leave the rename field selected")
            run("wtype", "-k", "Escape")
            time.sleep(max(settle, .5))

    # Key releases must rearm the same keys. Verify that this seat
    # generates repeats by holding an ordinary key in the terminal.
    run("wtype", "-k", "Escape", "-k", "Return", "-k", "KP_Enter",
        "-P", "x", "-s", "1100", "-p", "x")
    time.sleep(max(settle, .5))
    data = (root / "tab-3").read_bytes()
    (output / "repeat-control.bin").write_bytes(data)
    if not re.fullmatch(rb"ac!z\x1b\r\rx{2,}", data):
        raise RuntimeError(f"Unexpected foreground keys after release, got {data!r}")
    print("Verified held menu and search keys, rename focus and foreground repeats after release")

    def tab_menu(shot):
        run(*cursor, "set", str(x + 53), str(y + 80))
        run(*cursor, "press", "button3")
        run(*cursor, "release", "button3")
        run(*cursor, "set", "1", "1")
        time.sleep(max(settle, .5))
        capture(shot)

    # The first label belongs to tab 3 after the drag. Opening and
    # cancelling its menu must leave the second tab active.
    key("Tab")
    tab_menu("tab-menu")
    run("wtype", "-k", "Escape", "u")
    time.sleep(max(settle, .5))
    if (root / "received").read_bytes() != first + b"beu":
        raise RuntimeError("Opening a tab menu changed the foreground session")
    tab_menu("tab-rename")
    # Exercise pointer activation too. Keyboard navigation holds its own
    # reference to the button while it emits the clicked signal.
    run(*cursor, "set", str(x + 112), str(y + 130))
    run(*cursor, "press", "button1")
    run(*cursor, "release", "button1")
    run(*cursor, "set", "1", "1")
    time.sleep(max(settle, .5))
    capture("tab-rename-field")
    if run("wl-paste", "-n", "-p") != b"Sync 3":
        raise RuntimeError("Rename did not target the clicked tab after a drag")
    run("wtype", "Build", "-k", "Return", "v")
    time.sleep(max(settle, .5))
    if (root / "tab-3").read_bytes() != data + b"v":
        raise RuntimeError("Saving a name did not focus the clicked tab")
    key("Tab")
    # Splitting an inactive tab also switches notebook pages. A deferred
    # focus change must not send input back to the main pane.
    tab_menu("tab-split")
    # Send Ctrl+U in the same burst as activation. It clears an empty
    # shell line, but would leave a byte in either raw reader if input
    # leaked to a main tab before the new VTE was mapped.
    run("wtype", "-k", "Down", "-k", "Return", "-M", "ctrl", "-k", "u", "-m", "ctrl")
    # The shell can start before GTK displays the split. Its Paste
    # button stays disabled until VTE reports that the child is ready.
    # Compare it with Paste in the running pane on this 800×500 seat.
    def paste_label(offset):
        area = f"{x + 80 + offset},{y + 108} 61x26"
        return run("grim", "-t", "ppm", "-g", area, "-")

    wait_until(lambda: paste_label(0) == paste_label(385), "Split toolbar did not become ready")
    time.sleep(max(settle, .8))
    if ((root / "tab-3").read_bytes() != data + b"v"
            or (root / "received").read_bytes() != first + b"beu"):
        raise RuntimeError("A key during split activation reached a main tab")
    print("Verified that early split input stayed out of both main tabs")
    run("wtype", 'exec python3 -B "$HOME/tab.py" 4', "-k", "Return")
    wait_until((root / "tab-4").exists, "The tab menu did not focus the new split")
    run("wtype", "s")
    time.sleep(max(settle, .5))
    capture("tab-split-open")
    if (root / "tab-4").read_bytes() != b"s" or (root / "tab-3").read_bytes() != data + b"v":
        raise RuntimeError("Input went to the wrong pane after opening a split")

    # Neither strip needs to change its current page when clicking a
    # selected label. The PTY in the clicked pane should receive the key.
    for dx, marker in [(455, "i"), (53, "m"), (455, "j")]:
        run(*cursor, "set", str(x + dx), str(y + 80))
        run(*cursor, "press", "button1")
        run(*cursor, "release", "button1")
        run(*cursor, "set", "1", "1")
        time.sleep(max(settle, .3))
        run("wtype", marker)
        time.sleep(max(settle, .3))
        capture("tab-label-" + marker)
    for path, expected in [("tab-4", b"sij"), ("tab-3", data + b"vm")]:
        actual = (root / path).read_bytes()
        (output / f"label-{path}.bin").write_bytes(actual)
        if actual != expected:
            raise RuntimeError(f"{path} received {actual!r} after label clicks, expected {expected!r}")
    print("Verified typing in each pane after clicking its tab label")
    key("d", True)
    key("Tab")
    tab_menu("tab-close")
    run("wtype", "-k", "End", "-k", "Return")
    time.sleep(max(settle, .5))
    capture("tab-closed")
    key("Tab")
    run("wtype", "w")
    time.sleep(max(settle, .5))
    if (root / "received").read_bytes() != first + b"beu\tw":
        raise RuntimeError("Closing the inactive tab did not leave the original reader alone")
    print("Verified tab menu dismissal, rename, split and close after a drag")


def verify_terminal_links(root, output, run, rect, settle, check):
    """The shell is a raw reader. Both possible URL launchers are private recorders."""
    cursor = ("swaymsg", "-q", "seat", "seat0", "cursor")
    launches = root / "opened"
    url = "https://example.invalid/catalogue?item=42&lang=en#art"

    def menu(row):
        run(*cursor, "set", str(rect["x"] + 64), str(rect["y"] + 152 + row * 17))
        run(*cursor, "press", "button3")
        run(*cursor, "release", "button3")
        run(*cursor, "set", "1", "1")
        time.sleep(max(.4, settle))

    def copy(row, expected, name):
        menu(row)
        run("wtype", "-k", "Return")
        check(f"link-{name}-copied", b"")
        wait_until(lambda: run("wl-paste", "-n") == expected.encode(), "Missing link address")
        for mime in (UTF8_MIME, "UTF8_STRING", "text/plain"):
            if run("wl-paste", "-n", "-t", mime) != expected.encode():
                raise RuntimeError(f"Unexpected link on {mime}")

    def first_link():
        # Keep the pointer at x+64 and the next row's blinking cursor
        # out of the comparison. Only the underline should change here.
        area = f'{rect["x"] + 16},{rect["y"] + 145} 32x17'
        return run("grim", "-t", "ppm", "-g", area, "-")

    run(*cursor, "set", "1", "1")
    # The raw reader uses the file's presence as its signal. Publish
    # the complete target before it can read an empty OSC 8 address.
    pending = root / "links.next"
    pending.write_text(url)
    pending.replace(root / "links")
    wait_until((root / "shown").exists, "No test links")
    check("link-sample", b"")
    normal = first_link()
    copy(0, url, "target")
    # The pointer left during the menu. Another motion here could hide a
    # stale underline even if the address reached the clipboard correctly.
    if first_link() != normal:
        raise RuntimeError("Terminal kept the link highlighted after Copy Link")
    run(*cursor, "set", str(rect["x"] + 64), str(rect["y"] + 152))
    check("link-hover", b"")
    if first_link() == normal:
        raise RuntimeError("Terminal did not highlight the link on re-entry")
    run(*cursor, "set", "1", "1")
    check("link-left", b"")
    if first_link() != normal:
        raise RuntimeError("Terminal did not clear the link on pointer leave")
    print("Verified link hover after menu dismissal, re-entry and leave")
    copy(1, "https://docs.invalid/read(v2)?p=1,2;x=3", "plain")
    menu(0)
    run("wtype", "-k", "Down", "-k", "Return")
    check("link-review", b"")
    run("wtype", "-k", "Return")
    check("link-cancel", b"")
    if launches.exists():
        raise RuntimeError("A link opened without confirmation")
    menu(0)
    run("wtype", "-k", "Down", "-k", "Return")
    check("link-pending", b"")
    (root / "change").touch()
    wait_until((root / "changed").exists, "Link target did not change")
    check("link-changed", b"")
    run("wtype", "-k", "Tab", "-k", "Return")
    wait_until(launches.exists, "No link passed to the recorder")
    check("link-sent", b"")
    copy(0, "https://changed.invalid", "updated")
    result = launches.read_bytes()
    (output / "link.txt").write_bytes(result)
    if result != f"finn-open\n1\n{url}\n".encode():
        raise RuntimeError(f"Unexpected link launch {result!r}")
    if run("wl-paste", "-n", "-p") != b"primary\nsecond\n":
        raise RuntimeError("Copy Link changed PRIMARY")
    (root / "reset-links").touch()
    wait_until((root / "restored").exists, "Terminal screen did not return")
    print("Verified link targets, copy, cancellation and one confirmed request to a private opener")


def verify_terminal_drag(run, seat, rect, check, offer, sample, enabled):
    """Only a user drag with an explicit preference should replace CLIPBOARD."""
    cursor = ("swaymsg", "-q", "seat", "seat0", "cursor")
    run(*cursor, "set", str(rect["x"] + 18), str(rect["y"] + 152))
    run(*cursor, "press", "button1")
    # Pointer warps can skip motion during an implicit Wayland grab.
    for dx in (20, 40, 60):
        if seat.cmd(f"move {dx} 0") != "MOVED":
            raise RuntimeError("Terminal selection motion failed")
        time.sleep(.1)
    check("select-dragging", b"")
    if run("wl-paste", "-n") != b"ordinary clipboard":
        raise RuntimeError("Clipboard changed before releasing the mouse")
    run(*cursor, "release", "button1")
    run(*cursor, "set", "1", "1")
    check("select-released", b"")
    selected = run("wl-paste", "-n", "-p")
    if len(selected) < 4 or len(selected) >= len(sample) or not sample.startswith(selected):
        raise RuntimeError(f"Unexpected Terminal drag selection {selected!r}")
    expected = selected if enabled else b"ordinary clipboard"
    if run("wl-paste", "-n") != expected:
        raise RuntimeError("Terminal drag did not respect copyOnSelect")
    if enabled:
        for mime in (UTF8_MIME, "UTF8_STRING", "text/plain"):
            if run("wl-paste", "-n", "-t", mime) != selected:
                raise RuntimeError(f"Terminal drag changed the text for {mime}")
        offer(b"ordinary clipboard")

    # A click clears the selection. Selecting all from the keyboard sets
    # PRIMARY, but neither operation should repeat the clipboard offer.
    run(*cursor, "set", str(rect["x"] + 97), str(rect["y"] + 152))
    for action in ("press", "release"):
        run(*cursor, action, "button1")
    run("wtype", "-M", "ctrl", "-M", "shift", "-k", "a", "-m", "shift", "-m", "ctrl")
    check("select-all", b"")
    if (run("wl-paste", "-n") != b"ordinary clipboard"
            or run("wl-paste", "-n", "-p").rstrip(b"\n") != sample):
        raise RuntimeError("Select All changed CLIPBOARD or lost the terminal selection")
    print(f"Verified drag selection, release, Select All and copyOnSelect={enabled}")


def verify_terminal_cursor(root, output, rect, check, style):
    """Compare the profile to VTE's own foreground cursor shapes on this seat."""
    from PIL import Image

    def capture(name):
        if name != "initial":
            (root / f"cursor-{name}").touch()
            wait_until((root / f"shown-{name}").exists, f"Missing foreground cursor {name}")
        check(f"cursor-{name}", b"")
        with Image.open(output / f"cursor-{name}.png") as frame:
            grid = frame.crop((12, 145, rect["width"] - 12, rect["height"] - 16))
            return grid.convert("RGB").tobytes()

    initial = capture("initial")
    shapes = {k: capture(k) for k in ("block", "underline", "bar")}
    restored = capture("reset")
    if len(set(shapes.values())) != 3:
        raise RuntimeError("Foreground cursor commands did not produce three distinct shapes")
    expected = shapes["bar" if style == "beam" else style]
    if initial != expected or restored != expected:
        raise RuntimeError(f"Terminal ignored cursorStyle={style} at startup or after reset")
    print(f"Verified cursorStyle={style}, foreground changes and reset")


def verify_terminal_colors(output, custom, tints):
    """Check profile colors against blank cells in this live window."""
    from PIL import Image

    def grid(name):
        with Image.open(output / f"{name}.png") as frame:
            return frame.crop((17, 145, frame.width - 24, 296)).convert("RGB")

    block = grid("cursor-block")
    # The reader writes a short single line. Sample blank cells below it.
    paper = block.getpixel((300, 90))

    def count(image, color, opacity):
        target = [fg * opacity + bg * (1 - opacity) for fg, bg in zip(color, paper)]
        colors = image.getcolors(image.width * image.height)
        return sum(n for n, rgb in colors if all(abs(a - b) <= 1 for a, b in zip(rgb, target)))

    if custom:
        if paper != (255, 242, 218) or count(block, (34, 59, 85), 1) < 10:
            raise RuntimeError("Terminal did not apply the custom paper and ink")
        print("Verified custom Terminal paper and ink")
    accent = (86, 58, 199)
    cursor = ((202, 20, 100), .8) if tints else (accent, 1)
    selection = ((0, 166, 111), .5) if tints else (accent, 100 / 255)
    if count(block, *cursor) < 40:
        raise RuntimeError("Terminal did not apply the expected cursor color and opacity")
    selected = grid("select-all")
    if count(selected, *selection) < selected.width * selected.height // 2:
        raise RuntimeError("Terminal did not apply the expected selection color and opacity")
    if tints:
        print("Verified saved cursor and selection colors with independent opacity")
    else:
        print("Verified custom accent on the cursor and selection")


def verify_terminal_palette(root, output, check, palette):
    """Compare the shell's direct and indexed bands in the alternate screen."""
    from itertools import groupby
    from PIL import Image

    (root / "palette").touch()
    wait_until((root / "palette-shown").exists, "Missing Terminal palette")
    check("palette", b"")
    first = [bytes.fromhex(value) for value in palette]
    expected = [first[:8], first[8:], first[:8], first[8:],
                [bytes.fromhex("35a281"), bytes.fromhex("d78700")]]
    with Image.open(output / "palette.png") as frame:
        grid = frame.crop((17, 145, frame.width - 24, 296)).convert("RGB")
        # Each stripe spans six spaces. Look for complete rows without
        # assuming a particular font's cell dimensions.
        pixels = grid.load()
        rows = []
        for y in range(grid.height):
            runs = groupby(pixels[x, y] for x in range(grid.width))
            bands = [bytes(rgb) for rgb, group in runs if sum(1 for _ in group) >= 16]
            for row in expected:
                if bands[:len(row)] == row:
                    rows.append(row)
                    break
        actual = [(row, len(list(group))) for row, group in groupby(rows)]
        if [row for row, height in actual if height >= 5] != expected:
            raise RuntimeError("Unexpected ANSI, indexed or true-color output")
    (root / "leave-palette").touch()
    wait_until((root / "palette-left").exists, "Terminal palette was not dismissed")
    check("palette-restored", b"")
    print("Verified 16 saved ANSI colors, indexed output and a true-color strip")


def verify_terminal_scrollbar(output, enabled):
    # These frames contain only short history lines. Compare the middle
    # of the thumb against the blank grid just to its left, independent
    # of shell output, palette and cursor position.
    from PIL import Image

    def marks(state):
        with Image.open(output / f"{state}.png") as image:
            grid = image.convert("L")
            x = grid.width - 21
            values = {}
            for y in range(146, grid.height - 18):
                delta = abs(grid.getpixel((x, y)) - grid.getpixel((x - 4, y)))
                if delta > 6:
                    values[y] = delta
            return values

    tail, scrolled = marks("resumed"), marks("history")
    if enabled:
        if not (len(tail) >= 20 and len(scrolled) >= 20
                and min(scrolled) < min(tail) and max(scrolled) < max(tail)
                and max(scrolled.values()) > max(tail.values())):
            raise RuntimeError("The Terminal scroll indicator did not follow the history")
    elif tail or scrolled:
        raise RuntimeError("Terminal drew a scroll indicator with showScrollbar disabled")
    print(f"Verified Terminal scroll indicator with showScrollbar={enabled}")


def verify_tab_icons(output, scale):
    """Check the saved symbol, separate from GTK's tab selection stripe."""
    from PIL import Image

    def accent(step, rect):
        with Image.open(output / f"{step}.png") as image:
            glyph = image.crop(tuple(n * scale for n in rect)).convert("RGB")
        # The private profile uses blue in both themes. Exclude the
        # inactive foreground, even where the tab caption starts here.
        rgb = glyph.tobytes()
        return sum(b - r > 80 for r, b in zip(rgb[::3], rgb[2::3])) >= 10 * scale**2

    rows = [(26, 82, 46, 102), (26, 132, 46, 152)]
    for step, selected in (("selected-first", 0), ("selected-second", 1)):
        for index, rect in enumerate(rows):
            if accent(step, rect) != (index == selected):
                raise RuntimeError(f"Wrong active Terminal tab icon at {step}, row {index + 1}")
    # Horizontal tabs can scroll. Look across the row above the underline.
    if not accent("compact", (24, 73, 312, 94)):
        raise RuntimeError("Missing active tab icon in the compact strip")
    print("Verified saved Terminal tab icons follow clicks and compact layout")


def verify_vertical_tabs(root, output, run, window, pointer, settle, dark_2x, spacing, padding, icons):
    """Track three live readers while the tab strip changes sides."""
    (root / "grid.py").write_text(r"""
import os, sys, tty
from pathlib import Path
name = sys.argv[1]
(Path.home() / f"{name}.pid").write_text(str(os.getpid()))
tty.setraw(0)
os.write(1, f'\x1b]2;Pane {name}\a\x1b[2J\x1b[3J\x1b[HPane {name}'.encode())
with (Path.home() / name).open("x", buffering=1) as log:
    while key := os.read(0, 1):
        cols, rows = os.get_terminal_size()
        print(key.hex(), rows, cols, file=log)
""")
    pause = max(.6, settle)
    signals = {}
    if dark_2x:
        (output / "zoom").mkdir()

    def check_zoom(rect, step):
        from PIL import Image

        # Compare the same zoom controls with focus on the PTY. A
        # switch can briefly focus a button before the page maps.
        time.sleep(pause)
        shot = output / "zoom" / f"{step}.png"
        run("grim", "-g", f'{rect["x"] + 800},{rect["y"] + 63} 190x37', shot)
        with Image.open(shot) as image:
            if image.size != (380, 74):
                raise RuntimeError("Expected a double-scale Terminal toolbar")
            if step == "wide":
                low, high = image.convert("L").getextrema()
                if high - low < 32:
                    raise RuntimeError("Missing reference zoom controls")
                return
            pixels = image.convert("RGB").tobytes()
        with Image.open(output / "zoom" / "wide.png") as first:
            if pixels != first.convert("RGB").tobytes():
                raise RuntimeError(f"Zoom controls changed after focus returned at {step}")

    def start(name):
        signals[name] = []
        run("wtype", f'exec python3 -B "$HOME/grid.py" {name}', "-k", "Return")
        wait_until((root / name).exists, f"Missing foreground reader {name}")

    def probe(name, step):
        time.sleep(pause)
        rect = window()
        key = chr(ord("a") + sum(map(len, signals.values())))
        run("wtype", key)
        code = key.encode().hex()
        signals[name].append(code)

        def received():
            return any(code in (root / r).read_text().split()[::3] for r in signals)

        wait_until(received, f"Missing {key} on {name} at {step}")
        for reader, wanted in signals.items():
            data = (root / reader).read_text()
            (output / f"{reader}.txt").write_text(data)
            if [line.split()[0] for line in data.splitlines()] != wanted:
                raise RuntimeError(f"Input went to the wrong pane at {step}: {reader} {data!r}")
        size = tuple(map(int, (root / name).read_text().splitlines()[-1].split()[1:]))
        if dark_2x and step in ("wide", "reordered", "moved-down", "moved-up",
                                "before-close", "cancelled", "unaffected", "kept"):
            check_zoom(rect, step)
        # A switch can still be showing the previous pane. Capture only
        # after the selected foreground reader has received its marker.
        run("grim", "-g", f'{rect["x"]},{rect["y"]} {rect["width"]}x{rect["height"]}',
            output / f"{step}.png")
        print(step, name, size)
        return size

    def resize(width, height):
        run("swaymsg", "-q", f'[title="^Terminal$"] resize set {width} {height}, move position center')

        def ready():
            rect = window()
            return rect and (rect["width"], rect["height"]) == (width, height)

        wait_until(ready, f"Terminal did not resize to {width}x{height}")
        time.sleep(pause)
        if not ready():
            raise RuntimeError(f"Terminal changed size after reaching {width}x{height}")

    def new_tab_button():
        # Keep the crop inside the action widget. The labels and arrows
        # to its left depend on tab order, font and icon theme.
        rect = window()
        at = f'{rect["x"] + rect["width"] - 58},{rect["y"] + 63} 42x40'
        return run("grim", "-t", "ppm", "-g", at, "-")

    def shortcut(key):
        run("wtype", "-M", "ctrl", "-M", "shift", "-k", key)
        time.sleep(pause)

    def tab(y, drag=False, menu=False):
        rect = window()
        cursor = ("swaymsg", "-q", "seat", "seat0", "cursor")
        # Click and drag on the icon itself when present.
        run(*cursor, "set", str(rect["x"] + (36 if icons else 65)), str(rect["y"] + y))
        button = "button3" if menu else "button1"
        run(*cursor, "press", button)
        if drag:
            # Deliver motion during the grab through the virtual pointer.
            for _ in range(2):
                if pointer.cmd("move 0 -27") != "MOVED":
                    raise RuntimeError("Missing vertical drag motion")
                time.sleep(.25)
        run(*cursor, "release", button)
        run(*cursor, "set", "1", "1")

    start("first")
    normal = probe("first", "initial")
    if spacing:
        # The toolbar and tab strip cancel out of the height difference.
        # At 13 px with lineHeight=2, adding 260 px must add ten rows.
        resize(800, 760)
        tall = probe("first", "spaced")
        if tall != (normal[0] + 10, normal[1]):
            raise RuntimeError(f"Expected ten extra rows at 13 px, got {normal} to {tall}")
        run("wtype", "-M", "ctrl", "-k", "equal", "-m", "ctrl")
        larger = probe("first", "spaced-larger")
        resize(800, 480)
        short = probe("first", "spaced-short")
        if larger != (short[0] + 10, short[1]) or larger[0] >= tall[0]:
            raise RuntimeError(f"Expected ten fewer rows at 14 px, got {larger} to {short}")
        run("wtype", "-M", "ctrl", "-k", "0", "-m", "ctrl")
        resize(800, 500)
        if probe("first", "spaced-reset") != normal:
            raise RuntimeError("Reset did not restore the saved line spacing")
        print("Verified Terminal line spacing at 13 px, 14 px and reset on a live PTY")
    shortcut("t")
    start("second")
    if probe("second", "new-tab") != normal:
        raise RuntimeError("Adding a tab resized the vertical layout")
    resize(380, 480)
    compact = probe("second", "compact")
    if padding:
        add_button = new_tab_button()
    resize(800, 500)
    if probe("second", "restored") != normal:
        raise RuntimeError("The left strip did not return on resize")
    tab(92)
    probe("first", "selected-first")
    tab(140)
    probe("second", "selected-second")
    if icons:
        verify_tab_icons(output, 2 if dark_2x else 1)
        # The active icon opens the same rename field as the caption.
        # Exercise both clicks in one IPC request, then read its
        # selection on this private seat before dismissing the sheet.
        rect = window()
        run("swaymsg", "-q", "seat", "seat0", "cursor", "set",
            str(rect["x"] + 36), str(rect["y"] + 140))
        click = "seat seat0 cursor press button1; seat seat0 cursor release button1"
        run("swaymsg", "-q", f"{click}; {click}; seat seat0 cursor set 1 1")
        time.sleep(pause)
        if run("wl-paste", "-n", "-p") != b"Pane second":
            raise RuntimeError("Double-click on the icon did not select the current tab title")
        run("wtype", "-k", "Escape")
        time.sleep(pause)
        print("Verified double-click rename on the selected tab icon")
    shortcut("d")
    start("side")
    middle = probe("side", "split")
    shortcut("d")
    if probe("second", "hidden") != normal:
        raise RuntimeError("Hiding the split failed to restore the selected tab")
    resize(1000, 620)
    wide = probe("second", "wide")
    if padding:
        # One grid has two 40 px margins. Two grids have four 32 px
        # margins. Add the difference to compare usable columns below.
        resize(1048, 620)
    shortcut("d")
    right = probe("side", "reused")
    tab(92)
    left = probe("first", "left")
    if not (normal[0] > middle[0] and compact[1] < normal[1] < wide[1]
            and left[0] == wide[0] > right[0] and left[1] > right[1]
            and abs(wide[1] - left[1] - right[1]) <= 2):
        raise RuntimeError("Expected the tab strip on the left only where both grids fit")
    shortcut("d")
    if padding:
        resize(1000, 620)
        print("Verified Terminal padding with 40 px sides and 32 px in split panes")
    tab(140, drag=True)
    probe("second", "reordered")
    tab(140)
    probe("first", "moved-down")
    tab(92)
    probe("second", "moved-up")
    resize(520, 760)
    shortcut("d")
    probe("side", "stacked")
    shortcut("d")
    if padding:
        # Show Split disappears at compact widths. Its previous label
        # must not keep the first request at a wider minimum.
        resize(360, 480)
        if new_tab_button() != add_button:
            raise RuntimeError("New Tab moved or clipped after hiding the bottom pane")
        print("Verified the compact New Tab button after hiding a bottom pane")
    resize(800, 500)
    if probe("second", "after-stack") != normal:
        raise RuntimeError("The left strip did not return after a bottom split")
    resize(380, 480)
    if probe("second", "compact-again") != compact:
        raise RuntimeError("A hidden bottom split changed the compact grid")
    print("Verified vertical tabs, compact fallback, split widths and input on three PTYs")
    print("Verified vertical drag order and focus after hiding the split")

    # Tab order is second, first. Right-click the inactive first
    # reader. Opening or cancelling must not switch the current job.
    resize(1000, 620)
    shortcut("t")
    start("third")
    probe("third", "before-close")

    def review(tag):
        tab(140, menu=True)
        time.sleep(pause)
        run("wtype", "-k", "End", "-k", "Up", "-k", "Return")
        time.sleep(pause)
        rect = window()
        run("grim", "-g", f'{rect["x"]},{rect["y"]} {rect["width"]}x{rect["height"]}',
            output / f"{tag}.png")

    review("cancel-others")
    run("wtype", "-k", "Return")
    probe("third", "cancelled")
    tab(92)
    probe("second", "unaffected")
    review("close-others")
    run("wtype", "-k", "Tab", "-k", "Return")
    for name in ("second", "third"):
        pid = int((root / f"{name}.pid").read_text())
        wait_until(lambda: not Path(f"/proc/{pid}").exists(), f"Closed tab {name} still running")
    probe("first", "kept")
    shortcut("d")
    probe("side", "split-alive")
    print("Verified Close Other Tabs cancellation, kept tab, shell exits and hidden split")
    if dark_2x:
        print("Verified the dark zoom controls after switching tabs at 2x")


def terminal_scroll_samples(output, check, seat, run, x, y, speed):
    """Compare the painted rows without assuming a wheel distance or font height."""
    from PIL import Image

    def rows(name):
        check(name, b"")
        with Image.open(output / f"{name}.png") as frame:
            return frame.convert("RGB").crop((110, 175, 111, 395)).tobytes()

    run("swaymsg", "-q", "seat", "seat0", "cursor", "set", str(x + 210), str(y + 260))
    tail = rows("tail")
    samples = [tail]
    for action in ("up", "finger-up"):
        previous = tail
        for index in range(2 if speed == 1 else 1):
            print(action, file=seat.proc.stdin, flush=True)
            current = rows(f"{action}-{index + 1}")
            if current == previous:
                raise RuntimeError(f"Terminal did not scroll with {action} at {speed}x")
            previous = current
        samples.append(previous)
        run("wtype", "-M", "shift", "-k", "Page_Down", "-m", "shift")
        if rows(f"{action}-reset") != tail:
            raise RuntimeError("Page Down did not return to the original Terminal rows")
    run("wtype", "-M", "shift", "-k", "Page_Up", "-m", "shift")
    page = rows("page")
    if page == tail:
        raise RuntimeError("Terminal did not page through the sample history")
    return samples + [page]


def terminal_status(root, output, run, rect, settle, enabled):
    """Check the PTY size and the live shell indicator without relying on host statistics."""
    from PIL import Image

    run("wtype", "cd && stty size > status-size", "-k", "Return")
    size = root / "status-size"
    wait_until(lambda: size.exists() and len(size.read_text().split()) == 2,
               "The status check did not receive a PTY size")
    (output / "grid.txt").write_bytes(size.read_bytes())
    width, height = rect["width"], rect["height"]

    def capture(name):
        time.sleep(max(settle, 1.65))
        path = output / f"{name}.png"
        run("grim", "-g", f'{rect["x"]},{rect["y"]} {width}x{height}', path)
        with Image.open(path) as image:
            # Inside the window margins, clear of the cursor and the toolbar.
            return image.convert("RGB").crop(
                (width - 170, height - 40, width - 24, height - 20)).tobytes()

    first = capture("running")
    later = capture("later")
    if (first != later) != enabled:
        raise RuntimeError("Unexpected shell time change with statusCmd=" + str(enabled))
    run("wtype", "exit 7", "-k", "Return")
    ended = capture("ended")
    if ended != capture("stable") or (enabled and ended == later):
        raise RuntimeError("Terminal did not retain a stable shell result")
    return tuple(map(int, size.read_text().split()))


def install_terminal_themes(profile):
    """Keep the first slot when a later file replaces the same name."""
    directory = profile.with_name("terminal-themes")
    directory.mkdir()
    theme = ("name=Harbor\nbg=#33212e\nfg=#fffef3\naccent=#e8a238\n"
             "normal=121212,ffb2a1,abf6c1,ffc07f,90ccf8,bd94fe,8acbee,e1f0fc\n"
             "bright=103353,764623,57dbcf,d4a24e,2a6097,9a3f7b,00929e,e7d9c2\n")
    files = {"40-evening.conf": theme,
             "10-no-palette.conf": "name=Partial\n",
             "30-other.conf": theme.replace("Harbor", "Garden").replace("33212e", "102636"),
             "20-first.conf": theme.replace("33212e", "551133")}
    for name, content in files.items():
        (directory / name).write_text(content)
    return files


def verify_terminal_scheme(root, output, check, scheme):
    """Compare a built-in or local scheme with the Rust Terminal palette."""
    from PIL import Image

    if scheme == "Harbor":
        paper, ink = (51, 33, 46), (255, 254, 243)
        expected = ("121212 ffb2a1 abf6c1 ffc07f 90ccf8 bd94fe 8acbee e1f0fc "
                    "7c8fa0 916b4f 57dbcf d4a24e 4a78a7 a95c8f 00929e e7d9c2").split()
    else:
        paper, ink = (248, 243, 231), (66, 84, 90)
        expected = ("073642 ae4b44 6a7b34 8a6b24 2f6b90 984b71 3d807b 90897b "
                    "42545a c46a62 839250 a18646 4a8cb0 b16c92 56938e 8c8b87").split()
    check("scheme", b"")
    with Image.open(output / "scheme.png") as frame:
        # Reverse video spaces expose the foreground without antialiasing.
        grid = frame.crop((17, 145, frame.width - 24, 296)).convert("RGB")
        colors = {rgb: n for n, rgb in grid.getcolors(grid.width * grid.height)}
        if colors.get(paper, 0) < 50000 or colors.get(ink, 0) < 300:
            raise RuntimeError(f"Unexpected {scheme} paper or ink")
    verify_terminal_palette(root, output, check, expected)
    print(f"Verified saved Terminal scheme with contrast correction ({scheme})")


def verify_terminal_sway(root, output, terminal, compiler, settle, vte_lib_dir, vertical,
                         speed=None, status=None, scheme=None):
    """Run the requested Terminal checks on a private seat with PRIMARY support."""
    import json

    output.mkdir(parents=True, exist_ok=False)
    pointer = build_reader(compiler, root / "seat")
    env = dict(os.environ, XDG_RUNTIME_DIR=str(root), HOME=str(root),
               XDG_CONFIG_HOME=str(root / ".config"), XDG_CACHE_HOME=str(root / ".cache"),
               WLR_BACKENDS="headless", WLR_RENDERER="pixman", WLR_LIBINPUT_NO_DEVICES="1",
               DBUS_SESSION_BUS_ADDRESS=f"unix:path={root}/absent", NO_AT_BRIDGE="1",
               GSETTINGS_BACKEND="memory", GDK_BACKEND="wayland", FINN_SESSION_SOCK=str(root / "session"))
    for key in ("DISPLAY", "SWAYSOCK", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "NOTIFY_SOCKET"):
        env.pop(key, None)
    dark_2x = vertical and os.getenv("FINN_TEST_VTE_DARK_2X") == "1"
    spacing = vertical and os.getenv("FINN_TEST_VTE_SPACING") == "1"
    padding = vertical and os.getenv("FINN_TEST_VTE_PADDING") == "1"
    icons = vertical and os.getenv("FINN_TEST_VTE_ICONS") == "1"
    resolution = "2560x1664 scale 2" if dark_2x else "1280x832"
    config = root / "sway.conf"
    config.write_text(
        f'xwayland disable\noutput * resolution {resolution}\ndefault_border none\n'
        'bindsym --no-repeat Shift+F12 seat seat0 cursor press button2, '
        'seat seat0 cursor release button2\n'
        'for_window [title="^Terminal$"] floating enable, resize set 800 500, move position center\n'
    )
    # The foreground process never executes a byte of pasted text. Enable
    # mouse reports only after the ordinary paste tests have finished.
    (root / "sink.py").write_text(r"""
import os, select, tty
from pathlib import Path
tty.setraw(0)
os.write(1, b'\x1b[?2004h')
if Path("draft-input").exists():
    os.write(1, b"\x1b[2J\x1b[3J\x1b[H" + Path("draft-input").read_bytes())
shapes = [("block", 2), ("underline", 4), ("bar", 6), ("reset", 0)] if Path("test-cursor").exists() else []
with open("received", "wb", buffering=0) as out:
    Path("ready").touch()
    while True:
        if shapes and Path(f"cursor-{shapes[0][0]}").exists():
            name, code = shapes.pop(0)
            os.write(1, f"\x1b[{code} q".encode())
            Path(f"shown-{name}").touch()
        if Path("palette").exists() and not Path("palette-shown").exists():
            bands = ["\x1b[?1049h\x1b[H"]
            for prefix, base in (("", 40), ("", 100), ("48;5;", 0), ("48;5;", 8)):
                bands.extend(f"\x1b[{prefix}{base+i}m      " for i in range(8))
                bands.append("\x1b[0m\r\n")
            bands.append("\x1b[48;2;53;162;129m      \x1b[48;5;172m      \x1b[0m")
            os.write(1, "".join(bands).encode())
            Path("palette-shown").touch()
        if Path("leave-palette").exists() and not Path("palette-left").exists():
            os.write(1, b"\x1b[?1049l")
            Path("palette-left").touch()
        if Path("links").exists() and not Path("shown").exists():
            url = Path("links").read_bytes()
            os.write(1, b"\x1b[?1049h\x1b[H\x1b]8;;" + url + b"\x1b\\Catalogue\x1b]8;;\x1b\\"
                        b"\r\n(https://docs.invalid/read(v2)?p=1,2;x=3).")
            Path("shown").touch()
        if Path("change").exists() and not Path("changed").exists():
            os.write(1, b"\x1b[H\x1b]8;;https://changed.invalid\x1b\\Updated  \x1b]8;;\x1b\\")
            Path("changed").touch()
        if Path("reset-links").exists() and not Path("restored").exists():
            os.write(1, b"\x1b[?1049l")
            Path("restored").touch()
        if Path("track").exists() and not Path("tracking").exists():
            os.write(1, b'history\r\n' * 100 + b'\x1b[?1000h\x1b[?1006h')
            Path("tracking").touch()
        if select.select([0], [], [], .1)[0]:
            data = os.read(0, 4096)
            if not data:
                break
            out.write(data)
""")

    with contextlib.ExitStack() as stack:
        def start(*args, **kwargs):
            return stack.enter_context(process(args, kwargs.pop("env", env), **kwargs))

        def run(*args):
            if keyboard.poll() is not None:
                raise RuntimeError("The private Sway keyboard exited during input checks")
            return subprocess.check_output(args, env=env, timeout=8)

        log = stack.enter_context((output / "sway.log").open("wb"))
        start("sway", "-c", config, stdout=log, stderr=subprocess.STDOUT)
        for var, pattern in (("WAYLAND_DISPLAY", "wayland-*"), ("SWAYSOCK", "sway-ipc*.sock")):
            wait_until(lambda: any(p.is_socket() for p in root.glob(pattern)), f"Missing private {var}")
            env[var] = next(str(p) for p in root.glob(pattern) if p.is_socket())
        device = start(pointer, "--headless-pointer", stdin=subprocess.PIPE,
                       stdout=subprocess.PIPE, text=True)
        seat = ClipboardReader(device, lambda: "Private Sway pointer failed")
        # Keep a keyboard on the private seat between commands. Under
        # emulation the tab run can outlast three minutes. ExitStack
        # terminates this helper when the test ends.
        keyboard = start("wtype", "-s", "900000")
        term_env = dict(env, G_DEBUG="fatal-criticals")
        tabs = os.getenv("FINN_TEST_VTE_TABS") == "1"
        selection = os.getenv("FINN_TEST_VTE_SELECT")
        if selection not in (None, "default", "0", "1"):
            raise ValueError("FINN_TEST_VTE_SELECT accepts default, 0 or 1")
        cursor = os.getenv("FINN_TEST_VTE_CURSOR")
        if cursor not in (None, "block", "bar", "beam", "underline"):
            raise ValueError("FINN_TEST_VTE_CURSOR accepts block, bar, beam or underline")
        colors = os.getenv("FINN_TEST_VTE_COLORS") == "1"
        custom = os.getenv("FINN_TEST_VTE_THEME") == "1"
        ansi = os.getenv("FINN_TEST_VTE_PALETTE") == "1"
        if ansi:
            selection = selection or "default"
        if colors or custom:
            cursor = cursor or "block"
            selection = selection or "default"
        scrollbar = os.getenv("FINN_TEST_VTE_SCROLLBAR")
        if scrollbar not in (None, "default", "0", "1"):
            raise ValueError("FINN_TEST_VTE_SCROLLBAR accepts default, 0 or 1")
        if speed or tabs or selection or cursor or scrollbar or vertical or status is not None or scheme:
            profile = root / ".config/finn/finn-terminal.conf"
            profile.parent.mkdir(parents=True, exist_ok=True)
            settings = "cursorBlink=false\n"
            if speed:
                settings += f"scrollSpeed={speed}\n"
            if cursor:
                (root / "test-cursor").touch()
                settings += f"cursorStyle={cursor}\n"
            if scrollbar in ("0", "1"):
                settings += f"showScrollbar={scrollbar}\n"
            if selection in ("0", "1"):
                settings += f"copyOnSelect={selection}\n"
            if colors:
                settings += ("cursorColor=#ca1464\ncursorOpacity=0.8\n"
                             "selectionColor=00a66f\nselectionOpacity=0.5\n")
            if custom:
                settings += ("customTheme=true\ncustomBg=#FFF2DA\n"
                             "customInk=#223B55\ncustomAccent=#563AC7\n")
            if ansi:
                palette = ("142433 f26a61 48ce9f f8c061 59b5ff e28cf4 51ccd9 d9e1ed "
                           "a3acb9 ff9b89 80edd2 ffdf8a 7bcfff ffbaf9 8beaf6 fef8ef").split()
                settings += ("customTheme=true\ncontrastGuard=false\n"
                             "customNormal=#" + ",#".join(palette[:8]) + "\n"
                             "customBright=#" + ",#".join(palette[8:]) + "\n")
            if spacing:
                settings += "lineHeight=2.0\n"
            if padding:
                settings += "paddingX=40\n"
            if vertical:
                settings += "[Tabs]\ntabPosition=vertical\nsplitRatio=0.6\n"
            if icons:
                settings += "tabShowIcons=true\ntabIcon=rocket\n"
            if status is not None:
                settings += ("[Status bar]\nshowStatusBar=1\nstatusCpu=0\nstatusRam=0\n"
                             "statusGpu=0\nstatusDisk=0\nstatusLoad=0\nstatusClock=0\n"
                             f"statusCmd={int(status)}\n")
            if scheme:
                index = {"Solarized Light": 5, "Harbor": 7}[scheme]
                settings = f"cursorBlink=false\n[General]\ncolorScheme={index}\ncontrastGuard=true\n"
                if scheme == "Harbor":
                    themes = install_terminal_themes(profile)
            profile.write_text(settings)
            if dark_2x or icons:
                profile.with_name("settings").write_text(
                    f"dark={int(dark_2x)}\naccent=#0092DD\nreduced_motion=1\n")
        links = os.getenv("FINN_TEST_VTE_LINKS") == "1"
        if links:
            # No desktop opener or network access for this test.
            handlers = root / "handlers"
            handlers.mkdir()
            for name in ("finn-open", "xdg-open"):
                stub = handlers / name
                stub.write_text("#!/bin/sh\nprintf '%s\\n' " + name + " \"$#\" \"$@\" >> \"$HOME/opened\"\n")
                stub.chmod(0o700)
            term_env["PATH"] = str(handlers) + os.pathsep + env["PATH"]
        if vte_lib_dir:
            prior = term_env.get("LD_LIBRARY_PATH", "")
            term_env["LD_LIBRARY_PATH"] = f"{vte_lib_dir}:{prior}" if prior else str(vte_lib_dir)
        log = stack.enter_context((output / "terminal.log").open("wb"))
        client = start(terminal, "terminal", env=term_env, stdout=log, stderr=subprocess.STDOUT, cwd=root)

        def window():
            nodes = [json.loads(run("swaymsg", "-rt", "get_tree"))]
            while nodes:
                node = nodes.pop()
                if node.get("focused") and node.get("pid") == client.pid:
                    return node["rect"]
                nodes.extend(node["nodes"] + node["floating_nodes"])

        wait_until(window, "Terminal did not receive private focus")
        rect = window()
        x, y = rect["x"], rect["y"]
        time.sleep(max(settle, .8))
        if vertical:
            verify_vertical_tabs(root, output, run, window, seat, settle, dark_2x, spacing, padding, icons)
            if profile.read_text() != settings:
                raise RuntimeError("Terminal modified its vertical tab settings")
            return
        if status is not None:
            grid = terminal_status(root, output, run, rect, settle, status)
            if profile.read_text() != settings:
                raise RuntimeError("Terminal changed the status bar profile")
            return grid
        review = os.getenv("FINN_TEST_VTE_DRAFT") == "1"
        if scheme:
            (root / "draft-input").write_bytes(b"\x1b[7m        \x1b[0m " + scheme.encode())
        elif speed:
            # The foreground reader prints one background color per row.
            sample = "".join(f"\x1b[48;2;{n};128;162m\x1b[K\x1b[0m\r\n" for n in range(160))
            (root / "draft-input").write_bytes(sample.encode())
        elif review or selection:
            sample = ("Draft <sample> & Σ --action test" if review
                      else "Café Terminal selection and trailing text").encode()
            (root / "draft-input").write_bytes(sample)
        run("wtype", "cd && exec python3 -B sink.py", "-k", "Return")
        wait_until((root / "ready").exists, "Raw foreground reader did not start")
        received = root / "received"

        def offer(data, *flags):
            source = start("wl-copy", "-f", "-t", UTF8_MIME, *flags, stdin=subprocess.PIPE)
            source.stdin.write(data)
            source.stdin.close()
            time.sleep(.25)
            wait_until(lambda: run("wl-paste", "-n", *flags) == data, "Missing private selection")

        def middle(shift=False, at=(120, 250)):
            dx, dy = at
            run("swaymsg", "-q", "seat", "seat0", "cursor", "set", str(x + dx), str(y + dy))
            if shift:
                # Let the private compositor issue both button events while
                # Shift is down. Starting wtype and guessing when it has
                # the modifier can send an ordinary click to the shell.
                run("wtype", "-M", "shift", "-k", "F12", "-m", "shift")
            else:
                for action in ("press", "release"):
                    run("swaymsg", "-q", "seat", "seat0", "cursor", action, "button2")
            run("swaymsg", "-q", "seat", "seat0", "cursor", "set", "1", "1")

        def check(name, expected):
            time.sleep(max(settle, .5))
            data = received.read_bytes()
            (output / f"{name}.bin").write_bytes(data)
            run("grim", "-g", f'{x},{y} {rect["width"]}x{rect["height"]}', output / f"{name}.png")
            if client.poll() is not None or data != expected:
                raise RuntimeError(f"{name} received {data!r}, expected {expected!r}")

        if scheme:
            verify_terminal_scheme(root, output, check, scheme)
            if profile.read_text() != settings:
                raise RuntimeError("Terminal changed the saved color scheme")
            if scheme == "Harbor":
                files = profile.with_name("terminal-themes").iterdir()
                if {p.name: p.read_text() for p in files} != themes:
                    raise RuntimeError("Terminal changed the local theme files")
            return
        if speed:
            samples = terminal_scroll_samples(output, check, seat, run, x, y, speed)
            if profile.read_text() != settings:
                raise RuntimeError("Terminal changed the scroll speed profile")
            return samples

        offer(b"ordinary clipboard")
        if cursor:
            verify_terminal_cursor(root, output, rect, check, cursor)
        if ansi:
            verify_terminal_palette(root, output, check, palette)
        if tabs:
            # The raw reader produces no more output until prompted. Keep
            # the cursor steady in the tab captures and check that the
            # pane actually applied the private profile at startup.
            time.sleep(max(settle, .5))
            area = f'{x + 12},{y + 145} {rect["width"] - 24}x{rect["height"] - 161}'
            first = run("grim", "-t", "ppm", "-g", area, "-")
            for _ in range(12):
                time.sleep(.15)
                if run("grim", "-t", "ppm", "-g", area, "-") != first:
                    raise RuntimeError("Terminal grid changed with cursorBlink disabled")
            print("Verified a steady idle grid with cursorBlink disabled")
        if review:
            # Requires an available FinnIntelligence app. Only review and
            # cancel. Never accept a draft or start an assistant in this test.
            check("draft-ready", b"")
            run("wtype", "-M", "ctrl", "-M", "shift", "-k", "a", "-m", "shift", "-m", "ctrl")
            check("draft-selected", b"")
            selected = run("wl-paste", "-n", "-p")
            if selected.rstrip(b"\n") != sample:
                raise RuntimeError("Unexpected draft selection")
            from PIL import Image, ImageChops

            def center(name):
                with Image.open(output / f"{name}.png") as frame:
                    return frame.convert("L").crop((260, 198, 540, 350))

            selected_frame = center("draft-selected")
            # Both actions follow Copy, Paste, Select All and Copy All Output.
            for name, offset in (("draft", 4), ("summary", 5)):
                run("wtype", "-M", "shift", "-k", "F10", "-m", "shift")
                check(f"{name}-menu", b"")
                run("wtype", "-k", "Home", *(["-k", "Down"] * offset), "-k", "Return")
                check(f"{name}-review", b"")
                run("wtype", "x", "-k", "Escape")
                check(f"{name}-cancel", b"")
                if (not window() or run("wl-paste", "-n", "-p") != selected
                        or run("wl-paste", "-n") != b"ordinary clipboard"):
                    raise RuntimeError(f"{name} review lost the active pane or changed the selections")
                shown = ImageChops.difference(selected_frame, center(f"{name}-review"))
                if (sum(shown.histogram()[32:]) < 800
                        or ImageChops.difference(selected_frame, center(f"{name}-cancel")).getbbox()):
                    raise RuntimeError(f"{name} review did not open and close inside Terminal")
            if not ImageChops.difference(center("draft-review"), center("summary-review")).getbbox():
                raise RuntimeError("Draft and summary must have distinct reviews")
            print("Verified draft and summary review, cancellation, shell input and both selections")
        if selection:
            verify_terminal_drag(run, seat, rect, check, offer, sample, selection == "1")
            if colors or custom:
                verify_terminal_colors(output, custom, colors)
        offer(b"primary\nsecond\n", "-p")
        if links:
            verify_terminal_links(root, output, run, rect, settle, check)
            offer(b"ordinary clipboard")
        middle()
        check("pending", b"")
        run("wtype", "-k", "Return")
        check("default-cancel", b"")
        middle()
        check("confirm", b"")
        offer(b"changed", "-p")
        run("wtype", "-k", "Tab", "-k", "Return")
        approved = b"\x1b[200~primary\rsecond\r\x1b[201~"
        check("snapshot", approved)
        middle()
        approved += b"\x1b[200~changed\x1b[201~"
        check("single", approved)

        # Keep the raw reader in bracketed mode. A held paste must
        # deliver one complete frame, and a fresh press must work again.
        run("swaymsg", "-q", "input", "type:keyboard", "repeat_delay", "330")
        run("swaymsg", "-q", "input", "type:keyboard", "repeat_rate", "16")
        for name, keys, key, text in [
                ("clipboard", ["ctrl", "shift"], "v", b"ordinary clipboard"),
                ("primary", ["shift"], "Insert", b"changed")]:
            # Release each modifier before testing unmodified mouse reports.
            press = [arg for k in keys for arg in ("-M", k)]
            release = [arg for k in reversed(keys) for arg in ("-m", k)]
            frame = b"\x1b[200~" + text + b"\x1b[201~"
            run("wtype", *press, "-P", key, "-s", "1100", "-p", key, *release)
            approved += frame
            check(name + "-held", approved)
            run("wtype", *press, "-k", key, *release)
            approved += frame
            check(name + "-again", approved)
        print("Verified one bracketed paste per press from the clipboard and PRIMARY")

        (root / "track").touch()
        wait_until((root / "tracking").exists, "Mouse mode did not start")
        offer(b"trailing\n", "-p")
        middle()
        wait_until(lambda: received.read_bytes().endswith(b"m"), "Missing SGR mouse release")
        reports = received.read_bytes()[len(approved):]
        if not re.fullmatch(rb"\x1b\[<1;(\d+);(\d+)M\x1b\[<1;\1;\2m", reports):
            raise RuntimeError(f"Expected one SGR middle press and release, got {reports!r}")
        approved += reports
        check("reports", approved)
        middle(shift=True)
        check("shift", approved)
        run("wtype", "-k", "Tab", "-k", "Return")
        approved += b"\x1b[200~trailing\r\x1b[201~"
        check("override", approved)
        middle()
        approved += reports
        check("resumed", approved)
        if scrollbar:
            # The 3 px overlay must pass clicks through to the same
            # foreground program. Aim at the middle of the bottom thumb.
            middle(at=(rect["width"] - 21, rect["height"] - 48))
            wait_until(lambda: received.read_bytes()[len(approved):].endswith(b"m"),
                       "Missing SGR mouse release at the scroll indicator")
            edge = received.read_bytes()[len(approved):]
            if not re.fullmatch(rb"\x1b\[<1;(\d+);(\d+)M\x1b\[<1;\1;\2m", edge):
                raise RuntimeError(f"Expected one SGR click at the scroll indicator, got {edge!r}")
            approved += edge
            run("swaymsg", "-q", "seat", "seat0", "cursor", "set", str(x + 120), str(y + 250))
        # VTE may decline a click on a history row even in mouse mode.
        # A nonempty single-line PRIMARY would reach the raw reader immediately.
        offer(b"scroll-line", "-p")
        run("wtype", "-M", "shift", "-k", "Page_Up", "-m", "shift")
        check("history", approved)
        if scrollbar:
            verify_terminal_scrollbar(output, scrollbar != "0")
        middle()
        check("ignored", approved)
        middle(shift=True)
        approved += b"\x1b[200~scroll-line\x1b[201~"
        check("explicit", approved)
        if tabs:
            verify_tab_order(root, output, run, seat, rect, settle, approved)
        if (tabs or selection or cursor or scrollbar) and profile.read_text() != settings:
            raise RuntimeError("Terminal modified the private profile")
    print("Verified middle paste, cancellation, original PRIMARY, Shift override and SGR mouse reports")


def terminal_icon_contrast(frame, dark):
    """Measure the three GTK window glyphs on the 1× Terminal fixture."""
    def luminance(rgb):
        def linear(value):
            v = value / 255
            return v / 12.92 if v <= .04045 else ((v + .055) / 1.055) ** 2.4

        r, g, b = map(linear, rgb)
        return .2126 * r + .7152 * g + .0722 * b

    scores = {}
    for name, right in (("Maximize", 86), ("Minimize", 58), ("Close", 30)):
        x = frame.width - right
        # Inside each 28px button, away from its neighbors and rounded
        # corners. Use the median background and require six ink pixels
        # so a stray pixel or a JPEG edge cannot pass for a visible icon.
        tile = frame.crop((x - 9, 18, x + 9, 36)).convert("RGB")
        samples = sorted(luminance(tile.getpixel((u, v))) for u in range(18) for v in range(18))
        background = samples[len(samples) // 2] + .05
        light = (samples[-6] + .05) / background
        shadow = background / (samples[5] + .05)
        # A dark icon on a dark bar cannot satisfy the light-ink check.
        correct = (light > shadow) == dark and (background < .55) == dark
        scores[name] = max(light, shadow), correct
    return scores


def verify_terminal_controls(desktop, window, root, output, wait_checked, pause, check_copy):
    """Verify actual PTY sizes and the visible grid, independently of the UI labels."""
    import io
    from PIL import Image

    output.mkdir(parents=True, exist_ok=False)
    x, y = window["x"], window["y"]
    area = (x, y, x + window["width"], y + window["height"])

    def capture(name):
        data = desktop.screenshot()
        (output / f"{name}.jpg").write_bytes(data)
        with Image.open(io.BytesIO(data)) as frame:
            grid = frame.crop(area).convert("RGB")
        colors = grid.getcolors(maxcolors=grid.width * grid.height)
        return sum(count for count, (r, g, b) in colors if r - max(g, b) > 55)

    def command(text):
        desktop.act(dict(action="type", text=text), dict(action="key", chord="Enter"))

    def size(name, chord=None, count=1, *, expected=None):
        if chord:
            desktop.act(*(dict(action="key", chord=chord) for _ in range(count)))
            pause(0.4)
            # A preview missing the shortcut can leave literal characters
            # on the shell prompt. Measure the grid even in this case.
            desktop.act(dict(action="key", chord="Ctrl+U"))
        # The key event can be processed before GTK allocates the new grid.
        # Query the foreground PTY again on a mismatch, never repeat a key.
        # A slow shell can spend the whole resize timeout returning the
        # first, stale size. Start the retry window on that response.
        deadline = None
        attempt = 0
        while True:
            path = root / (name if not attempt else f"{name}-{attempt}")
            command(f"stty size > {path.name}")
            wait_checked(lambda: path.exists() and len(path.read_text().split()) == 2,
                         "The terminal did not return its dimensions")
            body = path.read_text()
            grid = tuple(map(int, body.split()))
            if expected is None or expected(grid):
                break
            if deadline is None:
                deadline = time.monotonic() + 5
            elif time.monotonic() >= deadline:
                break
            print(name, "waiting for resize", grid, flush=True)
            attempt += 1
            time.sleep(0.2)
        (output / f"{name}.txt").write_text(body)
        print(name, grid, flush=True)
        return grid

    def theme(name, dark, accent, selected=None):
        prefs = root / ".config/finn/settings"
        prefs.parent.mkdir(parents=True, exist_ok=True)
        updated = prefs.with_suffix(".next")
        updated.write_text(f"dark={int(dark)}\naccent={accent}\nreduced_motion=1\n")
        updated.replace(prefs)

        def ready():
            data = desktop.screenshot()
            with Image.open(io.BytesIO(data)) as im:
                frame = im.crop(area).convert("RGB")
            paper = frame.getpixel((frame.width - 65, frame.height - 55))
            if not (max(paper) < 42 if dark else min(paper) > 225):
                return False
            # The accent changes while Select All remains active. Avoid
            # relying on cursor blink or the exact contents of a prompt.
            region = frame.crop((frame.width // 2, 145, frame.width - 35, 216))
            if selected is not None:
                colors = region.getcolors(maxcolors=region.width * region.height)
                if sum(n for n, rgb in colors if selected(*rgb)) < 4500:
                    return False
            else:
                # A true-color strip set by the foreground program survives
                # a theme switch and deselection.
                body = frame.crop((18, 140, frame.width - 18, frame.height - 18))
                colors = body.getcolors(maxcolors=body.width * body.height)
                if sum(n for n, (r, g, b) in colors
                       if r < 70 and 110 < g < 165 and 175 < b < 225) < 1500:
                    return False
            (output / f"{name}.jpg").write_bytes(data)
            return True

        wait_checked(ready, f"Missing live Terminal palette for {name}")

    command(r"printf '\033[48;2;31;140;200m%40s\033[0m\n' demo && touch vte-colors")
    wait_checked(lambda: (root / "vte-colors").is_file(), "Missing colored terminal output")
    theme("light", False, "#AE1D67")
    desktop.act(dict(action="key", chord="Ctrl+Shift+A"))
    theme("rose", False, "#AE1D67", lambda r, g, b: r - g > 35 and b - g > 14)
    theme("green", False, "#008844", lambda r, g, b: g - r > 35 and g - b > 12)
    theme("night", True, "#0092DD", lambda r, g, b: b - r > 60 and b - g > 15 and b < 145)
    desktop.act(click(x + 150, y + 258))
    theme("dark", True, "#0092DD")
    theme("day", False, "#AE1D67")
    print("Verified live Terminal appearance, selection accent and persistent true-color output")

    if os.environ.get("FINN_TEST_VTE_WINDOW_ICONS") == "1":
        issues = []
        for mode in ("light", "rose", "green", "night", "dark", "day"):
            with Image.open(output / f"{mode}.jpg") as image:
                scores = terminal_icon_contrast(image.crop(area), mode in ("night", "dark"))
            for button, (ratio, correct) in scores.items():
                if ratio < 3 or not correct:
                    reason = "" if correct else " (wrong ink or theme)"
                    issues.append(f"{mode} {button} {ratio:.2f}:1{reason}")
        if issues:
            raise RuntimeError("Terminal window icon contrast below 3:1 or reversed — " + ", ".join(issues))
        print("Verified Terminal window icon contrast in light, dark and restored light modes")

    normal = size("normal")
    if os.environ.get("FINN_TEST_VTE_PROGRESS") == "1":
        # VTE 0.80 and later expose OSC 9;4 properties. Use the string
        # terminator (ESC backslash), not BEL. The selection underline,
        # title and pointer remain fixed in this crop, outside the PTY.
        from PIL import ImageChops

        def tab_region(data):
            with Image.open(io.BytesIO(data)) as image:
                return image.crop((x + 24, y + 66, x + 147, y + 102)).convert("RGB")

        def difference(left, right):
            diff = ImageChops.difference(left, right)
            return sum(n * sum(channels) for n, channels in diff.getcolors(5000))

        def accent(view):
            # Match the custom rose accent from the live theme check above.
            # Allow slight JPEG variation at the edges of the two-pixel line.
            return sum(n for n, (r, g, b) in view.getcolors(5000)
                       if r > 130 and g < 75 and 50 < b < 150)

        idle = tab_region(desktop.screenshot())

        def progress(name, report, ready):
            marker = "progress-" + name
            command(r"printf '\033]9;4;" + report + r"\033\134' && touch " + marker)
            wait_checked(lambda: (root / marker).is_file(), "No progress report from the shell")

            def presented():
                data = desktop.screenshot()
                view = tab_region(data)
                if ready(view):
                    (output / f"{marker}.jpg").write_bytes(data)
                    return view
                return None

            wait_checked(presented, f"Missing Terminal progress frame for {name}")
            return tab_region((output / f"{marker}.jpg").read_bytes())

        quarter = progress("quarter", "1;25", lambda view: accent(view) > 8)
        most = progress("most", "1;75", lambda view: 2 * accent(quarter) < accent(view) < 4 * accent(quarter))
        paused = progress("paused", "4;75", lambda view: difference(view, most) > 1400
                          and difference(view, idle) > 3000)
        error = progress("error", "2;75", lambda view: difference(view, paused) > 1400
                         and difference(view, idle) > 3000)
        busy = progress("busy", "3;0", lambda view: difference(view, error) > 1400
                        and 8 < accent(view) < accent(most) * 0.65)
        pause(0.45)
        if difference(busy, tab_region(desktop.screenshot())):
            raise RuntimeError("Indeterminate progress moved with reduced motion enabled")
        progress("cleared", "0;0", lambda view: difference(view, idle) == 0)
        if size("progress-size") != normal:
            raise RuntimeError("A progress report resized the shell")
        print("Verified two progress levels, pause, error, reduced motion and reset on a live PTY")

    large = size("larger", "Ctrl+=", 3, expected=lambda grid: all(a < b for a, b in zip(grid, normal)))
    small = size("smaller", "Ctrl+-", 6, expected=lambda grid: all(a > b for a, b in zip(grid, normal)))
    if os.environ.get("FINN_TEST_VTE_ZOOM") == "1":
        # From the profile's 16 px, two groups of three steps reach
        # 13 and then 10. An ignored profile would hit 10 on the first.
        minimum = size("minimum", "Ctrl+-", 3, expected=lambda grid: all(
            a > b for a, b in zip(grid, small)))
        if not all(a > b for a, b in zip(minimum, small)):
            raise RuntimeError("Terminal did not start at the saved text size")
        if size("minimum-again", "Ctrl+-") != minimum:
            raise RuntimeError("Terminal zoomed below the minimum text size")
        if (root / ".config/finn/finn-terminal.conf").read_text() != "fontSize=16\n":
            raise RuntimeError("Zoom modified the saved Terminal profile")
    restored = size("restored", "Ctrl+0", expected=lambda grid: grid == normal)
    if restored != normal or not all(a < b < c for a, b, c in zip(large, normal, small)):
        raise RuntimeError("Zoom did not resize the PTY and restore the original grid")
    command(r"printf '\033[41m%48s\033[0m\n' a b c d && touch stripes")
    wait_checked(lambda: (root / "stripes").is_file(), "Missing colored output")
    # A raw one-byte foreground reader detects even keys that a line
    # discipline would otherwise consume. Only the final z should arrive.
    command("stty raw -echo && touch vte-raw && dd bs=1 count=1 of=vte-key 2>/dev/null"
            " && stty sane && touch vte-restored")
    wait_checked(lambda: (root / "vte-raw").is_file(), "Raw foreground reader missing")
    pause(0.4)
    before = capture("before-clear")
    desktop.act(dict(action="key", chord="Ctrl+Shift+K"))
    pause(0.5)
    after = capture("cleared")
    if before - after < 3500:
        raise RuntimeError(f"Clear left the visible terminal output in place ({before}, {after})")
    desktop.act(dict(action="type", text="z"))
    wait_checked(lambda: (root / "vte-restored").is_file(), "Foreground reader did not exit")
    if (root / "vte-key").read_bytes() != b"z":
        raise RuntimeError("Clear sent data to the foreground job")
    if size("after-clear") != normal:
        raise RuntimeError("Clear changed the PTY size")
    print("Verified zoom, reset and visible clear with a live foreground shell")

    def shortcut(chord):
        desktop.act(dict(action="key", chord=chord))
        pause(0.5)

    # Neither complete match appears in the echoed command. The raw reader
    # detects any shortcut, query or navigation leaking to the foreground.
    (root / "find-source").write_text(
        r"printf 'one %s.[7] first\nsecond %s.[7] last\n' FinnOS finnos && "
        "stty raw -echo && touch find-live && dd bs=1 count=1 of=find-key 2>/dev/null "
        "&& stty sane && touch find-done\n")
    command("sh ./find-source")
    wait_checked(lambda: (root / "find-live").exists(), "Search key reader did not start")
    for name, query, keys, expected in [
        ("next", "finnos.[7]", ("Enter",), b"FinnOS.[7]"),
        ("previous", "finnos.[7]", ("Enter", "Shift+Enter"), b"finnos.[7]"),
        ("single", "finnos.[7] last", ("Enter",), b"finnos.[7] last"),
    ]:
        shortcut("Ctrl+Shift+F")
        desktop.act(dict(action="type", text=query))
        pause(0.45)
        for key in keys:
            shortcut(key)
        capture("find-" + name)
        shortcut("Escape")
        check_copy(expected)
    # Reopen Find on the same live shell after changing the disposable
    # profile. The clipboard preserves the case of the actual match.
    config = root / ".config/finn/finn-terminal.conf"
    for name, value, expected in [
        ("strict", '"YES" ; literal', b"finnos.[7]"),
        ("folded", "off", b"FinnOS.[7]"),
    ]:
        profile = f"[Behavior]\nsearchCaseSensitive={value}\n"
        config.write_text(profile)
        shortcut("Ctrl+Shift+F")
        desktop.act(dict(action="type", text="finnos.[7]"))
        pause(0.45)
        shortcut("Enter")
        capture("find-" + name)
        shortcut("Escape")
        check_copy(expected)
        if config.read_text() != profile:
            raise RuntimeError("Search modified the Terminal profile")
    config.unlink()
    print("Verified profile case changes across two searches on the same PTY")
    # Copy/Cut in either entry must not publish a GTK persistence
    # request on a Wayland source that has already been used.
    shortcut("Ctrl+Shift+F")
    desktop.act(dict(action="type", text="sample"), dict(action="key", chord="Ctrl+A"))
    check_copy(b"sample", "Ctrl+X")
    desktop.act(dict(action="type", text="query"), dict(action="key", chord="Ctrl+A"))
    check_copy(b"query", "Ctrl+C")
    shortcut("Escape")

    def edit_title():
        shortcut("Shift+F10")
        desktop.act(*(dict(action="key", chord=key) for key in ("End", "Up", "Up", "Enter")))
        pause(0.5)

    def selected_title(name):
        # The input request can return with only part of the title drawn.
        # Check it through another client, then wait for the selection to
        # settle after focus returns. Compare only the centered editor.
        check_copy(b"Build 12", "Ctrl+C")
        data = desktop.still(name, lambda _: True)
        cx, cy = x + window["width"] // 2, y + window["height"] // 2
        with Image.open(io.BytesIO(data)) as frame:
            field = frame.crop((cx - 96, cy - 7, cx + 80, cy + 15)).convert("RGB")
        return data, field.tobytes()

    edit_title()
    desktop.act(dict(action="type", text="Build 12"), dict(action="key", chord="Ctrl+A"))
    draft, selected = selected_title("title-draft")
    shortcut("Enter")
    capture("title-saved")
    edit_title()
    if selected_title("title-reopened")[1] != selected:
        raise RuntimeError("The selected tab title changed after saving")
    (output / "title-editor.jpg").write_bytes(draft)
    desktop.act(dict(action="key", chord="Ctrl+A"), dict(action="type", text="discard"))
    shortcut("Escape")
    edit_title()
    check_copy(b"Build 12", "Ctrl+X")
    shortcut("Enter")
    capture("title-reset")
    print("Verified Terminal entry Copy and Cut, title save, cancel and reset")
    shortcut("Ctrl+F")
    wait_checked(lambda: (root / "find-done").exists(), "Ctrl+F did not reach the foreground")
    if (root / "find-key").read_bytes() != b"\x06" or size("after-search") != normal:
        raise RuntimeError("Search affected PTY input or size")
    print("Verified literal search, wrapped navigation, match copy and foreground Ctrl+F")

    def copy_output(name, grid, select):
        # The first line scrolls out of view. Include a soft wrap, cursor
        # movement, empty lines, colors and padding before the last row.
        _, columns = grid
        marker = "Keeper" if select else "Split"
        # VTE counts visible and wrapped rows. Put the marker on the
        # oldest retained row, after enough lines to exercise eviction.
        limit = 5000 if select else 777
        lines = [marker, *(str(i) for i in range(limit - 6)), "ß" * (columns + 8), ""]
        shown = "\n".join([*lines, "Öykü     end  ", "\033[31mVisible\033[0m   "])
        expected = "\n".join([*lines, "Öykü     end", "Visible"]).encode()
        (root / f"{name}-data").write_bytes(
            b"\033[H\033[2J\033[3J" + b"discard\n" * 32
            + shown.replace("     end", "\033[5Cend").encode())
        (root / f"{name}-script").write_text(
            f"set -e\ncat {name}-data\nstty raw -echo\ntouch {name}-ready\n"
            f"dd bs=1 count=1 of={name}-key 2>/dev/null\nstty sane\ntouch {name}-done\n")
        command(f"sh ./{name}-script")
        wait_checked(lambda: (root / f"{name}-ready").exists(), "Output reader did not start")
        if select:
            shortcut("Ctrl+Shift+F")
            desktop.act(dict(action="type", text=marker))
            shortcut("Enter")
            shortcut("Escape")
            check_copy(marker.encode())
            capture(name + "-before")
        else:
            # The helper can enter raw mode while VTE still shows the
            # preceding command. Wait for its final red "Visible" line
            # in the right pane. A blinking cursor occupies one cell.
            def visible(data):
                right, bottom = area[2:]
                with Image.open(io.BytesIO(data)) as frame:
                    box = (x + window["width"] // 2, bottom - 90, right - 12, bottom - 12)
                    strip = frame.crop(box).convert("RGB")
                columns = set()
                for row in range(strip.height):
                    for col in range(strip.width):
                        r, g, b = strip.getpixel((col, row))
                        if r > max(g, b) + 65:
                            columns.add(col)
                return len(columns) >= 20

            label = name + "-before"
            (output / f"{label}.jpg").write_bytes(desktop.capture(label, visible))
        shortcut("Shift+F10")
        # Copy is skipped without a selection. Paste has an existing offer.
        desktop.act(*(dict(action="key", chord="Down") for _ in range(3 if select else 2)))
        pause(0.4)
        capture(name + "-menu")
        check_copy(expected, "Enter")
        capture(name + "-after")
        if select:
            check_copy(marker.encode())
        desktop.act(dict(action="type", text="z"))
        wait_checked(lambda: (root / f"{name}-done").exists(), "Output reader did not finish")
        if (root / f"{name}-key").read_bytes() != b"z":
            raise RuntimeError("Copy All Output sent input to the foreground job")

    copy_output("full-output", normal, True)
    print("Verified whole scrollback copy, soft wraps, Unicode, selection and raw PTY input")

    if os.environ.get("FINN_TEST_VTE_PROMPTS") == "1":
        # Overflow the preview's 5,000-row history before three OSC 133
        # prompts. Similar unmarked output between them is not a stop.
        (root / "prompt-source").write_text(r"""
set -e
seq 1 5050
for color in 1 2 3; do
    printf '\033]133;A\033\134\033[4%sm%40s\033[0m\033]133;B\033\134 example\n' "$color" prompt
    printf '\033]133;C\033\134'
    seq 1 16
    printf 'unmarked prompt >\n'
    seq 17 32
    printf '\033]133;D;0\033\134'
done
stty raw -echo
touch prompts-live
dd bs=1 count=1 of=prompt-key 2>/dev/null
stty sane
touch prompts-done
""")
        command("sh ./prompt-source")
        wait_checked(lambda: (root / "prompts-live").exists(), "Shell marks did not start")
        pause(0.4)

        def prompt(name, chord, channels):
            shortcut(chord)

            def at_prompt():
                data = desktop.screenshot()
                with Image.open(io.BytesIO(data)) as frame:
                    top = frame.crop((x + 25, y + 146, x + 250, y + 159)).convert("RGB")
                colors = top.getcolors(top.width * top.height)
                matches = sum(n for n, rgb in colors
                              if all(c > 135 if flag else c < 65 for c, flag in zip(rgb, channels)))
                if matches < 2000:
                    return False
                (output / f"prompt-{name}.jpg").write_bytes(data)
                return True

            wait_checked(at_prompt, f"Missing prompt at top of screen for {name}")

        prompt("third", "Ctrl+Shift+Left", (1, 1, 0))
        prompt("second", "Ctrl+Shift+Left", (0, 1, 0))
        prompt("first", "Ctrl+Shift+Left", (1, 0, 0))
        prompt("forward", "Ctrl+Shift+Right", (0, 1, 0))
        prompt("latest", "Ctrl+Shift+Right", (1, 1, 0))
        shortcut("Ctrl+Shift+Right")
        shortcut("Ctrl+F")
        wait_checked(lambda: (root / "prompts-done").exists(), "Could not resume foreground input")
        if (root / "prompt-key").read_bytes() != b"\x06" or size("after-prompts") != normal:
            raise RuntimeError("Prompt navigation affected PTY input or size")
        print("Verified OSC 133 prompt navigation through retained history")

    def shell(name):
        path = root / name
        command(f"echo $$ > {name}")
        wait_checked(lambda: path.is_file() and path.read_text().strip().isdigit(),
                     f"Missing shell identifier at {name}")
        return int(path.read_text())

    def close_sheet(name):
        # Park off the title bar while checking the confirmation sheet.
        # Exercise an intentional hover after cancelling it below.
        desktop.act(click(x + window["width"] - 30, y + 27),
                    dict(action="pointer", x=x + 100, y=y + 190))
        pause(0.5)

        # Input can be acknowledged while the previous frame is still
        # visible. Wait for the 36% shade on the unused light grid, then
        # compare against the actual background after dismissal below.
        def shaded(data):
            with Image.open(io.BytesIO(data)) as frame:
                value = frame.convert("L").getpixel(paper_sample)
            return 0.64 * 225 - 8 <= value <= 0.64 * 255 + 8

        data = desktop.capture(name, shaded)
        (output / f"{name}.jpg").write_bytes(data)

    def directory(name, expected, before=""):
        # Test the physical directory of the live shell, not OSC output or
        # a tab label. HOME is the private fixture, independent of the cwd.
        path = root / name
        command(before + f'pwd -P > "$HOME"/{name}')
        wait_checked(lambda: path.exists() and path.read_text().endswith("\n"),
                     f"Missing working directory at {name}")
        actual = Path(path.read_text().rstrip("\n"))
        if not actual.samefile(root / expected):
            raise RuntimeError(f"{name}: expected {expected}, observed {actual.name}")
        (output / f"{name}.txt").write_text(f"{expected}\n")

    (root / "tab project").mkdir()
    (root / "split project").mkdir()
    original = shell("first-tab")
    directory("first-dir", "tab project", "cd 'tab project' && ")
    shortcut("Ctrl+Shift+T")
    directory("tab-inherits", "tab project")
    directory("tab-home", ".", "cd && ")
    second = shell("second-tab")
    if original == second:
        raise RuntimeError("New tab did not start its own shell")
    command(r"printf '\033]2;Editor\007'")
    if size("tab-zoom", "Ctrl+=", 3, expected=lambda grid: grid == large) != large:
        raise RuntimeError("The second tab did not respond to zoom")
    shortcut("Ctrl+PageUp")
    directory("original-still-here", "tab project")
    directory("original-home", ".", "cd && ")
    if shell("previous-tab") != original or size("tab-shared", expected=lambda grid: grid == large) != large:
        raise RuntimeError("The first tab lost its shell or shared text size")
    shortcut("Ctrl+PageDown")
    # The size file can exist before the shell has redrawn its prompt.
    # Return to the same tab before taking the picture.
    capture("two-tabs")
    if shell("next-tab") != second:
        raise RuntimeError("Switching to the next tab lost the second shell")
    shortcut("Ctrl+Tab")
    if shell("tab-forward") != original:
        raise RuntimeError("Ctrl+Tab failed to return to the first shell")
    shortcut("Ctrl+Shift+Tab")
    if shell("tab-backward") != second:
        raise RuntimeError("Ctrl+Shift+Tab failed to return to the last shell")
    paper_sample = (x + window["width"] - 65, y + window["height"] - 55)
    close_sheet("confirm-close")
    # Closing a tab must be blocked until the user dismisses the sheet.
    shortcut("Ctrl+Shift+W")
    shortcut("Escape")

    # The review compositor lacks popup roles. Hover used to disconnect
    # the entire Terminal as soon as a key dismissed the Close tooltip.
    from PIL import ImageChops

    right = x + window["width"]
    # Below the controls, clear of the hover tint and blinking cursor.
    close_hint = (right - 128, y + 57, right - 8, y + 96)
    title_hint = (x + 150, y + 108, x + 310, y + 140)

    def hint_region(name, region):
        capture(name)
        with Image.open(output / f"{name}.jpg") as shot:
            return shot.crop(region).convert("L")

    def changed_pixels(before, after):
        return sum(ImageChops.difference(before, after).histogram()[32:])

    before = hint_region("close-ready", close_hint)
    desktop.act(dict(action="pointer", x=x + window["width"] - 29, y=y + 27))
    pause(1.25)
    hovered = hint_region("close-hover", close_hint)
    shortcut("Ctrl+U")
    if not any(w["id"] == window["id"] and w["focused"] for w in desktop.windows()):
        raise RuntimeError("Terminal lost focus or disconnected after dismissing Close")
    dismissed = hint_region("close-dismissed", close_hint)
    if changed_pixels(before, hovered) < 60 or changed_pixels(before, dismissed) > 12:
        raise RuntimeError("The Close hint did not appear and dismiss inside Terminal")
    if shell("cancel-close") != second:
        raise RuntimeError("Cancelling Close All did not restore the active shell")

    # The sheet dims the grid, leaving the PTY dimensions intact. Sample
    # the same unused light background as the live appearance checks.
    def paper(name):
        with Image.open(output / f"{name}.jpg") as frame:
            return frame.convert("L").getpixel(paper_sample)

    background = paper("close-dismissed")
    if background < 225 or abs(paper("confirm-close") - 0.64 * background) > 8:
        raise RuntimeError("Close All did not dim the grid")

    close_sheet("close-again")
    # A press on the message must stay inside the sheet. The next
    # click overlaps the first tab, which must not become active.
    desktop.act(click(x + window["width"] // 2, y + window["height"] // 2 + 20))
    pause(0.35)
    capture("close-inside")
    if abs(paper("close-inside") - paper("confirm-close")) > 4:
        raise RuntimeError("Clicking the sheet dismissed it")
    desktop.act(click(x + 68, y + 78))
    pause(0.5)
    capture("close-outside")
    if abs(paper("close-outside") - background) > 4 or shell("outside-cancel") != second:
        raise RuntimeError("An outside click did not restore the second shell")
    print("Verified Close All shading, inside and outside clicks and shell focus")

    # Jump from the second tab to the window edge in a single motion.
    # A second event can mask a stale GTK tooltip query.
    before = hint_region("tab-ready", title_hint)
    desktop.act(dict(action="pointer", x=x + 205, y=y + 84))
    pause(1.25)
    hovered = hint_region("tab-hover", title_hint)
    desktop.act(dict(action="pointer", x=right - 11, y=y + 210))
    pause(0.6)
    dismissed = hint_region("tab-dismissed", title_hint)
    if changed_pixels(before, hovered) < 60 or changed_pixels(before, dismissed) > 12:
        raise RuntimeError("The second tab hint did not appear and clear on pointer exit")
    shortcut("Ctrl+Shift+W")
    if (shell("remaining-tab") != original
            or size("tab-restored", "Ctrl+0", expected=lambda grid: grid == normal) != normal):
        raise RuntimeError("Closing the second tab lost the first shell or text size")
    wait_checked(lambda: not Path(f"/proc/{second}").exists(), "Closed tab shell still running")
    print("Verified independent tabs, shared zoom, input focus, close cancellation and shell exit")

    directory("split-source", "split project", "cd 'split project' && ")
    # Only the next panes should pick up the private Terminal preference.
    profile = "[Behavior]\nscrollbackLimit=777  # rows\nsplitRatio=0.58\n"
    config.write_text(profile)
    shortcut("Ctrl+Shift+D")
    directory("split-inherits", "split project")
    directory("active-side", "tab project", "cd '../tab project' && ")
    shortcut("Ctrl+Shift+T")
    directory("tab-from-split", "tab project")
    shortcut("Ctrl+Shift+W")
    desktop.act(click(x + window["width"] - 120, y + 180))
    directory("side-still-here", "tab project")
    directory("side-home", ".", "cd && ")
    side = shell("split-shell")
    if side == original:
        raise RuntimeError("Split did not start an independent shell")
    side_grid = size("split-side", expected=lambda grid: 0 < grid[1] < normal[1] / 2)
    capture("split")
    copy_output("side-output", side_grid, False)
    if config.read_text() != profile:
        raise RuntimeError("The preview modified the Terminal preference")
    print("Verified Copy All Output on the split pane without a selection")
    desktop.act(click(x + 120, y + 180))
    directory("left-still-here", "split project")
    directory("left-home", ".", "cd && ")
    print("Verified new tab and split directories from the active shell and independent cd")
    if shell("split-first") != original:
        raise RuntimeError("Clicking the first pane did not direct input to it")
    first_grid = size("split-first-size", expected=lambda grid: normal[1] / 2 < grid[1] < normal[1])
    if not all(0 < cols < normal[1] for _, cols in (first_grid, side_grid)):
        raise RuntimeError("The two PTYs did not both shrink to the split width")
    # Use the real PTY dimensions. Allow for the divider, cell rounding
    # and padding on each pane. An equal split must still fail.
    share = first_grid[1] / (first_grid[1] + side_grid[1])
    if not 0.54 <= share <= 0.62:
        raise RuntimeError(f"Saved split ratio did not reach the PTYs: {first_grid} {side_grid}")
    shortcut("Ctrl+Shift+D")
    if size("split-hidden", expected=lambda grid: grid == normal) != normal:
        raise RuntimeError("Hiding the split did not restore the first PTY")
    close_sheet("confirm-hidden")
    shortcut("Escape")
    if shell("hidden-cancel") != original:
        raise RuntimeError("Close confirmation lost the first shell")
    close_sheet("close-hidden-again")
    desktop.act(dict(action="pointer", x=x + 49, y=y + window["height"] - 45, button="right"))
    pause(0.5)
    if shell("hidden-outside") != original:
        raise RuntimeError("Close confirmation lost the first shell")
    # New panes pick up a changed preference. A hidden session keeps
    # the profile it opened with, even when the file changes.
    updated = profile.replace("splitRatio=0.58", "splitRatio=0.35")
    config.write_text(updated)
    shortcut("Ctrl+Shift+D")
    if shell("split-again") != side:
        raise RuntimeError("The hidden split did not keep its shell")
    if size("split-again-size", expected=lambda grid: grid == side_grid) != side_grid:
        raise RuntimeError("Reopening the split lost the saved divider position")
    if config.read_text() != updated:
        raise RuntimeError("Reopening the split changed the updated preference")
    print("Verified the saved split ratio and restored PTY size")
    command("exit")
    wait_checked(lambda: not Path(f"/proc/{side}").exists(), "Split shell did not exit")
    shortcut("Ctrl+Shift+D")
    if shell("split-closed") != original or size("split-restored") != normal:
        raise RuntimeError("Closing an ended split disturbed the primary shell")
    print("Verified split PTYs, pointer focus, hide, cancellation, restoration and shell exit")

    # Shift+F10 must not also send its escape sequence. The next plain
    # F10 should be the only input reaching the raw foreground process.
    command("stty raw -echo && touch vte-menu-ready && dd bs=1 count=5 of=vte-f10 2>/dev/null"
            " && stty sane && touch vte-menu-done")
    wait_checked(lambda: (root / "vte-menu-ready").exists(), "Menu key reader did not start")
    shortcut("Shift+F10")
    capture("menu-keyboard")
    shortcut("Escape")
    shortcut("F10")
    wait_checked(lambda: (root / "vte-menu-done").exists(), "Plain F10 did not reach the job")
    if (root / "vte-f10").read_bytes() != b"\033[21~":
        raise RuntimeError("The menu shortcut leaked input to the foreground job")
    # A renamed directory and an unrelated OSC 7 hint exercise the local
    # VTE child lookup. There is no command injection into the new shell.
    directory("menu-source", "tab project", "cd 'tab project' && ")
    (root / "tab project").rename(root / "renamed project")
    directory("menu-renamed", "renamed project", r"printf '\033]7;file://localhost/\007' && ")
    # Without a selection the first active row is Paste. Move through
    # Select All and Copy All Output to New Tab, skipping the separator.
    desktop.act(dict(action="pointer", x=x + 134, y=y + 234, button="right"))
    pause(0.6)
    desktop.act(*(dict(action="key", chord="Down") for _ in range(3)))
    pause(0.3)
    capture("menu-new-tab")
    shortcut("Enter")
    directory("menu-inherits", "renamed project")
    directory("menu-tab-home", ".", "cd && ")
    extra = shell("menu-shell")
    if extra == original:
        raise RuntimeError("The Terminal context menu did not start a new tab")
    shortcut("Ctrl+Shift+W")
    directory("menu-parent-home", ".", "cd && ")
    if shell("menu-original") != original:
        raise RuntimeError("Closing a menu-created tab did not restore the original shell")
    print("Verified Terminal context menu, foreground F10, keyboard activation and renamed directory")


# Chords are expressed in the compositor's current XKB layout. The four
# letters are the keys for Find, Select All, Copy and Undo respectively.
SHORTCUT_LAYOUTS = {
    "us": ("facz", "sound"),
    "de": ("facz", "größe"),
    "fr": ("facz", "été"),
    "ru": ("афся", "звук"),
    "gr": ("φαψζ", "ηχο"),
    "il": ("כשבז", "שלום"),
}


def verify_shortcuts(layout, settings, env, desktop, reader, reader_id, focus, wait, pause, log):
    keys, query = SHORTCUT_LAYOUTS[layout]
    find, select, copy, undo = keys

    def key(chord):
        return dict(action="key", chord=chord)

    def shortcut(letter):
        return key("Ctrl+" + letter)

    def check(expected, *actions, transfer=None):
        # Check each new offer even if undo restores a previous value.
        before = count_in(log, ".set_selection(")
        desktop.act(*actions, key(transfer) if transfer else shortcut(copy))
        wait_source_offer(log, before, wait, f"{layout} failed to offer {expected!r}")
        focus(reader_id, READER_TITLE)
        wait(lambda: reader.status()["offer"] != 0, f"{layout} reader missing offer")
        payload = reader.read(UTF8_MIME)
        if payload != expected.encode("utf-8"):
            raise RuntimeError(f"{layout} expected {expected!r}, got {payload!r}")
        focus(wid, "Settings")

    with log.open("w") as stream, process(
        [settings], dict(env, WAYLAND_DEBUG="client"), stderr=stream
    ):
        wait(lambda: any(w["app"] == "finn-settings-native" and w["focused"]
                         for w in desktop.windows()), f"{layout} Settings missing focus")
        wid = next(w["id"] for w in desktop.windows() if w["app"] == "finn-settings-native")
        pause(0.8)
        check(query, shortcut(find), dict(action="type", text=query), shortcut(select))
        # On AZERTY, Ctrl+Q occupies the US Select All position. It
        # must leave the cursor at the end for the following insertion.
        extra = [shortcut("q")] if layout == "fr" else []
        check(query + "1", key("End"), *extra, dict(action="type", text="1"), shortcut(select))
        check(query, shortcut(undo), shortcut(select))
        check(query + "1", key("Ctrl+Shift+" + undo), shortcut(select))
        # Check the menu accelerator independently from the redo key.
        check(query + "1", key("Shift+F10"))
        # With the caret collapsed, opening the menu and immediately
        # copying must see Select All even before a new frame is drawn.
        desktop.act(key("End"))
        pause(0.3)
        check(query + "1", shortcut(select), key("Shift+F10"))
        # In reverse, disabled Copy must leave the menu open. Otherwise
        # Escape clears the query and the final Copy has no selection.
        check(query + "1", key("End"), key("Shift+F10"), shortcut(copy),
              key("Escape"), shortcut(select))
        # Named keys are independent of the active layout. Exercise
        # both the focused editor and the open menu with a real offer.
        check(query + "1", transfer="Ctrl+Insert")
        check(query + "1", key("Shift+F10"), transfer="Ctrl+Insert")
        check(query + "1", transfer="Shift+Delete")
        receives = count_in(log, ".receive(")
        desktop.act(dict(action="type", text="2"), key("Shift+Insert"))
        wait(lambda: count_in(log, ".receive(") > receives,
             f"{layout} Shift+Insert did not request the clipboard")
        pause(0.4)
        check("2" + query + "1", shortcut(select))
    print(f"Verified {layout} Calculator Copy and Settings typing, Find, Select All, "
          "undo, redo, edit menu Copy, Ctrl+Insert, Shift+Delete and Shift+Insert")


def verify_terminal_shortcuts(layout, terminal, env, desktop, reader, reader_id,
                              focus, wait, pause, root, log):
    find, select, copy, _ = SHORTCUT_LAYOUTS[layout][0]
    paste, tab, split, cut = {"ru": "мевч", "gr": "ωτδχ", "il": "האגס"}.get(layout, "vtdx")

    def chord(letter):
        desktop.act(dict(action="key", chord="Ctrl+Shift+" + letter))

    def read_selection(transfer=None):
        before = count_in(log, ".set_selection(")
        desktop.act(dict(action="key", chord=transfer or "Ctrl+Shift+" + copy))
        wait_source_offer(log, before, wait, f"{layout} Terminal did not offer the selection")
        focus(reader_id, READER_TITLE)
        wait(lambda: reader.status()["offer"], f"{layout} missing Terminal offer")
        return reader.read(UTF8_MIME)

    # Distinct, unsubmitted input in each pane. The test doesn't need to
    # type a shell command in a layout without ASCII letters.
    tokens = ["first-147", "second-258", "third-369"]
    with log.open("w") as stream, process(
        [terminal, "terminal"], env, cwd=root, stderr=stream
    ):
        wait(lambda: any(w["title"] == "Terminal" and w["focused"] for w in desktop.windows()),
             f"{layout} Terminal missing focus")
        wid = next(w["id"] for w in desktop.windows() if w["title"] == "Terminal")
        focus(reader_id, READER_TITLE)
        for action, text in zip((None, tab, split), tokens):
            reader.claim(text)
            before = reader.status()["sends"]
            focus(wid, "Terminal")
            if action:
                chord(action)
            pause(0.8)
            chord(paste)
            wait(lambda: reader.status()["sends"] > before, f"{layout} Terminal paste failed")
            pause(0.4)
            chord(select)
            pause(0.2)
            payload = read_selection()
            if [t for t in tokens if t.encode() in payload] != [text]:
                raise RuntimeError(f"{layout} Terminal expected only {text!r} in the active pane")

        focus(wid, "Terminal")
        chord(find)
        pause(0.4)
        desktop.act(dict(action="type", text="369"))
        pause(0.4)
        desktop.act(dict(action="key", chord="Escape"))
        pause(0.3)
        if read_selection() != b"369":
            raise RuntimeError(f"{layout} Terminal search did not select the numeric suffix")

        # In a text field the ordinary Ctrl chords edit the field.
        # Type a new query after Escape cleared the previous one.
        focus(wid, "Terminal")
        chord(find)
        pause(0.4)
        desktop.act(dict(action="type", text="369"), dict(action="key", chord="Ctrl+" + select))
        if read_selection("Ctrl+" + cut) != b"369":
            raise RuntimeError(f"{layout} Terminal search Cut failed")

        # Paste a fresh value from a different process. A character
        # inserted first also checks that Cut removed the old query.
        reader.claim("147")
        before = reader.status()["sends"]
        focus(wid, "Terminal")
        desktop.act(dict(action="type", text="2"), dict(action="key", chord="Ctrl+" + paste))
        wait(lambda: reader.status()["sends"] > before, f"{layout} search Paste failed")
        pause(0.4)
        desktop.act(dict(action="key", chord="Ctrl+" + select))
        if read_selection("Ctrl+" + copy) != b"2147":
            raise RuntimeError(f"{layout} Terminal search Copy failed")
    print(f"Verified {layout} Terminal Paste, Select All, Copy, New Tab, Split, Search and entry editing")


def verify_clipboard(bin_dir, root, calc_bin, terminal_bin, vte_lib_dir, compiler, settle,
                     settings_paste=False, terminal_controls=None, shortcut_layout=None):
    os.chmod(root, 0o700)
    marker = root / "login-user"
    marker.write_text(f"review\n{os.getuid()}\n")
    path = root / "wayland"
    reader_bin = build_reader(compiler, root / "clipboard-reader")

    env = dict(
        os.environ,
        HOME=str(root),
        XDG_RUNTIME_DIR=str(root),
        XDG_CONFIG_HOME=str(root / ".config"),
        XDG_CACHE_HOME=str(root / ".cache"),
        FINN_SESSION_SOCK=str(root / "session.sock"),
        WAYLAND_DISPLAY=str(path),
        FINN_WAYLAND_SOCK=str(path),
    )
    for key in ("WAYLAND_SOCKET", "DISPLAY", "NOTIFY_SOCKET", "DBUS_SESSION_BUS_ADDRESS"):
        env.pop(key, None)
    server_cmd = [
        bin_dir / "finn-comp-rs",
        "--headless",
        "--socket",
        path,
        "--state-dir",
        root,
        "--login-marker",
        marker,
        "--width",
        "1280",
        "--height",
        "832",
        "--light",
    ]

    if shortcut_layout:
        server_cmd += ["--layout", shortcut_layout]
    comp_log = root / "compositor.log"
    calc_log = root / "calculator.log"
    reader_err = root / "reader.err"
    term_out = root / "terminal.out"
    term_err = root / "terminal.err"

    def diag():
        parts = []
        for label, log in (
            ("reader.err", reader_err),
            ("calculator.log", calc_log),
            ("settings.log", root / "settings.log"),
            ("terminal.err", term_err),
            ("terminal.out", term_out),
            ("compositor.log", comp_log),
        ):
            if log.exists():
                body = log.read_text(errors="replace").strip()
                if body:
                    lines = body.splitlines()
                    if len(lines) > 80:
                        body = "\n".join(lines[-80:])
                    parts.append(f"--- {label} ---\n{body}")
        return "\n".join(parts)

    def wait_checked(check, message):
        try:
            wait_until(check, message)
        except RuntimeError as exc:
            raise RuntimeError(f"{exc}\n{diag()}") from None

    def pause(seconds):
        time.sleep(max(seconds, settle))

    term_env = dict(env, GDK_BACKEND="wayland", G_DEBUG="fatal-criticals", WAYLAND_DEBUG="client")
    if vte_lib_dir is not None:
        prior = term_env.get("LD_LIBRARY_PATH", "")
        term_env["LD_LIBRARY_PATH"] = f"{vte_lib_dir}:{prior}" if prior else str(vte_lib_dir)

    with contextlib.ExitStack() as stack:
        comp_fh = stack.enter_context(comp_log.open("w"))
        stack.enter_context(process(server_cmd, env, stdout=comp_fh, stderr=subprocess.STDOUT))
        wait_checked(lambda: connected(path), "No compositor listener")

        mcp = stack.enter_context(
            process(
                [bin_dir / "finn-mcp"],
                env,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                text=True,
            )
        )
        desktop = Desktop(mcp, root, 1)

        def window_by_id(wid):
            for win in desktop.windows():
                if win["id"] == wid:
                    return win
            return None

        def focus_window(wid, label):
            desktop.act(dict(action="focus", id=wid))
            wait_checked(
                lambda: any(w["id"] == wid and w["focused"] for w in desktop.windows()),
                f"{label} did not receive focus",
            )
            # Allow secondary client Wayland queues (such as smithay-clipboard) to consume Enter.
            time.sleep(max(0.25, settle * 0.25))

        calc_fh = stack.enter_context(calc_log.open("w"))
        calc = stack.enter_context(
            process([calc_bin], dict(env, WAYLAND_DEBUG="client"), stderr=calc_fh)
        )
        wait_checked(
            lambda: len(desktop.windows()) == 1
            and desktop.windows()[0]["title"] == "Calculator"
            and desktop.windows()[0]["focused"],
            "Calculator window did not map and gain focus",
        )
        calc_id = desktop.windows()[0]["id"]
        pause(0.8)

        # Stage 1: Calculator Ctrl+C transfer to an independent real Wayland client.
        set_sel = count_in(calc_log, ".set_selection(")
        if shortcut_layout:
            copy = SHORTCUT_LAYOUTS[shortcut_layout][0][2]
            desktop.act(dict(action="type", text="14"), dict(action="key", chord="Ctrl+" + copy))
        else:
            desktop.act(
                dict(action="type", text="2+3*4"),
                dict(action="key", chord="Enter"),
                dict(action="key", chord="Ctrl+C"),
            )
        wait_source_offer(
            calc_log, set_sel, wait_checked,
            "Calculator Ctrl+C did not call wl_data_device.set_selection",
        )

        reader_err_fh = stack.enter_context(reader_err.open("w"))
        reader_proc = stack.enter_context(
            process(
                [reader_bin, "--title", READER_TITLE],
                env,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=reader_err_fh,
                text=True,
            )
        )
        reader = ClipboardReader(reader_proc, diag)
        wait_checked(
            lambda: any(w["title"] == READER_TITLE and w["focused"] for w in desktop.windows()),
            "Clipboard reader window did not map and gain focus",
        )
        reader_id = next(w["id"] for w in desktop.windows() if w["title"] == READER_TITLE)

        wait_checked(
            lambda: (st := reader.status())["focused"]
            and st["offer"] != 0
            and UTF8_MIME in st["mimes"],
            "Reader did not receive UTF-8 clipboard offer on focus",
        )
        calc_sends = count_in(calc_log, ".send(")
        payload = reader.read(UTF8_MIME)
        if payload != b"14":
            raise RuntimeError(f"Expected b'14' from Calculator Ctrl+C, got {payload!r}\n{diag()}")
        wait_checked(
            lambda: count_in(calc_log, ".send(") > calc_sends,
            "Calculator did not serve wl_data_source.send for Ctrl+C transfer",
        )
        if shortcut_layout:
            verify_shortcuts(shortcut_layout, bin_dir / "finn-settings-native", env, desktop,
                             reader, reader_id, focus_window, wait_checked, pause, root / "settings.log")
            if terminal_bin:
                verify_terminal_shortcuts(shortcut_layout, terminal_bin, term_env, desktop,
                                          reader, reader_id, focus_window, wait_checked,
                                          pause, root, term_err)
            reader.quit()
            return
        unsupported = reader.read("image/png")
        if unsupported != b"":
            raise RuntimeError(
                f"Expected empty EOF for unsupported MIME image/png, got {unsupported!r}\n{diag()}"
            )

        # Stage 2: Focus-loss revocation and Calculator native Copy button click (pointer serial).
        focus_window(calc_id, "Calculator")
        wait_checked(
            lambda: (st := reader.status())["offer"] == 0 and not st["focused"],
            "Reader retained clipboard offer after losing keyboard focus",
        )

        calc_win = window_by_id(calc_id)
        copy_x = calc_win["x"] + calc_win["width"] - 128
        copy_y = calc_win["y"] + 20
        set_sel = count_in(calc_log, ".set_selection(")
        calc_cancels = count_in(calc_log, ".cancelled(")
        desktop.act(
            dict(action="key", chord="Escape"),
            dict(action="type", text="9-2"),
            dict(action="key", chord="Enter"),
            dict(action="key", chord="Enter"),
            dict(action="wait", ms=150),
            click(copy_x, copy_y),
        )
        wait_source_offer(
            calc_log, set_sel, wait_checked,
            "Calculator native Copy button click did not set selection",
        )
        wait_checked(
            lambda: count_in(calc_log, ".cancelled(") > calc_cancels,
            "Previous Calculator wl_data_source was not cancelled on replacement",
        )
        focus_window(reader_id, READER_TITLE)
        wait_checked(
            lambda: (st := reader.status())["focused"] and st["offer"] != 0,
            "Reader did not receive offer after native Copy button click",
        )
        payload = reader.read(UTF8_MIME)
        if payload != b"5":
            raise RuntimeError(
                f"Expected b'5' from repeated equals + native Copy button, got {payload!r}\n{diag()}"
            )

        # Stage 3: Bidirectional ownership takeover, UTF-8 payload, and Calculator error readout.
        calc_cancels = count_in(calc_log, ".cancelled(")
        prev_offer = reader.status()["offer"]
        sample = "finn-clip-check-\u2713"
        reader.claim(sample)
        wait_checked(
            lambda: count_in(calc_log, ".cancelled(") > calc_cancels,
            "Calculator data source was not cancelled when independent reader claimed ownership",
        )
        wait_checked(
            lambda: (st := reader.status())["has_source"]
            and st["offer"] not in (0, prev_offer),
            "Reader did not observe its own active selection",
        )
        payload = reader.read(UTF8_MIME)
        if payload != sample.encode("utf-8"):
            raise RuntimeError(
                f"Expected UTF-8 sample {sample.encode('utf-8')!r}, got {payload!r}\n{diag()}"
            )
        if reader.status()["sends"] < 1:
            raise RuntimeError(f"Reader did not record wl_data_source.send\n{diag()}")

        focus_window(calc_id, "Calculator")
        set_sel = count_in(calc_log, ".set_selection(")
        reader_cancels = reader.status()["cancelled"]
        desktop.act(
            dict(action="key", chord="Escape"),
            dict(action="type", text="1/0"),
            dict(action="key", chord="Enter"),
            dict(action="key", chord="Ctrl+C"),
        )
        wait_source_offer(
            calc_log, set_sel, wait_checked,
            "Calculator error readout Ctrl+C did not set selection",
        )
        wait_checked(
            lambda: (st := reader.status())["cancelled"] > reader_cancels and not st["has_source"],
            "Reader data source was not cancelled when Calculator reclaimed ownership",
        )
        focus_window(reader_id, READER_TITLE)
        wait_checked(
            lambda: (st := reader.status())["focused"] and st["offer"] != 0,
            "Reader did not receive Calculator error selection",
        )
        payload = reader.read(UTF8_MIME)
        if payload != b"Cannot divide by zero":
            raise RuntimeError(
                f"Expected b'Cannot divide by zero', got {payload!r}\n{diag()}"
            )

        # Stage 4: Paste Calculator result directly into focused GTK VTE when available.
        vte_verified = False
        if terminal_bin is not None:
            focus_window(calc_id, "Calculator")
            set_sel = count_in(calc_log, ".set_selection(")
            desktop.act(
                dict(action="key", chord="Escape"),
                dict(action="type", text="2+3*4"),
                dict(action="key", chord="Enter"),
                dict(action="key", chord="Ctrl+C"),
            )
            wait_source_offer(
                calc_log, set_sel, wait_checked,
                "Calculator did not offer 14 before GTK VTE paste",
            )

            if terminal_controls and os.environ.get("FINN_TEST_VTE_ZOOM") == "1":
                config = root / ".config/finn/finn-terminal.conf"
                config.parent.mkdir(parents=True, exist_ok=True)
                config.write_text("fontSize=16\n")
            term_out_fh = stack.enter_context(term_out.open("w"))
            term_err_fh = stack.enter_context(term_err.open("w"))
            term = stack.enter_context(
                process(
                    [terminal_bin, "terminal"],
                    term_env,
                    cwd=root,
                    stdout=term_out_fh,
                    stderr=term_err_fh,
                )
            )

            def terminal_mapped():
                if term.poll() is not None:
                    raise RuntimeError(
                        f"GTK VTE terminal exited early with {term.returncode}\n{diag()}"
                    )
                return any(w["title"] == "Terminal" and w["focused"] for w in desktop.windows())

            wait_checked(terminal_mapped, "GTK VTE terminal did not map and gain focus")
            pause(0.8)
            if term.poll() is not None:
                raise RuntimeError(
                    f"GTK VTE terminal exited before paste with {term.returncode}\n{diag()}"
                )

            term_win = next(w for w in desktop.windows() if w["title"] == "Terminal")
            cx = term_win["x"] + term_win["width"] // 2
            cy = term_win["y"] + (term_win["height"] * 2) // 3
            ready_file = root / "vte-ready.txt"
            paste_ready = root / "vte-paste-ready"
            pasted_file = root / "vte-pasted.txt"

            desktop.act(
                click(cx, cy),
                dict(action="wait", ms=200),
                dict(action="type", text="printf ready > vte-ready.txt"),
                dict(action="key", chord="Enter"),
            )

            def shell_ready():
                if term.poll() is not None:
                    raise RuntimeError(
                        f"GTK VTE terminal exited waiting for shell ({term.returncode})\n{diag()}"
                    )
                return ready_file.is_file() and ready_file.read_text(errors="replace").strip() == "ready"

            wait_checked(shell_ready, "GTK VTE shell did not become ready for input")

            # With no selection, Copy must leave Calculator's offer alone.
            offers = count_in(term_err, ".set_selection(")
            desktop.act(dict(action="key", chord="Ctrl+Shift+C"))
            pause(0.3)
            if count_in(term_err, ".set_selection(") != offers:
                raise RuntimeError("VTE published an empty selection")

            term_receives = count_in(term_err, ".receive(")
            calc_sends = count_in(calc_log, ".send(")
            desktop.act(
                dict(action="type", text="sh -c 'touch vte-paste-ready && exec cat > vte-pasted.txt'"),
                dict(action="key", chord="Enter"),
            )
            wait_checked(lambda: paste_ready.is_file(), "VTE paste sink did not start")
            time.sleep(max(0.25, settle * 0.25))

            desktop.act(dict(action="key", chord="Ctrl+Shift+V"))
            wait_checked(
                lambda: count_in(term_err, ".receive(") > term_receives
                and count_in(calc_log, ".send(") > calc_sends,
                "Ctrl+Shift+V in focused GTK VTE did not trigger a real Wayland clipboard transfer",
            )
            time.sleep(max(0.25, settle * 0.25))
            desktop.act(dict(action="key", chord="Enter"), dict(action="key", chord="Ctrl+D"))
            wait_checked(
                lambda: pasted_file.is_file()
                and pasted_file.read_text(errors="replace").strip() == "14",
                "Focused GTK VTE did not receive pasted Calculator value '14'",
            )

            if terminal_controls:
                def check_copy(expected, chord="Ctrl+Shift+C"):
                    prior = count_in(term_err, ".set_selection(")
                    desktop.act(dict(action="key", chord=chord))
                    wait_source_offer(term_err, prior, wait_checked,
                                      f"Terminal did not offer text on {chord}")
                    focus_window(reader_id, READER_TITLE)
                    wait_checked(lambda: (st := reader.status())["focused"] and UTF8_MIME in st["mimes"],
                                 "Reader did not receive the Terminal offer")
                    if count_in(term_err, ".set_selection(") != prior + 1:
                        raise RuntimeError(f"Terminal offered the same selection twice on {chord}")
                    for mime in (UTF8_MIME, "UTF8_STRING", "text/plain"):
                        actual = reader.read(mime)
                        if actual is None:
                            raise RuntimeError(f"Terminal withdrew {mime} during {chord}")
                        if actual != expected:
                            raise RuntimeError(f"{chord} {mime} expected {len(expected)} bytes "
                                               f"starting {expected[:64]!r}, got {len(actual)} "
                                               f"starting {actual[:64]!r}")
                    focus_window(term_win["id"], "Terminal")

                verify_terminal_controls(desktop, term_win, root, terminal_controls,
                                         wait_checked, pause, check_copy)

                if os.environ.get("FINN_TEST_VTE_GUARD") == "1":
                    # Test the live PTY in bracketed-paste mode. The raw
                    # sink never evaluates clipboard text as a command.
                    received = root / "guard-bytes"
                    expected = b"\x1b[200~north\rsouth\r\x1b[201~"
                    (root / "guard-source").write_text(
                        "set -e\nstty raw -echo\n"
                        r"printf '\033[?2004h'" + "\ntouch guard-live\n"
                        f"dd bs=1 count={len(expected)} of=guard-bytes 2>/dev/null\n"
                        r"printf '\033[?2004l'" + "\nstty sane\ntouch guard-done\n")
                    desktop.act(dict(action="type", text="sh ./guard-source"),
                                dict(action="key", chord="Enter"))
                    wait_checked(lambda: (root / "guard-live").is_file() and received.exists(),
                                 "No raw PTY reader for paste confirmation")

                    def guard(name, payload, deferred=False):
                        # GDK can cache an unchanged offer. Give each
                        # request its own source so sends are observable.
                        focus_window(reader_id, READER_TITLE)
                        reader.claim(payload)
                        wait_checked(lambda: reader.status()["has_source"], "No multiline offer")
                        focus_window(term_win["id"], "Terminal")
                        sent = reader.status()["sends"]
                        if deferred and reader.cmd("HOLD_NEXT") != "HOLDING":
                            raise RuntimeError("Could not defer VTE clipboard response")
                        desktop.act(dict(action="key", chord="Ctrl+Shift+V"))
                        wait_checked(lambda: reader.status()["sends"] == sent + 1,
                                     "Paste did not retrieve the offered text once")
                        if deferred:
                            # The next shortcut invalidates a delayed
                            # response even while the same pane has focus.
                            desktop.act(dict(action="key", chord="Ctrl+0"))
                            pause(0.3)
                            if reader.cmd("RELEASE") != "RELEASED":
                                raise RuntimeError("Could not release deferred VTE clipboard")
                        pause(0.45)
                        (terminal_controls / f"paste-{name}.jpg").write_bytes(desktop.screenshot())
                        if received.read_bytes():
                            raise RuntimeError("Clipboard text reached the PTY without confirmation")
                        return sent + 1

                    guard("stale", "delayed", deferred=True)
                    guard("cancel", "cancel\r")
                    desktop.act(dict(action="key", chord="Escape"))
                    pause(0.3)
                    guard("focus", "discard\n")
                    transfers = guard("accept", "north\nsouth\n")
                    desktop.act(dict(action="key", chord="Tab"), dict(action="key", chord="Enter"))
                    wait_checked(lambda: (root / "guard-done").is_file(), "No confirmed paste")
                    if received.read_bytes() != expected or reader.status()["sends"] != transfers:
                        raise RuntimeError("Confirmed paste changed bytes or fetched new text")
                    (terminal_controls / "paste.bin").write_bytes(received.read_bytes())
                    print("Verified cancelled, abandoned and confirmed bracketed multiline paste")

            # Keep Ctrl+C available to the shell. Print a value that does
            # not occur literally in the input, so echo alone cannot pass.
            desktop.act(
                dict(action="type", text="sh -c 'touch vte-job && exec cat'"),
                dict(action="key", chord="Enter"),
            )
            wait_checked(lambda: (root / "vte-job").is_file(), "Foreground job missing")
            desktop.act(
                dict(action="key", chord="Ctrl+C"),
                dict(action="wait", ms=200),
                dict(action="type", text=r"printf 'vte-%s-ok Caf\303\251\n' selected && touch vte-output"),
                dict(action="key", chord="Enter"),
            )
            wait_checked(lambda: (root / "vte-output").is_file(), "Ctrl+C did not interrupt cat")
            desktop.act(
                dict(action="type", text="touch vte-ended && exit"),
                dict(action="key", chord="Enter"),
            )
            wait_checked(lambda: (root / "vte-ended").is_file(), "Shell exit command missing")
            pause(0.8)
            # Output remains selectable, but a dead PTY must not request
            # clipboard contents from a still-running application.
            receives = count_in(term_err, ".receive(")
            desktop.act(dict(action="key", chord="Ctrl+Shift+V"))
            pause(0.3)
            if count_in(term_err, ".receive(") != receives:
                raise RuntimeError("GTK VTE requested a paste after shell exit")
            offers = count_in(term_err, ".set_selection(")
            desktop.act(
                dict(action="key", chord="Ctrl+Shift+A"),
                dict(action="key", chord="Ctrl+Shift+C"),
            )
            wait_source_offer(term_err, offers, wait_checked,
                              "GTK VTE did not offer the selected output")
            focus_window(reader_id, READER_TITLE)
            wait_checked(lambda: (st := reader.status())["focused"] and UTF8_MIME in st["mimes"],
                         "Reader did not receive the terminal offer")
            sends = count_in(term_err, ".send(")
            selected = reader.read()
            wait_checked(lambda: count_in(term_err, ".send(") > sends,
                         "Terminal did not serve the selected output")
            if count_in(term_err, ".set_selection(") != offers + 1:
                raise RuntimeError("Terminal offered its final selection more than once")
            if "vte-selected-ok Café".encode() not in (selected or b""):
                raise RuntimeError("Reader could not find the printed output in VTE's selection")
            if "text/plain" in reader.status()["mimes"] and reader.read("text/plain") != selected:
                raise RuntimeError("Terminal changed UTF-8 output for a plain text reader")
            print("Verified foreground interrupt, disabled Paste after exit and VTE Copy to reader")

            term.terminate()
            term.wait(timeout=10)
            wait_checked(
                lambda: not any(w["title"] == "Terminal" for w in desktop.windows()),
                "GTK VTE terminal surface leaked after close",
            )
            term_err_fh.flush()
            verify_trace(term_err.read_text(errors="replace"))
            wait_checked(lambda: reader.status()["offer"] == 0,
                         "Terminal clipboard ownership survived exit")
            vte_verified = True

        # Stage 5a: Scientific mode Copy + session lock revocation cleanup.
        focus_window(calc_id, "Calculator")
        set_sel = count_in(calc_log, ".set_selection(")
        desktop.act(dict(action="key", chord="Escape"), dict(action="key", chord="Ctrl+S"))
        wait_checked(
            lambda: (win := window_by_id(calc_id)) is not None and win["width"] == 560,
            "Calculator did not expand to scientific width 560",
        )
        desktop.act(
            dict(action="type", text="pow(3,4)"),
            dict(action="key", chord="Enter"),
            dict(action="key", chord="Ctrl+C"),
        )
        wait_source_offer(
            calc_log, set_sel, wait_checked,
            "Calculator scientific Ctrl+C did not set selection",
        )
        focus_window(reader_id, READER_TITLE)
        wait_checked(
            lambda: (st := reader.status())["focused"] and st["offer"] != 0,
            "Reader did not receive scientific result offer",
        )
        payload = reader.read(UTF8_MIME)
        if payload != b"81":
            raise RuntimeError(f"Expected b'81' from pow(3,4), got {payload!r}\n{diag()}")

        calc_cancels = count_in(calc_log, ".cancelled(")
        lock_file = root / "lock-request"
        lock_file.write_text("1\n")
        try:
            wait_checked(
                lambda: (st := reader.status())["offer"] == 0 and not st["focused"],
                "Session lock-request did not revoke reader clipboard offer",
            )
            wait_checked(
                lambda: count_in(calc_log, ".cancelled(") > calc_cancels,
                "Session lock-request did not cancel Calculator clipboard ownership",
            )
        finally:
            if lock_file.exists():
                lock_file.unlink()
        wait_checked(
            lambda: (st := reader.status())["focused"] and st["offer"] == 0,
            "Revoked clipboard offer reappeared after unlocking session",
        )

        # Stage 5b: Owner process exit cleanup while reader stays focused.
        focus_window(calc_id, "Calculator")
        set_sel = count_in(calc_log, ".set_selection(")
        desktop.act(dict(action="key", chord="Ctrl+C"))
        wait_source_offer(
            calc_log, set_sel, wait_checked,
            "Calculator could not reclaim selection after unlock",
        )
        focus_window(reader_id, READER_TITLE)
        wait_checked(
            lambda: (st := reader.status())["focused"] and st["offer"] != 0,
            "Reader did not receive post-unlock clipboard offer",
        )
        payload = reader.read(UTF8_MIME)
        if payload != b"81":
            raise RuntimeError(f"Expected post-unlock b'81', got {payload!r}\n{diag()}")

        calc.terminate()
        calc.wait(timeout=10)
        wait_checked(
            lambda: (st := reader.status())["focused"] and st["offer"] == 0,
            "Clipboard offer lingered after Calculator exited while reader remained focused",
        )
        if reader.read(UTF8_MIME) is not None:
            raise RuntimeError(
                f"Expected NO_OFFER after clipboard owner exited\n{diag()}"
            )

        # Stage 5c: Explicit wl_data_source.destroy cleanup.
        reader.claim("ephemeral-owner")
        wait_checked(
            lambda: (st := reader.status())["has_source"] and st["offer"] != 0,
            "Reader claim did not activate before destroy_source check",
        )
        if reader.read(UTF8_MIME) != b"ephemeral-owner":
            raise RuntimeError(f"Reader self-transfer failed before destroy_source\n{diag()}")
        reader.destroy_source()
        wait_checked(
            lambda: (st := reader.status())["offer"] == 0 and not st["has_source"],
            "Destroying wl_data_source did not clear compositor clipboard selection",
        )
        if reader.read(UTF8_MIME) is not None:
            raise RuntimeError(
                f"Expected NO_OFFER after explicit wl_data_source.destroy\n{diag()}"
            )

        # Stage 6: Read the selection, then the text left after a cut. This
        # independently checks the edited query as well as Wayland ownership.
        settings_bin = bin_dir / "finn-settings-native"
        if settings_paste and not settings_bin.is_file():
            raise RuntimeError("The paste review requires native Settings")
        if settings_bin.is_file():
            settings_log = root / "settings.log"
            with settings_log.open("w") as log, process(
                [settings_bin], dict(env, WAYLAND_DEBUG="client"), stderr=log
            ):
                wait_checked(
                    lambda: any(w["app"] == "finn-settings-native" and w["focused"]
                                for w in desktop.windows()),
                    "Settings did not receive focus",
                )
                settings_id = next(w["id"] for w in desktop.windows() if w["app"] == "finn-settings-native")
                pause(0.8)
                if settings_paste:
                    # The reader must see the same card snapshot through
                    # each input path. Keep machine details out of diagnostics.
                    window = window_by_id(settings_id)
                    right, top = window["x"] + window["width"], window["y"]
                    first = None
                    for name, action in (
                        ("click", click(right - 65, top + 49)),
                        ("Enter", dict(action="key", chord="Enter")),
                        ("Space", dict(action="key", chord="Space")),
                    ):
                        before = count_in(settings_log, ".set_selection(")
                        desktop.act(action)
                        wait_source_offer(settings_log, before, wait_checked,
                                          f"About did not offer a system summary on {name}")
                        focus_window(reader_id, READER_TITLE)
                        wait_checked(lambda: (st := reader.status())["focused"] and st["offer"] != 0,
                                     "Missing About clipboard offer")
                        data = reader.read(UTF8_MIME)
                        lines = data.decode("utf-8").splitlines() if data else []
                        if not 1 <= len(lines) <= 5 or not any(row.startswith("RAM\t") for row in lines):
                            raise RuntimeError("Missing About readings in the private clipboard")
                        if first is not None and data != first:
                            raise RuntimeError(f"About copied a different snapshot on {name}")
                        if count_in(settings_log, ".set_selection(") != before + 1:
                            raise RuntimeError(f"About offered more than one summary on {name}")
                        first = data
                        focus_window(settings_id, "Settings")
                    print("Verified About details from a click, Enter and Space")
                expected_offers = count_in(settings_log, ".set_selection(")
                if settings_paste:
                    # A modified Space must leave the selection alone.
                    # Check the count after reading the following cut so
                    # a slow client cannot make a negative check pass.
                    desktop.act(dict(action="key", chord="Ctrl+Space"))
                desktop.act(dict(action="key", chord="Ctrl+F"), dict(action="type", text="volumex"))
                for select_chord, transfer, expected in (
                    ("Shift+Left", "Ctrl+X", b"x"), ("Ctrl+A", "Ctrl+C", b"volume")
                ):
                    before = count_in(settings_log, ".set_selection(")
                    expected_offers += 1
                    desktop.act(dict(action="key", chord=select_chord), dict(action="key", chord=transfer))
                    wait_source_offer(settings_log, before, wait_checked,
                                      f"Settings {transfer} did not offer the search selection")
                    focus_window(reader_id, READER_TITLE)
                    wait_checked(lambda: (st := reader.status())["focused"] and st["offer"] != 0,
                                 "Missing Settings clipboard offer")
                    payload = reader.read(UTF8_MIME)
                    if payload != expected or count_in(settings_log, ".set_selection(") != expected_offers:
                        raise RuntimeError(f"Expected one Settings clipboard offer containing {expected!r}")
                    focus_window(settings_id, "Settings")
                if settings_paste:
                    def chord(value):
                        return dict(action="key", chord=value)

                    def paste(source, expected, select="Ctrl+A", hold=None, *, menu=False, once=False):
                        focus_window(reader_id, READER_TITLE)
                        reader.claim(source)
                        wait_checked(lambda: reader.status()["has_source"],
                                     "Test source was not accepted")
                        sent = reader.status()["sends"]
                        if hold and reader.cmd("HOLD_NEXT") != "HOLDING":
                            raise RuntimeError("Cannot defer clipboard completion")
                        if once and reader.cmd("RETIRE_NEXT") != "RETIRING":
                            raise RuntimeError("Cannot arm a single-use owner")
                        focus_window(settings_id, "Settings")
                        # Collapse any previous Ctrl+A selection first.
                        desktop.act(chord("End"), chord(select))
                        if menu:
                            # Move backwards from Select All to Paste. The
                            # owner must see no request until activation.
                            pause(0.4)
                            desktop.act(chord("Shift+F10"))
                            pause(0.4)
                            desktop.act(chord("Up"), chord("Up"))
                            pause(0.3)
                        if reader.status()["sends"] != sent:
                            raise RuntimeError("Settings fetched text before Paste")
                        requested = time.monotonic()
                        desktop.act(chord("Enter" if menu else "Ctrl+V"))
                        wait_checked(lambda: reader.status()["sends"] == sent + 1,
                                     "Settings did not request the selection")
                        if once:
                            wait_checked(lambda: not reader.status()["has_source"],
                                         "One-shot owner did not close after sending")
                        if hold:
                            if reader.cmd("HELD") != "OPEN":
                                raise RuntimeError(f"{hold} paste was not pending before the check")
                            if hold == "focus":
                                # Measure cancellation before any input settling.
                                # At --settle 8 the focus helper sleeps for the entire deadline.
                                desktop.act(dict(action="focus", id=reader_id))
                            elif hold == "owner":
                                reader.destroy_source()
                            elif hold == "edit":
                                desktop.act(chord("End"), dict(action="type", text="x"))
                            wait_checked(lambda: reader.cmd("HELD") == "CLOSED",
                                         "Pending paste did not release its transfer")
                            elapsed = time.monotonic() - requested
                            if hold != "timeout" and elapsed >= 2:
                                raise RuntimeError(f"{hold} failed to cancel before timeout")
                            if hold == "timeout" and elapsed < 1.95:
                                raise RuntimeError("Transfer ended before the timeout")
                            if hold == "focus":
                                wait_checked(
                                    lambda: reader.status()["focused"] and any(
                                        w["id"] == reader_id and w["focused"] for w in desktop.windows()
                                    ),
                                    "Clipboard reader did not receive focus",
                                )
                            if reader.cmd("RELEASE") != "RELEASED":
                                raise RuntimeError("Could not release clipboard fixture")
                            if hold == "focus":
                                focus_window(settings_id, "Settings")
                        else:
                            time.sleep(max(0.25, settle * 0.25))
                        before = count_in(settings_log, ".set_selection(")
                        desktop.act(chord("Ctrl+A"), chord("Ctrl+C"))
                        wait_source_offer(settings_log, before, wait_checked,
                                          "Settings stopped responding after paste")
                        focus_window(reader_id, READER_TITLE)
                        wait_checked(lambda: (st := reader.status())["offer"] != 0
                                     and not st["has_source"], "Missing Settings readback")
                        actual = reader.read(UTF8_MIME)
                        if actual != expected.encode("utf-8"):
                            raise RuntimeError(f"Expected {expected!r} after paste, got {actual!r}")
                        focus_window(settings_id, "Settings")

                    paste("é", "volumé", "Shift+Left")
                    paste("two\nlines", "volumé")
                    paste("a" * 129, "volumé")
                    paste("discard", "volumé", hold="focus")
                    paste("discard", "volumé", hold="owner")
                    paste("discard", "voluméx", hold="edit")
                    paste("discard", "voluméx", hold="timeout")
                    paste("Türkçe", "Türkçe")
                    paste("Café", "Café", menu=True)
                    paste("discard", "Café", hold="owner", menu=True)
                    paste("Olé", "Olé", once=True)
                    paste("Öykü", "Öykü", menu=True, once=True)
                    print("Verified Settings paste by shortcut and menu, single-use owners, "
                          "cancellation, size limit and timeout")
            focus_window(reader_id, READER_TITLE)
            wait_checked(lambda: reader.status()["offer"] == 0, "Settings clipboard survived exit")
            print("Verified Settings search selection, cut, copy and ownership cleanup")

        reader.quit()
        wait_checked(lambda: not desktop.windows(), "Client surface leaked after teardown")

    if vte_verified:
        print(
            "Verified real Wayland clipboard transfers (Calculator Ctrl+C, Copy button, "
            "independent reader, focused GTK VTE paste) and ownership cleanup"
        )
    else:
        print(
            "Verified real Wayland clipboard transfers (Calculator Ctrl+C, Copy button, "
            "independent reader) and ownership cleanup (GTK VTE stage skipped: finn-desktop-rs not present)"
        )


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "bin_dir",
        type=Path,
        help="directory containing finn-comp-rs, finn-mcp, finn-calculator-native, and optional finn-desktop-rs",
    )
    parser.add_argument(
        "--calculator-bin",
        type=Path,
        default=None,
        help="optional path to native Calculator binary (defaults to bin_dir/finn-calculator-native)",
    )
    parser.add_argument(
        "--terminal-bin",
        type=Path,
        default=None,
        help="optional path to finn-desktop-rs binary for focused GTK VTE paste verification",
    )
    parser.add_argument(
        "--vte-lib-dir",
        type=Path,
        default=None,
        help="optional directory containing libvte-2.91.so.0 for GTK VTE paste",
    )
    parser.add_argument(
        "--shortcut-layout",
        choices=SHORTCUT_LAYOUTS,
        help="check Calculator and Settings shortcuts with this XKB layout, plus GTK with --terminal-bin",
    )
    parser.add_argument(
        "--settings-paste",
        action="store_true",
        help="test About copy and the integrated Settings paste receiver and cancellation",
    )
    sway = parser.add_mutually_exclusive_group()
    sway.add_argument(
        "--terminal-vertical",
        type=Path,
        metavar="DIR",
        help="check vertical tabs, resizes and split focus on private Sway, saving evidence in DIR",
    )
    sway.add_argument(
        "--terminal-primary",
        type=Path,
        metavar="DIR",
        help="run only the private Sway middle-paste and mouse-report checks in a new directory",
    )
    parser.add_argument(
        "--terminal-controls",
        type=Path,
        metavar="DIR",
        help="check Terminal colors, zoom, Clear, Copy All Output, tab and split directories "
             "and menu, saving evidence in a new directory",
    )
    parser.add_argument(
        "--no-terminal",
        action="store_true",
        help="skip the focused GTK VTE paste stage even if finn-desktop-rs is present",
    )
    parser.add_argument(
        "--require-terminal",
        action="store_true",
        help="fail if finn-desktop-rs is unavailable for the focused GTK VTE paste stage",
    )
    parser.add_argument(
        "--cc",
        default=None,
        help="C compiler used to build tests/clipboard-reader.c",
    )
    parser.add_argument(
        "--settle",
        type=int,
        choices=range(0, 31),
        default=0,
        help="minimum seconds before input on slow emulators",
    )
    args = parser.parse_args(argv)
    args.sway_output = args.terminal_primary or args.terminal_vertical
    if args.shortcut_layout and (args.sway_output or args.terminal_controls or args.settings_paste):
        parser.error("--shortcut-layout runs independently of paste and terminal control tests")
    if args.shortcut_layout and args.no_terminal and args.terminal_bin:
        parser.error("Cannot request and skip Terminal shortcuts")
    if args.no_terminal and args.require_terminal:
        parser.error("Cannot pass both --no-terminal and --require-terminal")
    if args.terminal_controls and args.no_terminal:
        parser.error("--terminal-controls needs the GTK VTE terminal")
    if args.sway_output and (args.no_terminal or args.terminal_controls or args.settings_paste
                             or args.calculator_bin):
        parser.error("Sway Terminal tests run independently of software compositor checks")
    return args


def main(argv=None):
    args = parse_args(argv)
    if sys.platform != "linux":
        raise SystemExit("Run these Wayland clipboard regressions on Linux")
    if not os.getuid():
        raise SystemExit("Use an unprivileged Linux review account")

    bin_dir = args.bin_dir.resolve()
    if args.sway_output:
        terminal = (args.terminal_bin or bin_dir / "finn-desktop-rs").resolve()
        if not terminal.is_file():
            raise SystemExit(f"Missing GTK VTE terminal binary: {terminal}")
        def review(output, speed=None, status=None, scheme=None):
            with tempfile.TemporaryDirectory() as runtime:
                return verify_terminal_sway(Path(runtime), output, terminal,
                                            resolve_compiler(args.cc), args.settle,
                                            args.vte_lib_dir.resolve() if args.vte_lib_dir else None,
                                            args.terminal_vertical is not None, speed, status, scheme)

        output = args.sway_output.resolve()
        review(output)
        if args.terminal_primary and os.getenv("FINN_TEST_VTE_SPEED") == "1":
            normal = review(output / "speed-1", 1)
            fast = review(output / "speed-2", 2)
            if normal != fast:
                raise RuntimeError("One 2x gesture did not match two 1x gestures or page movement changed")
            print("Verified Terminal wheel and touchpad speed, page keys and raw PTY input")
        if args.terminal_primary and os.getenv("FINN_TEST_VTE_STATUS") == "1":
            rows, columns = review(output / "status-off", status=False)
            fewer, same = review(output / "status-on", status=True)
            if not 0 < fewer < rows or same != columns:
                raise RuntimeError("Unexpected Terminal grid after enabling the status bar")
            print("Verified Terminal status bar, shell timer, exit and PTY dimensions")
        if args.terminal_primary and os.getenv("FINN_TEST_VTE_SCHEME") == "1":
            review(output / "scheme", scheme="Solarized Light")
            review(output / "local-scheme", scheme="Harbor")
        return
    calc_bin = (
        args.calculator_bin.resolve()
        if args.calculator_bin is not None
        else (
            bin_dir / "finn-calculator-native"
            if (bin_dir / "finn-calculator-native").is_file()
            else bin_dir / "finn-calculator"
        )
    )
    for label, required in (
        ("finn-comp-rs", bin_dir / "finn-comp-rs"),
        ("finn-mcp", bin_dir / "finn-mcp"),
        ("Calculator", calc_bin),
    ):
        if not required.is_file():
            raise SystemExit(f"Missing required binary ({label}): {required}")

    terminal_bin = None
    if not args.no_terminal and (not args.shortcut_layout or args.terminal_bin or args.require_terminal):
        candidate = (
            args.terminal_bin.resolve()
            if args.terminal_bin is not None
            else bin_dir / "finn-desktop-rs"
        )
        if candidate.is_file():
            terminal_bin = candidate
        elif args.require_terminal or args.terminal_controls or args.terminal_bin is not None:
            raise SystemExit(f"Missing GTK VTE terminal binary: {candidate}")

    compiler = resolve_compiler(args.cc)
    vte_lib_dir = args.vte_lib_dir.resolve() if args.vte_lib_dir is not None else None
    with tempfile.TemporaryDirectory() as runtime:
        verify_clipboard(
            bin_dir,
            Path(runtime),
            calc_bin,
            terminal_bin,
            vte_lib_dir,
            compiler,
            args.settle,
            args.settings_paste,
            args.terminal_controls,
            args.shortcut_layout,
        )


if __name__ == "__main__":
    main()
