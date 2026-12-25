#!/usr/bin/env python3
"""Exercise real native clients through a private Rust compositor and MCP socket."""
import argparse
import base64
import contextlib
import io
import json
import os
from pathlib import Path
import re
import select
import socket
import subprocess
import sys
import tempfile
import time


@contextlib.contextmanager
def process(args, env, **kwargs):
    child = subprocess.Popen(args, env=env, **kwargs)
    try:
        yield child
    finally:
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()


def wait_until(check, message):
    deadline = time.monotonic() + 45
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.08)
    raise RuntimeError(message)


def connected(path):
    with socket.socket(socket.AF_UNIX) as probe:
        try:
            probe.connect(str(path))
            return True
        except (ConnectionRefusedError, FileNotFoundError):
            return False


class Desktop:
    def __init__(self, mcp, destination, scale):
        self.scale = scale
        self.mcp = mcp
        self.destination = destination
        self.seq = 0
        self.rpc("initialize", protocolVersion="2024-11-05", capabilities={},
                 clientInfo={"name": "native-review", "version": "1"})
        self.rpc("notifications/initialized")

    def rpc(self, method, **params):
        self.seq += 1
        request = dict(jsonrpc="2.0", method=method, params=params)
        if not method.startswith("notifications/"):
            request["id"] = self.seq
        print(json.dumps(request), file=self.mcp.stdin, flush=True)
        if "id" not in request:
            return
        if not select.select([self.mcp.stdout], [], [], 90)[0]:
            raise TimeoutError(method)
        response = json.loads(self.mcp.stdout.readline())
        if "error" in response or response["id"] != self.seq:
            raise RuntimeError(response)
        return response["result"]

    def call(self, name, **args):
        reply = self.rpc("tools/call", name=name, arguments=args)
        if reply.get("isError"):
            raise RuntimeError(reply["content"][0]["text"])
        return reply["content"]

    def windows(self):
        return json.loads(self.call("desktop_state")[0]["text"])["windows"]

    def screenshot(self):
        reply = self.call("screenshot", maxWidth=1280)
        data = base64.b64decode(next(c["data"] for c in reply if c["type"] == "image"), validate=True)
        if not data:
            raise RuntimeError("Empty frame")
        return data

    def capture(self, name, ready=None):
        # MCP acknowledges the input before the client submits its next buffer.
        # Only publish the frame that satisfied the visual condition.
        data = self.screenshot()
        if ready is not None and not ready(data):
            def presented():
                nonlocal data
                data = self.screenshot()
                return ready(data)
            wait_until(presented, f"Timed out waiting for the {name} frame")
        (self.destination / (name + ".jpg")).write_bytes(data)
        windows = self.windows()
        (self.destination / (name + ".json")).write_text(json.dumps(windows, indent=2))
        print(name, windows, flush=True)
        return data

    def expect(self, **fields):
        for key in ("x", "y", "width", "height"):
            if key in fields:
                fields[key] *= self.scale

        def match():
            wins = self.windows()
            return len(wins) == 1 and all(wins[0][k] == v for k, v in fields.items())
        wait_until(match, f"Expected one window matching {fields}")

    def act(self, *steps):
        physical = [dict(step, x=step["x"] * self.scale, y=step["y"] * self.scale)
                    if step["action"] == "pointer" else step for step in steps]
        self.call("desktop_actions", steps=physical)


def click(x, y):
    return dict(action="pointer", x=x, y=y, button="left")


def submitted(trace, wait_for_frame, start=0):
    # Decoration subsurfaces can commit before the application does.
    role = re.search(r"\.get_xdg_surface\(new id xdg_surface[#@]\d+, (wl_surface[#@]\d+)\)", trace)
    if not role:
        return False
    surface = role[1]
    _, attach, after = trace[start:].partition(surface + ".attach(wl_buffer")
    requests, commit, events = after.partition(surface + ".commit()")
    if not attach or not commit:
        return False
    if not wait_for_frame:
        return True
    frame = re.search(re.escape(surface) + r"\.frame\(new id (wl_callback[#@]\d+)\)", requests)
    return bool(frame and frame[1] + ".done(" in events)


def qt_disconnects(compositor, bin_dir, root, cycles):
    """Stress queued Qt teardown on a disposable socket, without an installed session."""
    path = root / "wayland"
    env = dict(os.environ, HOME=str(root), XDG_RUNTIME_DIR=str(root),
               XDG_CONFIG_HOME=str(root / ".config"), XDG_CACHE_HOME=str(root / ".cache"),
               FINN_SESSION_SOCK=str(root / "session.sock"), FINN_DISABLE_XWAYLAND="1",
               QT_QPA_PLATFORM="offscreen", QT_QUICK_BACKEND="software")
    for key in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DISPLAY", "NOTIFY_SOCKET",
                "DBUS_SESSION_BUS_ADDRESS", "WAYLAND_DEBUG"):
        env.pop(key, None)
    clients = dict(env, WAYLAND_DISPLAY=str(path), WAYLAND_DEBUG="client")
    prefs = root / ".config/finn/settings"
    prefs.parent.mkdir(parents=True)
    dark = False
    prefs.write_text("dark=0\n")
    with process([compositor, "--socket", path], env) as server:
        def alive():
            if server.poll() is not None:
                raise RuntimeError(f"Qt compositor exited with status {server.returncode}")
            return True

        wait_until(lambda: alive() and path.is_socket(), "No private Qt compositor socket")
        # Alternate disconnects just after commit with disconnects after a
        # frame callback. A final fresh client checks that Qt still dispatches.
        for n in range(cycles + 1):
            final = n == cycles
            names = ["finn-settings-native"]
            if not final:
                names.append("finn-calculator-native")
            with contextlib.ExitStack() as group:
                running = []
                offsets = {}
                for name in names:
                    trace = root / (name + ".log")
                    log = group.enter_context(trace.open("w"))
                    child = group.enter_context(process([bin_dir / name], clients, stderr=log))
                    running.append((child, trace))

                def ready():
                    alive()
                    for child, trace in running:
                        events = trace.read_text(errors="replace")
                        if child.poll() is not None or re.search(r"wl_display[#@]1\.error\(", events):
                            raise RuntimeError(f"{trace.stem} failed in Qt cycle {n + 1}\n{events[-1500:]}")
                        if not submitted(events, final or n % 2 == 0, offsets.get(trace, 0)):
                            return False
                    return True

                wait_until(ready, f"No Qt client frame in cycle {n + 1}")
                if not final and n % 2 == 0:
                    # A single frame may never exercise the next shared-memory
                    # buffer. Force another redraw while Qt owns the first one.
                    for _, trace in running:
                        offsets[trace] = len(trace.read_text(errors="replace"))
                    dark = not dark
                    prefs.write_text(f"dark={int(dark)}\n")
                    wait_until(ready, f"No Qt client repaint in cycle {n + 1}")
                for child, _ in (running if n % 2 else reversed(running)):
                    child.terminate()
            alive()
        print(f"Qt survived {cycles} paired client disconnects and delivered a fresh frame")


def radio_fixtures(root, env):
    """Use named, disposable samples. No radio service or network access."""
    cases = {
        "nmcli -t -f DEVICE,TYPE,STATE,CONNECTION dev status": "wlan0:wifi:connected:Example",
        "nmcli -t -f WIFI general": "enabled",
        "nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY dev wifi list --rescan no":
            "*:Example:73:WPA3\n:Test\\:Guest:47:WPA2\n:Lab:33:\n:Studio:60:WPA2",
        "bluetoothctl show": "Controller 02:00:00:00:00:00\n Alias: Test adapter\n Powered: yes",
        "bluetoothctl devices Paired":
            "Device 02:00:00:00:00:01 Test keyboard\nDevice 02:00:00:00:00:02 Test mouse",
        "bluetoothctl devices Connected": "Device 02:00:00:00:00:01 Test keyboard",
    }
    directory = root / "fixtures"
    directory.mkdir()
    for name in ("nmcli", "bluetoothctl"):
        script = directory / name
        script.write_text(
            f"#!{sys.executable}\n"
            "import pathlib, sys\n"
            "me = pathlib.Path(__file__)\n"
            "command = ' '.join([me.name, *sys.argv[1:]])\n"
            "with me.with_name('calls').open('a') as log:\n"
            "    print(command, file=log)\n"
            "if me.with_name('offline').exists():\n"
            "    sys.exit(1)\n"
            f"print({cases!r}[command])\n"
        )
        script.chmod(0o700)

    def verify():
        commands = (directory / "calls").read_text().splitlines()
        if set(commands) != set(cases):
            raise RuntimeError(f"Unexpected radio queries: {commands}")

    return dict(env, PATH=str(directory) + os.pathsep + env["PATH"]), verify


def settings_routes(broker, client, desktop, env, root, pause, changed):
    """Exercise the real user broker, dispatching only to a private argv recorder."""
    from PIL import Image

    marker = root / "installed"
    registry = root / "registry"
    recorder = root / "record.py"
    output = root / "received"
    recorder.write_text(
        "import json, pathlib, sys\n"
        "with pathlib.Path(__file__).with_name('received').open('a') as log:\n"
        "    print(json.dumps(sys.argv[1:]), file=log)\n"
    )
    registry.write_text(f'settings|Settings|settings.svg|"{sys.executable}" "{recorder}"|Settings\n')
    output.touch()
    expected = []

    def received(page):
        expected.append(["--page=" + page])

        def check():
            rows = [json.loads(line) for line in output.read_text().splitlines()]
            if rows != expected[:len(rows)]:
                raise RuntimeError(f"Unexpected launch arguments: {rows}")
            return rows == expected

        wait_until(check, f"Missing Settings request for {page}")
        print(f"Received --page={page}", flush=True)

    def key(chord):
        return dict(action="key", chord=chord)

    def device_page(rows, previous=False, following=False):
        # Distinguish pending probes and adjacent pages even if the title
        # and background have already changed. Both scales use a 1280px JPEG.
        def visible(data):
            with Image.open(io.BytesIO(data)) as image:
                frame = image.convert("L")

            def ink(rect):
                low, high = frame.crop(rect).getextrema()
                return high - low > 90

            titles = [ink((513, y, 759, y + 24)) for y in (234, 294, 354, 414)]
            buttons = [ink((x, 479, x + 100, 505)) for x in (540, 720, 889)]
            return titles == [i < rows for i in range(4)] and buttons == [previous, following, True]
        return visible

    with process([broker, "--socket", env["FINN_SESSION_SOCK"], "--registry", registry,
                  "--installed", marker], env):
        wait_until(lambda: Path(env["FINN_SESSION_SOCK"]).is_socket(), "No private user broker")
        clients, verify_radios = radio_fixtures(root, env)
        with process([client, "--page=about"], clients) as settings:
            desktop.expect(x=240, y=166, width=800, height=500, focused=True)
            pause(0.6)
            about = desktop.capture("route-about")
            # The app is absent initially. Confirm the error and retry in the
            # same window after changing only the private installed marker.
            desktop.act(click(320, 298))
            pause(1.3)
            desktop.capture("fixture-wifi", device_page(4, following=True))
            desktop.act(key("PageDown"))
            desktop.capture("fixture-wifi-next", device_page(2, previous=True))
            desktop.act(key("PageUp"))
            desktop.capture("fixture-wifi-back", device_page(4, following=True))
            offline = root / "fixtures/offline"
            offline.touch()
            desktop.act(key("F5"))
            desktop.capture("fixture-wifi-offline", device_page(1))
            offline.unlink()
            desktop.act(key("F5"))
            desktop.capture("fixture-wifi-recovered", device_page(4, following=True))
            desktop.act(click(720, 539))
            pause(1.3)
            footer = (502, 640, 1028, 664)

            def error_visible(data):
                with Image.open(io.BytesIO(data)) as frame:
                    pixels = frame.crop(footer).convert("RGB")
                    values = (pixels.getpixel((x, y)) for y in range(pixels.height)
                              for x in range(pixels.width))
                    return sum(r - max(g, b) > 35 for r, g, b in values) > 30

            desktop.capture("route-unavailable", error_visible)
            if output.stat().st_size:
                raise RuntimeError("Uninstalled app received a launch request")
            marker.write_text("settings\n")
            desktop.act(key("Ctrl+F"), dict(action="type", text="missing"))
            desktop.capture("route-empty", changed(about, (252, 320, 480, 640), 3))
            desktop.act(click(462, 245))
            pause(0.4)
            desktop.act(dict(action="type", text="wifx"), key("Shift+Left"),
                        dict(action="type", text="i"), key("Down"), key("Enter"))
            pause(1.3)
            has_message = changed(about, footer, 0.5)
            desktop.capture("route-retry", lambda data: not has_message(data))
            desktop.act(click(720, 539))
            received("wifi")
            pause(1.3)
            desktop.act(click(320, 339))
            pause(1.3)
            desktop.capture("fixture-bluetooth", device_page(3))
            offline.touch()
            desktop.act(key("F5"))
            desktop.capture("fixture-bluetooth-offline", device_page(1))
            offline.unlink()
            desktop.act(key("F5"))
            desktop.capture("fixture-bluetooth-recovered", device_page(3))
            verify_radios()
            desktop.act(click(720, 539))
            received("bluetooth")
            pause(1.3)
            desktop.act(click(320, 436))
            pause(0.4)
            general = desktop.capture("route-general", changed(about, (502, 230, 1028, 494), 2))
            for page, y in (("language", 313), ("mouse", 351), ("users", 389),
                            ("deepsystem", 427), ("compat", 503), ("updates", 541),
                            ("general", 590)):
                desktop.act(click(650, y))
                received(page)
                pause(1.3)
            desktop.act(click(650, 465))
            pause(1.3)
            desktop.capture("route-power", changed(general, (502, 292, 1028, 493), 1))
            desktop.act(click(720, 539))
            received("power")
            desktop.act(click(1020, 186))
            if settings.wait(timeout=30):
                raise RuntimeError("Settings failed during sidebar routing")
            wait_until(lambda: not desktop.windows(), "Settings route surface leaked")
        for page, y in (("network", 539), ("appearance", 552), ("sound", 539), ("displays", 539)):
            with process([client, "--page=" + page], env) as settings:
                desktop.expect(x=240, y=166, width=800, height=500, focused=True)
                pause(1.3)
                desktop.capture("route-" + page)
                if page == "displays":
                    desktop.act(click(950, 493))
                    pause(1.3)
                    desktop.capture("route-displays-refresh")
                desktop.act(click(720, y))
                received(page)
                desktop.act(click(1020, 186))
                if settings.wait(timeout=30):
                    raise RuntimeError(f"Settings failed on {page}")
                wait_until(lambda: not desktop.windows(), f"Surface leaked on {page}")
        for page in ("keyboard", "privacy"):
            subprocess.run([client, "--page=" + page], env=env, timeout=20, check=True)
            received(page)
        for invalid in (["--page=missing"], ["--page=wifi", "--page=sound"]):
            if not subprocess.run([client, *invalid], env=env, timeout=20,
                                  stderr=subprocess.PIPE).returncode:
                raise RuntimeError("Bad Settings arguments accepted")
        if [json.loads(line) for line in output.read_text().splitlines()] != expected:
            raise RuntimeError("Extra Settings launch request")
        (desktop.destination / "launches.json").write_text(json.dumps(expected, indent=2))


def review(bin_dir, destination, dark, root, scale, settle, broker=None):
    from PIL import Image, ImageChops, ImageStat

    def changed(before, rect, minimum):
        # Both scales are captured at the same logical resolution. Ignore
        # transient hover/focus feedback outside the area under test.
        def crop(data):
            with Image.open(io.BytesIO(data)) as frame:
                return frame.crop(rect).convert("RGB")
        baseline = crop(before)

        def visible(data):
            delta = ImageChops.difference(baseline, crop(data)).convert("L")
            return ImageStat.Stat(delta).mean[0] > minimum
        return visible

    def pause(seconds):
        time.sleep(max(seconds, settle))

    (root / ".config/finn").mkdir(parents=True)
    (root / ".config/finn/settings").write_text(f"dark={int(dark)}\n")
    marker = root / "login-user"
    marker.write_text(f"review\n{os.getuid()}\n")
    path = root / "wayland"
    env = dict(os.environ, HOME=str(root), XDG_RUNTIME_DIR=str(root),
               XDG_CONFIG_HOME=str(root / ".config"), XDG_CACHE_HOME=str(root / ".cache"),
               FINN_SESSION_SOCK=str(root / "session.sock"),
               WAYLAND_DISPLAY=str(path), FINN_WAYLAND_SOCK=str(path))
    for key in ("WAYLAND_SOCKET", "DISPLAY", "NOTIFY_SOCKET", "DBUS_SESSION_BUS_ADDRESS"):
        env.pop(key, None)
    server = [bin_dir / "finn-comp-rs", "--headless", "--socket", path,
              "--state-dir", root, "--login-marker", marker, "--width", str(1280 * scale),
              "--height", str(832 * scale), "--scale", str(scale), "--dark" if dark else "--light"]
    with contextlib.ExitStack() as stack:
        stack.enter_context(process(server, env))
        wait_until(lambda: connected(path), "No compositor listener")
        mcp = stack.enter_context(process([bin_dir / "finn-mcp"], env, stdin=subprocess.PIPE,
                                          stdout=subprocess.PIPE, text=True))
        desktop = Desktop(mcp, destination, scale)
        if broker:
            return settings_routes(broker, bin_dir / "finn-settings-native", desktop, env,
                                   root, pause, changed)
        rest = desktop.capture("wallpaper")
        settings = stack.enter_context(process([bin_dir / "finn-settings-native"], env))
        normal = dict(x=240, y=166, width=800, height=500, maximized=False, minimized=False)
        desktop.expect(**normal, focused=True)
        wid = desktop.windows()[0]["id"]
        pause(0.8)
        about = desktop.capture("about")
        desktop.act(dict(action="pointer", x=320, y=558))
        pause(0.4)
        desktop.capture("hover", changed(about, (352, 546, 470, 570), 4))
        desktop.act(click(320, 558))
        pause(1.3)
        detail = (502, 230, 1028, 390)
        sound = desktop.capture("sound", changed(about, detail, 2))
        desktop.act(click(330, 247), dict(action="type", text="abo"))
        pause(0.6)
        # A focused search box alone also changes the JPEG. Wait for the
        # nonmatching rows below the first result to actually disappear.
        filtered = desktop.capture("filtered", changed(sound, (252, 320, 480, 640), 3))
        if len({rest, about, sound, filtered}) != 4:
            raise RuntimeError("Expected distinct wallpaper, About, Sound and filtered frames")
        desktop.act(dict(action="key", chord="Enter"), click(960, 186))
        desktop.expect(x=0, y=0, width=1280, height=832, maximized=True)
        pause(0.8)
        desktop.capture("maximized")
        desktop.act(click(1200, 20))
        desktop.expect(**normal)
        pause(0.8)
        restored = desktop.capture("restored")
        desktop.act(click(320, 380))
        pause(1.5)
        desktop.capture("network", changed(restored, detail, 2))
        desktop.act(click(950, 493))
        pause(1.5)
        desktop.capture("network-refresh")
        desktop.act(click(320, 478))
        pause(1.5)
        original = desktop.capture("appearance")
        prefs = root / ".config/finn/settings"

        def change_theme(to_dark):
            desktop.act(click(900 if to_dark else 600, 285))
            wait_until(lambda: f"dark={int(to_dark)}" in prefs.read_text().splitlines(),
                       "Appearance did not persist the requested scheme")
            pause(1.5)

        change_theme(not dark)
        desktop.capture("live-theme", changed(original, (507, 550, 995, 610), 80))
        change_theme(dark)
        desktop.act(click(990, 186))
        desktop.expect(minimized=True, focused=False)
        pause(0.8)
        if desktop.capture("minimized") != rest:
            raise RuntimeError("Minimized client still visible")
        desktop.act(dict(action="focus", id=wid))
        desktop.expect(**normal, focused=True)
        pause(0.8)
        desktop.act(click(1020, 186))
        if settings.wait(timeout=30):
            raise RuntimeError("Settings exited abnormally")
        wait_until(lambda: not desktop.windows(), "Settings surface leaked")
        calc = stack.enter_context(process([bin_dir / "finn-calculator-native"], env))
        desktop.expect(x=450, y=146, width=380, height=540, focused=True)
        pause(0.8)
        desktop.act(dict(action="type", text="2+3*4"), dict(action="key", chord="Enter"))
        pause(0.8)
        desktop.capture("calculator")
        calc_id = desktop.windows()[0]["id"]
        other = stack.enter_context(process([bin_dir / "finn-settings-native"], env))

        def focused(calculator):
            windows = desktop.windows()
            return len(windows) == 2 and all(
                w["focused"] == ((w["id"] == calc_id) == calculator) for w in windows
            )

        wait_until(lambda: focused(False), "New client did not receive focus")
        pause(0.8)
        desktop.act(click(650, 158))
        wait_until(lambda: focused(True), "Exposed calculator did not regain focus")
        pause(0.5)
        desktop.capture("overlap")
        desktop.act(click(330, 247))
        wait_until(lambda: focused(False), "Click on exposed search did not raise Settings")
        desktop.act(click(1020, 186))
        if other.wait(timeout=30):
            raise RuntimeError("Second Settings client exited abnormally")
        desktop.expect(id=calc_id, focused=True)
        desktop.act(click(810, 166))
        if calc.wait(timeout=30):
            raise RuntimeError("Calculator exited abnormally")
        wait_until(lambda: not desktop.windows(), "Calculator surface leaked")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bin_dir", type=Path)
    parser.add_argument("output", type=Path, nargs="?", help="capture directory for the Rust compositor")
    parser.add_argument("--dark", action="store_true")
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--qt-compositor", type=Path,
                        help="run a separate offscreen disconnect test with a built Qt finn-comp")
    parser.add_argument("--session-broker", type=Path,
                        help="check Settings routes with a private finn-session-rs and test registry")
    parser.add_argument("--cycles", type=int, help="number of paired Qt disconnects (default 10)")
    parser.add_argument("--settle", type=int, choices=range(0, 31), default=0,
                        help="minimum seconds between input and capture on slow emulators")
    args = parser.parse_args()
    if not os.getuid():
        parser.error("Use an unprivileged Linux review account")
    if args.cycles is not None and (not args.qt_compositor or args.cycles < 1):
        parser.error("--cycles requires --qt-compositor and a positive count")
    with tempfile.TemporaryDirectory() as runtime:
        if args.qt_compositor:
            if args.output or args.dark or args.scale != 1 or args.settle or args.session_broker:
                parser.error("Capture options cannot be combined with --qt-compositor")
            qt_disconnects(args.qt_compositor.resolve(), args.bin_dir.resolve(),
                           Path(runtime), args.cycles or 10)
        else:
            if not args.output:
                parser.error("Specify a capture directory or --qt-compositor")
            args.output.mkdir(parents=True, exist_ok=True)
            review(args.bin_dir.resolve(), args.output, args.dark, Path(runtime), args.scale, args.settle,
                   args.session_broker.resolve() if args.session_broker else None)
